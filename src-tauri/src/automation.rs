use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use tauri::ipc::{InvokeBody, Request, Response};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use universal_core::automation::{self, Seen};

type Reply<T> = Result<T, String>;

const LARGEST_INPUT: u64 = 200_000_000;
const PASSWORD: &str = "UNIVERSAL_PASSWORD";

#[derive(Default)]
pub struct Automation(Mutex<Option<File>>);

#[derive(Default, Clone, Serialize)]
pub struct Launch {
    command: Option<Vec<String>>,
    open: Option<PathBuf>,
}

impl Launch {
    pub fn read(arguments: impl IntoIterator<Item = String>) -> Self {
        let mut arguments = arguments.into_iter();
        match arguments.next().as_deref() {
            Some("--cli") => Self {
                command: Some(arguments.collect()),
                open: None,
            },
            Some("--open") => Self {
                command: None,
                open: arguments.next().map(PathBuf::from),
            },
            _ => Self::default(),
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.command.is_some()
    }
}

fn explain(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[tauri::command]
pub fn launch_request(launch: State<Launch>) -> Launch {
    launch.inner().clone()
}

fn only_cli(launch: &Launch) -> Reply<()> {
    if launch.is_hidden() {
        Ok(())
    } else {
        Err("This is only available on the command line".into())
    }
}

#[tauri::command(async)]
pub fn cli_password(launch: State<Launch>) -> Reply<Option<String>> {
    only_cli(&launch)?;
    Ok(std::env::var(PASSWORD).ok())
}

#[tauri::command(async)]
pub fn cli_path(launch: State<Launch>, path: PathBuf) -> Reply<PathBuf> {
    only_cli(&launch)?;
    let path = std::path::absolute(path).map_err(explain)?;
    fs::metadata(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(path)
}

#[tauri::command(async)]
pub fn cli_read(launch: State<Launch>, path: PathBuf) -> Reply<Response> {
    only_cli(&launch)?;
    if fs::metadata(&path).map_err(explain)?.len() > LARGEST_INPUT {
        return Err(format!("{} is larger than 200 MB", path.display()));
    }
    fs::read(path).map(Response::new).map_err(explain)
}

#[tauri::command(async)]
pub fn cli_save(launch: State<Launch>, request: Request<'_>) -> Reply<PathBuf> {
    only_cli(&launch)?;
    let (InvokeBody::Raw(bytes), Some(path)) = (
        request.body(),
        request
            .headers()
            .get("path")
            .and_then(|path| path.to_str().ok()),
    ) else {
        return Err("The file content is missing".into());
    };
    let path = percent_encoding::percent_decode_str(path)
        .decode_utf8()
        .map_err(explain)?;
    let path = std::path::absolute(Path::new(&*path)).map_err(explain)?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(path)
}

#[tauri::command(async)]
pub fn cli_finish(
    app: AppHandle,
    launch: State<Launch>,
    text: String,
    notice: String,
    code: i32,
) -> Reply<()> {
    only_cli(&launch)?;
    let written = writeln!(io::stdout(), "{text}").and_then(|()| {
        if notice.is_empty() {
            Ok(())
        } else {
            writeln!(io::stderr(), "{notice}")
        }
    });
    app.exit(if written.is_ok() { code } else { 1 });
    Ok(())
}

#[tauri::command(async)]
pub fn claim_automation(app: AppHandle, held: State<Automation>) -> Reply<bool> {
    let mut held = held.0.lock().unwrap_or_else(PoisonError::into_inner);
    if held.is_some() {
        return Ok(true);
    }
    let folder = app.path().app_local_data_dir().map_err(explain)?;
    fs::create_dir_all(&folder).map_err(explain)?;
    let file = File::create(folder.join("automation.lock")).map_err(explain)?;
    if file.try_lock().is_err() {
        return Ok(false);
    }
    *held = Some(file);
    Ok(true)
}

#[tauri::command(async)]
pub fn watched_files(folder: PathBuf) -> Reply<Vec<Seen>> {
    automation::files_in(&folder).map_err(explain)
}

#[tauri::command(async)]
pub fn check_watch(
    watched: PathBuf,
    results: PathBuf,
    others: Vec<(PathBuf, PathBuf)>,
) -> Reply<()> {
    automation::check_others(&watched, &results, &others).map_err(explain)
}

#[tauri::command(async)]
pub fn take_watched(watched: PathBuf, name: String, results: PathBuf) -> Reply<PathBuf> {
    automation::take_copy(&watched, &name, &results).map_err(explain)
}

fn menu_name(app: &AppHandle) -> &'static str {
    if app.config().identifier.ends_with(".test") {
        "UNIVERSAL test"
    } else {
        "UNIVERSAL"
    }
}

#[tauri::command(async)]
pub fn explorer_menu(app: AppHandle) -> bool {
    automation::menu_is_on(menu_name(&app))
}

#[tauri::command(async)]
pub fn set_explorer_menu(app: AppHandle, on: bool) -> Reply<()> {
    let name = menu_name(&app);
    if on {
        let program = std::env::current_exe().map_err(explain)?;
        automation::add_menu(name, &program)
    } else {
        automation::remove_menu(name)
    }
    .map_err(explain)
}

#[derive(Deserialize)]
pub struct Shortcut {
    keys: String,
    tool: String,
}

#[tauri::command]
pub fn set_shortcuts(app: AppHandle, shortcuts: Vec<Shortcut>) -> Reply<Vec<String>> {
    let known = app.global_shortcut();
    known.unregister_all().map_err(explain)?;
    let mut problems = Vec::new();
    for Shortcut { keys, tool } in shortcuts {
        let done = known.on_shortcut(keys.as_str(), move |app, _, event| {
            if event.state == ShortcutState::Pressed {
                show_tool(app, &tool);
            }
        });
        if let Err(error) = done {
            problems.push(format!("{keys}: {error}"));
        }
    }
    Ok(problems)
}

fn show_tool(app: &AppHandle, tool: &str) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        let _ = app.emit_to("main", "open-tool", tool);
    }
}
