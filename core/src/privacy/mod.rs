pub mod locked;
pub mod shred;
pub mod signing;
pub mod traces;
pub mod vault;

use crate::output;
use crate::tool::ToolError;
use std::ffi::OsString;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

pub(crate) fn refuse(reason: impl Into<String>) -> ToolError {
    ToolError::Settings(reason.into())
}

fn folder_of(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

fn fill_beside(
    path: &Path,
    stem: OsString,
    extension: &str,
    work: impl FnOnce(File) -> Result<(), ToolError>,
) -> Result<PathBuf, ToolError> {
    let (file, target) = output::create_unused(folder_of(path), &stem, extension)?;
    if let Err(error) = work(file) {
        fs::remove_file(&target)?;
        return Err(error);
    }
    Ok(target)
}
