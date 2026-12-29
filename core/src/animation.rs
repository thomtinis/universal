use crate::output;
use crate::tool::{ToolError, stop_if_cancelled};
use color_quant::NeuQuant;
use fast_image_resize::{ResizeOptions, Resizer};
use gif::{DisposalMethod, Encoder, Frame, Repeat};
use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageReader, Rgba, RgbaImage};
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const MAX_FRAME_BYTES: u64 = 1 << 30;
const SHORTEST_DELAY: f64 = 20.0;
const SAMPLE_STEP: i32 = 10;

pub(crate) struct Picture {
    pub pixels: RgbaImage,
    pub milliseconds: f64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Edit {
    pub order: String,
    pub remove: String,
    pub reverse: bool,
    pub keep_every: Option<usize>,
    pub speed: Option<f64>,
    pub milliseconds: Option<f64>,
    pub width: Option<u32>,
    pub loops: Option<u16>,
    pub colors: Option<usize>,
    pub tolerance: u8,
    pub suffix: String,
}

fn refuse(reason: impl Into<String>) -> ToolError {
    ToolError::Settings(reason.into())
}

pub fn parse_frames(text: &str, count: usize) -> Result<Vec<usize>, ToolError> {
    parse_numbers(text, count, "Frames")
}

pub fn parse_numbers(text: &str, count: usize, name: &str) -> Result<Vec<usize>, ToolError> {
    let mut found = Vec::new();
    for part in text.split([',', ' ', ';']).filter(|part| !part.is_empty()) {
        let number = |text: &str| {
            text.parse::<usize>()
                .ok()
                .filter(|number| (1..=count).contains(number))
                .map(|number| number - 1)
                .ok_or_else(|| refuse(format!("{name} go from 1 to {count}, not \"{text}\"")))
        };
        let (start, end) = part.split_once('-').unwrap_or((part, part));
        let (start, end) = (number(start)?, number(end)?);
        if start <= end {
            found.extend(start..=end);
        } else {
            found.extend((end..=start).rev());
        }
        if found.len() > 100_000 {
            return Err(refuse(format!(
                "These are too many {}",
                name.to_lowercase()
            )));
        }
    }
    Ok(found)
}

fn plays(path: &Path) -> Result<u16, ToolError> {
    let failed = |error: gif::DecodingError| ToolError::Io(std::io::Error::other(error));
    let mut decoder = gif::Decoder::new(BufReader::new(File::open(path)?)).map_err(failed)?;
    decoder.next_frame_info().map_err(failed)?;
    Ok(match decoder.repeat() {
        Repeat::Infinite => 0,
        Repeat::Finite(more) => more.saturating_add(1),
    })
}

fn read(path: &Path, cancel: &AtomicBool) -> Result<(Vec<Picture>, u16), ToolError> {
    let decoder = GifDecoder::new(BufReader::new(File::open(path)?))?;
    let (width, height) = decoder.dimensions();
    let loops = plays(path)?;
    let size = u64::from(width) * u64::from(height) * 4;
    let mut pictures = Vec::new();
    for frame in decoder.into_frames() {
        stop_if_cancelled(cancel)?;
        let frame = frame?;
        let (numerator, denominator) = frame.delay().numer_denom_ms();
        pictures.push(Picture {
            milliseconds: f64::from(numerator) / f64::from(denominator),
            pixels: frame.into_buffer(),
        });
        if size * pictures.len() as u64 > MAX_FRAME_BYTES {
            return Err(refuse(
                "This animation is too large. The frames would need more than 1 GB of memory",
            ));
        }
    }
    if pictures.is_empty() {
        return Err(refuse("The animation has no frames"));
    }
    Ok((pictures, loops))
}

fn resized(pixels: RgbaImage, width: u32, height: u32) -> Result<RgbaImage, ToolError> {
    if pixels.dimensions() == (width, height) {
        return Ok(pixels);
    }
    let mut target = DynamicImage::new_rgba8(width, height);
    Resizer::new()
        .resize(
            &DynamicImage::ImageRgba8(pixels),
            &mut target,
            &ResizeOptions::new(),
        )
        .map_err(|error| ToolError::Resize(error.to_string()))?;
    Ok(target.into_rgba8())
}

fn fitting_height(width: u32, from: (u32, u32)) -> Result<u32, ToolError> {
    let height = (u64::from(from.1) * u64::from(width) / u64::from(from.0.max(1))).max(1);
    if width == 0 || width > 4096 || height > 4096 {
        return Err(refuse("Width and height must be from 1 to 4096 pixels"));
    }
    Ok(height as u32)
}

fn differs(a: Rgba<u8>, b: Rgba<u8>, tolerance: u8) -> bool {
    a.0.iter()
        .zip(b.0)
        .any(|(first, second)| first.abs_diff(second) > tolerance)
}

struct Indexed {
    palette: Vec<u8>,
    indices: Vec<u8>,
    transparent: Option<u8>,
}

fn index_pixels(pixels: &[Option<[u8; 3]>], colors: usize) -> Indexed {
    let room = colors.clamp(2, 256) - 1;
    let mut known: HashMap<[u8; 3], u8> = HashMap::new();
    let exact = pixels.iter().flatten().all(|color| {
        let next = known.len();
        known.contains_key(color) || next < room && known.insert(*color, next as u8).is_none()
    });
    let has_gaps = pixels.contains(&None);
    if exact {
        let mut palette = vec![0; known.len() * 3];
        for (color, &index) in &known {
            palette[usize::from(index) * 3..][..3].copy_from_slice(color);
        }
        let gap = known.len() as u8;
        if has_gaps || palette.is_empty() {
            palette.extend([0; 3]);
        }
        return Indexed {
            palette,
            indices: pixels
                .iter()
                .map(|pixel| pixel.map_or(gap, |color| known[&color]))
                .collect(),
            transparent: has_gaps.then_some(gap),
        };
    }
    let flat: Vec<u8> = pixels
        .iter()
        .flatten()
        .flat_map(|&[red, green, blue]| [red, green, blue, 255])
        .collect();
    let step = if flat.len() < 40_000 { 1 } else { SAMPLE_STEP };
    let quantizer = NeuQuant::new(step, room.max(64), &flat);
    let mut palette = quantizer.color_map_rgb();
    palette.truncate(room.max(64) * 3);
    let palette = merge_colors(palette, room);
    let count = palette.len() / 3;
    let mut nearest: HashMap<[u8; 3], u8> = HashMap::new();
    let indices = pixels
        .iter()
        .map(|pixel| match pixel {
            None => count as u8,
            Some(color) => *nearest
                .entry(*color)
                .or_insert_with(|| nearest_color(&palette, *color)),
        })
        .collect();
    let mut palette = palette;
    palette.extend([0; 3]);
    Indexed {
        palette,
        indices,
        transparent: has_gaps.then_some(count as u8),
    }
}

fn distance(a: &[u8], b: &[u8]) -> u32 {
    a.iter()
        .zip(b)
        .map(|(first, second)| u32::from(first.abs_diff(*second)).pow(2))
        .sum()
}

fn nearest_color(palette: &[u8], color: [u8; 3]) -> u8 {
    palette
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .min_by_key(|(_, candidate)| distance(&candidate[..], &color))
        .map_or(0, |(index, _)| index as u8)
}

fn merge_colors(palette: Vec<u8>, room: usize) -> Vec<u8> {
    let mut colors: Vec<[u8; 3]> = palette.as_chunks::<3>().0.to_vec();
    while colors.len() > room {
        let mut closest = (u32::MAX, 0, 1);
        for first in 0..colors.len() {
            for second in first + 1..colors.len() {
                let gap = distance(&colors[first], &colors[second]);
                if gap < closest.0 {
                    closest = (gap, first, second);
                }
            }
        }
        let gone = colors.swap_remove(closest.2);
        let kept = &mut colors[closest.1];
        for (value, other) in kept.iter_mut().zip(gone) {
            *value = u8::midpoint(*value, other);
        }
    }
    colors.concat()
}

fn write(
    target: impl Write,
    pictures: &[Picture],
    loops: u16,
    colors: usize,
    tolerance: u8,
    cancel: &AtomicBool,
) -> Result<(), ToolError> {
    let failed = |error: gif::EncodingError| ToolError::Io(std::io::Error::other(error));
    let (width, height) = pictures[0].pixels.dimensions();
    let mut encoder = Encoder::new(target, width as u16, height as u16, &[]).map_err(failed)?;
    match loops {
        0 => encoder.set_repeat(Repeat::Infinite).map_err(failed)?,
        1 => {}
        more => encoder
            .set_repeat(Repeat::Finite(more - 1))
            .map_err(failed)?,
    }
    let is_clear = |pixel: &Rgba<u8>| pixel.0[3] < 128;
    let see_through = pictures
        .iter()
        .any(|picture| picture.pixels.pixels().any(is_clear));
    let mut shown: Option<RgbaImage> = None;
    let mut late = 0.0;
    for picture in pictures {
        stop_if_cancelled(cancel)?;
        let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
        match &shown {
            Some(shown) if !see_through => {
                for (x, y, pixel) in picture.pixels.enumerate_pixels() {
                    if differs(*pixel, *shown.get_pixel(x, y), tolerance) {
                        (left, right) = (left.min(x), right.max(x + 1));
                        (top, bottom) = (top.min(y), bottom.max(y + 1));
                    }
                }
                if right == 0 {
                    (left, top, right, bottom) = (0, 0, 1, 1);
                }
            }
            _ => (left, top, right, bottom) = (0, 0, width, height),
        }
        let mut part = Vec::with_capacity(((right - left) * (bottom - top)) as usize);
        for y in top..bottom {
            for x in left..right {
                let pixel = *picture.pixels.get_pixel(x, y);
                let same = !see_through
                    && shown
                        .as_ref()
                        .is_some_and(|shown| !differs(pixel, *shown.get_pixel(x, y), tolerance));
                let [red, green, blue, _] = pixel.0;
                part.push((!same && !is_clear(&pixel)).then_some([red, green, blue]));
                if !same && let Some(shown) = &mut shown {
                    shown.put_pixel(x, y, pixel);
                }
            }
        }
        let indexed = index_pixels(&part, colors);
        let wanted = picture.milliseconds + late;
        let delay = (wanted / 10.0).round().clamp(0.0, 65_535.0);
        late = wanted - delay * 10.0;
        encoder
            .write_frame(&Frame {
                delay: delay as u16,
                dispose: if see_through {
                    DisposalMethod::Background
                } else {
                    DisposalMethod::Keep
                },
                transparent: indexed.transparent,
                left: left as u16,
                top: top as u16,
                width: (right - left) as u16,
                height: (bottom - top) as u16,
                palette: Some(indexed.palette),
                buffer: Cow::Owned(indexed.indices),
                ..Frame::default()
            })
            .map_err(failed)?;
        shown.get_or_insert_with(|| picture.pixels.clone());
    }
    Ok(encoder.into_inner().map_err(failed)?.flush()?)
}

fn save(
    beside: &Path,
    suffix: &str,
    pictures: &[Picture],
    loops: u16,
    colors: usize,
    tolerance: u8,
    cancel: &AtomicBool,
) -> Result<PathBuf, ToolError> {
    let mut stem = beside.file_stem().unwrap_or_default().to_owned();
    stem.push(suffix);
    let (file, path) = output::create_unused(beside.parent().unwrap_or(beside), &stem, "gif")?;
    let written = write(
        BufWriter::new(file),
        pictures,
        loops,
        colors,
        tolerance,
        cancel,
    );
    if let Err(error) = written {
        fs::remove_file(path)?;
        return Err(error);
    }
    Ok(path)
}

pub fn edit(path: &Path, edit: &Edit, cancel: &AtomicBool) -> Result<PathBuf, ToolError> {
    let (pictures, loops) = read(path, cancel)?;
    let count = pictures.len();
    let removed = parse_frames(&edit.remove, count)?;
    let mut order = if edit.order.trim().is_empty() {
        (0..count).collect()
    } else {
        parse_frames(&edit.order, count)?
    };
    order.retain(|index| !removed.contains(index));
    if edit.reverse {
        order.reverse();
    }
    if order.is_empty() {
        return Err(refuse("At least one frame must stay"));
    }
    let speed = edit.speed.unwrap_or(1.0);
    if !(0.05..=50.0).contains(&speed) {
        return Err(refuse("The speed must be from 0.05 to 50"));
    }
    let keep_every = edit.keep_every.unwrap_or(1).max(1);
    let from = pictures[0].pixels.dimensions();
    let size = match edit.width {
        Some(width) => (width, fitting_height(width, from)?),
        None => from,
    };
    let bytes = u64::from(size.0) * u64::from(size.1) * 4 * order.len() as u64;
    if bytes > MAX_FRAME_BYTES {
        return Err(refuse("The result would be too large"));
    }
    let mut made: Vec<Picture> = Vec::new();
    for (position, &index) in order.iter().enumerate() {
        stop_if_cancelled(cancel)?;
        let source = &pictures[index];
        let time = edit.milliseconds.unwrap_or(source.milliseconds) / speed;
        match made.last_mut() {
            Some(last) if position % keep_every != 0 => last.milliseconds += time,
            _ => made.push(Picture {
                pixels: resized(source.pixels.clone(), size.0, size.1)?,
                milliseconds: time,
            }),
        }
    }
    if made.len() > 1 {
        for picture in &mut made {
            picture.milliseconds = picture.milliseconds.max(SHORTEST_DELAY);
        }
    }
    save(
        path,
        &edit.suffix,
        &made,
        edit.loops.unwrap_or(loops),
        edit.colors.unwrap_or(256),
        edit.tolerance,
        cancel,
    )
}

pub(crate) fn save_frames(
    pictures: &[Picture],
    folder: &Path,
    name: &str,
) -> Result<PathBuf, ToolError> {
    let keep = AtomicBool::new(false);
    save(&folder.join(name), "", pictures, 0, 256, 0, &keep)
}

pub fn from_images(
    paths: &[PathBuf],
    milliseconds: f64,
    width: Option<u32>,
    loops: u16,
    cancel: &AtomicBool,
) -> Result<PathBuf, ToolError> {
    let first = paths
        .first()
        .ok_or_else(|| refuse("Choose at least one image"))?;
    if !(SHORTEST_DELAY..=600_000.0).contains(&milliseconds) {
        return Err(refuse(
            "The time for each image must be from 20 to 600000 ms",
        ));
    }
    let mut size = None;
    let mut pictures = Vec::new();
    for path in paths {
        stop_if_cancelled(cancel)?;
        let pixels = ImageReader::open(path)?
            .with_guessed_format()?
            .decode()?
            .into_rgba8();
        let from = pixels.dimensions();
        let (wide, high) = match size {
            Some(size) => size,
            None => {
                let width = width.unwrap_or(from.0);
                *size.insert((width, fitting_height(width, from)?))
            }
        };
        if u64::from(wide) * u64::from(high) * 4 * paths.len() as u64 > MAX_FRAME_BYTES {
            return Err(refuse("The images are too large. Choose a smaller width"));
        }
        let scale = (f64::from(wide) / f64::from(from.0)).min(f64::from(high) / f64::from(from.1));
        let fitted = (
            ((f64::from(from.0) * scale).round() as u32).clamp(1, wide),
            ((f64::from(from.1) * scale).round() as u32).clamp(1, high),
        );
        let picture = resized(pixels, fitted.0, fitted.1)?;
        let mut canvas = RgbaImage::new(wide, high);
        image::imageops::replace(
            &mut canvas,
            &picture,
            i64::from((wide - fitted.0) / 2),
            i64::from((high - fitted.1) / 2),
        );
        pictures.push(Picture {
            pixels: canvas,
            milliseconds,
        });
    }
    save(first, "-animation", &pictures, loops, 256, 0, cancel)
}

pub fn extract_frames(
    path: &Path,
    frames: &str,
    cancel: &AtomicBool,
) -> Result<(PathBuf, usize), ToolError> {
    let (pictures, _) = read(path, cancel)?;
    let chosen = if frames.trim().is_empty() {
        (0..pictures.len()).collect()
    } else {
        parse_frames(frames, pictures.len())?
    };
    let mut name = path.file_stem().unwrap_or(OsStr::new("gif")).to_owned();
    name.push("-frames");
    let folder = output::create_new_folder(path.parent().unwrap_or(path), &name)?;
    let work = || -> Result<(), ToolError> {
        for &index in &chosen {
            stop_if_cancelled(cancel)?;
            let target = folder.join(format!("frame-{:04}.png", index + 1));
            pictures[index].pixels.save(target)?;
        }
        Ok(())
    };
    if let Err(error) = work() {
        fs::remove_dir_all(&folder)?;
        return Err(error);
    }
    Ok((folder, chosen.len()))
}

pub fn describe(
    path: &Path,
    cancel: &AtomicBool,
) -> Result<(usize, u32, u32, f64, u16), ToolError> {
    let (pictures, loops) = read(path, cancel)?;
    let (width, height) = pictures[0].pixels.dimensions();
    let time = pictures.iter().map(|picture| picture.milliseconds).sum();
    Ok((pictures.len(), width, height, time, loops))
}
