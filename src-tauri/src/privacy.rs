use crate::audio::{FileReply, guarded, run_each};
use crate::files::Work;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, State};
use universal_core::privacy::traces::{self, Clean, Trace};
use universal_core::privacy::vault::{Account, Code, Vault};
use universal_core::privacy::{locked, shred, signing};
use universal_core::tool::ToolError;

type Reply<T> = Result<T, String>;

#[derive(Default)]
pub struct OpenVault(Mutex<Option<Vault>>);

impl OpenVault {
    fn hold(&self) -> MutexGuard<'_, Option<Vault>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn one(done: Result<PathBuf, ToolError>) -> Result<Vec<PathBuf>, ToolError> {
    done.map(|path| vec![path])
}

#[tauri::command(async)]
pub fn lock_files(
    app: AppHandle,
    work: State<Work>,
    paths: Vec<PathBuf>,
    password: String,
    open: bool,
) -> Vec<FileReply> {
    let cancel = work.begin();
    run_each(&app, &paths, false, &cancel, &|files, _| {
        one(if open {
            locked::decrypt(&files[0], &password, &cancel)
        } else {
            locked::encrypt(&files[0], &password, &cancel)
        })
    })
}

#[tauri::command(async)]
pub fn clean_photos(
    app: AppHandle,
    work: State<Work>,
    paths: Vec<PathBuf>,
    clean: Clean,
) -> Vec<FileReply> {
    let cancel = work.begin();
    run_each(&app, &paths, false, &cancel, &|files, _| {
        one(traces::clean_photo_file(&files[0], clean))
    })
}

#[tauri::command(async)]
pub fn clean_documents(
    app: AppHandle,
    work: State<Work>,
    paths: Vec<PathBuf>,
    password: String,
) -> (Vec<FileReply>, Vec<String>) {
    let cancel = work.begin();
    let unclean = Mutex::new(Vec::new());
    let replies = run_each(&app, &paths, false, &cancel, &|files, _| {
        let (saved, left) = traces::clean_document(&files[0], &password)?;
        let name = files[0].file_name().unwrap_or_default().to_string_lossy();
        unclean
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(left.iter().map(|part| format!("{name}: {part}")));
        Ok(vec![saved])
    });
    let unclean = unclean.into_inner().unwrap_or_else(PoisonError::into_inner);
    (replies, unclean)
}

#[tauri::command(async)]
pub fn privacy_report(path: PathBuf, password: String) -> Reply<Vec<Trace>> {
    guarded(|| traces::report(&path, &password))
}

#[tauri::command(async)]
pub fn create_keys(folder: PathBuf, name: String, password: String) -> Reply<(PathBuf, PathBuf)> {
    guarded(|| signing::create_keys(&folder, &name, &password))
}

#[tauri::command(async)]
pub fn sign_files(
    app: AppHandle,
    work: State<Work>,
    paths: Vec<PathBuf>,
    key: PathBuf,
    password: String,
    comment: String,
) -> Vec<FileReply> {
    let cancel = work.begin();
    run_each(&app, &paths, false, &cancel, &|files, _| {
        one(signing::sign(&files[0], &key, &password, &comment))
    })
}

fn small_text(path: &Path) -> Result<String, ToolError> {
    if fs::metadata(path)?.len() > 10_000 {
        return Err(ToolError::Settings("This is not a public key".into()));
    }
    fs::read_to_string(path).map_err(|_| ToolError::Settings("This is not a public key".into()))
}

#[tauri::command(async)]
pub fn verify_file(
    path: PathBuf,
    signature: Option<PathBuf>,
    key_file: Option<PathBuf>,
    key: String,
) -> Reply<String> {
    guarded(|| {
        let signature = signature
            .or_else(|| signing::signature_beside(&path))
            .ok_or_else(|| ToolError::Settings("Choose the signature file".into()))?;
        let key = match key_file {
            Some(file) => small_text(&file)?,
            None => key,
        };
        signing::verify(&path, &signature, &key)
    })
}

#[tauri::command(async)]
pub fn shred_files(app: AppHandle, work: State<Work>, paths: Vec<PathBuf>) -> Vec<FileReply> {
    let cancel = work.begin();
    run_each(&app, &paths, false, &cancel, &|files, _| {
        shred::shred(&files[0], &cancel).map(|()| files.to_vec())
    })
}

fn vault_path(app: &AppHandle) -> Reply<PathBuf> {
    let folder = app
        .path()
        .app_local_data_dir()
        .map_err(|error| error.to_string())?;
    fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    Ok(folder.join("codes.age"))
}

#[tauri::command(async)]
pub fn vault_state(app: AppHandle, vault: State<OpenVault>) -> Reply<&'static str> {
    Ok(if vault.hold().is_some() {
        "open"
    } else if vault_path(&app)?.exists() {
        "locked"
    } else {
        "missing"
    })
}

#[tauri::command(async)]
pub fn unlock_vault(app: AppHandle, vault: State<OpenVault>, password: String) -> Reply<()> {
    let path = vault_path(&app)?;
    let opened = guarded(|| {
        if path.exists() {
            Vault::open(&path, &password)
        } else {
            Vault::create(&path, &password)
        }
    })?;
    *vault.hold() = Some(opened);
    Ok(())
}

#[tauri::command(async)]
pub fn lock_vault(vault: State<OpenVault>) {
    vault.hold().take();
}

fn with_vault<T>(
    vault: &OpenVault,
    action: impl FnOnce(&mut Vault) -> Result<T, ToolError>,
) -> Reply<T> {
    let mut held = vault.hold();
    let vault = held.as_mut().ok_or("The vault is locked")?;
    guarded(|| action(vault))
}

#[tauri::command(async)]
pub fn add_account(vault: State<OpenVault>, account: Account) -> Reply<()> {
    with_vault(&vault, |vault| vault.add(account))
}

#[tauri::command(async)]
pub fn add_account_address(vault: State<OpenVault>, address: String) -> Reply<()> {
    with_vault(&vault, |vault| vault.add(Account::read(&address)?))
}

#[tauri::command(async)]
pub fn remove_account(vault: State<OpenVault>, name: String) -> Reply<()> {
    with_vault(&vault, |vault| vault.remove(&name))
}

#[tauri::command(async)]
pub fn vault_codes(vault: State<OpenVault>) -> Reply<Vec<Code>> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    with_vault(&vault, |vault| vault.codes(now))
}
