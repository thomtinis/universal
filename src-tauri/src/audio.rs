use crate::files::Work;
use serde::Serialize;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use tauri::{AppHandle, Emitter, State};
use universal_core::audio::{self, Effect, Output, Tags, Waveform};
use universal_core::tool::{ToolError, stop_if_cancelled};

type Reply<T> = Result<T, String>;

pub fn guarded<T>(action: impl FnOnce() -> Result<T, ToolError>) -> Reply<T> {
    catch_unwind(AssertUnwindSafe(action))
        .unwrap_or(Err(ToolError::Crashed))
        .map_err(|error| error.to_string())
}

#[derive(Serialize)]
pub struct FileReply {
    input: PathBuf,
    outputs: Vec<PathBuf>,
    error: Option<String>,
}

type Action<'a> = &'a dyn Fn(&[PathBuf], &str) -> Result<Vec<PathBuf>, ToolError>;

pub fn run_each(
    app: &AppHandle,
    paths: &[PathBuf],
    together: bool,
    cancel: &AtomicBool,
    action: Action,
) -> Vec<FileReply> {
    let groups: Vec<&[PathBuf]> = if together {
        vec![paths]
    } else {
        paths.chunks(1).collect()
    };
    let count = groups.len();
    let mut replies = Vec::new();
    for (index, group) in groups.into_iter().enumerate() {
        let place = format!("File {} of {count}", index + 1);
        let _ = app.emit("work-progress", &place);
        let outcome = guarded(|| {
            stop_if_cancelled(cancel)?;
            action(group, &place)
        });
        let (outputs, error) = match outcome {
            Ok(outputs) => (outputs, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        replies.push(FileReply {
            input: group.first().cloned().unwrap_or_default(),
            outputs,
            error,
        });
    }
    replies
}

#[tauri::command(async)]
pub fn process_audio(
    app: AppHandle,
    work: State<Work>,
    paths: Vec<PathBuf>,
    effects: Vec<Effect>,
    output: Output,
    merge: bool,
) -> Reply<Vec<FileReply>> {
    let cancel = work.begin();
    Ok(run_each(&app, &paths, merge, &cancel, &|files, _| {
        audio::process(files, &effects, &output, &cancel)
    }))
}

#[tauri::command(async)]
pub fn audio_waveform(work: State<Work>, path: PathBuf) -> Reply<Waveform> {
    let cancel = work.begin();
    guarded(|| audio::waveform(&path, &cancel))
}

#[tauri::command(async)]
pub fn read_audio_tags(path: PathBuf) -> Reply<Tags> {
    guarded(|| audio::read_tags(&path))
}

#[tauri::command(async)]
pub fn write_audio_tags(path: PathBuf, changes: Tags) -> Reply<PathBuf> {
    guarded(|| audio::write_tags(&path, &changes))
}
