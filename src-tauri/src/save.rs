use std::fs;
use tauri::AppHandle;
use tauri::ipc::{InvokeBody, Request};
use tauri_plugin_dialog::DialogExt;

#[tauri::command]
pub async fn save_file(app: AppHandle, request: Request<'_>) -> Result<Option<String>, String> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("The file content is missing".into());
    };
    let name = request
        .headers()
        .get("name")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("result.txt");
    let Some(chosen) = app
        .dialog()
        .file()
        .set_file_name(decode_name(name))
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let path = chosen.into_path().map_err(|error| error.to_string())?;
    fs::write(&path, bytes).map_err(|error| error.to_string())?;
    Ok(Some(path.display().to_string()))
}

fn decode_name(encoded: &str) -> String {
    percent_encoding::percent_decode_str(encoded)
        .decode_utf8_lossy()
        .replace(['/', '\\', ':'], "_")
}
