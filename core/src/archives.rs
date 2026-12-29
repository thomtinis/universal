use crate::output;
use crate::tool::{ToolError, stop_if_cancelled};
use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use flate2::Compression;
use flate2::read::MultiGzDecoder;
use flate2::write::GzEncoder;
use sevenz_rust2::encoder_options::AesEncoderOptions;
use sevenz_rust2::{
    ArchiveEntry, ArchiveReader, ArchiveWriter, EncoderConfiguration, EncoderMethod, NtTime,
    Password,
};
use std::cell::Cell;
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::SystemTime;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{AesMode, ZipArchive, ZipWriter};

const MAX_ENTRIES: usize = 200_000;
const ALWAYS_ALLOWED_BYTES: u64 = 1_000_000_000;
const MAX_EXPANSION: u64 = 500;
const MAX_TAR_HEADER_BYTES: u64 = 1 << 20;
const MAX_7Z_MEMORY_KIB: usize = 1024 * 1024;
const BUFFER_BYTES: usize = 1 << 16;
const TAR_MARK: std::ops::Range<usize> = 257..262;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const TOO_LARGE: &str = "It expands far more than normal files do, so it was stopped";
const RESERVED_NAMES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub bytes: u64,
    pub folder: bool,
    pub link: bool,
    pub modified: Option<SystemTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Zip,
    SevenZip,
    Tar,
    TarGz,
    TarZst,
    Gz,
    Zst,
    Rar,
}

type Visitor<'a> = dyn FnMut(&Entry, &mut dyn Read) -> Result<(), ToolError> + 'a;

fn damaged(error: impl std::fmt::Display) -> ToolError {
    ToolError::Archive(error.to_string())
}

fn kind_of(path: &Path) -> Result<Kind, ToolError> {
    let start = read_start(File::open(path)?)?;
    let holds_tar = |inner: &[u8]| inner.get(TAR_MARK) == Some(b"ustar");
    let unpacked =
        |reader: io::Result<Vec<u8>>| reader.map(|start| holds_tar(&start)).unwrap_or(false);
    let file = || File::open(path).map(BufReader::new);
    Ok(match &start[..] {
        [b'P', b'K', 3, 4, ..] | [b'P', b'K', 5, 6, ..] => Kind::Zip,
        [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C, ..] => Kind::SevenZip,
        [b'R', b'a', b'r', b'!', 0x1A, 7, ..] => Kind::Rar,
        [0x1F, 0x8B, ..] if unpacked(read_start(MultiGzDecoder::new(file()?))) => Kind::TarGz,
        [0x1F, 0x8B, ..] => Kind::Gz,
        [0x28, 0xB5, 0x2F, 0xFD, ..]
            if unpacked(zstd::Decoder::new(file()?).and_then(read_start)) =>
        {
            Kind::TarZst
        }
        [0x28, 0xB5, 0x2F, 0xFD, ..] => Kind::Zst,
        _ if holds_tar(&start) => Kind::Tar,
        _ => return Err(ToolError::Archive("The format is not supported".into())),
    })
}

fn read_start(reader: impl Read) -> io::Result<Vec<u8>> {
    let mut start = Vec::new();
    reader.take(512).read_to_end(&mut start)?;
    Ok(start)
}

fn visit(
    path: &Path,
    password: &str,
    contents: bool,
    cancel: &AtomicBool,
    visitor: &mut Visitor,
) -> Result<(), ToolError> {
    let budget = Budget::for_archive(path, cancel)?;
    let mut count = 0;
    let mut counted = |entry: &Entry, reader: &mut dyn Read| {
        count += 1;
        if count > MAX_ENTRIES {
            return Err(ToolError::Archive("It holds too many entries".into()));
        }
        visitor(entry, reader)
    };
    let open = || File::open(path).map(BufReader::new);
    match kind_of(path)? {
        Kind::Zip => visit_zip(open()?, password, contents, &mut counted),
        Kind::SevenZip => visit_7z(open()?, password, contents, budget, &mut counted),
        Kind::Tar => visit_tar(open()?, budget, &mut counted),
        Kind::TarGz => visit_tar(MultiGzDecoder::new(open()?), budget, &mut counted),
        Kind::TarZst => visit_tar(zstd::Decoder::new(open()?)?, budget, &mut counted),
        Kind::Gz => counted(&only_entry(path), &mut MultiGzDecoder::new(open()?)),
        Kind::Zst => counted(&only_entry(path), &mut zstd::Decoder::new(open()?)?),
        Kind::Rar => visit_rar(path, budget, &mut counted),
    }
}

fn only_entry(path: &Path) -> Entry {
    let name = path.file_stem().unwrap_or(OsStr::new("content"));
    Entry {
        name: name.to_string_lossy().into_owned(),
        bytes: 0,
        folder: false,
        link: false,
        modified: None,
    }
}

fn visit_zip(
    source: impl Read + Seek,
    password: &str,
    contents: bool,
    visitor: &mut Visitor,
) -> Result<(), ToolError> {
    let mut archive = ZipArchive::new(source).map_err(damaged)?;
    for index in 0..archive.len() {
        let (entry, encrypted) = {
            let file = archive.by_index_raw(index).map_err(damaged)?;
            let entry = Entry {
                name: file.name().map_err(damaged)?.into_owned(),
                bytes: file.size(),
                folder: file.is_dir(),
                link: file.is_symlink(),
                modified: file
                    .last_modified()
                    .and_then(|moment| NaiveDateTime::try_from(moment).ok())
                    .and_then(|moment| Local.from_local_datetime(&moment).earliest())
                    .map(SystemTime::from),
            };
            (entry, file.encrypted())
        };
        if !contents || entry.folder {
            visitor(&entry, &mut io::empty())?;
        } else if encrypted {
            if password.is_empty() {
                return Err(ToolError::WrongPassword);
            }
            let mut file = archive
                .by_index_decrypt(index, password.as_bytes())
                .map_err(|_| ToolError::WrongPassword)?;
            visitor(&entry, &mut file)?;
        } else {
            visitor(&entry, &mut archive.by_index(index).map_err(damaged)?)?;
        }
    }
    Ok(())
}

fn describe_7z(entry: &ArchiveEntry) -> Entry {
    Entry {
        name: entry.name().to_owned(),
        bytes: entry.size(),
        folder: entry.is_directory(),
        link: false,
        modified: entry
            .has_last_modified_date
            .then(|| SystemTime::from(entry.last_modified_date())),
    }
}

fn visit_7z(
    source: impl Read + Seek,
    password: &str,
    contents: bool,
    mut budget: Budget,
    visitor: &mut Visitor,
) -> Result<(), ToolError> {
    let explain = |error: sevenz_rust2::Error| match error {
        sevenz_rust2::Error::PasswordRequired | sevenz_rust2::Error::MaybeBadPassword(_) => {
            ToolError::WrongPassword
        }
        other => damaged(other),
    };
    let mut reader =
        ArchiveReader::new_with_memory_limit(source, Password::from(password), MAX_7Z_MEMORY_KIB)
            .map_err(explain)?;
    if !contents {
        return reader
            .archive()
            .files
            .iter()
            .try_for_each(|entry| visitor(&describe_7z(entry), &mut io::empty()));
    }
    let mut failure = None;
    let outcome = reader.for_each_entries(|entry, content| {
        let visited = visitor(&describe_7z(entry), content)
            .and_then(|()| budget.copy(content, &mut io::sink()));
        visited.map_err(|error| {
            let message = error.to_string();
            failure = Some(error);
            sevenz_rust2::Error::from(io::Error::other(message))
        })?;
        Ok(true)
    });
    match failure {
        Some(ToolError::Io(error)) if !password.is_empty() => {
            Err(damaged(format!("{error}. The password may be wrong")))
        }
        Some(error) => Err(error),
        None => outcome.map_err(explain),
    }
}

struct TarLimits<'a> {
    total: Cell<u64>,
    header: Cell<u64>,
    in_content: Cell<bool>,
    allowed: u64,
    cancel: &'a AtomicBool,
}

struct Guarded<'a, R> {
    source: R,
    limits: &'a TarLimits<'a>,
}

impl<R: Read> Read for Guarded<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let limits = self.limits;
        if limits.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other(ToolError::Cancelled));
        }
        let length = self.source.read(buffer)?;
        limits.total.set(limits.total.get() + length as u64);
        if !limits.in_content.get() {
            limits.header.set(limits.header.get() + length as u64);
        }
        if limits.total.get() > limits.allowed || limits.header.get() > MAX_TAR_HEADER_BYTES {
            return Err(io::Error::other(TOO_LARGE));
        }
        Ok(length)
    }
}

fn visit_tar(
    source: impl Read,
    mut budget: Budget,
    visitor: &mut Visitor,
) -> Result<(), ToolError> {
    let limits = TarLimits {
        total: Cell::new(0),
        header: Cell::new(0),
        in_content: Cell::new(false),
        allowed: budget.allowed.saturating_mul(2),
        cancel: budget.cancel,
    };
    let guarded = Guarded {
        source,
        limits: &limits,
    };
    let outcome = visit_tar_entries(guarded, &limits, &mut budget, visitor);
    stop_if_cancelled(budget.cancel)?;
    outcome
}

fn visit_tar_entries(
    source: Guarded<impl Read>,
    limits: &TarLimits,
    budget: &mut Budget,
    visitor: &mut Visitor,
) -> Result<(), ToolError> {
    let mut archive = tar::Archive::new(source);
    for entry in archive.entries().map_err(damaged)? {
        let mut entry = entry.map_err(damaged)?;
        let kind = entry.header().entry_type();
        let described = Entry {
            name: String::from_utf8_lossy(&entry.path_bytes()).into_owned(),
            bytes: entry.size(),
            folder: kind.is_dir(),
            link: !kind.is_dir() && !kind.is_file() && !kind.is_contiguous(),
            modified: entry
                .header()
                .mtime()
                .ok()
                .and_then(|seconds| DateTime::from_timestamp(seconds.try_into().ok()?, 0))
                .map(SystemTime::from),
        };
        if !kind.is_pax_global_extensions() {
            limits.in_content.set(true);
            visitor(&described, &mut entry)?;
            budget.copy(&mut entry, &mut io::sink())?;
            limits.in_content.set(false);
        }
        limits.header.set(0);
    }
    Ok(())
}

fn visit_rar(path: &Path, budget: Budget, visitor: &mut Visitor) -> Result<(), ToolError> {
    let system = std::env::var_os("SYSTEMROOT").unwrap_or_else(|| "C:\\Windows".into());
    let mut source = OsString::from("@");
    source.push(path);
    let mut reader = Command::new(Path::new(&system).join("System32").join("tar.exe"))
        .args(["--format", "pax", "-cf", "-"])
        .arg(source)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|_| ToolError::Archive("Windows has no RAR reader on this computer".into()))?;
    let complaints = reader.stderr.take().map(|mut errors| {
        thread::spawn(move || io::copy(&mut errors, &mut io::sink()).unwrap_or(1))
    });
    let mut found = false;
    let outcome = match reader.stdout.take() {
        Some(output) => visit_tar(BufReader::new(output), budget, &mut |entry, content| {
            found = true;
            visitor(entry, content)
        }),
        None => Err(ToolError::Crashed),
    };
    if outcome.is_err() {
        let _ = reader.kill();
    }
    let status = reader.wait()?;
    let complained = complaints.is_none_or(|errors| errors.join().map_or(true, |bytes| bytes > 0));
    outcome?;
    if complained || !found || !status.success() {
        return Err(ToolError::Archive(
            "Windows could not read all of this RAR file. It may be damaged or encrypted".into(),
        ));
    }
    Ok(())
}

pub fn list(path: &Path, password: &str, cancel: &AtomicBool) -> Result<Vec<Entry>, ToolError> {
    let mut entries = Vec::new();
    visit(path, password, false, cancel, &mut |entry, _| {
        entries.push(entry.clone());
        Ok(())
    })?;
    Ok(entries)
}

struct Budget<'a> {
    used: u64,
    allowed: u64,
    cancel: &'a AtomicBool,
}

impl<'a> Budget<'a> {
    fn for_archive(path: &Path, cancel: &'a AtomicBool) -> io::Result<Self> {
        let packed = fs::metadata(path)?.len();
        Ok(Self {
            used: 0,
            allowed: ALWAYS_ALLOWED_BYTES.max(packed.saturating_mul(MAX_EXPANSION)),
            cancel,
        })
    }

    fn copy(&mut self, from: &mut dyn Read, to: &mut dyn Write) -> Result<u64, ToolError> {
        let mut buffer = vec![0; BUFFER_BYTES];
        let mut copied = 0;
        loop {
            stop_if_cancelled(self.cancel)?;
            let length = from.read(&mut buffer)?;
            if length == 0 {
                return Ok(copied);
            }
            copied += length as u64;
            self.used += length as u64;
            if self.used > self.allowed {
                return Err(ToolError::Archive(TOO_LARGE.into()));
            }
            to.write_all(&buffer[..length])?;
        }
    }
}

pub fn test(path: &Path, password: &str, cancel: &AtomicBool) -> Result<usize, ToolError> {
    let mut budget = Budget::for_archive(path, cancel)?;
    let mut files = 0;
    visit(path, password, true, cancel, &mut |entry, content| {
        budget.copy(content, &mut io::sink())?;
        files += usize::from(!entry.folder && !entry.link);
        Ok(())
    })?;
    Ok(files)
}

pub fn safe_path(name: &str) -> Option<PathBuf> {
    if name.starts_with(['/', '\\']) {
        return None;
    }
    let parts: Vec<&str> = name
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    (!parts.is_empty() && parts.iter().all(|part| is_safe_name(part)))
        .then(|| parts.iter().collect())
}

pub fn is_safe_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_uppercase();
    let is_port = ["COM", "LPT"].iter().any(|port| {
        stem.strip_prefix(port)
            .is_some_and(|rest| rest.chars().count() == 1 && rest.chars().all(|c| c.is_numeric()))
    });
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.contains(|c: char| c.is_control() || "<>:\"/\\|?*".contains(c))
        && !is_port
        && !RESERVED_NAMES.contains(&stem.as_str())
}

pub struct Extracted {
    pub folder: PathBuf,
    pub files: usize,
    pub skipped: Vec<String>,
}

pub fn extract(
    path: &Path,
    password: &str,
    selected: Option<&HashSet<String>>,
    parent: &Path,
    cancel: &AtomicBool,
) -> Result<Extracted, ToolError> {
    let folder = output::create_new_folder(parent, path.file_stem().unwrap_or(path.as_os_str()))?;
    let outcome = extract_into(path, password, selected, &folder, cancel);
    if outcome.is_err() {
        fs::remove_dir_all(&folder)?;
    }
    outcome
}

fn origin_mark(path: &Path) -> PathBuf {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    stream.into()
}

fn extract_into(
    path: &Path,
    password: &str,
    selected: Option<&HashSet<String>>,
    folder: &Path,
    cancel: &AtomicBool,
) -> Result<Extracted, ToolError> {
    let mut budget = Budget::for_archive(path, cancel)?;
    let origin = fs::read(origin_mark(path)).ok();
    let mut files = 0;
    let mut skipped = Vec::new();
    visit(path, password, true, cancel, &mut |entry, content| {
        if selected.is_some_and(|names| !names.contains(&entry.name)) {
            return Ok(());
        }
        let Some(relative) = safe_path(&entry.name).filter(|_| !entry.link) else {
            skipped.push(entry.name.clone());
            return Ok(());
        };
        let target = folder.join(relative);
        if entry.folder {
            fs::create_dir_all(&target)?;
            return Ok(());
        }
        let parent = target.parent().unwrap_or(folder);
        fs::create_dir_all(parent)?;
        let (mut file, target) = output::create_like_named(&target)?;
        budget.copy(content, &mut file)?;
        if let Some(origin) = &origin {
            let _ = fs::write(origin_mark(&target), origin);
        }
        if let Some(modified) = entry.modified {
            let _ = file.set_modified(modified);
        }
        files += 1;
        Ok(())
    })?;
    if let Some(names) = selected.filter(|_| files == 0) {
        return Err(damaged(format!(
            "None of the {} chosen files were found",
            names.len()
        )));
    }
    Ok(Extracted {
        folder: folder.to_owned(),
        files,
        skipped,
    })
}

enum Packer {
    Zip(Box<ZipWriter<File>>, Option<String>),
    SevenZip(Box<ArchiveWriter<File>>),
    TarGz(Box<tar::Builder<GzEncoder<BufWriter<File>>>>),
    TarZst(Box<tar::Builder<zstd::Encoder<'static, BufWriter<File>>>>),
}

impl Packer {
    fn new(file: File, extension: &str, password: &str) -> Result<Self, ToolError> {
        let secret = (!password.is_empty()).then(|| password.to_owned());
        if secret.is_some() && !matches!(extension, "zip" | "7z") {
            return Err(ToolError::Settings(
                "Only ZIP and 7Z archives can have a password".into(),
            ));
        }
        Ok(match extension {
            "zip" => Self::Zip(Box::new(ZipWriter::new(file)), secret),
            "7z" => {
                let mut writer = ArchiveWriter::new(file).map_err(damaged)?;
                if let Some(secret) = secret {
                    writer.set_content_methods(vec![
                        AesEncoderOptions::new(Password::from(secret.as_str())).into(),
                        EncoderConfiguration::new(EncoderMethod::LZMA2),
                    ]);
                }
                Self::SevenZip(Box::new(writer))
            }
            "tar.gz" => Self::TarGz(Box::new(tar::Builder::new(GzEncoder::new(
                BufWriter::new(file),
                Compression::default(),
            )))),
            "tar.zst" => {
                let encoder = zstd::Encoder::new(BufWriter::new(file), 10)?;
                Self::TarZst(Box::new(tar::Builder::new(encoder)))
            }
            other => return Err(ToolError::Settings(format!("{other} is not supported"))),
        })
    }

    fn add(
        &mut self,
        entry: &Entry,
        content: &mut dyn Read,
        budget: &mut Budget,
    ) -> Result<(), ToolError> {
        match self {
            Self::Zip(writer, password) => add_to_zip(writer, password, entry, content, budget),
            Self::SevenZip(writer) => add_to_7z(writer, entry, content, budget),
            Self::TarGz(builder) => add_to_tar(builder, entry, content, budget),
            Self::TarZst(builder) => add_to_tar(builder, entry, content, budget),
        }
    }

    fn finish(self) -> Result<(), ToolError> {
        match self {
            Self::Zip(writer, _) => writer.finish().map_err(damaged)?.sync_all()?,
            Self::SevenZip(writer) => writer.finish()?.sync_all()?,
            Self::TarGz(builder) => builder.into_inner()?.finish()?.flush()?,
            Self::TarZst(builder) => builder.into_inner()?.finish()?.flush()?,
        }
        Ok(())
    }
}

fn add_to_zip(
    writer: &mut ZipWriter<File>,
    password: &Option<String>,
    entry: &Entry,
    content: &mut dyn Read,
    budget: &mut Budget,
) -> Result<(), ToolError> {
    let mut options = SimpleFileOptions::default().large_file(true);
    if let Some(moment) = entry
        .modified
        .map(|modified| DateTime::<Local>::from(modified).naive_local())
        .and_then(|moment| zip::DateTime::try_from(moment).ok())
    {
        options = options.last_modified_time(moment);
    }
    if entry.folder {
        return writer.add_directory(&entry.name, options).map_err(damaged);
    }
    match password {
        Some(password) => writer.start_file(
            &entry.name,
            options.with_aes_encryption(AesMode::Aes256, password),
        ),
        None => writer.start_file(&entry.name, options),
    }
    .map_err(damaged)?;
    budget.copy(content, writer)?;
    Ok(())
}

struct Metered<'a, 'b, 'c> {
    content: &'a mut dyn Read,
    budget: &'b mut Budget<'c>,
    failure: Option<ToolError>,
}

impl Read for Metered<'_, '_, '_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut target = &mut *buffer;
        let room = target.len();
        let mut limited = (&mut *self.content).take(room.min(BUFFER_BYTES) as u64);
        match self.budget.copy(&mut limited, &mut target) {
            Ok(length) => Ok(length as usize),
            Err(error) => {
                let message = error.to_string();
                self.failure = Some(error);
                Err(io::Error::other(message))
            }
        }
    }
}

fn add_to_7z(
    writer: &mut ArchiveWriter<File>,
    entry: &Entry,
    content: &mut dyn Read,
    budget: &mut Budget,
) -> Result<(), ToolError> {
    let mut described = if entry.folder {
        ArchiveEntry::new_directory(&entry.name)
    } else {
        ArchiveEntry::new_file(&entry.name)
    };
    if let Some(modified) = entry.modified.and_then(|time| NtTime::try_from(time).ok()) {
        described.has_last_modified_date = true;
        described.last_modified_date = modified;
    }
    let mut metered = Metered {
        content,
        budget,
        failure: None,
    };
    let source = (!entry.folder).then_some(&mut metered);
    let outcome = writer
        .push_archive_entry(described, source)
        .map(|_| ())
        .map_err(damaged);
    metered.failure.map_or(outcome, Err)
}

fn add_to_tar(
    builder: &mut tar::Builder<impl Write>,
    entry: &Entry,
    content: &mut dyn Read,
    budget: &mut Budget,
) -> Result<(), ToolError> {
    let mut header = tar::Header::new_gnu();
    header.set_mode(if entry.folder { 0o755 } else { 0o644 });
    header.set_size(if entry.folder { 0 } else { entry.bytes });
    header.set_entry_type(if entry.folder {
        tar::EntryType::Directory
    } else {
        tar::EntryType::Regular
    });
    let age = entry
        .modified
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok());
    header.set_mtime(age.map_or(0, |age| age.as_secs()));
    if entry.folder {
        return Ok(builder.append_data(&mut header, &entry.name, io::empty())?);
    }
    let mut metered = Metered {
        content,
        budget,
        failure: None,
    };
    let before = metered.budget.used;
    let outcome = builder.append_data(&mut header, &entry.name, &mut metered);
    if let Some(error) = metered.failure {
        return Err(error);
    }
    outcome?;
    if metered.budget.used - before != entry.bytes {
        return Err(damaged(format!(
            "{} changed its size while reading",
            entry.name
        )));
    }
    Ok(())
}

fn write_archive(
    dir: &Path,
    stem: &OsStr,
    extension: &str,
    password: &str,
    fill: impl FnOnce(&mut Packer) -> Result<(), ToolError>,
) -> Result<PathBuf, ToolError> {
    let (file, path) = output::create_unused(dir, stem, extension)?;
    let outcome = Packer::new(file, extension, password).and_then(|mut packer| {
        fill(&mut packer)?;
        packer.finish()
    });
    if let Err(error) = outcome {
        fs::remove_file(&path)?;
        return Err(error);
    }
    Ok(path)
}

pub fn create(
    inputs: &[PathBuf],
    extension: &str,
    password: &str,
    cancel: &AtomicBool,
) -> Result<Created, ToolError> {
    let first = inputs
        .first()
        .ok_or_else(|| ToolError::Settings("Choose files or a folder first".into()))?;
    let dir = first.parent().unwrap_or(first);
    let stem = if first.is_dir() {
        first.file_name()
    } else {
        first.file_stem()
    };
    let mut budget = Budget {
        used: 0,
        allowed: u64::MAX,
        cancel,
    };
    let (sources, skipped) = collect(inputs)?;
    let path = write_archive(
        dir,
        stem.unwrap_or(OsStr::new("archive")),
        extension,
        password,
        |packer| {
            for (path, entry) in &sources {
                if entry.folder {
                    packer.add(entry, &mut io::empty(), &mut budget)?;
                } else {
                    packer.add(entry, &mut File::open(path)?, &mut budget)?;
                }
            }
            Ok(())
        },
    )?;
    Ok(Created { path, skipped })
}

type Sources = Vec<(PathBuf, Entry)>;

fn collect(inputs: &[PathBuf]) -> Result<(Sources, Vec<String>), ToolError> {
    let mut sources = Vec::new();
    let mut skipped = Vec::new();
    let mut names = HashSet::new();
    for input in inputs {
        let root = input.parent().unwrap_or(input);
        for item in WalkDir::new(input).sort_by_file_name() {
            let item = item.map_err(io::Error::from)?;
            let metadata = item.metadata().map_err(io::Error::from)?;
            if !metadata.is_dir() && !metadata.is_file() {
                skipped.push(item.path().to_string_lossy().into_owned());
                continue;
            }
            let relative = item.path().strip_prefix(root).unwrap_or(item.path());
            let name = relative.to_string_lossy().replace('\\', "/");
            if !names.insert(name.to_lowercase()) {
                return Err(ToolError::Settings(format!("{name} was chosen twice")));
            }
            sources.push((
                item.path().to_owned(),
                Entry {
                    name,
                    bytes: metadata.len(),
                    folder: metadata.is_dir(),
                    link: false,
                    modified: metadata.modified().ok(),
                },
            ));
        }
    }
    Ok((sources, skipped))
}

pub struct Created {
    pub path: PathBuf,
    pub skipped: Vec<String>,
}

pub fn convert(
    path: &Path,
    password: &str,
    extension: &str,
    new_password: &str,
    cancel: &AtomicBool,
) -> Result<Created, ToolError> {
    if matches!(kind_of(path)?, Kind::Gz | Kind::Zst) && extension.starts_with("tar") {
        return Err(ToolError::Settings(
            "This file holds a single compressed file. Choose ZIP or 7Z".into(),
        ));
    }
    let mut budget = Budget::for_archive(path, cancel)?;
    let mut skipped = Vec::new();
    let stem = path.file_stem().unwrap_or(path.as_os_str());
    let stem = Path::new(stem)
        .extension()
        .filter(|inner| inner.eq_ignore_ascii_case("tar"))
        .and(Path::new(stem).file_stem())
        .unwrap_or(stem);
    let output = write_archive(
        path.parent().unwrap_or(path),
        stem,
        extension,
        new_password,
        |packer| {
            visit(path, password, true, cancel, &mut |entry, content| {
                if entry.link || safe_path(&entry.name).is_none() {
                    skipped.push(entry.name.clone());
                    return Ok(());
                }
                packer.add(entry, content, &mut budget)
            })
        },
    )?;
    Ok(Created {
        path: output,
        skipped,
    })
}
