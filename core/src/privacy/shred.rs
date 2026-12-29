use super::{folder_of, refuse};
use crate::tool::{ToolError, stop_if_cancelled};
use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};

const BLOCK: usize = 1 << 20;

fn names_of(file: &File) -> Result<u32, ToolError> {
    let mut found = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut found) }
        .map_err(|error| ToolError::Io(error.into()))?;
    Ok(found.nNumberOfLinks)
}

fn random(buffer: &mut [u8]) -> Result<(), ToolError> {
    getrandom::fill(buffer).map_err(|_| refuse("Windows returned no random numbers"))
}

pub fn shred(path: &Path, cancel: &AtomicBool) -> Result<(), ToolError> {
    let details = fs::symlink_metadata(path)?;
    if !details.is_file() {
        return Err(refuse("Only files can be deleted, not folders or links"));
    }
    if details.permissions().readonly() {
        return Err(refuse("This file is write protected"));
    }
    let mut file = OpenOptions::new().write(true).open(path)?;
    if names_of(&file)? > 1 {
        return Err(refuse(
            "This file has more than one name on the disk, so it was left alone",
        ));
    }
    stop_if_cancelled(cancel)?;
    let mut block = vec![0; BLOCK];
    let mut left = details.len();
    file.seek(SeekFrom::Start(0))?;
    while left > 0 {
        random(&mut block)?;
        let part = usize::try_from(left).unwrap_or(BLOCK).min(BLOCK);
        file.write_all(&block[..part])?;
        left -= part as u64;
    }
    file.sync_all()?;
    drop(file);
    let mut name = [0; 12];
    random(&mut name)?;
    let name: String = name.iter().map(|byte| format!("{byte:02x}")).collect();
    let hidden = folder_of(path).join(name);
    crate::moves::rename_new(path, &hidden)?;
    fs::remove_file(hidden)?;
    Ok(())
}
