use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

pub fn save_new(dir: &Path, stem: &OsStr, extension: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let (mut file, path) = create_unused(dir, stem, extension)?;
    let written = file.write_all(bytes);
    drop(file);
    if let Err(error) = written {
        fs::remove_file(&path)?;
        return Err(error);
    }
    Ok(path)
}

pub fn create_unused(dir: &Path, stem: &OsStr, extension: &str) -> io::Result<(File, PathBuf)> {
    let mut copy = 0u32;
    loop {
        let path = dir.join(numbered_name(stem, extension, copy));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists || path.is_dir() => copy += 1,
            Err(error) => return Err(error),
        }
    }
}

fn numbered_name(stem: &OsStr, extension: &str, copy: u32) -> OsString {
    let mut name = stem.to_owned();
    if copy > 0 {
        name.push(format!(" ({copy})"));
    }
    if !extension.is_empty() {
        name.push(".");
        name.push(extension);
    }
    name
}

pub fn create_like_named(path: &Path) -> io::Result<(File, PathBuf)> {
    let dir = path.parent().unwrap_or(path);
    let stem = path.file_stem().unwrap_or_default();
    match path.extension().and_then(OsStr::to_str) {
        Some(extension) => create_unused(dir, stem, extension),
        None => create_unused(dir, path.file_name().unwrap_or_default(), ""),
    }
}

pub fn create_new_folder(parent: &Path, name: &OsStr) -> io::Result<PathBuf> {
    let mut copy = 0u32;
    loop {
        let path = parent.join(numbered_name(name, "", copy));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => copy += 1,
            Err(error) => return Err(error),
        }
    }
}
