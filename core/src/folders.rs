use crate::tool::ToolError;
use regex::{NoExpand, Regex, RegexBuilder};
use sha2::{Digest, Sha256, Sha384, Sha512};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const BUFFER_BYTES: usize = 1 << 16;
const MAX_REPLACE_BYTES: u64 = 20_000_000;

pub fn file_hash(path: &Path, algorithm: &str) -> Result<String, ToolError> {
    match algorithm {
        "SHA-256" => Ok(hash_with::<Sha256>(path)?),
        "SHA-384" => Ok(hash_with::<Sha384>(path)?),
        "SHA-512" => Ok(hash_with::<Sha512>(path)?),
        other => Err(ToolError::Settings(format!("{other} is not supported"))),
    }
}

fn hash_with<D: Digest>(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = D::new();
    let mut buffer = vec![0; BUFFER_BYTES];
    loop {
        let length = file.read(&mut buffer)?;
        if length == 0 {
            break;
        }
        hasher.update(&buffer[..length]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub struct Duplicates {
    pub groups: Vec<Vec<PathBuf>>,
    pub unreadable: Vec<PathBuf>,
}

pub fn find_duplicates(folder: &Path) -> Result<Duplicates, ToolError> {
    let mut by_size: BTreeMap<u64, Vec<PathBuf>> = BTreeMap::new();
    let mut unreadable = Vec::new();
    for entry in files_in(folder)? {
        match entry.metadata() {
            Ok(metadata) if metadata.len() > 0 => by_size
                .entry(metadata.len())
                .or_default()
                .push(entry.into_path()),
            Ok(_) => {}
            Err(_) => unreadable.push(entry.into_path()),
        }
    }
    let mut groups = Vec::new();
    for paths in by_size.into_values().filter(|paths| paths.len() > 1) {
        let mut by_hash: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for path in paths {
            match hash_with::<Sha256>(&path) {
                Ok(hash) => by_hash.entry(hash).or_default().push(path),
                Err(_) => unreadable.push(path),
            }
        }
        groups.extend(by_hash.into_values().filter(|paths| paths.len() > 1));
    }
    for group in &mut groups {
        group.sort_by_key(|path| (path.components().count(), path.clone()));
    }
    Ok(Duplicates { groups, unreadable })
}

pub fn files_in(folder: &Path) -> Result<Vec<walkdir::DirEntry>, ToolError> {
    if !folder.is_dir() {
        return Err(ToolError::Settings("Choose a folder first".into()));
    }
    Ok(WalkDir::new(folder)
        .sort_by_file_name()
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .collect())
}

pub struct Replacement<'a> {
    pub find: &'a str,
    pub replace: &'a str,
    pub is_pattern: bool,
    pub ignore_case: bool,
    pub extensions: &'a [String],
}

pub struct Changes {
    pub files: Vec<(PathBuf, usize)>,
    pub skipped: Vec<PathBuf>,
}

pub fn replace_in_files(
    folder: &Path,
    request: &Replacement,
    write: bool,
) -> Result<Changes, ToolError> {
    if request.find.is_empty() {
        return Err(ToolError::Settings("Enter the text to find".into()));
    }
    let source = if request.is_pattern {
        request.find.to_owned()
    } else {
        regex::escape(request.find)
    };
    let pattern = RegexBuilder::new(&source)
        .case_insensitive(request.ignore_case)
        .multi_line(true)
        .build()
        .map_err(|error| ToolError::Settings(error.to_string()))?;
    let mut changes = Changes {
        files: Vec::new(),
        skipped: Vec::new(),
    };
    for entry in files_in(folder)? {
        let path = entry.into_path();
        if !has_extension(&path, request.extensions) {
            continue;
        }
        match replace_in_file(&path, &pattern, request, write) {
            Ok(0) => {}
            Ok(count) => changes.files.push((path, count)),
            Err(_) => changes.skipped.push(path),
        }
    }
    Ok(changes)
}

pub fn has_extension(path: &Path, wanted: &[String]) -> bool {
    let actual = path.extension().and_then(|extension| extension.to_str());
    wanted.is_empty()
        || actual.is_some_and(|actual| wanted.iter().any(|name| name.eq_ignore_ascii_case(actual)))
}

fn replace_in_file(
    path: &Path,
    pattern: &Regex,
    request: &Replacement,
    write: bool,
) -> io::Result<usize> {
    if fs::metadata(path)?.len() > MAX_REPLACE_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let content = fs::read_to_string(path)?;
    let count = pattern.find_iter(&content).count();
    if count > 0 && write {
        let changed = if request.is_pattern {
            pattern.replace_all(&content, request.replace)
        } else {
            pattern.replace_all(&content, NoExpand(request.replace))
        };
        write_in_place(path, changed.as_bytes())?;
    }
    Ok(count)
}

fn write_in_place(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".universal-new");
    let temporary = path.with_file_name(name);
    let mut file = File::create_new(&temporary)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    written
        .and_then(|()| fs::rename(&temporary, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&temporary);
        })
}

pub fn move_to_recycle_bin(paths: &[PathBuf]) -> Result<(), ToolError> {
    trash::delete_all(paths).map_err(|error| ToolError::Settings(error.to_string()))
}
