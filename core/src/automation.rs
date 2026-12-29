use crate::output;
use crate::tool::ToolError;
use serde::Serialize;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use windows_registry::CURRENT_USER;

const MOST_FILES: usize = 20_000;
const UNFINISHED: [&str; 6] = [
    "crdownload",
    "download",
    "opdownload",
    "part",
    "partial",
    "tmp",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Seen {
    pub name: String,
    pub bytes: u64,
    pub changed: u64,
}

fn refuse(reason: &str) -> ToolError {
    ToolError::Settings(reason.into())
}

fn is_finished(name: &str) -> bool {
    let extension = Path::new(name)
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    !name.starts_with(['.', '~']) && !UNFINISHED.contains(&extension.as_str())
}

pub fn files_in(folder: &Path) -> Result<Vec<Seen>, ToolError> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !is_finished(&name) || !entry.file_type()?.is_file() {
            continue;
        }
        let details = match entry.metadata() {
            Ok(details) => details,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        if found.len() == MOST_FILES {
            return Err(refuse("This folder holds too many files to watch"));
        }
        let changed = details
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_millis() as u64);
        found.push(Seen {
            name,
            bytes: details.len(),
            changed,
        });
    }
    Ok(found)
}

pub fn check_folders(watched: &Path, results: &Path) -> Result<(), ToolError> {
    let watched = fs::canonicalize(watched)?;
    let results = fs::canonicalize(results)?;
    if !watched.is_dir() || !results.is_dir() {
        return Err(refuse("Choose two folders"));
    }
    if watched.starts_with(&results) || results.starts_with(&watched) {
        return Err(refuse(
            "The folder for results must not be the watched folder, inside it or around it",
        ));
    }
    Ok(())
}

pub fn check_others(
    watched: &Path,
    results: &Path,
    others: &[(PathBuf, PathBuf)],
) -> Result<(), ToolError> {
    check_folders(watched, results)?;
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.into());
    let overlap = |one: &Path, two: &Path| {
        let (one, two) = (real(one), real(two));
        one.starts_with(&two) || two.starts_with(&one)
    };
    if others
        .iter()
        .any(|(other, other_results)| overlap(results, other) || overlap(other_results, watched))
    {
        return Err(refuse(
            "Results of one watched folder must not land in another watched folder",
        ));
    }
    Ok(())
}

pub fn take_copy(watched: &Path, name: &str, results: &Path) -> Result<PathBuf, ToolError> {
    check_folders(watched, results)?;
    if Path::new(name).file_name() != Some(name.as_ref()) {
        return Err(refuse("This is not a file name"));
    }
    let source = watched.join(name);
    if !fs::symlink_metadata(&source)?.is_file() {
        return Err(refuse("Only files can be processed"));
    }
    let mut source = File::open(source)?;
    let (mut file, path) = output::create_like_named(&results.join(name))?;
    if let Err(error) = io::copy(&mut source, &mut file).and_then(|_| file.sync_all()) {
        drop(file);
        fs::remove_file(&path)?;
        return Err(error.into());
    }
    Ok(path)
}

fn menu_key(name: &str) -> String {
    format!(r"Software\Classes\*\shell\{name}")
}

pub fn menu_command(program: &Path) -> String {
    format!("\"{}\" --open \"%1\"", program.display())
}

pub fn menu_is_on(name: &str) -> bool {
    CURRENT_USER
        .open(format!(r"{}\command", menu_key(name)))
        .is_ok()
}

pub fn add_menu(name: &str, program: &Path) -> Result<(), ToolError> {
    let write = || -> windows_registry::Result<()> {
        let key = CURRENT_USER.create(menu_key(name))?;
        key.set_string("MUIVerb", format!("Open with {name}"))?;
        key.set_string("Icon", format!("\"{}\"", program.display()))?;
        key.set_string("MultiSelectModel", "Single")?;
        key.create("command")?.set_string("", menu_command(program))
    };
    write().map_err(|error| {
        let _ = remove_menu(name);
        refuse(&format!("The menu entry could not be added: {error}"))
    })
}

pub fn remove_menu(name: &str) -> Result<(), ToolError> {
    if CURRENT_USER.open(menu_key(name)).is_err() {
        return Ok(());
    }
    CURRENT_USER
        .remove_tree(menu_key(name))
        .map_err(|error| refuse(&format!("The menu entry could not be removed: {error}")))
}
