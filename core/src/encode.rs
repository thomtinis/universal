use crate::decode::Picture;
use crate::image_kind::ImageKind;
use crate::tool::{ToolError, stop_if_cancelled};
use image::codecs::{
    avif::AvifEncoder,
    bmp::BmpEncoder,
    ico::{IcoEncoder, IcoFrame},
    jpeg::JpegEncoder,
    png::{CompressionType, FilterType, PngEncoder},
    tiff::TiffEncoder,
};
use image::imageops::{self, FilterType as Resampling};
use image::{DynamicImage, ExtendedColorType, ImageEncoder, ImageResult, RgbImage, RgbaImage};
use moxcms::{ColorProfile, Layout, TransformOptions};
use serde::Deserialize;
use std::io::Cursor;
use std::sync::atomic::AtomicBool;

const WEBP_MAX_SIDE: u32 = 16_383;
const VP8X_ICC_FLAG: u8 = 0x20;
const AVIF_SPEED: u8 = 8;
const ICON_SIDES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Quality {
    Percent(u8),
    MaxBytes(usize),
    Lossless,
}

impl Quality {
    pub fn check(self, kind: ImageKind) -> Result<(), ToolError> {
        if !kind.can_be_written() {
            return Err(ToolError::Settings("This format can only be read".into()));
        }
        match self {
            Self::Percent(percent) if !(1..=100).contains(&percent) => {
                Err(ToolError::InvalidQuality)
            }
            Self::MaxBytes(_) if !kind.is_lossy() => Err(ToolError::Settings(
                "A target size needs JPG, WEBP or AVIF".into(),
            )),
            Self::Lossless if matches!(kind, ImageKind::Jpeg | ImageKind::Avif) => Err(
                ToolError::Settings("This format cannot be saved without loss".into()),
            ),
            _ => Ok(()),
        }
    }
}

pub fn encode_as(
    picture: Picture,
    kind: ImageKind,
    quality: Quality,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, ToolError> {
    quality.check(kind)?;
    match quality {
        Quality::Percent(percent) => encode(picture, kind, percent),
        Quality::MaxBytes(limit) => encode_below(&picture, kind, limit, cancel),
        Quality::Lossless if kind == ImageKind::Webp => {
            encode_webp(picture.pixels, picture.icc_profile, None)
        }
        Quality::Lossless if kind == ImageKind::Png => {
            let bytes = encode(picture, kind, 100)?;
            stop_if_cancelled(cancel)?;
            oxipng::optimize_from_memory(&bytes, &oxipng::Options::from_preset(4))
                .map_err(|error| ToolError::Settings(error.to_string()))
        }
        Quality::Lossless => encode(picture, kind, 100),
    }
}

fn encode_below(
    picture: &Picture,
    kind: ImageKind,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, ToolError> {
    let mut best = encode(picture.clone(), kind, 1)?;
    if best.len() > limit {
        return Err(ToolError::TargetTooSmall(best.len().div_ceil(1000)));
    }
    let (mut low, mut high) = (1u8, 100);
    while low < high {
        stop_if_cancelled(cancel)?;
        let middle = (low + high).div_ceil(2);
        let bytes = encode(picture.clone(), kind, middle)?;
        if bytes.len() <= limit {
            best = bytes;
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    Ok(best)
}

fn encode(picture: Picture, kind: ImageKind, quality: u8) -> Result<Vec<u8>, ToolError> {
    let Picture {
        pixels,
        icc_profile,
    } = picture;
    let mut bytes = Vec::new();
    match kind {
        ImageKind::Png => {
            let encoder = PngEncoder::new_with_quality(
                &mut bytes,
                CompressionType::Default,
                FilterType::Adaptive,
            );
            write_with_profile(&pixels, encoder, icc_profile)?;
        }
        ImageKind::Jpeg => {
            let encoder = JpegEncoder::new_with_quality(&mut bytes, quality);
            write_with_profile(&opaque_8_bit(pixels), encoder, icc_profile)?;
        }
        ImageKind::Webp => return encode_webp(pixels, icc_profile, Some(quality)),
        ImageKind::Bmp => {
            let pixels = opaque_8_bit(to_srgb(pixels, icc_profile)?);
            pixels.write_with_encoder(BmpEncoder::new(&mut bytes))?;
        }
        ImageKind::Tiff => {
            let pixels = match to_srgb(pixels, icc_profile)? {
                DynamicImage::ImageLumaA8(pixels) => DynamicImage::from(pixels).into_rgba8().into(),
                DynamicImage::ImageLumaA16(pixels) => {
                    DynamicImage::from(pixels).into_rgba16().into()
                }
                pixels => pixels,
            };
            pixels.write_with_encoder(TiffEncoder::new(Cursor::new(&mut bytes)))?;
        }
        ImageKind::Avif => {
            let pixels = to_srgb(pixels, icc_profile)?;
            let encoder = AvifEncoder::new_with_speed_quality(&mut bytes, AVIF_SPEED, quality);
            if pixels.color().has_alpha() {
                pixels.into_rgba8().write_with_encoder(encoder)?;
            } else {
                pixels.into_rgb8().write_with_encoder(encoder)?;
            }
        }
        ImageKind::Ico => write_icon(&to_srgb(pixels, icc_profile)?.into_rgba8(), &mut bytes)?,
        ImageKind::Gif | ImageKind::Heic | ImageKind::Raw => {
            return Err(ToolError::UnsupportedFile);
        }
    }
    Ok(bytes)
}

pub fn to_srgb(pixels: DynamicImage, profile: Option<Vec<u8>>) -> Result<DynamicImage, ToolError> {
    let Some(profile) = matching_profile(profile, true) else {
        return Ok(pixels);
    };
    let failed = |error: moxcms::CmsError| ToolError::Settings(error.to_string());
    let has_alpha = pixels.color().has_alpha();
    let mut source = pixels.into_rgba8();
    let transform = ColorProfile::new_from_slice(&profile)
        .map_err(failed)?
        .create_transform_8bit(
            Layout::Rgba,
            &ColorProfile::new_srgb(),
            Layout::Rgba,
            TransformOptions::default(),
        )
        .map_err(failed)?;
    let input = source.clone();
    transform.transform(&input, &mut source).map_err(failed)?;
    let converted = DynamicImage::from(source);
    Ok(if has_alpha {
        converted
    } else {
        converted.into_rgb8().into()
    })
}

fn write_icon(pixels: &RgbaImage, bytes: &mut Vec<u8>) -> ImageResult<()> {
    let longest = pixels.width().max(pixels.height());
    let frames = ICON_SIDES
        .into_iter()
        .filter(|&side| side <= longest.max(ICON_SIDES[0]))
        .map(|side| {
            let scaled = |length: u32| (length * side / longest).max(1);
            let (width, height) = (scaled(pixels.width()), scaled(pixels.height()));
            let small = imageops::resize(pixels, width, height, Resampling::Lanczos3);
            let mut square = RgbaImage::new(side, side);
            let offset = |length: u32| i64::from((side - length) / 2);
            imageops::replace(&mut square, &small, offset(width), offset(height));
            IcoFrame::as_png(&square, side, side, ExtendedColorType::Rgba8)
        })
        .collect::<ImageResult<Vec<_>>>()?;
    IcoEncoder::new(bytes).encode_images(&frames)
}

fn write_with_profile(
    pixels: &DynamicImage,
    mut encoder: impl ImageEncoder,
    icc_profile: Option<Vec<u8>>,
) -> ImageResult<()> {
    if let Some(profile) = matching_profile(icc_profile, pixels.color().has_color()) {
        encoder
            .set_icc_profile(profile)
            .map_err(image::ImageError::Unsupported)?;
    }
    pixels.write_with_encoder(encoder)
}

fn matching_profile(profile: Option<Vec<u8>>, has_color: bool) -> Option<Vec<u8>> {
    let expected = if has_color { b"RGB " } else { b"GRAY" };
    profile.filter(|bytes| bytes.get(16..20) == Some(expected))
}

fn opaque_8_bit(pixels: DynamicImage) -> DynamicImage {
    if pixels.color().has_alpha() {
        on_white(pixels).into()
    } else if pixels.color().has_color() {
        pixels.into_rgb8().into()
    } else {
        pixels.into_luma8().into()
    }
}

pub fn on_white(pixels: DynamicImage) -> RgbImage {
    let source = pixels.into_rgba8();
    RgbImage::from_fn(source.width(), source.height(), |x, y| {
        let [red, green, blue, alpha] = source.get_pixel(x, y).0;
        let blend = |channel: u8| {
            let alpha = u32::from(alpha);
            ((u32::from(channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8
        };
        image::Rgb([red, green, blue].map(blend))
    })
}

fn encode_webp(
    pixels: DynamicImage,
    icc_profile: Option<Vec<u8>>,
    quality: Option<u8>,
) -> Result<Vec<u8>, ToolError> {
    let (width, height) = (pixels.width(), pixels.height());
    if width > WEBP_MAX_SIDE || height > WEBP_MAX_SIDE {
        return Err(ToolError::TooLarge { width, height });
    }
    let (lossless, quality) = (quality.is_none(), f32::from(quality.unwrap_or(75)));
    let has_alpha = pixels.color().has_alpha();
    let encoded = if has_alpha {
        let rgba = pixels.into_rgba8();
        webp::Encoder::from_rgba(&rgba, width, height).encode_simple(lossless, quality)
    } else {
        let rgb = pixels.into_rgb8();
        webp::Encoder::from_rgb(&rgb, width, height).encode_simple(lossless, quality)
    }
    .map_err(|error| ToolError::Webp(format!("{error:?}")))?;
    Ok(match matching_profile(icc_profile, true) {
        Some(profile) => add_webp_profile(&encoded, &profile, width, height),
        None => encoded.to_vec(),
    })
}

fn add_webp_profile(webp: &[u8], profile: &[u8], width: u32, height: u32) -> Vec<u8> {
    let chunks = &webp[12..];
    let (header, image_data) = if chunks.starts_with(b"VP8X") {
        chunks.split_at(18)
    } else {
        (&[][..], chunks)
    };
    let mut canvas = [0; 10];
    canvas[0] = header.get(8).unwrap_or(&0) | VP8X_ICC_FLAG;
    canvas[4..7].copy_from_slice(&(width - 1).to_le_bytes()[..3]);
    canvas[7..10].copy_from_slice(&(height - 1).to_le_bytes()[..3]);

    let mut body = b"WEBP".to_vec();
    push_chunk(&mut body, b"VP8X", &canvas);
    push_chunk(&mut body, b"ICCP", profile);
    body.extend_from_slice(image_data);

    let mut file = Vec::with_capacity(body.len() + 8);
    push_chunk(&mut file, b"RIFF", &body);
    file
}

fn push_chunk(target: &mut Vec<u8>, name: &[u8; 4], content: &[u8]) {
    target.extend_from_slice(name);
    target.extend_from_slice(&(content.len() as u32).to_le_bytes());
    target.extend_from_slice(content);
    if content.len() % 2 == 1 {
        target.push(0);
    }
}
