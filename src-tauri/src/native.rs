use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use tauri::ipc::{InvokeBody, Request, Response};
use universal_core::folders::{self, Replacement};
use universal_core::{codes, tables};

type Reply<T> = Result<T, String>;

fn explain(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn body<'a>(request: &'a Request) -> Reply<&'a [u8]> {
    match request.body() {
        InvokeBody::Raw(bytes) => Ok(bytes),
        InvokeBody::Json(_) => Err("The file content is missing".into()),
    }
}

#[derive(Serialize)]
pub struct Code {
    svg: String,
    png: Vec<u8>,
}

#[tauri::command(async)]
pub fn make_code(text: &str, format: &str) -> Reply<Code> {
    let code = codes::make_code(text, format).map_err(explain)?;
    Ok(Code {
        svg: code.svg,
        png: code.png,
    })
}

#[tauri::command(async)]
pub fn read_codes(request: Request) -> Reply<Vec<(String, String)>> {
    let found = codes::read_codes(body(&request)?).map_err(explain)?;
    Ok(found
        .into_iter()
        .map(|code| (code.format, code.text))
        .collect())
}

#[derive(Serialize)]
pub struct Sheet {
    names: Vec<String>,
    csv: String,
}

#[tauri::command(async)]
pub fn xlsx_to_csv(request: Request) -> Reply<Sheet> {
    let sheet = request
        .headers()
        .get("sheet")
        .and_then(|value| value.to_str().ok()?.parse().ok())
        .unwrap_or(0);
    let sheet = tables::xlsx_to_csv(body(&request)?.to_vec(), sheet).map_err(explain)?;
    Ok(Sheet {
        names: sheet.names,
        csv: sheet.csv,
    })
}

#[tauri::command(async)]
pub fn rows_to_xlsx(rows: Vec<Vec<String>>, detect_numbers: bool) -> Reply<Response> {
    tables::rows_to_xlsx(&rows, detect_numbers)
        .map(Response::new)
        .map_err(explain)
}

#[tauri::command(async)]
pub fn list_tables(path: PathBuf) -> Reply<Vec<String>> {
    tables::list_tables(&path).map_err(explain)
}

#[derive(Serialize)]
pub struct Page {
    csv: String,
    rows: i64,
}

#[tauri::command(async)]
pub fn read_table(path: PathBuf, table: &str, offset: u32, limit: Option<u32>) -> Reply<Page> {
    let page =
        tables::read_table(&path, table, offset.into(), limit.map(Into::into)).map_err(explain)?;
    Ok(Page {
        csv: page.csv,
        rows: page.rows,
    })
}

#[tauri::command(async)]
pub fn file_hash(path: PathBuf, algorithm: &str) -> Reply<String> {
    folders::file_hash(&path, algorithm).map_err(explain)
}

#[derive(Serialize)]
pub struct Duplicates {
    groups: Vec<Vec<PathBuf>>,
    unreadable: Vec<PathBuf>,
    extra_bytes: u64,
}

#[tauri::command(async)]
pub fn find_duplicates(folder: PathBuf, remove: bool) -> Reply<Duplicates> {
    let found = folders::find_duplicates(&folder).map_err(explain)?;
    let extra: Vec<PathBuf> = found
        .groups
        .iter()
        .flat_map(|group| group[1..].to_vec())
        .collect();
    let extra_bytes = extra
        .iter()
        .filter_map(|path| Some(fs::metadata(path).ok()?.len()))
        .sum();
    if remove && !extra.is_empty() {
        folders::move_to_recycle_bin(&extra).map_err(explain)?;
    }
    Ok(Duplicates {
        groups: found.groups,
        unreadable: found.unreadable,
        extra_bytes,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceRequest {
    folder: PathBuf,
    find: String,
    replace: String,
    is_pattern: bool,
    ignore_case: bool,
    extensions: Vec<String>,
    write: bool,
}

#[derive(Serialize)]
pub struct Changes {
    files: Vec<(PathBuf, usize)>,
    skipped: Vec<PathBuf>,
}

#[tauri::command(async)]
pub fn replace_in_files(request: ReplaceRequest) -> Reply<Changes> {
    let replacement = Replacement {
        find: &request.find,
        replace: &request.replace,
        is_pattern: request.is_pattern,
        ignore_case: request.ignore_case,
        extensions: &request.extensions,
    };
    let changes =
        folders::replace_in_files(&request.folder, &replacement, request.write).map_err(explain)?;
    Ok(Changes {
        files: changes.files,
        skipped: changes.skipped,
    })
}
