use percent_encoding::percent_decode_str;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fs;
use std::path::PathBuf;
use tauri::ipc::{InvokeBody, Request, Response};
use universal_core::encode::Quality;
use universal_core::image_kind::ImageKind;
use universal_core::page_image::{encode_pixels, read_for_page};
use universal_core::{fonts, output};

type Reply<T> = Result<T, String>;

fn explain(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn header<T: DeserializeOwned>(request: &Request, name: &str) -> Reply<T> {
    let value = request
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| format!("{name} is missing"))?;
    let text = percent_decode_str(value).decode_utf8().map_err(explain)?;
    serde_json::from_str(&text).map_err(explain)
}

fn body(request: &Request) -> Reply<Vec<u8>> {
    match request.body() {
        InvokeBody::Raw(bytes) => Ok(bytes.clone()),
        InvokeBody::Json(_) => Err("The file content is missing".into()),
    }
}

#[tauri::command(async)]
pub fn open_image(path: PathBuf) -> Reply<Response> {
    read_for_page(&path).map(Response::new).map_err(explain)
}

fn encode_request(request: &Request) -> Reply<(ImageKind, Vec<u8>)> {
    let (width, height): (u32, u32) = header(request, "size")?;
    let kind: ImageKind = header(request, "kind")?;
    let quality: Quality = header(request, "quality")?;
    let bytes = encode_pixels(body(request)?, width, height, kind, quality).map_err(explain)?;
    Ok((kind, bytes))
}

#[tauri::command(async)]
pub fn encode_image(request: Request) -> Reply<Response> {
    encode_request(&request).map(|(_, bytes)| Response::new(bytes))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    path: PathBuf,
    bytes: usize,
    source_bytes: u64,
}

#[tauri::command(async)]
pub fn save_image(request: Request) -> Reply<Saved> {
    let source: PathBuf = header(&request, "source")?;
    let folder: Option<PathBuf> = header(&request, "folder")?;
    let (kind, bytes) = encode_request(&request)?;
    let folder = folder
        .or_else(|| source.parent().map(PathBuf::from))
        .ok_or("Choose a folder first")?;
    let mut stem = source.file_stem().unwrap_or_default().to_owned();
    let suffix: String = header(&request, "suffix")?;
    stem.push(suffix);
    let path = output::save_new(&folder, &stem, kind.extension(), &bytes).map_err(explain)?;
    Ok(Saved {
        path,
        bytes: bytes.len(),
        source_bytes: fs::metadata(&source).map_or(0, |metadata| metadata.len()),
    })
}

#[tauri::command(async)]
pub fn list_fonts() -> Vec<(String, usize, bool)> {
    fonts::installed_fonts()
        .into_iter()
        .map(|family| (family.name, family.styles, family.monospaced))
        .collect()
}

#[tauri::command(async)]
pub fn inspect_font(request: Request) -> Reply<Vec<(String, String)>> {
    fonts::inspect_font(&body(&request)?).map_err(explain)
}

#[derive(Serialize)]
pub struct FontReply {
    extension: &'static str,
    bytes: Vec<u8>,
    kept: usize,
    missing: String,
}

#[tauri::command(async)]
pub fn convert_font(request: Request) -> Reply<FontReply> {
    let bytes = body(&request)?;
    let to_woff2 = header(&request, "woff2")?;
    let text: Option<String> = header(&request, "text")?;
    let Some(text) = text else {
        let file = fonts::convert_font(&bytes, to_woff2).map_err(explain)?;
        return Ok(FontReply {
            extension: file.extension,
            bytes: file.bytes,
            kept: 0,
            missing: String::new(),
        });
    };
    let small = fonts::subset_font(&bytes, &text, to_woff2).map_err(explain)?;
    Ok(FontReply {
        extension: small.file.extension,
        bytes: small.file.bytes,
        kept: small.kept,
        missing: small.missing,
    })
}

#[tauri::command(async)]
pub fn find_characters(query: &str) -> Vec<(u32, String)> {
    fonts::find_characters(query)
}
