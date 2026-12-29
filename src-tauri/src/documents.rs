use crate::audio::{FileReply, guarded, run_each};
use crate::files::Work;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use tauri::ipc::Response;
use tauri::{AppHandle, State};
use universal_core::image_kind::ImageKind;
use universal_core::pdf::{
    self, Area, Block, Details, Edit, Layout, Pdf, Rights, Strength, Viewer,
};
use universal_core::tool::ToolError;

type Reply<T> = Result<T, String>;

const PREVIEW_SIDE: f32 = 6000.0;
const READABLE: [&str; 7] = ["docx", "epub", "htm", "html", "markdown", "md", "txt"];
const MAX_READ_BYTES: u64 = 200_000_000;

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Job {
    Edit {
        edits: Vec<Edit>,
        suffix: String,
    },
    Merge,
    Split {
        every: Option<usize>,
        groups: Vec<String>,
    },
    Images {
        pages: String,
        dpi: f32,
        format: ImageKind,
    },
    FromImages {
        layout: Layout,
    },
    Compress {
        strength: Strength,
    },
    Protect {
        user: String,
        owner: String,
        rights: Rights,
    },
    Unlock,
}

fn perform(
    job: &Job,
    files: &[PathBuf],
    password: &str,
    cancel: &AtomicBool,
) -> Result<PathBuf, ToolError> {
    let file = files
        .first()
        .ok_or_else(|| ToolError::Settings("Choose a file first".into()))?;
    match job {
        Job::Edit { edits, suffix } => pdf::edit(file, password, edits, suffix),
        Job::Merge => pdf::merge(files, cancel),
        Job::Split { every, groups } => {
            pdf::split(file, password, *every, groups, cancel).map(|(folder, _)| folder)
        }
        Job::Images { pages, dpi, format } => {
            pdf::to_images(file, password, pages, *dpi, *format, cancel)
        }
        Job::FromImages { layout } => {
            let bytes = pdf::from_images(files, layout, cancel)?;
            pdf::save_beside(file, "", &bytes)
        }
        Job::Compress { strength } => pdf::compress(file, password, *strength, cancel),
        Job::Protect {
            user,
            owner,
            rights,
        } => pdf::protect(file, password, user, owner, rights),
        Job::Unlock => pdf::unlock(file, password),
    }
}

#[tauri::command(async)]
pub fn process_pdf(
    app: AppHandle,
    work: State<Work>,
    paths: Vec<PathBuf>,
    password: String,
    job: Job,
) -> Reply<Vec<FileReply>> {
    let cancel = work.begin();
    let together = matches!(job, Job::Merge | Job::FromImages { .. });
    Ok(run_each(&app, &paths, together, &cancel, &|files, _| {
        perform(&job, files, &password, &cancel).map(|path| vec![path])
    }))
}

#[tauri::command(async)]
pub fn repair_pdf(path: PathBuf) -> Reply<(PathBuf, usize, usize)> {
    guarded(|| pdf::repair(&path))
}

#[tauri::command(async)]
pub fn redact_pdf(
    work: State<Work>,
    path: PathBuf,
    password: String,
    areas: Vec<Area>,
    words: Vec<String>,
) -> Reply<(PathBuf, usize)> {
    let cancel = work.begin();
    guarded(|| pdf::redact(&path, &password, &areas, &words, &cancel))
}

#[tauri::command(async)]
pub fn pdf_text(
    work: State<Work>,
    path: PathBuf,
    password: String,
    pages: String,
) -> Reply<String> {
    let cancel = work.begin();
    guarded(|| pdf::extract_text(&path, &password, &pages, &cancel))
}

#[tauri::command(async)]
pub fn pdf_details(path: PathBuf, password: String) -> Reply<Details> {
    guarded(|| Pdf::open(&path, &password)?.details())
}

fn png(picture: &image::RgbImage) -> Result<Response, ToolError> {
    let mut bytes = Vec::new();
    picture.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)?;
    Ok(Response::new(bytes))
}

#[tauri::command(async)]
pub fn pdf_page(path: PathBuf, password: String, page: usize, scale: f32) -> Reply<Response> {
    guarded(|| {
        let viewer = Viewer::open(pdf::read_file(&path)?, &password)?;
        let (width, height) = viewer.size(page)?;
        let scale = scale.clamp(0.1, 10.0).min(PREVIEW_SIDE / width.max(height));
        png(&viewer.render(page, scale)?)
    })
}

#[derive(Serialize)]
pub struct PageChange {
    page: usize,
    before: String,
    after: String,
    changed: f64,
}

fn both(before: &PathBuf, after: &PathBuf, password: &str) -> Result<[Viewer; 2], ToolError> {
    let open = |path: &PathBuf| {
        let bytes = pdf::read_file(path)?;
        Pdf::read(&bytes, password)?.require(pdf::Need::Copy)?;
        Viewer::open(bytes, password)
    };
    Ok([open(before)?, open(after)?])
}

#[tauri::command(async)]
pub fn compare_pdfs(
    work: State<Work>,
    before: PathBuf,
    after: PathBuf,
    password: String,
) -> Reply<Vec<PageChange>> {
    let cancel = work.begin();
    guarded(|| {
        let [before, after] = both(&before, &after, &password)?;
        let found = pdf::compare(&before, &after, &cancel)?;
        Ok(found
            .into_iter()
            .map(|found| PageChange {
                page: found.page,
                before: found.before,
                after: found.after,
                changed: found.changed,
            })
            .collect())
    })
}

#[tauri::command(async)]
pub fn compare_pdf_page(
    before: PathBuf,
    after: PathBuf,
    password: String,
    page: usize,
) -> Reply<Response> {
    guarded(|| {
        let [before, after] = both(&before, &after, &password)?;
        png(&pdf::overlay(&before, &after, page, 1.5)?.0)
    })
}

#[derive(Serialize)]
pub struct Typeset {
    bytes: Vec<u8>,
    pages: usize,
    missing: usize,
}

#[tauri::command(async)]
pub fn write_pdf(work: State<Work>, blocks: Vec<Block>, layout: Layout) -> Reply<Typeset> {
    let cancel = work.begin();
    guarded(|| {
        let written = pdf::from_blocks(&blocks, &layout, &cancel)?;
        Ok(Typeset {
            bytes: written.bytes,
            pages: written.pages,
            missing: written.missing,
        })
    })
}

#[tauri::command(async)]
pub fn read_document(path: PathBuf) -> Reply<Response> {
    guarded(|| {
        let known = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| READABLE.contains(&extension.to_lowercase().as_str()));
        if !known {
            return Err(ToolError::Settings(
                "This kind of document cannot be shown".into(),
            ));
        }
        if fs::metadata(&path)?.len() > MAX_READ_BYTES {
            return Err(ToolError::Settings(
                "Files over 200 MB are not supported".into(),
            ));
        }
        Ok(Response::new(fs::read(&path)?))
    })
}
