use crate::image_kind::ImageKind;
use crate::tool::ToolError;
use crate::windows_codec::decode_with_windows;
use image::codecs::{
    bmp::BmpDecoder, gif::GifDecoder, ico::IcoDecoder, jpeg::JpegDecoder, png::PngDecoder,
    tiff::TiffDecoder, webp::WebPDecoder,
};
use image::{DynamicImage, ImageDecoder, Limits};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

const MAX_PIXELS: u64 = 100_000_000;
const MAX_DECODER_BYTES: u64 = 1 << 30;

#[derive(Clone)]
pub struct Picture {
    pub pixels: DynamicImage,
    pub icc_profile: Option<Vec<u8>>,
}

pub fn decode(path: &Path) -> Result<Picture, ToolError> {
    let kind = ImageKind::of_file(path)?;
    let Some(mut decoder) = open_decoder(path, kind)? else {
        return decode_with_windows(path);
    };
    let (width, height) = decoder.dimensions();
    check_size(width, height)?;
    decoder.set_limits(limits())?;
    let orientation = decoder.orientation()?;
    let icc_profile = decoder.icc_profile()?;
    let mut pixels = DynamicImage::from_decoder(decoder)?;
    pixels.apply_orientation(orientation);
    Ok(Picture {
        pixels,
        icc_profile,
    })
}

pub fn check_size(width: u32, height: u32) -> Result<(), ToolError> {
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(ToolError::TooLarge { width, height });
    }
    Ok(())
}

pub fn check_file_size(path: &Path) -> Result<(), ToolError> {
    if let Some(decoder) = open_decoder(path, ImageKind::of_file(path)?)? {
        let (width, height) = decoder.dimensions();
        check_size(width, height)?;
    }
    Ok(())
}

fn open_decoder(path: &Path, kind: ImageKind) -> Result<Option<Box<dyn ImageDecoder>>, ToolError> {
    let file = BufReader::new(File::open(path)?);
    Ok(Some(match kind {
        ImageKind::Png => {
            let decoder = PngDecoder::with_limits(file, limits())?;
            if decoder.is_apng()? {
                return Err(ToolError::Animated);
            }
            Box::new(decoder)
        }
        ImageKind::Jpeg => Box::new(JpegDecoder::new(file)?),
        ImageKind::Webp => {
            let decoder = WebPDecoder::new(file)?;
            if decoder.has_animation() {
                return Err(ToolError::Animated);
            }
            Box::new(decoder)
        }
        ImageKind::Bmp => Box::new(BmpDecoder::new(file)?),
        ImageKind::Tiff => Box::new(TiffDecoder::new(file)?),
        ImageKind::Gif => Box::new(GifDecoder::new(file)?),
        ImageKind::Ico => Box::new(IcoDecoder::new(file)?),
        ImageKind::Avif => return Err(ToolError::NeedsPage),
        ImageKind::Heic | ImageKind::Raw => return Ok(None),
    }))
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODER_BYTES);
    limits
}
