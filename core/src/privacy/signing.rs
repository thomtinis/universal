use super::{fill_beside, folder_of, refuse};
use crate::output;
use crate::tool::ToolError;
use minisign::{
    ErrorKind, KeyAlgorithm, KeyPair, PError, PublicKey, PublicKeyBox, SecretKeyBox, SignatureBox,
};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};

const MOST_TEXT: u64 = 100_000;

fn failed(error: PError) -> ToolError {
    refuse(match error.kind() {
        ErrorKind::Verify => "The signature does not match".into(),
        _ => format!("The key or signature cannot be used: {error}"),
    })
}

fn read_small(path: &Path) -> Result<String, ToolError> {
    if fs::metadata(path)?.len() > MOST_TEXT {
        return Err(refuse("This is not a key or signature file"));
    }
    fs::read_to_string(path).map_err(|_| refuse("This is not a key or signature file"))
}

fn public_key(text: &str) -> Result<PublicKey, ToolError> {
    let text = text.trim();
    if text.lines().count() == 1 {
        return PublicKey::from_base64(text).map_err(failed);
    }
    PublicKeyBox::from_string(text)
        .and_then(PublicKeyBox::into_public_key)
        .map_err(failed)
}

pub fn create_keys(
    folder: &Path,
    name: &str,
    password: &str,
) -> Result<(PathBuf, PathBuf), ToolError> {
    super::locked::check_password(password)?;
    let name = name.trim();
    if name.is_empty() || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
        return Err(refuse("Enter a simple name for the key"));
    }
    let pair = KeyPair::generate_encrypted_keypair(KeyAlgorithm::Ed25519, Some(password.into()))
        .map_err(failed)?;
    let secret = pair.sk.to_box(None).map_err(failed)?.into_string();
    let public = pair.pk.to_box().map_err(failed)?.into_string();
    let secret_path = output::save_new(folder, OsStr::new(name), "key", secret.as_bytes())?;
    let public_path = output::save_new(folder, OsStr::new(name), "pub", public.as_bytes())?;
    Ok((secret_path, public_path))
}

pub fn sign(path: &Path, key: &Path, password: &str, comment: &str) -> Result<PathBuf, ToolError> {
    if comment.contains(['\n', '\r']) {
        return Err(refuse("The comment must be a single line"));
    }
    let secret = SecretKeyBox::from_string(&read_small(key)?)
        .and_then(|key| key.into_secret_key(Some(password.into())))
        .map_err(|_| refuse("The password is wrong, or this is not a secret key"))?;
    let public = PublicKey::from_secret_key(&secret).map_err(failed)?;
    let name = path.file_name().unwrap_or_default();
    let trusted = match comment.trim() {
        "" => format!(
            "{} signed {}",
            name.to_string_lossy(),
            chrono::Local::now().format("%Y-%m-%d %H:%M")
        ),
        comment => comment.into(),
    };
    let source = BufReader::new(File::open(path)?);
    let signature = minisign::sign(Some(&public), &secret, source, Some(&trusted), None)
        .map_err(failed)?
        .into_string();
    fill_beside(path, name.to_owned(), "minisig", |mut file| {
        file.write_all(signature.as_bytes())?;
        Ok(file.sync_all()?)
    })
}

pub fn signature_beside(path: &Path) -> Option<PathBuf> {
    let mut name = path.file_name()?.to_owned();
    name.push(".minisig");
    let found = folder_of(path).join(name);
    found.is_file().then_some(found)
}

pub fn verify(path: &Path, signature: &Path, key: &str) -> Result<String, ToolError> {
    let public = public_key(key)?;
    let signature = SignatureBox::from_string(&read_small(signature)?).map_err(failed)?;
    let source = BufReader::new(File::open(path)?);
    minisign::verify(&public, &signature, source, true, false, false).map_err(failed)?;
    signature.trusted_comment().map_err(failed)
}
