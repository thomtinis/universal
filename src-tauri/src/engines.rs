use crate::files::Work;
use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use universal_core::engines::{EngineState, Engines};

type Reply<T> = Result<T, String>;

fn explain(error: impl std::fmt::Display) -> String {
    error.to_string()
}

pub fn open(app: &AppHandle) -> Reply<Engines> {
    let folder = app
        .path()
        .app_local_data_dir()
        .map_err(explain)?
        .join("engines");
    fs::create_dir_all(&folder).map_err(explain)?;
    Ok(Engines::new(folder))
}

#[tauri::command(async)]
pub fn list_engines(app: AppHandle) -> Reply<Vec<EngineState>> {
    Ok(open(&app)?.list())
}

#[tauri::command(async)]
pub fn install_engine(app: AppHandle, work: State<Work>, id: &str) -> Reply<()> {
    let mut shown = u64::MAX;
    open(&app)?
        .install(id, &work.begin(), &mut |done| {
            let megabytes = done / 1_000_000;
            if megabytes != shown {
                shown = megabytes;
                let _ = app.emit("engine-progress", megabytes);
            }
        })
        .map_err(explain)
}

#[tauri::command(async)]
pub fn choose_engine(app: AppHandle, id: &str) -> Reply<Option<PathBuf>> {
    let picked = app
        .dialog()
        .file()
        .add_filter("Program", &["exe"])
        .blocking_pick_file();
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(explain)?;
    open(&app)?.choose(id, &path).map_err(explain)?;
    Ok(Some(path))
}

#[tauri::command(async)]
pub fn remove_engine(app: AppHandle, id: &str) -> Reply<()> {
    open(&app)?.remove(id).map_err(explain)
}
