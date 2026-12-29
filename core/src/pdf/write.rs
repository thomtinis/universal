use super::{failed, refuse};
use crate::decode::{Picture, decode};
use crate::encode::{Quality, encode_as};
use crate::image_kind::ImageKind;
use crate::tool::{ToolError, stop_if_cancelled};
use fontdb::{Database, Family, ID, Query, Style, Weight};
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point, Rect, Size, Transform};
use krilla::image::Image;
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::Fill;
use krilla::surface::Surface;
use krilla::text::{Font, TextDirection};
use krilla::{Document, metadata::Metadata};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const POINTS_PER_MILLIMETRE: f32 = 72.0 / 25.4;
const LINE_HEIGHT: f32 = 1.4;
const MAX_PAGES: usize = 20_000;
const MAX_TABLE_COLUMNS: usize = 40;
const JPEG_QUALITY: u8 = 92;
const FALLBACK_FAMILIES: [&str; 12] = [
    "Segoe UI",
    "Segoe UI Symbol",
    "Segoe UI Emoji",
    "Microsoft YaHei",
    "Yu Gothic",
    "Malgun Gothic",
    "Nirmala UI",
    "Leelawadee UI",
    "Ebrima",
    "Cambria Math",
    "Segoe UI Historic",
    "MS Gothic",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Run {
    pub text: String,
    #[serde(flatten)]
    pub look: Look,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Block {
    Heading {
        level: u8,
        runs: Vec<Run>,
    },
    Text {
        runs: Vec<Run>,
        #[serde(default)]
        indent: u8,
        #[serde(default)]
        marker: String,
        #[serde(default)]
        quote: bool,
    },
    Code {
        text: String,
    },
    Table {
        rows: Vec<Vec<Vec<Run>>>,
    },
    Rule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Paper {
    A4,
    A5,
    A3,
    Letter,
    Legal,
    Fit,
}

impl Paper {
    fn size(self) -> Option<(f32, f32)> {
        match self {
            Self::A3 => Some((841.89, 1190.55)),
            Self::A4 => Some((595.28, 841.89)),
            Self::A5 => Some((419.53, 595.28)),
            Self::Letter => Some((612.0, 792.0)),
            Self::Legal => Some((612.0, 1008.0)),
            Self::Fit => None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    pub paper: Paper,
    #[serde(default)]
    pub landscape: bool,
    pub margin: f32,
    #[serde(default = "default_size")]
    pub size: f32,
    #[serde(default)]
    pub family: String,
    #[serde(default)]
    pub title: String,
}

fn default_size() -> f32 {
    11.0
}

impl Layout {
    fn page(&self) -> Result<(f32, f32, f32), ToolError> {
        let (width, height) = self.paper.size().unwrap_or((595.28, 841.89));
        let (width, height) = if self.landscape {
            (height, width)
        } else {
            (width, height)
        };
        let margin = self.margin * POINTS_PER_MILLIMETRE;
        if !(0.0..=width.min(height) / 3.0).contains(&margin) {
            return Err(refuse("The margin does not fit on this paper"));
        }
        if !(4.0..=72.0).contains(&self.size) {
            return Err(refuse("The text size must be between 4 and 72"));
        }
        Ok((width, height, margin))
    }
}

struct Face {
    font: Font,
    data: Vec<u8>,
    index: u32,
    widths: HashMap<char, Option<f32>>,
}

impl Face {
    fn width(&mut self, letter: char) -> Option<f32> {
        if let Some(width) = self.widths.get(&letter) {
            return *width;
        }
        let width = ttf_parser::Face::parse(&self.data, self.index)
            .ok()
            .and_then(|face| {
                let glyph = face.glyph_index(letter)?;
                let advance = face.glyph_hor_advance(glyph)?;
                Some(f32::from(advance) / f32::from(face.units_per_em()))
            });
        self.widths.insert(letter, width);
        width
    }
}

pub struct Fonts {
    installed: Database,
    family: String,
    faces: Vec<Face>,
    known: HashMap<ID, Option<usize>>,
    chosen: HashMap<(char, Look), usize>,
    pub missing: usize,
}

struct Piece {
    text: String,
    face: usize,
    width: f32,
}

impl Fonts {
    pub fn new(family: &str) -> Self {
        let mut installed = Database::new();
        installed.load_system_fonts();
        Self {
            installed,
            family: if family.is_empty() {
                "Segoe UI"
            } else {
                family
            }
            .into(),
            faces: Vec::new(),
            known: HashMap::new(),
            chosen: HashMap::new(),
            missing: 0,
        }
    }

    fn load(&mut self, id: ID) -> Option<usize> {
        if let Some(found) = self.known.get(&id) {
            return *found;
        }
        let loaded = self
            .installed
            .with_face_data(id, |data, index| (data.to_vec(), index))
            .and_then(|(data, index)| {
                let font = Font::new(data.clone().into(), index)?;
                self.faces.push(Face {
                    font,
                    data,
                    index,
                    widths: HashMap::new(),
                });
                Some(self.faces.len() - 1)
            });
        self.known.insert(id, loaded);
        loaded
    }

    fn find(&mut self, family: &str, look: Look) -> Option<usize> {
        let id = self.installed.query(&Query {
            families: &[Family::Name(family)],
            weight: if look.bold {
                Weight::BOLD
            } else {
                Weight::NORMAL
            },
            style: if look.italic {
                Style::Italic
            } else {
                Style::Normal
            },
            ..Query::default()
        })?;
        self.load(id)
    }

    fn face_for(&mut self, letter: char, look: Look) -> Result<usize, ToolError> {
        if let Some(face) = self.chosen.get(&(letter, look)) {
            return Ok(*face);
        }
        let own = if look.mono {
            "Consolas".into()
        } else {
            self.family.clone()
        };
        let families: Vec<String> = [own]
            .into_iter()
            .chain(FALLBACK_FAMILIES.map(String::from))
            .collect();
        let mut first = None;
        for family in families {
            let Some(face) = self.find(&family, look) else {
                continue;
            };
            first = first.or(Some(face));
            if letter.is_control() || self.faces[face].width(letter).is_some() {
                self.chosen.insert((letter, look), face);
                return Ok(face);
            }
        }
        self.missing += 1;
        first.ok_or_else(|| refuse("No usable font is installed"))
    }

    fn pieces(&mut self, text: &str, look: Look, size: f32) -> Result<Vec<Piece>, ToolError> {
        let mut pieces: Vec<Piece> = Vec::new();
        for letter in text.chars() {
            let face = self.face_for(letter, look)?;
            let width = self.faces[face].width(letter).unwrap_or(0.5) * size;
            match pieces.last_mut() {
                Some(piece) if piece.face == face => {
                    piece.text.push(letter);
                    piece.width += width;
                }
                _ => pieces.push(Piece {
                    text: letter.into(),
                    face,
                    width,
                }),
            }
        }
        Ok(pieces)
    }

    pub fn width(&mut self, text: &str, look: Look, size: f32) -> Result<f32, ToolError> {
        Ok(self
            .pieces(text, look, size)?
            .iter()
            .map(|piece| piece.width)
            .sum())
    }

    pub fn draw(
        &mut self,
        surface: &mut Surface,
        text: &str,
        look: Look,
        size: f32,
        (mut x, y): (f32, f32),
    ) -> Result<(), ToolError> {
        for piece in self.pieces(text, look, size)? {
            surface.draw_text(
                Point::from_xy(x, y),
                self.faces[piece.face].font.clone(),
                size,
                &piece.text,
                false,
                TextDirection::Auto,
            );
            x += piece.width;
        }
        Ok(())
    }
}

pub fn fill(surface: &mut Surface, [red, green, blue]: [u8; 3], opacity: f32) {
    surface.set_fill(Some(Fill {
        paint: rgb::Color::new(red, green, blue).into(),
        opacity: NormalizedF32::new(opacity).unwrap_or(NormalizedF32::ONE),
        rule: Default::default(),
    }));
}

fn rectangle(surface: &mut Surface, x: f32, y: f32, width: f32, height: f32) {
    let mut path = PathBuilder::new();
    if let Some(rect) = Rect::from_xywh(x, y, width, height) {
        path.push_rect(rect);
    }
    if let Some(path) = path.finish() {
        surface.draw_path(&path);
    }
}

struct Word {
    text: String,
    look: Look,
    width: f32,
}

type Line = Vec<Word>;

fn breaks_anywhere(letter: char) -> bool {
    matches!(u32::from(letter), 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

fn split_words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut previous = '\n';
    for letter in text.chars() {
        let starts = words.is_empty()
            || (letter == ' ') != (previous == ' ')
            || breaks_anywhere(letter)
            || breaks_anywhere(previous);
        if starts {
            words.push(letter.into());
        } else if let Some(word) = words.last_mut() {
            word.push(letter);
        }
        previous = letter;
    }
    words
}

fn clean(text: &str) -> String {
    text.replace('\t', "    ")
        .chars()
        .filter(|letter| *letter == '\n' || !letter.is_control())
        .collect()
}

fn wrap(
    fonts: &mut Fonts,
    runs: &[Run],
    size: f32,
    space: f32,
    keep_spaces: bool,
) -> Result<Vec<Line>, ToolError> {
    let mut lines: Vec<Line> = vec![Vec::new()];
    let mut used = 0.0;
    for run in runs {
        for (index, part) in clean(&run.text).split('\n').enumerate() {
            if index > 0 {
                lines.push(Vec::new());
                used = 0.0;
            }
            for word in split_words(part) {
                let blank = word.starts_with(' ');
                let width = fonts.width(&word, run.look, size)?;
                if used + width > space && used > 0.0 {
                    if blank && !keep_spaces {
                        continue;
                    }
                    lines.push(Vec::new());
                    used = 0.0;
                }
                if blank && used == 0.0 && !keep_spaces {
                    continue;
                }
                let mut rest = word;
                let mut rest_width = width;
                while rest_width > space && rest.chars().count() > 1 {
                    let mut head = String::new();
                    let mut head_width = 0.0;
                    for letter in rest.chars() {
                        let more = fonts.width(letter.encode_utf8(&mut [0; 4]), run.look, size)?;
                        if head_width + more > space && !head.is_empty() {
                            break;
                        }
                        head.push(letter);
                        head_width += more;
                    }
                    rest = rest[head.len()..].into();
                    rest_width = fonts.width(&rest, run.look, size)?;
                    if let Some(line) = lines.last_mut() {
                        line.push(Word {
                            text: head,
                            look: run.look,
                            width: head_width,
                        });
                    }
                    if rest.is_empty() {
                        break;
                    }
                    lines.push(Vec::new());
                    used = 0.0;
                }
                used += rest_width;
                if let Some(line) = lines.last_mut() {
                    line.push(Word {
                        text: rest,
                        look: run.look,
                        width: rest_width,
                    });
                }
            }
        }
    }
    Ok(lines)
}

enum Mark {
    Words { line: Line, size: f32 },
    Bar { width: f32, height: f32, shade: u8 },
}

struct Placed {
    x: f32,
    y: f32,
    mark: Mark,
}

struct Setter<'a> {
    fonts: &'a mut Fonts,
    pages: Vec<Vec<Placed>>,
    y: f32,
    left: f32,
    width: f32,
    top: f32,
    bottom: f32,
    size: f32,
}

impl Setter<'_> {
    fn room(&mut self, height: f32) -> Result<(), ToolError> {
        if self.y + height > self.bottom && self.y > self.top {
            if self.pages.len() >= MAX_PAGES {
                return Err(refuse("This text needs too many pages"));
            }
            self.pages.push(Vec::new());
            self.y = self.top;
        }
        Ok(())
    }

    fn place(&mut self, x: f32, y: f32, mark: Mark) {
        if let Some(page) = self.pages.last_mut() {
            page.push(Placed { x, y, mark });
        }
    }

    fn gap(&mut self, height: f32) {
        if self.y > self.top {
            self.y += height;
        }
    }

    fn lines(&mut self, lines: Vec<Line>, x: f32, size: f32, shade: bool) -> Result<(), ToolError> {
        let height = size * LINE_HEIGHT;
        for line in lines {
            self.room(height)?;
            if shade {
                let bar = Mark::Bar {
                    width: self.width + 8.0,
                    height,
                    shade: 243,
                };
                self.place(self.left - 4.0, self.y, bar);
            }
            self.place(x, self.y + size, Mark::Words { line, size });
            self.y += height;
        }
        Ok(())
    }

    fn block(&mut self, block: &Block) -> Result<(), ToolError> {
        let size = self.size;
        match block {
            Block::Heading { level, runs } => {
                let scale = [2.0, 1.6, 1.3, 1.15, 1.05, 1.0][usize::from(level.clamp(&1, &6) - 1)];
                let size = size * scale;
                let bold: Vec<Run> = runs
                    .iter()
                    .map(|run| Run {
                        look: Look {
                            bold: true,
                            ..run.look
                        },
                        ..run.clone()
                    })
                    .collect();
                self.gap(size * 0.6);
                let lines = wrap(self.fonts, &bold, size, self.width, false)?;
                self.room(size * LINE_HEIGHT * lines.len() as f32 + self.size * 2.0)?;
                self.lines(lines, self.left, size, false)?;
                self.gap(self.size * 0.3);
            }
            Block::Text {
                runs,
                indent,
                marker,
                quote,
            } => {
                let step = size * 1.8;
                let mut inset = f32::from(*indent).min(8.0) * step;
                if !marker.is_empty() {
                    let marker_width = self.fonts.width(marker, Look::default(), size)?;
                    self.room(size * LINE_HEIGHT)?;
                    let word = Word {
                        text: marker.clone(),
                        look: Look::default(),
                        width: marker_width,
                    };
                    let mark = Mark::Words {
                        line: vec![word],
                        size,
                    };
                    self.place(self.left + inset, self.y + size, mark);
                    inset += step.max(marker_width + size * 0.4);
                }
                if *quote {
                    inset += step * 0.6;
                }
                let lines = wrap(self.fonts, runs, size, self.width - inset, false)?;
                for line in lines {
                    self.room(size * LINE_HEIGHT)?;
                    if *quote {
                        let bar = Mark::Bar {
                            width: 2.5,
                            height: size * LINE_HEIGHT,
                            shade: 180,
                        };
                        self.place(self.left + inset - step * 0.6, self.y, bar);
                    }
                    self.lines(vec![line], self.left + inset, size, false)?;
                }
                self.y += size * if marker.is_empty() { 0.6 } else { 0.2 };
            }
            Block::Code { text } => {
                let run = Run {
                    text: text.trim_end_matches('\n').into(),
                    look: Look {
                        mono: true,
                        ..Look::default()
                    },
                };
                let lines = wrap(self.fonts, &[run], size * 0.9, self.width, true)?;
                self.lines(lines, self.left, size * 0.9, true)?;
                self.y += size * 0.6;
            }
            Block::Rule => {
                self.room(size)?;
                let bar = Mark::Bar {
                    width: self.width,
                    height: 0.8,
                    shade: 160,
                };
                self.place(self.left, self.y + size * 0.4, bar);
                self.y += size;
            }
            Block::Table { rows } => self.table(rows)?,
        }
        Ok(())
    }

    fn table(&mut self, rows: &[Vec<Vec<Run>>]) -> Result<(), ToolError> {
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return Ok(());
        }
        if columns > MAX_TABLE_COLUMNS {
            return Err(refuse("A table has too many columns for a page"));
        }
        let size = self.size * 0.95;
        let padding = 4.0;
        let column = self.width / columns as f32;
        for (index, row) in rows.iter().enumerate() {
            let mut cells = Vec::new();
            for cell in row {
                let runs: Vec<Run> = cell
                    .iter()
                    .map(|run| Run {
                        look: Look {
                            bold: run.look.bold || index == 0,
                            ..run.look
                        },
                        ..run.clone()
                    })
                    .collect();
                cells.push(wrap(
                    self.fonts,
                    &runs,
                    size,
                    column - 2.0 * padding,
                    false,
                )?);
            }
            let deepest = cells.iter().map(Vec::len).max().unwrap_or(1);
            let mut start = 0;
            while start < deepest {
                self.room(size * LINE_HEIGHT + 2.0 * padding)?;
                let fitting =
                    ((self.bottom - self.y - 2.0 * padding) / (size * LINE_HEIGHT)) as usize;
                let end = deepest.min(start + fitting.max(1));
                let height = (end - start) as f32 * size * LINE_HEIGHT + 2.0 * padding;
                for (place, cell) in cells.iter_mut().enumerate() {
                    let x = self.left + place as f32 * column + padding;
                    for (row, line) in cell.iter_mut().skip(start).take(end - start).enumerate() {
                        let y = self.y + padding + row as f32 * size * LINE_HEIGHT + size;
                        let line = std::mem::take(line);
                        self.place(x, y, Mark::Words { line, size });
                    }
                }
                self.y += height;
                let bar = Mark::Bar {
                    width: self.width,
                    height: 0.6,
                    shade: if index == 0 { 90 } else { 200 },
                };
                self.place(self.left, self.y, bar);
                start = end;
            }
        }
        self.y += self.size * 0.8;
        Ok(())
    }
}

pub struct Written {
    pub bytes: Vec<u8>,
    pub pages: usize,
    pub missing: usize,
}

pub fn from_blocks(
    blocks: &[Block],
    layout: &Layout,
    cancel: &AtomicBool,
) -> Result<Written, ToolError> {
    let (width, height, margin) = layout.page()?;
    let mut fonts = Fonts::new(&layout.family);
    let mut setter = Setter {
        fonts: &mut fonts,
        pages: vec![Vec::new()],
        y: margin,
        left: margin,
        width: width - 2.0 * margin,
        top: margin,
        bottom: height - margin,
        size: layout.size,
    };
    for block in blocks {
        stop_if_cancelled(cancel)?;
        setter.block(block)?;
    }
    let pages = setter.pages;
    let mut document = Document::new();
    for marks in &pages {
        stop_if_cancelled(cancel)?;
        let mut page = document.start_page_with(settings(width, height)?);
        let mut surface = page.surface();
        for placed in marks {
            match &placed.mark {
                Mark::Bar {
                    width,
                    height,
                    shade,
                } => {
                    fill(&mut surface, [*shade; 3], 1.0);
                    rectangle(&mut surface, placed.x, placed.y, *width, *height);
                }
                Mark::Words { line, size } => {
                    fill(&mut surface, [20; 3], 1.0);
                    let mut x = placed.x;
                    let mut index = 0;
                    while index < line.len() {
                        let look = line[index].look;
                        let same = line[index..]
                            .iter()
                            .take_while(|word| word.look == look)
                            .count();
                        let words = &line[index..index + same];
                        let text: String = words.iter().map(|word| word.text.as_str()).collect();
                        fonts.draw(&mut surface, &text, look, *size, (x, placed.y))?;
                        x += words.iter().map(|word| word.width).sum::<f32>();
                        index += same;
                    }
                }
            }
        }
        surface.finish();
        page.finish();
    }
    document.set_metadata(described(&layout.title));
    Ok(Written {
        bytes: document.finish().map_err(failed)?,
        pages: pages.len(),
        missing: fonts.missing,
    })
}

fn described(title: &str) -> Metadata {
    let metadata = Metadata::new().creator("UNIVERSAL".into());
    if title.is_empty() {
        metadata
    } else {
        metadata.title(title.into())
    }
}

fn settings(width: f32, height: f32) -> Result<PageSettings, ToolError> {
    PageSettings::from_wh(width, height).ok_or_else(|| refuse("The page size is not usable"))
}

pub fn picture(pixels: image::DynamicImage) -> Image {
    let pixels = pixels.into_rgba8();
    let (width, height) = pixels.dimensions();
    Image::from_rgba8(pixels.into_raw(), width, height)
}

fn load_picture(path: &Path, cancel: &AtomicBool) -> Result<Image, ToolError> {
    let kind = ImageKind::of_file(path)?;
    let Picture {
        pixels,
        icc_profile,
    } = decode(path).map_err(|error| match error {
        ToolError::NeedsPage => refuse("Convert AVIF pictures to PNG or JPG first"),
        error => error,
    })?;
    if kind.is_lossy() || matches!(kind, ImageKind::Heic | ImageKind::Raw) {
        let opaque = !pixels.color().has_alpha();
        if opaque {
            let picture = Picture {
                pixels,
                icc_profile,
            };
            let bytes = encode_as(
                picture,
                ImageKind::Jpeg,
                Quality::Percent(JPEG_QUALITY),
                cancel,
            )?;
            return Image::from_jpeg(bytes.into(), true).map_err(failed);
        }
    }
    Ok(picture(crate::encode::to_srgb(pixels, icc_profile)?))
}

fn untouched_jpeg(path: &Path) -> Option<Image> {
    if ImageKind::of_file(path).ok()? != ImageKind::Jpeg {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let turned = exif::Reader::new()
        .read_from_container(&mut std::io::Cursor::new(&bytes))
        .ok()
        .and_then(|data| {
            data.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?
                .value
                .get_uint(0)
        })
        .is_some_and(|orientation| orientation != 1);
    if turned {
        return None;
    }
    Image::from_jpeg(bytes.into(), true).ok()
}

pub fn from_images(
    files: &[PathBuf],
    layout: &Layout,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, ToolError> {
    let (_, _, margin) = layout.page()?;
    let mut document = Document::new();
    for file in files {
        stop_if_cancelled(cancel)?;
        crate::decode::check_file_size(file).or_else(|error| match error {
            ToolError::NeedsPage => Ok(()),
            error => Err(error),
        })?;
        let image = match untouched_jpeg(file) {
            Some(image) => image,
            None => load_picture(file, cancel)?,
        };
        let (across, down) = image.size();
        let (across, down) = (across as f32, down as f32);
        let (width, height) = match layout.paper.size() {
            None => {
                let scale = (72.0f32 / 150.0).min(10_000.0 / across.max(down));
                (across * scale + 2.0 * margin, down * scale + 2.0 * margin)
            }
            Some((short, long)) if across > down => (long, short),
            Some(size) => size,
        };
        let (width, height) = (width.max(3.0), height.max(3.0));
        let scale = ((width - 2.0 * margin) / across).min((height - 2.0 * margin) / down);
        let size = Size::from_wh(across * scale, down * scale)
            .ok_or_else(|| refuse("This picture is too small for a page"))?;
        let mut page = document.start_page_with(settings(width, height)?);
        let mut surface = page.surface();
        surface.push_transform(&Transform::from_translate(
            (width - size.width()) / 2.0,
            (height - size.height()) / 2.0,
        ));
        surface.draw_image(image, size);
        surface.pop();
        surface.finish();
        page.finish();
    }
    document.set_metadata(described(&layout.title));
    document.finish().map_err(failed)
}

pub type Paint<'a> = &'a mut dyn FnMut(&mut Surface, usize, f32, f32) -> Result<(), ToolError>;

pub fn overlays(sizes: &[(f32, f32)], paint: Paint) -> Result<Vec<u8>, ToolError> {
    let mut document = Document::new();
    for (index, (width, height)) in sizes.iter().enumerate() {
        let mut page = document.start_page_with(settings(*width, *height)?);
        let mut surface = page.surface();
        paint(&mut surface, index, *width, *height)?;
        surface.finish();
        page.finish();
    }
    document.finish().map_err(failed)
}

pub struct TextBox {
    pub text: String,
    pub width: f32,
    pub height: f32,
    pub size: f32,
    pub side: i64,
    pub many: bool,
}

impl TextBox {
    pub fn draw(&self, surface: &mut Surface, fonts: &mut Fonts) -> Result<(), ToolError> {
        let look = Look::default();
        let padding = 2.0;
        let space = (self.width - 2.0 * padding).max(1.0);
        fill(surface, [0; 3], 1.0);
        let run = [Run {
            text: self.text.clone(),
            look,
        }];
        let mut size = match (self.size > 0.0, self.many) {
            (true, _) => self.size,
            (false, true) => 11.0,
            (false, false) => (self.height * 0.65).clamp(4.0, 12.0),
        };
        let mut lines = if self.many {
            wrap(fonts, &run, size, space, false)?
        } else {
            wrap(fonts, &run, size, f32::MAX, true)?
        };
        if self.size <= 0.0 {
            while size > 4.0 && self.overflows(&lines, size, space) {
                size -= 0.5;
                let limit = if self.many { space } else { f32::MAX };
                lines = wrap(fonts, &run, size, limit, !self.many)?;
            }
        }
        let mut y = if self.many {
            padding + size
        } else {
            (self.height + size * 0.7) / 2.0
        };
        for line in lines {
            let text: String = line.iter().map(|word| word.text.as_str()).collect();
            let long: f32 = line.iter().map(|word| word.width).sum();
            let x = padding
                + match self.side {
                    1 => (space - long) / 2.0,
                    2 => space - long,
                    _ => 0.0,
                };
            fonts.draw(surface, &text, look, size, (x, y))?;
            y += size * 1.2;
        }
        Ok(())
    }

    fn overflows(&self, lines: &[Line], size: f32, space: f32) -> bool {
        let widest = lines
            .iter()
            .map(|line| line.iter().map(|word| word.width).sum::<f32>())
            .fold(0.0, f32::max);
        widest > space || (self.many && lines.len() as f32 * size * 1.2 > self.height)
    }
}
