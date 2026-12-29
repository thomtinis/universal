use serde::{Deserialize, Serialize};
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};
use universal_core::encode::Quality;
use universal_core::image_kind::ImageKind;
use universal_core::image_tool::ImageTool;
use universal_core::queue::{JobEvent, run_jobs};
use universal_core::resize::Bounds;
use universal_core::tool::ToolError;

const MAX_WORKERS: usize = 4;

#[derive(Default)]
pub struct Batch {
    running: AtomicBool,
    cancel: AtomicBool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageSettings {
    output_kind: ImageKind,
    quality: Quality,
    bounds: Option<Bounds>,
}

#[derive(Clone, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum JobUpdate {
    Working {
        job: usize,
    },
    Done {
        job: usize,
        output: PathBuf,
        input_bytes: u64,
        output_bytes: u64,
    },
    Failed {
        job: usize,
        message: String,
    },
    Cancelled {
        job: usize,
    },
}

#[tauri::command]
pub async fn convert_images(
    app: AppHandle,
    inputs: Vec<PathBuf>,
    output_dir: Option<PathBuf>,
    settings: ImageSettings,
    updates: Channel<JobUpdate>,
) -> Result<(), String> {
    let tool = ImageTool::new(settings.output_kind, settings.quality, settings.bounds)
        .map_err(|error| error.to_string())?;
    if app.state::<Batch>().running.swap(true, Ordering::AcqRel) {
        return Err("Another batch is still running".into());
    }
    let worker = app.clone();
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        let batch = worker.state::<Batch>();
        batch.cancel.store(false, Ordering::Relaxed);
        let report = |event| {
            if updates.send(describe(event, &inputs)).is_err() {
                batch.cancel.store(true, Ordering::Relaxed);
            }
        };
        run_jobs(
            &tool,
            &inputs,
            output_dir.as_deref(),
            worker_count(),
            &batch.cancel,
            &report,
        );
    })
    .await;
    app.state::<Batch>().running.store(false, Ordering::Release);
    outcome.map_err(|error| error.to_string())
}

#[tauri::command]
pub fn cancel_batch(batch: State<Batch>) {
    batch.cancel.store(true, Ordering::Relaxed);
}

fn worker_count() -> NonZeroUsize {
    let limit = NonZeroUsize::new(MAX_WORKERS).unwrap_or(NonZeroUsize::MIN);
    thread::available_parallelism().map_or(NonZeroUsize::MIN, |cores| cores.min(limit))
}

fn describe(event: JobEvent, inputs: &[PathBuf]) -> JobUpdate {
    match event {
        JobEvent::Started { job } => JobUpdate::Working { job },
        JobEvent::Finished {
            job,
            result: Ok(output),
        } => JobUpdate::Done {
            job,
            input_bytes: file_size(&inputs[job]),
            output_bytes: file_size(&output),
            output,
        },
        JobEvent::Finished {
            job,
            result: Err(ToolError::Cancelled),
        } => JobUpdate::Cancelled { job },
        JobEvent::Finished {
            job,
            result: Err(error),
        } => JobUpdate::Failed {
            job,
            message: error.to_string(),
        },
    }
}

fn file_size(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |metadata| metadata.len())
}
