use super::refuse;
use crate::decode::check_size;
use crate::tool::{ToolError, stop_if_cancelled};
use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::hayro_syntax::{DecryptionError, LoadPdfError, Pdf as Source};
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, TransformExt, interpret_page,
};
use hayro::kurbo::{Affine, BezPath, Point, Rect, Shape};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use image::{Rgb, RgbImage};
use std::sync::atomic::AtomicBool;

const MAX_SIDE: f32 = 30_000.0;
const EM: f64 = 1000.0;
const VISIBLE_CHANGE: u8 = 48;

pub struct Viewer {
    source: Source,
}

#[derive(Debug, Clone)]
pub struct Letter {
    pub text: String,
    pub area: Rect,
    start: Point,
    end: Point,
    size: f64,
}

impl Viewer {
    pub fn open(bytes: Vec<u8>, password: &str) -> Result<Self, ToolError> {
        let source = Source::new_with_password(bytes, password).map_err(|error| match error {
            LoadPdfError::Decryption(DecryptionError::PasswordProtected) => {
                refuse("This PDF needs its password")
            }
            LoadPdfError::Decryption(_) => refuse("This kind of PDF protection is not supported"),
            LoadPdfError::Invalid => refuse("This file is not a readable PDF"),
        })?;
        Ok(Self { source })
    }

    pub fn count(&self) -> usize {
        self.source.pages().len()
    }

    pub fn size(&self, index: usize) -> Result<(f32, f32), ToolError> {
        let page = self.source.pages().get(index);
        page.map(|page| page.render_dimensions())
            .ok_or_else(|| refuse("This page does not exist"))
    }

    pub fn render(&self, index: usize, scale: f32) -> Result<RgbImage, ToolError> {
        let (width, height) = self.size(index)?;
        let scale = scale.min(MAX_SIDE / width.max(height));
        check_size((width * scale) as u32, (height * scale) as u32)?;
        let pages = self.source.pages();
        let pixels = hayro::render(
            &pages[index],
            &RenderCache::new(),
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &PixmapSettings {
                x_scale: scale.max(1.0 / width),
                y_scale: scale.max(1.0 / height),
                bg_color: WHITE,
            },
        );
        let (width, height) = (u32::from(pixels.width()), u32::from(pixels.height()));
        let raw = pixels
            .data()
            .iter()
            .flat_map(|pixel| [pixel.r, pixel.g, pixel.b])
            .collect();
        RgbImage::from_raw(width, height, raw).ok_or(ToolError::Crashed)
    }

    pub fn letters(&self, index: usize) -> Result<Vec<Letter>, ToolError> {
        self.size(index)?;
        let page = &self.source.pages()[index];
        let (width, height) = page.render_dimensions();
        let mut context = Context::new(
            page.initial_transform(true).to_kurbo(),
            Rect::new(0.0, 0.0, f64::from(width), f64::from(height)),
            &InterpreterCache::default(),
            page.xref(),
            InterpreterSettings::default(),
        );
        let mut reader = Reader::default();
        interpret_page(page, &mut context, &mut reader);
        Ok(reader.letters)
    }

    pub fn text(&self, index: usize) -> Result<String, ToolError> {
        Ok(read_text(&self.letters(index)?).0.trim_end().into())
    }
}

#[derive(Default)]
struct Reader {
    letters: Vec<Letter>,
}

impl Device<'_> for Reader {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'_>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'_>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, '_>, props: DrawProps<'_>, _: &DrawMode) {
        for glyph in run.glyphs() {
            let text = match glyph.as_unicode() {
                Some(BfString::Char(letter)) => letter.to_string(),
                Some(BfString::String(text)) => text,
                None => "\u{FFFD}".into(),
            };
            let place: Affine = props.transform * glyph.transform();
            let (advance, drawn) = match &**glyph {
                Glyph::Outline(outline) => (
                    outline.advance_width().unwrap_or(500.0),
                    outline.outline().bounding_box(),
                ),
                Glyph::Type3(glyph) => (glyph.advance_width().unwrap_or(500.0), Rect::ZERO),
            };
            let line = Rect::new(0.0, -0.22 * EM, f64::from(advance), 0.78 * EM);
            let covered = if drawn.area() > 0.0 {
                line.union(drawn)
            } else {
                line
            };
            let start = place * Point::ZERO;
            let up = place * Point::new(0.0, EM);
            self.letters.push(Letter {
                text,
                area: place.transform_rect_bbox(covered),
                start,
                end: place * Point::new(f64::from(advance), 0.0),
                size: start.distance(up),
            });
        }
    }

    fn draw_image(&mut self, _: Image<'_, '_>, _: ImageDrawProps<'_>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

pub fn read_text(letters: &[Letter]) -> (String, Vec<Option<usize>>) {
    let mut text = String::new();
    let mut origins = Vec::new();
    let mut push = |part: &str, origin: Option<usize>| {
        for letter in part.chars() {
            text.push(letter);
            origins.push(origin);
        }
    };
    let mut previous: Option<&Letter> = None;
    for (index, letter) in letters.iter().enumerate() {
        if let Some(before) = previous {
            let size = before.size.max(letter.size).max(0.1);
            let along = before.end - before.start;
            let along = if along.hypot() > 0.0 {
                along.normalize()
            } else {
                (1.0, 0.0).into()
            };
            let step = letter.start - before.end;
            let ahead = step.dot(along);
            let aside = step.cross(along).abs();
            if aside > size * 1.8 {
                push("\n\n", None);
            } else if aside > size * 0.5 || ahead < -size * 1.5 {
                push("\n", None);
            } else if ahead > size * 0.18 && before.text != " " && letter.text != " " {
                push(" ", None);
            }
        }
        push(&letter.text, Some(index));
        previous = Some(letter);
    }
    (text, origins)
}

pub fn find(letters: &[Letter], words: &[String]) -> Vec<Rect> {
    let (text, origins) = read_text(letters);
    let mut plain: Vec<(char, Option<usize>)> = Vec::new();
    for (letter, origin) in text.chars().zip(origins) {
        if letter.is_whitespace() {
            if plain.last().is_some_and(|(last, _)| *last != ' ') {
                plain.push((' ', origin));
            }
        } else {
            plain.extend(letter.to_lowercase().map(|letter| (letter, origin)));
        }
    }
    let mut areas = Vec::new();
    for word in words {
        let word = normal(word);
        let solid: Vec<char> = word.chars().filter(|letter| *letter != ' ').collect();
        if solid.is_empty() {
            continue;
        }
        for start in 0..plain.len() {
            if plain[start].0 != solid[0] {
                continue;
            }
            let mut place = start;
            let mut matched = 0;
            while matched < solid.len() && place < plain.len() {
                if plain[place].0 == solid[matched] {
                    matched += 1;
                } else if plain[place].0 != ' ' {
                    break;
                }
                place += 1;
            }
            if matched == solid.len() {
                areas.extend(
                    plain[start..place]
                        .iter()
                        .filter_map(|(_, origin)| Some(letters[(*origin)?].area)),
                );
            }
        }
    }
    areas
}

pub fn normal(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub struct Difference {
    pub page: usize,
    pub before: String,
    pub after: String,
    pub changed: f64,
}

pub fn compare(
    before: &Viewer,
    after: &Viewer,
    cancel: &AtomicBool,
) -> Result<Vec<Difference>, ToolError> {
    let text = |viewer: &Viewer, page| {
        if page < viewer.count() {
            viewer.text(page)
        } else {
            Ok(String::new())
        }
    };
    (0..before.count().max(after.count()))
        .map(|page| {
            stop_if_cancelled(cancel)?;
            Ok(Difference {
                page: page + 1,
                before: text(before, page)?,
                after: text(after, page)?,
                changed: overlay(before, after, page, 1.0)?.1,
            })
        })
        .collect()
}

pub fn overlay(
    before: &Viewer,
    after: &Viewer,
    page: usize,
    scale: f32,
) -> Result<(RgbImage, f64), ToolError> {
    let picture = |viewer: &Viewer| {
        if page < viewer.count() {
            viewer.render(page, scale).map(Some)
        } else {
            Ok(None)
        }
    };
    let (before, after) = (picture(before)?, picture(after)?);
    let side = |pick: fn(&RgbImage) -> u32| {
        let of = |image: &Option<RgbImage>| image.as_ref().map_or(0, pick);
        of(&before).max(of(&after))
    };
    let (width, height) = (side(RgbImage::width), side(RgbImage::height));
    check_size(width, height)?;
    let pixel = |image: &Option<RgbImage>, x, y| {
        image
            .as_ref()
            .and_then(|image| image.get_pixel_checked(x, y))
            .copied()
    };
    let mut changed = 0u64;
    let picture = RgbImage::from_fn(width, height, |x, y| {
        let (old, new) = (pixel(&before, x, y), pixel(&after, x, y));
        let differs = match (old, new) {
            (Some(old), Some(new)) => {
                (0..3).any(|part| old[part].abs_diff(new[part]) > VISIBLE_CHANGE)
            }
            (None, None) => false,
            _ => true,
        };
        if differs {
            changed += 1;
            return Rgb([225, 30, 45]);
        }
        let shown = new.or(old).unwrap_or(Rgb([255; 3]));
        Rgb(shown.0.map(|part| 170 + part / 3))
    });
    let total = (u64::from(width) * u64::from(height)).max(1);
    Ok((picture, changed as f64 * 100.0 / total as f64))
}
