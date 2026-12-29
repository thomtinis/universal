use crate::folders::{files_in, has_extension, move_to_recycle_bin};
use crate::moves::{Move, move_new};
use crate::output;
use crate::tool::{ToolError, stop_if_cancelled};
use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, FileTimes};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::os::windows::fs::FileTimesExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;
use walkdir::WalkDir;

const COMPARED_BYTES: u64 = 1 << 20;
const MAX_PARTS: u64 = 999;
const ALIKE: [&[&str]; 12] = [
    &["jpg", "jpeg", "jfif", "jpe"],
    &[
        "tif", "tiff", "dng", "cr2", "nef", "nrw", "arw", "sr2", "srw", "pef", "3fr", "iiq",
    ],
    &["htm", "html", "xhtml"],
    &["mid", "midi"],
    &["ogg", "oga", "ogv", "opus", "spx"],
    &["mp4", "m4v", "m4a", "m4b", "mov", "3gp"],
    &["mkv", "webm", "mka"],
    &["heic", "heif", "hif"],
    &[
        "exe", "dll", "sys", "scr", "ocx", "cpl", "drv", "efi", "mui", "ax", "node", "pyd",
    ],
    &["doc", "xls", "ppt", "msi", "msg", "db", "vsd", "pub"],
    &[
        "zip", "jar", "apk", "docx", "xlsx", "pptx", "docm", "xlsm", "pptm", "dotx", "xltx",
        "potx", "odt", "ods", "odp", "odg", "epub", "xpi", "crx", "vsix", "nupkg", "whl", "3mf",
        "kmz", "cbz", "appx", "msix", "ipa", "aar", "war",
    ],
    &["gz", "tgz", "svgz"],
];

pub struct Item {
    pub name: String,
    pub bytes: u64,
    pub files: usize,
    pub folder: bool,
}

pub fn folder_sizes(folder: &Path, cancel: &AtomicBool) -> Result<Vec<Item>, ToolError> {
    let mut items = Vec::new();
    for entry in fs::read_dir(folder)?.filter_map(Result::ok) {
        let mut item = Item {
            name: entry.file_name().to_string_lossy().into_owned(),
            bytes: 0,
            files: 0,
            folder: entry.file_type().is_ok_and(|kind| kind.is_dir()),
        };
        for inner in WalkDir::new(entry.path())
            .into_iter()
            .filter_map(Result::ok)
        {
            stop_if_cancelled(cancel)?;
            if inner.file_type().is_file() {
                item.files += 1;
                item.bytes += inner.metadata().map_or(0, |metadata| metadata.len());
            }
        }
        items.push(item);
    }
    items.sort_by_key(|item| std::cmp::Reverse(item.bytes));
    Ok(items)
}

pub fn largest_files(folder: &Path, count: usize) -> Result<Vec<(PathBuf, u64)>, ToolError> {
    let mut files: Vec<_> = files_in(folder)?
        .into_iter()
        .filter_map(|entry| {
            let bytes = entry.metadata().ok()?.len();
            Some((entry.into_path(), bytes))
        })
        .collect();
    files.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
    files.truncate(count);
    Ok(files)
}

pub fn empty_folders(folder: &Path) -> Result<Vec<PathBuf>, ToolError> {
    if !folder.is_dir() {
        return Err(ToolError::Settings("Choose a folder first".into()));
    }
    let mut filled = BTreeSet::new();
    let mut folders = Vec::new();
    for entry in WalkDir::new(folder).sort_by_file_name() {
        match entry {
            Ok(entry) if entry.file_type().is_dir() => folders.push(entry.into_path()),
            Ok(entry) => mark_filled(entry.path(), &mut filled),
            Err(error) => {
                if let Some(path) = error.path() {
                    filled.insert(path.to_owned());
                    mark_filled(path, &mut filled);
                }
            }
        }
    }
    let empty: BTreeSet<PathBuf> = folders
        .into_iter()
        .filter(|path| path != folder && !filled.contains(path))
        .collect();
    Ok(empty
        .iter()
        .filter(|path| path.parent().is_none_or(|parent| !empty.contains(parent)))
        .cloned()
        .collect())
}

fn mark_filled(path: &Path, filled: &mut BTreeSet<PathBuf>) {
    for parent in path.ancestors().skip(1) {
        if !filled.insert(parent.to_owned()) {
            break;
        }
    }
}

#[derive(Default)]
pub struct Difference {
    pub only_first: Vec<PathBuf>,
    pub only_second: Vec<PathBuf>,
    pub changed: Vec<PathBuf>,
    pub same: usize,
}

pub fn compare_folders(
    first: &Path,
    second: &Path,
    cancel: &AtomicBool,
) -> Result<Difference, ToolError> {
    let left = relative_files(first)?;
    let mut right = relative_files(second)?;
    let mut difference = Difference::default();
    for (key, path) in left {
        stop_if_cancelled(cancel)?;
        let Some(other) = right.remove(&key) else {
            difference.only_first.push(path);
            continue;
        };
        if same_content(&first.join(&path), &second.join(other), cancel)? {
            difference.same += 1;
        } else {
            difference.changed.push(path);
        }
    }
    difference.only_second = right.into_values().collect();
    Ok(difference)
}

fn relative_files(folder: &Path) -> Result<BTreeMap<String, PathBuf>, ToolError> {
    if !folder.is_dir() {
        return Err(ToolError::Settings("Choose both folders first".into()));
    }
    let mut files = BTreeMap::new();
    for entry in WalkDir::new(folder).min_depth(1) {
        let entry = entry.map_err(io::Error::from)?;
        if entry.path_is_symlink() {
            return Err(ToolError::Settings(format!(
                "{} is a link to another place. Folders with links are not supported",
                entry.path().display()
            )));
        }
        if entry.file_type().is_file() {
            let path = entry.path().strip_prefix(folder).unwrap_or(entry.path());
            files.insert(path.to_string_lossy().to_lowercase(), path.to_owned());
        }
    }
    Ok(files)
}

fn same_content(first: &Path, second: &Path, cancel: &AtomicBool) -> Result<bool, ToolError> {
    let (mut left, mut right) = (File::open(first)?, File::open(second)?);
    if left.metadata()?.len() != right.metadata()?.len() {
        return Ok(false);
    }
    let (mut a, mut b) = (Vec::new(), Vec::new());
    loop {
        stop_if_cancelled(cancel)?;
        a.clear();
        b.clear();
        (&mut left).take(COMPARED_BYTES).read_to_end(&mut a)?;
        (&mut right).take(COMPARED_BYTES).read_to_end(&mut b)?;
        if a != b {
            return Ok(false);
        }
        if a.is_empty() {
            return Ok(true);
        }
    }
}

pub fn sync(
    source: &Path,
    target: &Path,
    remove_extra: bool,
    write: bool,
    cancel: &AtomicBool,
) -> Result<Difference, ToolError> {
    let (from, to) = (fs::canonicalize(source)?, fs::canonicalize(target)?);
    if from.starts_with(&to) || to.starts_with(&from) {
        return Err(ToolError::Settings(
            "One folder is inside the other. Choose two separate folders".into(),
        ));
    }
    let difference = compare_folders(source, target, cancel)?;
    if !write {
        return Ok(difference);
    }
    for path in &difference.only_first {
        stop_if_cancelled(cancel)?;
        copy_new(&source.join(path), &target.join(path))?;
    }
    for path in &difference.changed {
        stop_if_cancelled(cancel)?;
        let (from, to) = (source.join(path), target.join(path));
        let mut waiting = to.clone().into_os_string();
        waiting.push(".universal-new");
        let waiting = PathBuf::from(waiting);
        copy_new(&from, &waiting)?;
        if let Err(error) = move_to_recycle_bin(std::slice::from_ref(&to)) {
            if to.exists() {
                fs::remove_file(&waiting)?;
            }
            return Err(error);
        }
        let step = Move { from: waiting, to };
        move_new(&step).map_err(|error| {
            ToolError::Settings(format!(
                "{} could not be replaced. {error} The new version is in {}, the old one in the Recycle Bin",
                step.to.display(),
                step.from.display()
            ))
        })?;
    }
    if remove_extra && !difference.only_second.is_empty() {
        let extra: Vec<PathBuf> = difference
            .only_second
            .iter()
            .map(|path| target.join(path))
            .collect();
        move_to_recycle_bin(&extra)?;
    }
    Ok(difference)
}

fn copy_new(from: &Path, to: &Path) -> Result<(), ToolError> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut source = File::open(from)?;
    let mut copy = File::create_new(to)
        .map_err(|error| ToolError::Settings(format!("{}: {error}", to.display())))?;
    let written = io::copy(&mut source, &mut copy)
        .and_then(|_| copy.set_modified(source.metadata()?.modified()?));
    drop(copy);
    written.inspect_err(|_| {
        let _ = fs::remove_file(to);
    })?;
    Ok(())
}

pub fn split_file(
    path: &Path,
    part_bytes: u64,
    cancel: &AtomicBool,
) -> Result<Vec<PathBuf>, ToolError> {
    let total = fs::metadata(path)?.len();
    if part_bytes == 0 || total <= part_bytes {
        return Err(ToolError::Settings(
            "The file already fits in one part".into(),
        ));
    }
    if total.div_ceil(part_bytes) > MAX_PARTS {
        return Err(ToolError::Settings(format!(
            "This needs more than {MAX_PARTS} parts"
        )));
    }
    let mut source = BufReader::new(File::open(path)?);
    let mut parts = Vec::new();
    let mut fill = || -> Result<(), ToolError> {
        for number in 1..=total.div_ceil(part_bytes) {
            stop_if_cancelled(cancel)?;
            let mut name = path.as_os_str().to_owned();
            name.push(format!(".{number:03}"));
            let part = PathBuf::from(name);
            let file = File::create_new(&part)
                .map_err(|error| ToolError::Settings(format!("{}: {error}", part.display())))?;
            parts.push(part);
            let mut file = BufWriter::new(file);
            io::copy(&mut (&mut source).take(part_bytes), &mut file)?;
            file.flush()?;
        }
        Ok(())
    };
    if let Err(error) = fill() {
        for part in &parts {
            fs::remove_file(part)?;
        }
        return Err(error);
    }
    Ok(parts)
}

pub fn join_files(first: &Path, cancel: &AtomicBool) -> Result<(PathBuf, usize), ToolError> {
    if first.extension().is_none_or(|extension| extension != "001") {
        return Err(ToolError::Settings(
            "Choose the part that ends with .001".into(),
        ));
    }
    let mut parts = Vec::new();
    let mut missing = None;
    for number in 1..=MAX_PARTS {
        let part = first.with_extension(format!("{number:03}"));
        match (part.try_exists()?, &missing) {
            (true, None) => parts.push(part),
            (true, Some(gap)) => {
                return Err(ToolError::Settings(format!("Part {gap:03} is missing")));
            }
            (false, None) => missing = Some(number),
            (false, Some(_)) => {}
        }
    }
    let whole = first.with_extension("");
    let (file, output) = output::create_like_named(&whole)?;
    let mut file = BufWriter::new(file);
    let mut fill = || -> Result<(), ToolError> {
        for part in &parts {
            stop_if_cancelled(cancel)?;
            io::copy(&mut File::open(part)?, &mut file)?;
        }
        Ok(file.flush()?)
    };
    if let Err(error) = fill() {
        drop(file);
        fs::remove_file(&output)?;
        return Err(error);
    }
    Ok((output, parts.len()))
}

pub fn set_times(
    folder: &Path,
    extensions: &[String],
    moment: &str,
    created: bool,
    write: bool,
) -> Result<Vec<PathBuf>, ToolError> {
    let time = NaiveDateTime::parse_from_str(moment, "%Y-%m-%dT%H:%M")
        .ok()
        .and_then(|moment| Local.from_local_datetime(&moment).earliest())
        .map(SystemTime::from)
        .ok_or_else(|| ToolError::Settings("Enter a date and time".into()))?;
    let files: Vec<PathBuf> = files_in(folder)?
        .into_iter()
        .map(walkdir::DirEntry::into_path)
        .filter(|path| has_extension(path, extensions))
        .collect();
    if write {
        let mut times = FileTimes::new().set_modified(time);
        if created {
            times = times.set_created(time);
        }
        for path in &files {
            File::options().write(true).open(path)?.set_times(times)?;
        }
    }
    Ok(files)
}

pub fn listing(folder: &Path) -> Result<Vec<(String, u64, String)>, ToolError> {
    Ok(files_in(folder)?
        .into_iter()
        .map(|entry| {
            let metadata = entry.metadata().ok();
            let modified = metadata
                .as_ref()
                .and_then(|metadata| metadata.modified().ok())
                .map(|time| {
                    DateTime::<Local>::from(time)
                        .format("%Y-%m-%d %H:%M:%S")
                        .to_string()
                });
            let path = entry.path().strip_prefix(folder).unwrap_or(entry.path());
            (
                path.to_string_lossy().into_owned(),
                metadata.map_or(0, |metadata| metadata.len()),
                modified.unwrap_or_default(),
            )
        })
        .collect())
}

pub fn wrong_extensions(folder: &Path) -> Result<Vec<(PathBuf, &'static str)>, ToolError> {
    Ok(files_in(folder)?
        .into_iter()
        .filter_map(|entry| {
            let path = entry.into_path();
            let actual = infer::get_from_path(&path).ok()??.extension();
            let named = path.extension()?.to_str()?.to_lowercase();
            let alike = named == actual
                || ALIKE
                    .iter()
                    .any(|group| group.contains(&named.as_str()) && group.contains(&actual));
            (!alike).then_some((path, actual))
        })
        .collect())
}
