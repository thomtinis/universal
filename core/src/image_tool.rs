use crate::encode::{Quality, encode_as};
use crate::image_kind::ImageKind;
use crate::resize::{Bounds, shrink_to_fit};
use crate::tool::{Tool, ToolError, stop_if_cancelled};
use crate::{decode, output};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub struct ImageTool {
    output_kind: ImageKind,
    quality: Quality,
    bounds: Option<Bounds>,
}

impl ImageTool {
    pub fn new(
        output_kind: ImageKind,
        quality: Quality,
        bounds: Option<Bounds>,
    ) -> Result<Self, ToolError> {
        quality.check(output_kind)?;
        if bounds.is_some_and(|bounds| bounds.width == 0 || bounds.height == 0) {
            return Err(ToolError::InvalidSize);
        }
        Ok(Self {
            output_kind,
            quality,
            bounds,
        })
    }
}

impl Tool for ImageTool {
    fn run(
        &self,
        input: &Path,
        output_dir: &Path,
        cancel: &AtomicBool,
    ) -> Result<PathBuf, ToolError> {
        stop_if_cancelled(cancel)?;
        let mut picture = decode::decode(input)?;
        stop_if_cancelled(cancel)?;
        if let Some(bounds) = self.bounds {
            picture.pixels = shrink_to_fit(picture.pixels, bounds)?;
            stop_if_cancelled(cancel)?;
        }
        let bytes = encode_as(picture, self.output_kind, self.quality, cancel)?;
        stop_if_cancelled(cancel)?;
        let stem = input.file_stem().unwrap_or(input.as_os_str());
        let extension = self.output_kind.extension();
        Ok(output::save_new(output_dir, stem, extension, &bytes)?)
    }
}
