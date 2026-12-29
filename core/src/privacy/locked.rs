use super::{fill_beside, refuse};
use crate::tool::{ToolError, stop_if_cancelled};
use age::secrecy::SecretString;
use age::{DecryptError, Decryptor, Encryptor, scrypt};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::iter;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const WORK_FACTOR: u8 = 18;
const MOST_WORK: u8 = 20;
const SHORTEST: usize = 8;

fn secret(password: &str) -> SecretString {
    SecretString::from(password.to_owned())
}

pub fn check_password(password: &str) -> Result<(), ToolError> {
    if password.chars().count() < SHORTEST {
        return Err(refuse(format!(
            "Use a password with at least {SHORTEST} characters"
        )));
    }
    Ok(())
}

fn explain(error: DecryptError) -> ToolError {
    match error {
        DecryptError::DecryptionFailed
        | DecryptError::KeyDecryptionFailed
        | DecryptError::NoMatchingKeys => refuse("The password is wrong, or the file was changed"),
        DecryptError::ExcessiveWork { .. } => {
            refuse("This file asks for too much memory and was refused")
        }
        DecryptError::Io(error) => ToolError::Io(error),
        _ => refuse("This is not a file encrypted with a password by UNIVERSAL or age"),
    }
}

fn copy(from: &mut dyn Read, to: &mut dyn Write, cancel: &AtomicBool) -> Result<(), ToolError> {
    let mut buffer = vec![0; 1 << 16];
    loop {
        stop_if_cancelled(cancel)?;
        let read = from.read(&mut buffer)?;
        if read == 0 {
            return Ok(());
        }
        to.write_all(&buffer[..read])?;
    }
}

pub fn seal(
    from: &mut dyn Read,
    to: &mut dyn Write,
    password: &str,
    cancel: &AtomicBool,
) -> Result<(), ToolError> {
    let mut recipient = scrypt::Recipient::new(secret(password));
    recipient.set_work_factor(WORK_FACTOR);
    let encryptor = Encryptor::with_recipients(iter::once(&recipient as _))
        .map_err(|error| refuse(error.to_string()))?;
    let mut writer = encryptor.wrap_output(to)?;
    copy(from, &mut writer, cancel)?;
    writer.finish()?.flush()?;
    Ok(())
}

pub fn unseal(
    from: impl Read,
    to: &mut dyn Write,
    password: &str,
    cancel: &AtomicBool,
) -> Result<(), ToolError> {
    let decryptor = Decryptor::new(from).map_err(explain)?;
    let mut identity = scrypt::Identity::new(secret(password));
    identity.set_max_work_factor(MOST_WORK);
    let mut reader = decryptor
        .decrypt(iter::once(&identity as _))
        .map_err(explain)?;
    copy(&mut reader, to, cancel).map_err(|error| match error {
        ToolError::Io(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::InvalidData | std::io::ErrorKind::UnexpectedEof
            ) =>
        {
            refuse("The file is damaged or was changed")
        }
        error => error,
    })?;
    to.flush()?;
    Ok(())
}

pub fn encrypt(path: &Path, password: &str, cancel: &AtomicBool) -> Result<PathBuf, ToolError> {
    check_password(password)?;
    let mut source = BufReader::new(File::open(path)?);
    let name = path.file_name().unwrap_or_default().to_owned();
    fill_beside(path, name, "age", |file| {
        let mut target = BufWriter::new(file);
        seal(&mut source, &mut target, password, cancel)?;
        target.get_ref().sync_all()?;
        Ok(())
    })
}

pub fn decrypt(path: &Path, password: &str, cancel: &AtomicBool) -> Result<PathBuf, ToolError> {
    let source = BufReader::new(File::open(path)?);
    let is_marked = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("age"));
    let name = if is_marked {
        PathBuf::from(path.file_stem().unwrap_or_default())
    } else {
        PathBuf::from(path.file_name().unwrap_or_default())
    };
    let stem = name.file_stem().unwrap_or_default().to_owned();
    let extension = name
        .extension()
        .map_or("bin".into(), |extension| extension.to_string_lossy());
    fill_beside(path, stem, &extension, |file| {
        unseal(source, &mut BufWriter::new(file), password, cancel)
    })
}
