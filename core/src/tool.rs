use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub trait Tool: Sync {
    fn run(
        &self,
        input: &Path,
        output_dir: &Path,
        cancel: &AtomicBool,
    ) -> Result<PathBuf, ToolError>;
}

pub fn stop_if_cancelled(cancel: &AtomicBool) -> Result<(), ToolError> {
    if cancel.load(Ordering::Relaxed) {
        Err(ToolError::Cancelled)
    } else {
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("The file is not a supported image")]
    UnsupportedFile,
    #[error("Animated images are not supported")]
    Animated,
    #[error("The image is too large: {width} x {height} pixels")]
    TooLarge { width: u32, height: u32 },
    #[error("The image is damaged or could not be processed: {0}")]
    Image(#[from] image::ImageError),
    #[error("The image could not be resized: {0}")]
    Resize(String),
    #[error("Quality must be between 1 and 100")]
    InvalidQuality,
    #[error("Width and height must be at least 1")]
    InvalidSize,
    #[error("The image could not be saved as WEBP: {0}")]
    Webp(String),
    #[error("Rename the file so that it ends with .avif, then try again")]
    NeedsPage,
    #[error(
        "Windows cannot open this format yet. Install the free HEIF or Raw Image Extension from the Microsoft Store. HEIC photos also need the HEVC extension"
    )]
    MissingCodec,
    #[error("Windows could not decode the image: {0}")]
    WindowsCodec(String),
    #[error("The smallest possible file has {0} KB")]
    TargetTooSmall(usize),
    #[error("The code could not be created: {0}")]
    Code(String),
    #[error("The table could not be processed: {0}")]
    Table(String),
    #[error("The package cannot be used: {0}")]
    Package(String),
    #[error("The download failed: {0}")]
    Download(String),
    #[error("The sound could not be processed: {0}")]
    Audio(String),
    #[error("The video could not be processed: {0}")]
    Video(String),
    #[error("The PDF could not be processed: {0}")]
    Pdf(String),
    #[error("The archive could not be processed: {0}")]
    Archive(String),
    #[error("Enter the right password for this archive")]
    WrongPassword,
    #[error("The font could not be processed: {0}")]
    Font(String),
    #[error("The database could not be read: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("{0}")]
    Settings(String),
    #[error("The file could not be read or written: {0}")]
    Io(#[from] io::Error),
    #[error("The file caused an unexpected failure")]
    Crashed,
    #[error("Cancelled")]
    Cancelled,
}
