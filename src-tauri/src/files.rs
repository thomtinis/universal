use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use tauri::{AppHandle, Manager, State};
use universal_core::folders::move_to_recycle_bin;
use universal_core::moves::{self, Move, Rule};
use universal_core::{archives, disk};

const KEPT_BATCHES: usize = 20;

type Reply<T> = Result<T, String>;

#[derive(Default)]
pub struct Work {
    cancel: Mutex<Arc<AtomicBool>>,
    journal: Mutex<()>,
}

impl Work {
    pub fn begin(&self) -> Arc<AtomicBool> {
        let fresh = Arc::new(AtomicBool::new(false));
        *self.cancel.lock().unwrap_or_else(PoisonError::into_inner) = fresh.clone();
        fresh
    }
}

#[tauri::command]
pub fn cancel_work(work: State<Work>) {
    work.cancel
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .store(true, Ordering::Relaxed);
}

fn explain(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[derive(Serialize)]
pub struct MoveReply {
    moves: Vec<Move>,
    skipped: Vec<PathBuf>,
}

#[tauri::command(async)]
pub fn move_files(
    app: AppHandle,
    work: State<Work>,
    folder: PathBuf,
    nested: bool,
    extensions: Vec<String>,
    rule: Rule,
    write: bool,
) -> Reply<MoveReply> {
    let plan = moves::plan(&folder, nested, &extensions, &rule).map_err(explain)?;
    if write && !plan.moves.is_empty() {
        let _guard = work.journal.lock().unwrap_or_else(PoisonError::into_inner);
        let mut batches = read_journal(&app)?;
        batches.push(plan.moves.clone());
        write_journal(&app, &batches)?;
        if let Err(error) = moves::apply(&plan.moves) {
            batches.pop();
            write_journal(&app, &batches)?;
            return Err(explain(error));
        }
    }
    Ok(MoveReply {
        moves: plan.moves,
        skipped: plan.skipped,
    })
}

#[tauri::command(async)]
pub fn undo_move(app: AppHandle, work: State<Work>, write: bool) -> Reply<Vec<Move>> {
    let _guard = work.journal.lock().unwrap_or_else(PoisonError::into_inner);
    let mut batches = read_journal(&app)?;
    let back = moves::reversed(&batches.pop().unwrap_or_default());
    if write && !back.is_empty() {
        moves::apply(&back).map_err(explain)?;
        write_journal(&app, &batches)?;
    }
    Ok(back)
}

fn journal_path(app: &AppHandle) -> Reply<PathBuf> {
    let folder = app.path().app_local_data_dir().map_err(explain)?;
    fs::create_dir_all(&folder).map_err(explain)?;
    Ok(folder.join("moves.json"))
}

fn read_journal(app: &AppHandle) -> Reply<Vec<Vec<Move>>> {
    match fs::read(journal_path(app)?) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(explain),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(explain(error)),
    }
}

fn write_journal(app: &AppHandle, batches: &[Vec<Move>]) -> Reply<()> {
    let path = journal_path(app)?;
    let kept = &batches[batches.len().saturating_sub(KEPT_BATCHES)..];
    let waiting = path.with_extension("new");
    fs::write(&waiting, serde_json::to_vec(kept).map_err(explain)?).map_err(explain)?;
    fs::rename(waiting, path).map_err(explain)
}

#[derive(Serialize)]
pub struct Item {
    name: String,
    bytes: u64,
    files: usize,
    folder: bool,
}

#[tauri::command(async)]
pub fn folder_sizes(work: State<Work>, folder: PathBuf) -> Reply<Vec<Item>> {
    let items = disk::folder_sizes(&folder, &work.begin()).map_err(explain)?;
    Ok(items
        .into_iter()
        .map(|item| Item {
            name: item.name,
            bytes: item.bytes,
            files: item.files,
            folder: item.folder,
        })
        .collect())
}

#[tauri::command(async)]
pub fn largest_files(folder: PathBuf, count: usize) -> Reply<Vec<(PathBuf, u64)>> {
    disk::largest_files(&folder, count).map_err(explain)
}

#[tauri::command(async)]
pub fn empty_folders(folder: PathBuf, remove: bool) -> Reply<Vec<PathBuf>> {
    let empty = disk::empty_folders(&folder).map_err(explain)?;
    if remove && !empty.is_empty() {
        move_to_recycle_bin(&empty).map_err(explain)?;
    }
    Ok(empty)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Difference {
    only_first: Vec<PathBuf>,
    only_second: Vec<PathBuf>,
    changed: Vec<PathBuf>,
    same: usize,
}

impl From<disk::Difference> for Difference {
    fn from(found: disk::Difference) -> Self {
        Self {
            only_first: found.only_first,
            only_second: found.only_second,
            changed: found.changed,
            same: found.same,
        }
    }
}

#[tauri::command(async)]
pub fn compare_folders(work: State<Work>, first: PathBuf, second: PathBuf) -> Reply<Difference> {
    disk::compare_folders(&first, &second, &work.begin())
        .map(Difference::from)
        .map_err(explain)
}

#[tauri::command(async)]
pub fn sync_folders(
    work: State<Work>,
    source: PathBuf,
    target: PathBuf,
    remove_extra: bool,
    write: bool,
) -> Reply<Difference> {
    disk::sync(&source, &target, remove_extra, write, &work.begin())
        .map(Difference::from)
        .map_err(explain)
}

#[tauri::command(async)]
pub fn split_file(work: State<Work>, path: PathBuf, part_bytes: u64) -> Reply<Vec<PathBuf>> {
    disk::split_file(&path, part_bytes, &work.begin()).map_err(explain)
}

#[tauri::command(async)]
pub fn join_files(work: State<Work>, path: PathBuf) -> Reply<(PathBuf, usize)> {
    disk::join_files(&path, &work.begin()).map_err(explain)
}

#[tauri::command(async)]
pub fn set_file_times(
    folder: PathBuf,
    extensions: Vec<String>,
    moment: &str,
    created: bool,
    write: bool,
) -> Reply<Vec<PathBuf>> {
    disk::set_times(&folder, &extensions, moment, created, write).map_err(explain)
}

#[tauri::command(async)]
pub fn list_folder(folder: PathBuf) -> Reply<Vec<(String, u64, String)>> {
    disk::listing(&folder).map_err(explain)
}

#[tauri::command(async)]
pub fn wrong_extensions(folder: PathBuf) -> Reply<Vec<(PathBuf, &'static str)>> {
    disk::wrong_extensions(&folder).map_err(explain)
}

#[derive(Serialize)]
pub struct ArchiveEntry {
    name: String,
    bytes: u64,
    folder: bool,
}

#[tauri::command(async)]
pub fn list_archive(work: State<Work>, path: PathBuf, password: &str) -> Reply<Vec<ArchiveEntry>> {
    let entries = archives::list(&path, password, &work.begin()).map_err(explain)?;
    Ok(entries
        .into_iter()
        .map(|entry| ArchiveEntry {
            name: entry.name,
            bytes: entry.bytes,
            folder: entry.folder,
        })
        .collect())
}

#[tauri::command(async)]
pub fn test_archive(work: State<Work>, path: PathBuf, password: &str) -> Reply<usize> {
    archives::test(&path, password, &work.begin()).map_err(explain)
}

#[derive(Serialize)]
pub struct ArchiveReply {
    path: PathBuf,
    files: usize,
    skipped: Vec<String>,
}

#[tauri::command(async)]
pub fn extract_archive(
    work: State<Work>,
    path: PathBuf,
    password: &str,
    selected: Option<HashSet<String>>,
    parent: Option<PathBuf>,
) -> Reply<ArchiveReply> {
    let parent = parent
        .or_else(|| path.parent().map(PathBuf::from))
        .ok_or("Choose a folder first")?;
    let result = archives::extract(&path, password, selected.as_ref(), &parent, &work.begin())
        .map_err(explain)?;
    Ok(ArchiveReply {
        path: result.folder,
        files: result.files,
        skipped: result.skipped,
    })
}

#[tauri::command(async)]
pub fn create_archive(
    work: State<Work>,
    inputs: Vec<PathBuf>,
    extension: &str,
    password: &str,
) -> Reply<ArchiveReply> {
    let result = archives::create(&inputs, extension, password, &work.begin()).map_err(explain)?;
    Ok(ArchiveReply {
        path: result.path,
        files: 0,
        skipped: result.skipped,
    })
}

#[tauri::command(async)]
pub fn convert_archive(
    work: State<Work>,
    path: PathBuf,
    password: &str,
    extension: &str,
    new_password: &str,
) -> Reply<ArchiveReply> {
    let result = archives::convert(&path, password, extension, new_password, &work.begin())
        .map_err(explain)?;
    Ok(ArchiveReply {
        path: result.path,
        files: 0,
        skipped: result.skipped,
    })
}
