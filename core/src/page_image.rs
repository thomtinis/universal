use crate::decode::{Picture, check_file_size, decode};
use crate::encode::{Quality, encode_as};
use crate::image_kind::ImageKind;
use crate::tool::ToolError;
use image::{DynamicImage, RgbaImage};
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;

const MAX_FILE_BYTES: u64 = 200_000_000;

pub fn read_for_page(path: &Path) -> Result<Vec<u8>, ToolError> {
    if fs::metadata(path)?.len() > MAX_FILE_BYTES {
        return Err(ToolError::Settings("The file is over 200 MB".into()));
    }
    if is_svg(path) {
        let source = fs::read_to_string(path)?;
        return if source.contains("<svg") {
            Ok(source.into_bytes())
        } else {
            Err(ToolError::UnsupportedFile)
        };
    }
    match ImageKind::of_file(path)? {
        ImageKind::Tiff | ImageKind::Heic | ImageKind::Raw => encode_as(
            decode(path)?,
            ImageKind::Png,
            Quality::Percent(100),
            &AtomicBool::new(false),
        ),
        ImageKind::Avif => Ok(fs::read(path)?),
        _ => {
            check_file_size(path)?;
            Ok(fs::read(path)?)
        }
    }
}

pub fn is_svg(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
}

pub fn encode_pixels(
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    kind: ImageKind,
    quality: Quality,
) -> Result<Vec<u8>, ToolError> {
    let pixels = RgbaImage::from_raw(width, height, pixels).ok_or(ToolError::InvalidSize)?;
    let opaque = pixels.pixels().all(|pixel| pixel.0[3] == u8::MAX);
    let pixels = DynamicImage::from(pixels);
    let picture = Picture {
        pixels: if opaque {
            pixels.into_rgb8().into()
        } else {
            pixels
        },
        icc_profile: None,
    };
    encode_as(picture, kind, quality, &AtomicBool::new(false))
}
