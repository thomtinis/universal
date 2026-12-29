use super::{Pdf, failed, read_file, refuse, save_beside};
use crate::decode::check_size;
use crate::tool::{ToolError, stop_if_cancelled};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, GrayImage, ImageFormat, RgbImage};
use lopdf::{Object, ObjectId, SaveOptions, Stream};
use serde::Deserialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const MAX_IMAGE_BYTES: usize = 400_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Strength {
    Lossless,
    Light,
    Medium,
    Strong,
}

impl Strength {
    fn limits(self) -> Option<(u32, u8)> {
        match self {
            Self::Lossless => None,
            Self::Light => Some((2600, 82)),
            Self::Medium => Some((1700, 70)),
            Self::Strong => Some((1100, 50)),
        }
    }
}

impl Pdf {
    fn channels(&self, stream: &Stream) -> Option<u8> {
        let space = self.resolve(stream.dict.get(b"ColorSpace").ok()?);
        if let Ok(name) = space.as_name() {
            return match name {
                b"DeviceRGB" | b"RGB" => Some(3),
                b"DeviceGray" | b"G" => Some(1),
                _ => None,
            };
        }
        let parts = space.as_array().ok()?;
        match parts.first()?.as_name().ok()? {
            b"CalRGB" => Some(3),
            b"CalGray" => Some(1),
            b"ICCBased" => {
                let Object::Stream(profile) = self.resolve(parts.get(1)?) else {
                    return None;
                };
                let count = profile.dict.get(b"N").ok()?.as_i64().ok()?;
                u8::try_from(count)
                    .ok()
                    .filter(|count| [1, 3].contains(count))
            }
            _ => None,
        }
    }

    fn smaller(&self, stream: &Stream, side: u32, quality: u8) -> Option<Stream> {
        let entries = &stream.dict;
        let is_picture = entries
            .get(b"Subtype")
            .and_then(Object::as_name)
            .is_ok_and(|name| name == b"Image");
        let special = [&b"Decode"[..], b"ImageMask", b"Mask", b"SMaskInData"];
        if !is_picture || special.iter().any(|key| entries.has(key)) {
            return None;
        }
        let number = |key: &[u8]| {
            let value = self.resolve(entries.get(key).ok()?);
            u32::try_from(value.as_i64().ok()?).ok()
        };
        let (width, height) = (number(b"Width")?, number(b"Height")?);
        check_size(width, height).ok()?;
        let channels = self.channels(stream)?;
        let pixels = match stream.filters().ok()?[..] {
            [b"DCTDecode"] => {
                let read = image::ImageReader::with_format(
                    std::io::Cursor::new(&stream.content),
                    ImageFormat::Jpeg,
                );
                let found = read.into_dimensions().ok()?;
                if found != (width, height) {
                    return None;
                }
                image::load_from_memory_with_format(&stream.content, ImageFormat::Jpeg).ok()?
            }
            [b"FlateDecode"] | [b"LZWDecode"] | [] if number(b"BitsPerComponent")? == 8 => {
                let raw = if stream.is_compressed() {
                    stream
                        .decompressed_content_with_limit(MAX_IMAGE_BYTES)
                        .ok()?
                } else {
                    stream.content.clone()
                };
                if channels == 1 {
                    DynamicImage::ImageLuma8(GrayImage::from_raw(width, height, raw)?)
                } else {
                    DynamicImage::ImageRgb8(RgbImage::from_raw(width, height, raw)?)
                }
            }
            _ => return None,
        };
        if pixels.color().channel_count() != channels {
            return None;
        }
        let pixels = if width.max(height) > side {
            pixels.resize(side, side, FilterType::Lanczos3)
        } else {
            pixels
        };
        let mut bytes = Vec::new();
        let encoder = JpegEncoder::new_with_quality(&mut bytes, quality);
        pixels.write_with_encoder(encoder).ok()?;
        if bytes.len() * 10 > stream.content.len() * 9 {
            return None;
        }
        let mut entries = entries.clone();
        entries.set("Filter", "DCTDecode");
        entries.remove(b"DecodeParms");
        entries.set("BitsPerComponent", 8);
        entries.set("Width", i64::from(pixels.width()));
        entries.set("Height", i64::from(pixels.height()));
        Some(Stream::new(entries, bytes).with_compression(false))
    }

    fn masks(&self) -> HashSet<ObjectId> {
        self.document
            .objects
            .values()
            .filter_map(|object| object.as_stream().ok()?.dict.get(b"SMask").ok())
            .filter_map(|mask| mask.as_reference().ok())
            .collect()
    }
}

pub fn compress(
    path: &Path,
    password: &str,
    strength: Strength,
    cancel: &AtomicBool,
) -> Result<PathBuf, ToolError> {
    let bytes = read_file(path)?;
    let mut pdf = Pdf::read(&bytes, password)?;
    pdf.require(super::Need::Change)?;
    pdf.document.prune_objects();
    if let Some((side, quality)) = strength.limits() {
        let masks = pdf.masks();
        let ids: Vec<ObjectId> = pdf
            .document
            .objects
            .iter()
            .filter(|(id, object)| object.as_stream().is_ok() && !masks.contains(id))
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            stop_if_cancelled(cancel)?;
            let smaller = pdf
                .document
                .get_object(id)
                .and_then(Object::as_stream)
                .ok()
                .and_then(|stream| pdf.smaller(stream, side, quality));
            if let Some(smaller) = smaller {
                pdf.document.set_object(id, smaller);
            }
        }
    }
    let small = if pdf.protection.is_some() {
        pdf.bytes()?
    } else {
        pdf.document.compress();
        let mut small = Vec::new();
        let options = SaveOptions::builder()
            .use_object_streams(true)
            .use_xref_streams(true)
            .compression_level(9)
            .build();
        pdf.document
            .save_with_options(&mut small, options)
            .map_err(failed)?;
        small
    };
    if small.len() * 100 > bytes.len() * 99 {
        return Err(refuse(
            "This PDF is already as small as this setting can make it",
        ));
    }
    if super::Viewer::open(small.clone(), password)?.count() == 0 {
        return Err(refuse("The smaller copy could not be opened again"));
    }
    save_beside(path, "-small", &small)
}
