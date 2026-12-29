use crate::files::Work;
use serde::Serialize;
use std::fs::{self, File};
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use tauri::{AppHandle, Emitter, Manager, State};
use universal_core::download::{download, fetch};
use universal_core::folders::file_hash;
use universal_core::output;
use universal_core::packages::{Catalog, Installed, Listing, MAX_PACKAGE_BYTES, Release, Store};

const PUBLISHER: Option<&str> = option_env!("UNIVERSAL_PUBLISHER_KEY");
const CATALOG_URL: Option<&str> = option_env!("UNIVERSAL_CATALOG_URL");
const MAX_CATALOG_BYTES: u64 = 5_000_000;
const SHARE_READ: u32 = 1;
const NO_SOURCE: &str = "This build has no package source yet";

type Reply<T> = Result<T, String>;

fn explain(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn data_folder(app: &AppHandle, name: &str) -> Reply<PathBuf> {
    let folder = app.path().app_local_data_dir().map_err(explain)?.join(name);
    fs::create_dir_all(&folder).map_err(explain)?;
    Ok(folder)
}

fn open(app: &AppHandle) -> Reply<Store> {
    let publisher = PUBLISHER.ok_or(NO_SOURCE)?;
    let version = app.package_info().version.to_string();
    Store::new(data_folder(app, "packages")?, publisher, &version).map_err(explain)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreState {
    configured: bool,
    app_version: String,
    catalog: Option<Catalog>,
    installed: Vec<Installed>,
    problem: Option<String>,
}

#[tauri::command(async)]
pub fn store_state(app: AppHandle) -> Reply<StoreState> {
    let configured = PUBLISHER.is_some() && CATALOG_URL.is_some();
    let app_version = app.package_info().version.to_string();
    if !configured {
        return Ok(StoreState {
            configured,
            app_version,
            catalog: None,
            installed: Vec::new(),
            problem: None,
        });
    }
    let store = open(&app)?;
    let (installed, problem) = match store.installed() {
        Ok(installed) => (installed, None),
        Err(error) => (Vec::new(), Some(explain(error))),
    };
    Ok(StoreState {
        configured,
        app_version,
        catalog: store.catalog().ok().flatten(),
        installed,
        problem,
    })
}

#[tauri::command(async)]
pub fn refresh_catalog(app: AppHandle) -> Reply<Catalog> {
    let store = open(&app)?;
    let bytes = fetch(CATALOG_URL.ok_or(NO_SOURCE)?, MAX_CATALOG_BYTES).map_err(explain)?;
    store.accept_catalog(&bytes).map_err(explain)
}

#[tauri::command(async)]
pub fn plan_install(app: AppHandle, id: &str, version: &str) -> Reply<Vec<Listing>> {
    let version = version.parse().map_err(explain)?;
    open(&app)?.plan(id, &version).map_err(explain)
}

fn package_bytes(app: &AppHandle, listing: &Listing, cancel: &AtomicBool) -> Reply<Vec<u8>> {
    if listing.bytes > MAX_PACKAGE_BYTES {
        return Err("The package is too large".into());
    }
    let target = download_target(app, &listing.sha256, "unvp")?;
    download(
        &listing.url,
        listing.bytes,
        &listing.sha256,
        &target,
        cancel,
        &mut |_| {},
    )
    .map_err(explain)?;
    let bytes = fs::read(&target).map_err(explain)?;
    fs::remove_file(target).map_err(explain)?;
    Ok(bytes)
}

fn download_target(app: &AppHandle, sha256: &str, extension: &str) -> Reply<PathBuf> {
    if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("The checksum in the package list is invalid".into());
    }
    Ok(data_folder(app, "downloads")?.join(format!("{sha256}.{extension}")))
}

#[tauri::command(async)]
pub fn install_package(app: AppHandle, work: State<Work>, id: &str, version: &str) -> Reply<()> {
    let store = open(&app)?;
    let cancel = work.begin();
    let version = version.parse().map_err(explain)?;
    for listing in store.plan(id, &version).map_err(explain)? {
        let bytes = package_bytes(&app, &listing, &cancel)?;
        store.install(&bytes, Some(&listing)).map_err(explain)?;
    }
    Ok(())
}

#[tauri::command(async)]
pub fn save_package(app: AppHandle, work: State<Work>, id: &str, version: &str) -> Reply<PathBuf> {
    let version = version.parse().map_err(explain)?;
    let plan = open(&app)?.plan(id, &version).map_err(explain)?;
    let listing = plan.last().ok_or(NO_SOURCE)?;
    let bytes = package_bytes(&app, listing, &work.begin())?;
    let folder = app.path().download_dir().map_err(explain)?;
    let name = folder.join(format!("{id}-{version}.unvp"));
    let (mut file, path) = output::create_like_named(&name).map_err(explain)?;
    file.write_all(&bytes).map_err(explain)?;
    Ok(path)
}

#[tauri::command(async)]
pub fn install_package_file(app: AppHandle, path: PathBuf) -> Reply<String> {
    let size = fs::metadata(&path).map_err(explain)?.len();
    if size > MAX_PACKAGE_BYTES {
        return Err("The package is too large".into());
    }
    let bytes = fs::read(path).map_err(explain)?;
    let manifest = open(&app)?.install(&bytes, None).map_err(explain)?;
    let details = manifest.details;
    let permissions = match details.permissions.join(", ") {
        list if list.is_empty() => "It needs no special permissions".into(),
        list => format!("It may use: {list}"),
    };
    Ok(format!("{} is installed. {permissions}", details.name))
}

#[tauri::command(async)]
pub fn use_package_version(app: AppHandle, id: &str, version: &str) -> Reply<()> {
    let version = version.parse().map_err(explain)?;
    open(&app)?.use_version(id, &version).map_err(explain)
}

#[tauri::command(async)]
pub fn enable_package(app: AppHandle, id: &str, enabled: bool) -> Reply<()> {
    open(&app)?.set_enabled(id, enabled).map_err(explain)
}

#[tauri::command(async)]
pub fn remove_package(app: AppHandle, id: &str) -> Reply<()> {
    open(&app)?.remove(id).map_err(explain)
}

fn find_release(app: &AppHandle, version: &str) -> Reply<(Release, PathBuf)> {
    let version = version.parse().map_err(explain)?;
    let release = open(app)?.release(&version).map_err(explain)?;
    let target = download_target(app, &release.sha256, "exe")?;
    Ok((release, target))
}

#[tauri::command(async)]
pub fn download_app(app: AppHandle, work: State<Work>, version: &str) -> Reply<()> {
    let (release, target) = find_release(&app, version)?;
    let mut shown = 0;
    download(
        &release.url,
        release.bytes,
        &release.sha256,
        &target,
        &work.begin(),
        &mut |done| {
            let percent = done * 100 / release.bytes.max(1);
            if percent != shown {
                shown = percent;
                let _ = app.emit("download-progress", percent);
            }
        },
    )
    .map_err(explain)
}

#[tauri::command(async)]
pub fn install_app(app: AppHandle, version: &str) -> Reply<()> {
    let (release, installer) = find_release(&app, version)?;
    let locked = File::options()
        .read(true)
        .share_mode(SHARE_READ)
        .open(&installer)
        .map_err(explain)?;
    if file_hash(&installer, "SHA-256").map_err(explain)? != release.sha256 {
        drop(locked);
        fs::remove_file(installer).map_err(explain)?;
        return Err("The installer was changed after the download, so it was deleted".into());
    }
    Command::new(&installer).spawn().map_err(explain)?;
    app.exit(0);
    Ok(())
}
