use crate::archives::is_safe_name;
use crate::folders::has_extension;
use crate::tool::ToolError;
use chrono::{DateTime, Local, NaiveDateTime};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader};
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;
use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
use windows::core::HSTRING;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    pub from: PathBuf,
    pub to: PathBuf,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Rule {
    Pattern { pattern: String, start: u32 },
    Expression { find: String, replace: String },
    Taken { pattern: String },
    SortByType,
    SortByDate { months: bool },
}

pub struct Plan {
    pub moves: Vec<Move>,
    pub skipped: Vec<PathBuf>,
}

const TYPE_FOLDERS: [(&str, &[&str]); 6] = [
    (
        "Images",
        &[
            "jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff", "heic", "avif", "svg",
            "ico", "dng", "cr2", "cr3", "nef", "arw",
        ],
    ),
    (
        "Videos",
        &[
            "mp4", "mov", "mkv", "avi", "webm", "wmv", "m4v", "mpg", "mpeg",
        ],
    ),
    (
        "Audio",
        &["mp3", "wav", "flac", "ogg", "opus", "m4a", "aac", "wma"],
    ),
    (
        "Documents",
        &[
            "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "txt", "md",
            "rtf", "csv", "epub",
        ],
    ),
    (
        "Archives",
        &["zip", "7z", "rar", "tar", "gz", "zst", "bz2", "xz"],
    ),
    (
        "Programs",
        &["exe", "msi", "bat", "cmd", "ps1", "msix", "appx"],
    ),
];

pub fn plan(
    folder: &Path,
    nested: bool,
    extensions: &[String],
    rule: &Rule,
) -> Result<Plan, ToolError> {
    if !folder.is_dir() {
        return Err(ToolError::Settings("Choose a folder first".into()));
    }
    let expression = match rule {
        Rule::Expression { find, .. } if find.is_empty() => {
            return Err(ToolError::Settings("Enter the text to find".into()));
        }
        Rule::Expression { find, .. } => {
            Some(Regex::new(find).map_err(|error| ToolError::Settings(error.to_string()))?)
        }
        _ => None,
    };
    let mut plan = Plan {
        moves: Vec::new(),
        skipped: Vec::new(),
    };
    let files = WalkDir::new(folder)
        .max_depth(if nested { usize::MAX } else { 1 })
        .sort_by_file_name()
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .map(walkdir::DirEntry::into_path)
        .filter(|path| has_extension(path, extensions));
    for (index, path) in (0u32..).zip(files) {
        let target = match rule {
            Rule::Pattern { pattern, start } => {
                fill(pattern, &path, start.saturating_add(index), None)
                    .map(|name| path.with_file_name(name))
            }
            Rule::Taken { pattern } => taken(&path)
                .and_then(|moment| fill(pattern, &path, index + 1, Some(moment)))
                .map(|name| path.with_file_name(name)),
            Rule::Expression { replace, .. } => {
                file_name(&path)
                    .zip(expression.as_ref())
                    .map(|(name, expression)| {
                        path.with_file_name(expression.replace_all(name, replace).as_ref())
                    })
            }
            Rule::SortByType => {
                file_name(&path).map(|name| folder.join(type_folder(&path)).join(name))
            }
            Rule::SortByDate { months } => {
                modified(&path).zip(file_name(&path)).map(|(moment, name)| {
                    let shape = if *months { "%Y-%m" } else { "%Y" };
                    folder.join(moment.format(shape).to_string()).join(name)
                })
            }
        };
        if let Some(target) = &target
            && !is_direct_target(rule, folder, &path, target)
        {
            return Err(ToolError::Settings(format!(
                "{} is not a valid file name",
                target.display()
            )));
        }
        match target {
            Some(target) if target == path => {}
            Some(target) => plan.moves.push(Move {
                from: path,
                to: target,
            }),
            None => plan.skipped.push(path),
        }
    }
    check(&plan.moves)?;
    Ok(plan)
}

fn is_direct_target(rule: &Rule, folder: &Path, path: &Path, target: &Path) -> bool {
    let (base, depth) = match rule {
        Rule::SortByType | Rule::SortByDate { .. } => (folder, 2),
        _ => (path.parent().unwrap_or(folder), 1),
    };
    target.strip_prefix(base).is_ok_and(|inner| {
        inner.components().count() == depth && inner.components().all(|part| {
            matches!(part, Component::Normal(name) if name.to_str().is_some_and(is_safe_name))
        })
    })
}

fn file_name(path: &Path) -> Option<&str> {
    path.file_name()?.to_str()
}

fn type_folder(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_lowercase();
    TYPE_FOLDERS
        .iter()
        .find(|(_, known)| known.contains(&extension.as_str()))
        .map_or("Other", |(name, _)| name)
}

fn modified(path: &Path) -> Option<NaiveDateTime> {
    let moment = fs::metadata(path).ok()?.modified().ok()?;
    Some(DateTime::<Local>::from(moment).naive_local())
}

fn taken(path: &Path) -> Option<NaiveDateTime> {
    let mut reader = BufReader::new(File::open(path).ok()?);
    let data = exif::Reader::new().read_from_container(&mut reader).ok()?;
    let field = data.get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)?;
    let exif::Value::Ascii(values) = &field.value else {
        return None;
    };
    let text = std::str::from_utf8(values.first()?).ok()?;
    NaiveDateTime::parse_from_str(text.trim_end_matches('\0').trim(), "%Y:%m:%d %H:%M:%S").ok()
}

fn fill(pattern: &str, path: &Path, number: u32, taken: Option<NaiveDateTime>) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    let extension = path.extension().map(|extension| extension.to_str());
    let mut name = String::new();
    let mut rest = pattern;
    while let Some(start) = rest.find('{') {
        name.push_str(&rest[..start]);
        let end = start + rest[start..].find('}')?;
        match &rest[start + 1..end] {
            "name" => name.push_str(stem),
            "date" => name.push_str(&modified(path)?.format("%Y-%m-%d").to_string()),
            "taken" => name.push_str(&taken?.format("%Y-%m-%d_%H-%M-%S").to_string()),
            token => {
                let digits = match token.strip_prefix('n')? {
                    "" => 1,
                    width => width.strip_prefix(':')?.parse::<usize>().ok()?.min(12),
                };
                name.push_str(&format!("{number:0digits$}"));
            }
        }
        rest = &rest[end + 1..];
    }
    name.push_str(rest);
    if let Some(extension) = extension {
        name.push('.');
        name.push_str(extension?);
    }
    Some(name)
}

fn key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn check(moves: &[Move]) -> Result<(), ToolError> {
    let sources: HashSet<String> = moves.iter().map(|item| key(&item.from)).collect();
    let mut targets = HashSet::new();
    for item in moves {
        let shown = item.to.display();
        if !file_name(&item.to).is_some_and(is_safe_name) {
            return Err(ToolError::Settings(format!(
                "{shown} is not a valid file name"
            )));
        }
        if !targets.insert(key(&item.to)) {
            return Err(ToolError::Settings(format!(
                "Several files would be named {shown}. Add {{n}} to the pattern"
            )));
        }
        if !sources.contains(&key(&item.to)) && item.to.symlink_metadata().is_ok() {
            return Err(ToolError::Settings(format!("{shown} already exists")));
        }
    }
    Ok(())
}

pub fn apply(moves: &[Move]) -> Result<(), ToolError> {
    check(moves)?;
    let sources: HashMap<String, usize> = moves
        .iter()
        .enumerate()
        .map(|(index, item)| (key(&item.from), index))
        .collect();
    let blocks_another = |index: usize| {
        let from = key(&moves[index].from);
        moves
            .iter()
            .enumerate()
            .any(|(other, item)| other != index && key(&item.to) == from)
    };
    let targets: HashSet<String> = moves.iter().map(|item| key(&item.to)).collect();
    let mut steps = Vec::new();
    let mut last = Vec::new();
    for (index, item) in moves.iter().enumerate() {
        let shared = targets.contains(&key(&item.from)) || sources.contains_key(&key(&item.to));
        if shared && blocks_another(index) {
            let mut parked = item.from.clone().into_os_string();
            parked.push(format!(".universal-{index}"));
            let parked = PathBuf::from(parked);
            steps.push(Move {
                from: item.from.clone(),
                to: parked.clone(),
            });
            last.push(Move {
                from: parked,
                to: item.to.clone(),
            });
        } else {
            last.push(item.clone());
        }
    }
    steps.extend(last);
    for (index, step) in steps.iter().enumerate() {
        if let Err(error) = move_new(step) {
            let stuck: Vec<String> = reversed(&steps[..index])
                .iter()
                .rev()
                .filter(|back| move_new(back).is_err())
                .map(|back| format!("{} (was {})", back.from.display(), back.to.display()))
                .collect();
            if !stuck.is_empty() {
                return Err(ToolError::Settings(format!(
                    "{} could not be moved. {error}. These files could not be moved back: {}",
                    step.from.display(),
                    stuck.join(", ")
                )));
            }
            return Err(ToolError::Settings(format!(
                "{} could not be moved, so nothing was changed. {error}",
                step.from.display()
            )));
        }
    }
    Ok(())
}

pub fn reversed(moves: &[Move]) -> Vec<Move> {
    moves
        .iter()
        .map(|item| Move {
            from: item.to.clone(),
            to: item.from.clone(),
        })
        .collect()
}

pub(crate) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    move_new(&Move {
        from: from.into(),
        to: to.into(),
    })
}

pub(crate) fn move_new(step: &Move) -> io::Result<()> {
    if let Some(parent) = step.to.parent() {
        fs::create_dir_all(parent)?;
    }
    let (from, to) = (
        HSTRING::from(step.from.as_path()),
        HSTRING::from(step.to.as_path()),
    );
    unsafe { MoveFileExW(&from, &to, MOVE_FILE_FLAGS(0)) }.map_err(io::Error::from)
}
