use crate::audio::{FileReply, guarded, run_each};
use crate::engines;
use crate::files::Work;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, State};
use universal_core::animation;
use universal_core::tool::ToolError;
use universal_core::video::{Edit, Ffmpeg, Output};

type Reply<T> = Result<T, String>;

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Job {
    Convert {
        edits: Vec<Edit>,
        output: Output,
    },
    Split {
        every: Option<f64>,
        cuts: Vec<f64>,
        output: Output,
    },
    Merge {
        output: Output,
    },
    Frames {
        every: f64,
    },
    Thumbnail {
        time: Option<f64>,
        width: u32,
    },
    Subtitles {
        extension: String,
    },
    Sound {
        extension: String,
    },
    ReplaceSound {
        sound: PathBuf,
    },
    GifEdit {
        edit: animation::Edit,
    },
    GifFromImages {
        milliseconds: f64,
        width: Option<u32>,
        loops: u16,
    },
    GifFrames {
        frames: String,
    },
}

fn ffmpeg(app: &AppHandle, cancel: &AtomicBool) -> Result<Ffmpeg, ToolError> {
    let program = engines::open(app)
        .map_err(ToolError::Settings)?
        .program("ffmpeg")?;
    Ffmpeg::open(program, cancel)
}

fn perform(
    engine: Option<&Ffmpeg>,
    job: &Job,
    files: &[PathBuf],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<Vec<PathBuf>, ToolError> {
    let file = files
        .first()
        .ok_or_else(|| ToolError::Settings("Choose a file first".into()))?;
    match job {
        Job::GifEdit { edit } => return Ok(vec![animation::edit(file, edit, cancel)?]),
        Job::GifFromImages {
            milliseconds,
            width,
            loops,
        } => {
            return Ok(vec![animation::from_images(
                files,
                *milliseconds,
                *width,
                *loops,
                cancel,
            )?]);
        }
        Job::GifFrames { frames } => {
            return Ok(vec![animation::extract_frames(file, frames, cancel)?.0]);
        }
        _ => {}
    }
    let engine = engine.ok_or(ToolError::Crashed)?;
    Ok(match job {
        Job::Convert { edits, output } => {
            vec![engine.convert(file, edits, output, cancel, progress)?]
        }
        Job::Split {
            every,
            cuts,
            output,
        } => engine.split(file, *every, cuts, output, cancel, progress)?,
        Job::Merge { output } => vec![engine.merge(files, output, cancel, progress)?],
        Job::Frames { every } => vec![engine.frames(file, *every, cancel, progress)?.0],
        Job::Thumbnail { time, width } => vec![engine.thumbnail(file, *time, *width, cancel)?],
        Job::Subtitles { extension } => engine.subtitles(file, extension, cancel)?,
        Job::Sound { extension } => vec![engine.sound(file, extension, cancel, progress)?],
        Job::ReplaceSound { sound } => vec![engine.replace_sound(file, sound, cancel, progress)?],
        Job::GifEdit { .. } | Job::GifFromImages { .. } | Job::GifFrames { .. } => Vec::new(),
    })
}

#[tauri::command(async)]
pub fn process_video(
    app: AppHandle,
    work: State<Work>,
    paths: Vec<PathBuf>,
    job: Job,
) -> Reply<Vec<FileReply>> {
    let cancel = work.begin();
    let together = matches!(job, Job::Merge { .. } | Job::GifFromImages { .. });
    let needs_engine = !matches!(
        job,
        Job::GifEdit { .. } | Job::GifFromImages { .. } | Job::GifFrames { .. }
    );
    let engine = needs_engine
        .then(|| guarded(|| ffmpeg(&app, &cancel)))
        .transpose()?;
    Ok(run_each(
        &app,
        &paths,
        together,
        &cancel,
        &|files, place| {
            let mut shown = 0;
            perform(engine.as_ref(), &job, files, &cancel, &mut |done| {
                let percent = (done * 100.0) as u32;
                if percent != shown {
                    shown = percent;
                    let _ = app.emit("work-progress", format!("{place}, {percent}%"));
                }
            })
        },
    ))
}

#[tauri::command(async)]
pub fn preview_video(
    app: AppHandle,
    work: State<Work>,
    path: PathBuf,
    time: f64,
    edits: Vec<Edit>,
) -> Reply<Response> {
    let cancel = work.begin();
    guarded(|| ffmpeg(&app, &cancel)?.frame(&path, time, &edits, &cancel)).map(Response::new)
}

#[tauri::command(async)]
pub fn describe_media(app: AppHandle, work: State<Work>, path: PathBuf) -> Reply<String> {
    let cancel = work.begin();
    guarded(|| {
        if is_gif(&path) {
            let (frames, width, height, time, loops) = animation::describe(&path, &cancel)?;
            let plays = match loops {
                0 => "forever".into(),
                1 => "once".into(),
                times => format!("{times} times"),
            };
            return Ok(format!(
                "{frames} frames\n{width} x {height} pixels\n{:.2} seconds\nPlays {plays}",
                time / 1000.0
            ));
        }
        let info = ffmpeg(&app, &cancel)?.info(&path, &cancel)?;
        let mut lines = vec![match info.seconds {
            Some(seconds) => format!("{seconds:.2} seconds"),
            None => "Unknown length".into(),
        }];
        for stream in info.streams {
            let mut line = format!("{:?}: {}", stream.kind, stream.codec);
            if stream.width > 0 {
                line += &format!(
                    ", {} x {} pixels, {} frames per second",
                    stream.width, stream.height, stream.fps
                );
            }
            if !matches!(stream.language.as_str(), "" | "und") {
                line += &format!(", language {}", stream.language);
            }
            lines.push(line);
        }
        Ok(lines.join("\n"))
    })
}

fn is_gif(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("gif"))
}
