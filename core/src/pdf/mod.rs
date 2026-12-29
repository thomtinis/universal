mod forms;
mod pages;
mod shrink;
mod structure;
mod write;

pub use forms::{Kind, Question};
pub use pages::{Viewer, compare, overlay};
pub use shrink::{Strength, compress};
pub use write::{Block, Layout, Look, Paper, Run, Written, from_blocks, from_images};

use crate::image_kind::ImageKind;
use crate::output;
use crate::tool::{ToolError, stop_if_cancelled};
use image::{DynamicImage, Rgb, RgbImage};
use krilla::geom::{Size, Transform};
use lopdf::encryption::crypt_filters::{Aes256CryptFilter, CryptFilter};
use lopdf::{
    Dictionary, Document, EncryptionState, EncryptionVersion, Error, LoadOptions, Object, ObjectId,
    Permissions, decode_text_string, dictionary, text_string,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use write::{Fonts, fill, overlays, picture};

const MAX_FILE_BYTES: u64 = 1 << 30;
const MAX_PARTS: usize = 2_000;
const POINTS_PER_MILLIMETRE: f32 = 72.0 / 25.4;
const REDACTION_SCALE: f32 = 200.0 / 72.0;
const INFO_KEYS: [&str; 4] = ["Title", "Author", "Subject", "Keywords"];

pub(crate) fn refuse(reason: impl Into<String>) -> ToolError {
    ToolError::Settings(reason.into())
}

pub(crate) fn failed(error: impl std::fmt::Debug) -> ToolError {
    ToolError::Pdf(format!("{error:?}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Copy,
    Change,
    Arrange,
    Fill,
    Everything,
}

pub struct Pdf {
    document: Document,
    protection: Option<EncryptionState>,
    owner: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Edit {
    Keep {
        pages: String,
    },
    Remove {
        pages: String,
    },
    Rotate {
        pages: String,
        degrees: i64,
    },
    Crop {
        pages: String,
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
    },
    Number {
        pages: String,
        text: String,
        first: i64,
        top: bool,
        side: Side,
        size: f32,
    },
    Watermark {
        pages: String,
        text: String,
        picture: Option<PathBuf>,
        angle: f32,
        opacity: f32,
        width: f32,
        color: [u8; 3],
        behind: bool,
    },
    Describe {
        values: BTreeMap<String, String>,
        clear: bool,
    },
    ForgetPeople,
    Fill {
        values: BTreeMap<String, String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Area {
    pub page: usize,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Rights {
    pub print: bool,
    pub copy: bool,
    pub change: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub pages: usize,
    pub width: f32,
    pub height: f32,
    pub version: String,
    pub protected: bool,
    pub values: BTreeMap<String, String>,
    pub questions: Vec<Question>,
}

pub fn read_file(path: &Path) -> Result<Vec<u8>, ToolError> {
    if fs::metadata(path)?.len() > MAX_FILE_BYTES {
        return Err(refuse("Files over 1 GB are not supported"));
    }
    Ok(fs::read(path)?)
}

fn is_owner(state: &EncryptionState, trailer: &Dictionary, password: &str) -> bool {
    let mut probe = Document::new();
    let Ok(dictionary) = state.encode() else {
        return false;
    };
    let id = probe.add_object(dictionary);
    probe.trailer.set("Encrypt", id);
    if let Ok(file_id) = trailer.get(b"ID") {
        probe.trailer.set("ID", file_id.clone());
    }
    probe.authenticate_owner_password(password).is_ok()
}

impl Pdf {
    pub fn open(path: &Path, password: &str) -> Result<Self, ToolError> {
        Self::read(&read_file(path)?, password)
    }

    pub fn read(bytes: &[u8], password: &str) -> Result<Self, ToolError> {
        let options = if password.is_empty() {
            LoadOptions::default()
        } else {
            LoadOptions::with_password(password)
        };
        let document = Document::load_mem_with_options(bytes, options).map_err(|error| {
            if matches!(error, Error::InvalidPassword) {
                refuse("The password is not right")
            } else {
                failed(error)
            }
        })?;
        if document.is_encrypted() {
            return Err(refuse("This PDF needs its password"));
        }
        let protection = document.encryption_state.clone();
        let owner = protection
            .as_ref()
            .is_none_or(|state| is_owner(state, &document.trailer, password));
        Ok(Self {
            document,
            protection,
            owner,
        })
    }

    pub fn allows(&self, need: Need) -> bool {
        if self.owner {
            return true;
        }
        let Some(state) = &self.protection else {
            return true;
        };
        let given = state.permissions();
        let every = Permissions::PRINTABLE
            | Permissions::MODIFIABLE
            | Permissions::COPYABLE
            | Permissions::ANNOTABLE;
        match need {
            Need::Copy => given.contains(Permissions::COPYABLE),
            Need::Change => given.contains(Permissions::MODIFIABLE),
            Need::Arrange => given.intersects(Permissions::MODIFIABLE | Permissions::ASSEMBLABLE),
            Need::Fill => given.intersects(Permissions::ANNOTABLE | Permissions::FILLABLE),
            Need::Everything => given.contains(every),
        }
    }

    pub fn require(&self, need: Need) -> Result<(), ToolError> {
        if self.allows(need) {
            return Ok(());
        }
        let action = match need {
            Need::Copy => "copying from it",
            Need::Change => "changing it",
            Need::Arrange => "changing its pages",
            Need::Fill => "filling in its form",
            Need::Everything => "removing its protection",
        };
        Err(refuse(format!(
            "The owner of this PDF does not allow {action}. Enter the owner password to go on"
        )))
    }

    pub fn count(&self) -> usize {
        self.document.page_iter().count()
    }

    pub fn bytes(mut self) -> Result<Vec<u8>, ToolError> {
        self.document.prune_objects();
        self.document.compress();
        let mut bytes = Vec::new();
        if let Some(state) = self.protection.take() {
            self.document.encrypt(&state).map_err(failed)?;
        }
        self.document.save_to(&mut bytes)?;
        Ok(bytes)
    }

    fn info(&self) -> Option<&Dictionary> {
        let (_, info) = self
            .document
            .dereference(self.document.trailer.get(b"Info").ok()?)
            .ok()?;
        info.as_dict().ok()
    }

    pub fn details(&self) -> Result<Details, ToolError> {
        let pages: Vec<ObjectId> = self.document.page_iter().collect();
        let first = *pages
            .first()
            .ok_or_else(|| refuse("This PDF has no pages"))?;
        let (width, height) = self.shown_size(first);
        let values = self
            .info()
            .into_iter()
            .flat_map(Dictionary::iter)
            .filter_map(|(key, value)| {
                let (_, value) = self.document.dereference(value).ok()?;
                let text = decode_text_string(value).ok()?;
                Some((String::from_utf8_lossy(key).into_owned(), text))
            })
            .collect();
        Ok(Details {
            pages: pages.len(),
            width,
            height,
            version: self.document.version.clone(),
            protected: self.protection.is_some(),
            values,
            questions: self.questions(),
        })
    }

    pub fn apply(&mut self, edit: &Edit) -> Result<(), ToolError> {
        self.require(match edit {
            Edit::Keep { .. } | Edit::Remove { .. } | Edit::Rotate { .. } => Need::Arrange,
            Edit::Fill { .. } => Need::Fill,
            _ => Need::Change,
        })?;
        let all: Vec<ObjectId> = self.document.page_iter().collect();
        let chosen = |pages: &str| -> Result<Vec<ObjectId>, ToolError> {
            if pages.trim().is_empty() {
                return Ok(all.clone());
            }
            let numbers = crate::animation::parse_numbers(pages, all.len(), "Pages")?;
            Ok(numbers.into_iter().map(|index| all[index]).collect())
        };
        match edit {
            Edit::Keep { pages } => self.set_pages(&chosen(pages)?)?,
            Edit::Remove { pages } => {
                if pages.trim().is_empty() {
                    return Err(refuse("Enter the pages to remove"));
                }
                let gone = chosen(pages)?;
                let rest: Vec<ObjectId> = all
                    .iter()
                    .filter(|id| !gone.contains(id))
                    .copied()
                    .collect();
                self.set_pages(&rest)?;
            }
            Edit::Rotate { pages, degrees } => {
                if degrees % 90 != 0 {
                    return Err(refuse("Pages turn in steps of 90 degrees"));
                }
                for id in distinct(chosen(pages)?) {
                    let turned = (self.rotation(id) + degrees).rem_euclid(360);
                    self.page_mut(id)?.set("Rotate", turned);
                }
            }
            Edit::Crop {
                pages,
                left,
                top,
                right,
                bottom,
            } => {
                let cut = [*left, *top, *right, *bottom].map(|side| side * POINTS_PER_MILLIMETRE);
                for id in distinct(chosen(pages)?) {
                    self.crop(id, cut)?;
                }
            }
            Edit::Number {
                pages,
                text,
                first,
                top,
                side,
                size,
            } => self.number(&distinct(chosen(pages)?), text, *first, *top, *side, *size)?,
            Edit::Watermark {
                pages,
                text,
                picture,
                angle,
                opacity,
                width,
                color,
                behind,
            } => {
                let look = Watermark {
                    text,
                    picture: picture.as_deref(),
                    angle: *angle,
                    opacity: *opacity,
                    width: *width,
                    color: *color,
                };
                self.watermark(&distinct(chosen(pages)?), &look, *behind)?;
            }
            Edit::Describe { values, clear } => self.describe(values, *clear)?,
            Edit::ForgetPeople => self.document.objects.values_mut().for_each(forget_people),
            Edit::Fill { values } => self.fill(values)?,
        }
        Ok(())
    }

    fn describe(
        &mut self,
        values: &BTreeMap<String, String>,
        clear: bool,
    ) -> Result<(), ToolError> {
        let mut info = if clear {
            Dictionary::new()
        } else {
            self.info().cloned().unwrap_or_default()
        };
        for (key, value) in values {
            if !INFO_KEYS.contains(&key.as_str()) {
                return Err(refuse("This detail cannot be changed"));
            }
            if value.trim().is_empty() {
                info.remove(key.as_bytes());
            } else {
                info.set(key.as_bytes(), text_string(value));
            }
        }
        self.document
            .catalog_mut()
            .map_err(failed)?
            .remove(b"Metadata");
        if info.is_empty() {
            self.document.trailer.remove(b"Info");
        } else {
            let id = self.document.add_object(info);
            self.document.trailer.set("Info", id);
        }
        Ok(())
    }

    fn number(
        &mut self,
        pages: &[ObjectId],
        text: &str,
        first: i64,
        top: bool,
        side: Side,
        size: f32,
    ) -> Result<(), ToolError> {
        if !(4.0..=72.0).contains(&size) {
            return Err(refuse("The text size must be between 4 and 72"));
        }
        if !text.contains("{page}") {
            return Err(refuse("The text needs {page} where the number goes"));
        }
        let sizes: Vec<(f32, f32)> = pages.iter().map(|id| self.shown_size(*id)).collect();
        let last = first + pages.len() as i64 - 1;
        let mut fonts = Fonts::new("");
        let bytes = overlays(&sizes, &mut |surface, index, width, height| {
            let label = text
                .replace("{page}", &(first + index as i64).to_string())
                .replace("{pages}", &last.to_string());
            let look = Look::default();
            let long = fonts.width(&label, look, size)?;
            let margin = 28.0;
            let x = match side {
                Side::Left => margin,
                Side::Middle => (width - long) / 2.0,
                Side::Right => width - margin - long,
            };
            let y = if top {
                margin
            } else {
                height - margin + size * 0.7
            };
            fill(surface, [20; 3], 1.0);
            fonts.draw(surface, &label, look, size, (x, y))
        })?;
        self.stamp(pages, &bytes, false)
    }

    fn watermark(
        &mut self,
        pages: &[ObjectId],
        look: &Watermark,
        behind: bool,
    ) -> Result<(), ToolError> {
        if !(0.01..=1.0).contains(&look.opacity) || !(0.05..=1.0).contains(&look.width) {
            return Err(refuse("The strength and the width go up to 100 percent"));
        }
        let image = match look.picture {
            Some(path) => {
                let read = crate::decode::decode(path)?;
                let pixels = crate::encode::to_srgb(read.pixels, read.icc_profile)?;
                Some((
                    pixels.width() as f32,
                    pixels.height() as f32,
                    picture(faded(pixels, look.opacity)),
                ))
            }
            None if look.text.trim().is_empty() => {
                return Err(refuse("Enter a text or choose a picture"));
            }
            None => None,
        };
        let sizes: Vec<(f32, f32)> = pages.iter().map(|id| self.shown_size(*id)).collect();
        let mut fonts = Fonts::new("");
        let bytes = overlays(&sizes, &mut |surface, _, width, height| {
            surface.push_transform(&Transform::from_translate(width / 2.0, height / 2.0));
            surface.push_transform(&Transform::from_rotate(-look.angle));
            let wide = width * look.width;
            let done = match &image {
                Some((across, down, image)) => {
                    let tall = wide * down / across;
                    let size = Size::from_wh(wide, tall)
                        .ok_or_else(|| refuse("The picture is too small"))?;
                    surface.push_transform(&Transform::from_translate(-wide / 2.0, -tall / 2.0));
                    surface.draw_image(image.clone(), size);
                    surface.pop();
                    Ok(())
                }
                None => {
                    let style = Look {
                        bold: true,
                        ..Look::default()
                    };
                    let size = wide / fonts.width(look.text, style, 1.0)?.max(0.1);
                    let size = size.min(height * 0.5);
                    let long = fonts.width(look.text, style, size)?;
                    fill(surface, look.color, look.opacity);
                    fonts.draw(surface, look.text, style, size, (-long / 2.0, size * 0.35))
                }
            };
            surface.pop();
            surface.pop();
            done
        })?;
        self.stamp(pages, &bytes, behind)
    }

    pub fn redact(
        &mut self,
        bytes: Vec<u8>,
        password: &str,
        areas: &[Area],
        words: &[String],
        cancel: &AtomicBool,
    ) -> Result<usize, ToolError> {
        self.require(Need::Change)?;
        let viewer = Viewer::open(bytes, password)?;
        let mut pages: Vec<ObjectId> = self.document.page_iter().collect();
        if viewer.count() != pages.len() {
            return Err(refuse("The pages of this PDF cannot be read reliably"));
        }
        let mut changed = 0;
        for (index, page) in pages.iter_mut().enumerate() {
            stop_if_cancelled(cancel)?;
            let (width, height) = viewer.size(index)?;
            let mut hidden: Vec<[f64; 4]> = areas
                .iter()
                .filter(|area| area.page == index + 1)
                .map(|area| [area.x, area.y, area.x + area.width, area.y + area.height])
                .collect();
            let (across, down) = (f64::from(width), f64::from(height));
            for area in pages::find(&viewer.letters(index)?, words) {
                let area = area.inflate(1.0, 1.0);
                hidden.push([
                    area.x0 / across,
                    area.y0 / down,
                    area.x1 / across,
                    area.y1 / down,
                ]);
            }
            if hidden.is_empty() {
                continue;
            }
            let mut shown = viewer.render(index, REDACTION_SCALE)?;
            for area in hidden {
                blacken(&mut shown, area);
            }
            *page = self.picture_page(shown, width, height)?;
            changed += 1;
        }
        if changed == 0 {
            return Err(refuse("Nothing to remove was found"));
        }
        self.set_pages(&pages)?;
        self.forget(words)?;
        Ok(changed)
    }

    fn picture_page(
        &mut self,
        shown: RgbImage,
        width: f32,
        height: f32,
    ) -> Result<ObjectId, ToolError> {
        let image = picture(DynamicImage::ImageRgb8(shown));
        let size = Size::from_wh(width, height).ok_or_else(|| refuse("This page is empty"))?;
        let bytes = overlays(&[(width, height)], &mut |surface, _, _, _| {
            surface.draw_image(image.clone(), size);
            Ok(())
        })?;
        let page = dictionary! {
            "Type" => "Page",
            "MediaBox" => vec![0.into(), 0.into(), width.into(), height.into()],
            "Resources" => Dictionary::new(),
            "Contents" => Vec::<Object>::new(),
        };
        let id = self.document.add_object(page);
        self.stamp(&[id], &bytes, false)?;
        Ok(id)
    }

    pub fn protect(&mut self, user: &str, owner: &str, rights: &Rights) -> Result<(), ToolError> {
        self.require(Need::Everything)?;
        if user.is_empty() && owner.is_empty() {
            return Err(refuse("Enter a password"));
        }
        if user.len().max(owner.len()) > 127 {
            return Err(refuse("The password is too long"));
        }
        let limited = !(rights.print && rights.copy && rights.change);
        if limited && (owner.is_empty() || owner == user) {
            return Err(refuse(
                "Limits need an owner password that differs from the one for opening",
            ));
        }
        let mut permissions = Permissions::COPYABLE_FOR_ACCESSIBILITY;
        if rights.print {
            permissions |= Permissions::PRINTABLE | Permissions::PRINTABLE_IN_HIGH_QUALITY;
        }
        if rights.copy {
            permissions |= Permissions::COPYABLE;
        }
        if rights.change {
            permissions |= Permissions::MODIFIABLE
                | Permissions::ANNOTABLE
                | Permissions::FILLABLE
                | Permissions::ASSEMBLABLE;
        }
        let mut key = [0; 32];
        getrandom::fill(&mut key).map_err(failed)?;
        let filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
        let version = EncryptionVersion::V5 {
            encrypt_metadata: true,
            crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]),
            file_encryption_key: &key,
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: if owner.is_empty() { user } else { owner },
            user_password: user,
            permissions,
        };
        self.protection = Some(EncryptionState::try_from(version).map_err(failed)?);
        "2.0".clone_into(&mut self.document.version);
        Ok(())
    }

    pub fn unlock(&mut self) -> Result<(), ToolError> {
        if self.protection.is_none() {
            return Err(refuse("This PDF has no password"));
        }
        self.require(Need::Everything)?;
        self.protection = None;
        Ok(())
    }
}

struct Watermark<'a> {
    text: &'a str,
    picture: Option<&'a Path>,
    angle: f32,
    opacity: f32,
    width: f32,
    color: [u8; 3],
}

fn distinct(mut pages: Vec<ObjectId>) -> Vec<ObjectId> {
    let mut seen = std::collections::HashSet::new();
    pages.retain(|id| seen.insert(*id));
    pages
}

fn faded(pixels: DynamicImage, opacity: f32) -> DynamicImage {
    let mut pixels = pixels.into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel[3] = (f32::from(pixel[3]) * opacity).round() as u8;
    }
    pixels.into()
}

fn blacken(shown: &mut RgbImage, area: [f64; 4]) {
    let (width, height) = shown.dimensions();
    let place = |part: f64, side: u32| (part * f64::from(side)).clamp(0.0, f64::from(side));
    let left = place(area[0], width).floor() as u32;
    let top = place(area[1], height).floor() as u32;
    let right = place(area[2], width).ceil() as u32;
    let bottom = place(area[3], height).ceil() as u32;
    for y in top..bottom {
        for x in left..right {
            shown.put_pixel(x, y, Rgb([0; 3]));
        }
    }
}

fn folder_of(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

fn named(path: &Path, suffix: &str) -> OsString {
    let mut name = path.file_stem().unwrap_or_default().to_owned();
    name.push(suffix);
    name
}

pub fn save_beside(path: &Path, suffix: &str, bytes: &[u8]) -> Result<PathBuf, ToolError> {
    Ok(output::save_new(
        folder_of(path),
        &named(path, suffix),
        "pdf",
        bytes,
    )?)
}

pub fn edit(
    path: &Path,
    password: &str,
    edits: &[Edit],
    suffix: &str,
) -> Result<PathBuf, ToolError> {
    let mut pdf = Pdf::open(path, password)?;
    for edit in edits {
        pdf.apply(edit)?;
    }
    save_beside(path, suffix, &pdf.bytes()?)
}

pub fn merge(files: &[PathBuf], cancel: &AtomicBool) -> Result<PathBuf, ToolError> {
    let first = files.first().ok_or_else(|| refuse("Choose files first"))?;
    if files.len() < 2 {
        return Err(refuse("Choose at least two PDF files"));
    }
    let mut parts = Vec::new();
    for file in files {
        stop_if_cancelled(cancel)?;
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let pdf = Pdf::open(file, "").map_err(|error| refuse(format!("{name}: {error}")))?;
        if pdf.protection.is_some() {
            return Err(refuse(format!(
                "{name} is protected. Remove its password first"
            )));
        }
        parts.push(pdf);
    }
    let merged = structure::merge(parts)?;
    save_beside(first, "-merged", &merged.bytes()?)
}

pub fn split(
    path: &Path,
    password: &str,
    every: Option<usize>,
    groups: &[String],
    cancel: &AtomicBool,
) -> Result<(PathBuf, usize), ToolError> {
    let source = Pdf::open(path, password)?;
    source.require(Need::Arrange)?;
    let count = source.count();
    let groups: Vec<String> = match every {
        Some(0) => return Err(refuse("A part needs at least one page")),
        Some(every) => (0..count)
            .step_by(every)
            .map(|start| format!("{}-{}", start + 1, (start + every).min(count)))
            .collect(),
        None => groups.to_vec(),
    };
    if groups.is_empty() || groups.len() > MAX_PARTS {
        return Err(refuse(format!("Choose between 1 and {MAX_PARTS} parts")));
    }
    for group in &groups {
        crate::animation::parse_numbers(group, count, "Pages")?;
    }
    let folder = output::create_new_folder(folder_of(path), &named(path, "-parts"))?;
    let digits = groups.len().to_string().len();
    for (index, pages) in groups.iter().enumerate() {
        let made = stop_if_cancelled(cancel).and_then(|()| {
            let mut part = Pdf {
                document: source.document.clone(),
                protection: source.protection.clone(),
                owner: source.owner,
            };
            part.apply(&Edit::Keep {
                pages: pages.clone(),
            })?;
            let name = named(path, &format!("-{:0digits$}", index + 1));
            Ok(output::save_new(&folder, &name, "pdf", &part.bytes()?)?)
        });
        if let Err(error) = made {
            fs::remove_dir_all(&folder)?;
            return Err(error);
        }
    }
    Ok((folder, groups.len()))
}

pub fn to_images(
    path: &Path,
    password: &str,
    pages: &str,
    dpi: f32,
    kind: ImageKind,
    cancel: &AtomicBool,
) -> Result<PathBuf, ToolError> {
    let bytes = read_file(path)?;
    Pdf::read(&bytes, password)?.require(Need::Copy)?;
    let viewer = Viewer::open(bytes, password)?;
    let pages = if pages.trim().is_empty() {
        (0..viewer.count()).collect()
    } else {
        crate::animation::parse_numbers(pages, viewer.count(), "Pages")?
    };
    if !(18.0..=1200.0).contains(&dpi) {
        return Err(refuse("The resolution must be between 18 and 1200 DPI"));
    }
    let save = |folder: &Path, index: usize, name: OsString| {
        stop_if_cancelled(cancel)?;
        let picture = crate::decode::Picture {
            pixels: DynamicImage::ImageRgb8(viewer.render(index, dpi / 72.0)?),
            icc_profile: None,
        };
        let quality = crate::encode::Quality::Percent(90);
        let bytes = crate::encode::encode_as(picture, kind, quality, cancel)?;
        Ok(output::save_new(folder, &name, kind.extension(), &bytes)?)
    };
    if let [only] = pages[..] {
        let name = named(path, &format!("-page-{}", only + 1));
        return save(folder_of(path), only, name);
    }
    let folder = output::create_new_folder(folder_of(path), &named(path, "-pages"))?;
    let digits = viewer.count().to_string().len();
    for index in distinct_numbers(pages) {
        let name = OsString::from(format!("page-{:0digits$}", index + 1));
        if let Err(error) = save(&folder, index, name) {
            fs::remove_dir_all(&folder)?;
            return Err(error);
        }
    }
    Ok(folder)
}

fn distinct_numbers(mut numbers: Vec<usize>) -> Vec<usize> {
    let mut seen = std::collections::HashSet::new();
    numbers.retain(|number| seen.insert(*number));
    numbers
}

pub fn extract_text(
    path: &Path,
    password: &str,
    pages: &str,
    cancel: &AtomicBool,
) -> Result<String, ToolError> {
    let bytes = read_file(path)?;
    Pdf::read(&bytes, password)?.require(Need::Copy)?;
    let viewer = Viewer::open(bytes, password)?;
    let pages = if pages.trim().is_empty() {
        (0..viewer.count()).collect()
    } else {
        crate::animation::parse_numbers(pages, viewer.count(), "Pages")?
    };
    let mut parts = Vec::new();
    for page in pages {
        stop_if_cancelled(cancel)?;
        parts.push(viewer.text(page)?);
    }
    Ok(parts.join("\n\n").trim().into())
}

pub fn redact(
    path: &Path,
    password: &str,
    areas: &[Area],
    words: &[String],
    cancel: &AtomicBool,
) -> Result<(PathBuf, usize), ToolError> {
    let words: Vec<String> = words
        .iter()
        .map(|word| pages::normal(word))
        .filter(|word| !word.is_empty())
        .collect();
    let bytes = read_file(path)?;
    let mut pdf = Pdf::read(&bytes, password)?;
    let changed = pdf.redact(bytes, password, areas, &words, cancel)?;
    let bytes = pdf.bytes()?;
    let check = Viewer::open(bytes.clone(), password)?;
    for page in 0..check.count() {
        stop_if_cancelled(cancel)?;
        if !pages::find(&check.letters(page)?, &words).is_empty() {
            return Err(refuse("A word could not be removed. Nothing was saved"));
        }
    }
    Ok((save_beside(path, "-redacted", &bytes)?, changed))
}

pub fn protect(
    path: &Path,
    password: &str,
    user: &str,
    owner: &str,
    rights: &Rights,
) -> Result<PathBuf, ToolError> {
    let mut pdf = Pdf::open(path, password)?;
    pdf.protect(user, owner, rights)?;
    let bytes = pdf.bytes()?;
    let pages = Viewer::open(bytes.clone(), user)?.count();
    if pages == 0 {
        return Err(refuse("The protected copy could not be opened again"));
    }
    save_beside(path, "-protected", &bytes)
}

pub fn unlock(path: &Path, password: &str) -> Result<PathBuf, ToolError> {
    let mut pdf = Pdf::open(path, password)?;
    pdf.unlock()?;
    save_beside(path, "-unlocked", &pdf.bytes()?)
}

pub fn repair(path: &Path) -> Result<(PathBuf, usize, usize), ToolError> {
    let mut pdf = Pdf::open(path, "")?;
    let pages = pdf.find_pages();
    if pages.is_empty() {
        return Err(refuse("No pages could be found in this file"));
    }
    pdf.set_pages(&pages)?;
    let bytes = pdf.bytes()?;
    let viewer = Viewer::open(bytes.clone(), "")?;
    let empty = (0..viewer.count())
        .filter(|page| {
            viewer
                .render(*page, 0.25)
                .is_ok_and(|shown| shown.pixels().all(|pixel| pixel.0 == [255; 3]))
        })
        .count();
    Ok((
        save_beside(path, "-repaired", &bytes)?,
        viewer.count(),
        empty,
    ))
}

const MARKUP: [&[u8]; 16] = [
    b"Text",
    b"FreeText",
    b"Line",
    b"Square",
    b"Circle",
    b"Polygon",
    b"PolyLine",
    b"Highlight",
    b"Underline",
    b"Squiggly",
    b"StrikeOut",
    b"Caret",
    b"Stamp",
    b"Ink",
    b"FileAttachment",
    b"Sound",
];

fn forget_people(object: &mut Object) {
    let dictionary = match object {
        Object::Array(items) => return items.iter_mut().for_each(forget_people),
        Object::Dictionary(dictionary) => dictionary,
        Object::Stream(stream) => &mut stream.dict,
        _ => return,
    };
    if dictionary
        .get(b"Metadata")
        .is_ok_and(|value| value.as_reference().is_ok())
    {
        dictionary.remove(b"Metadata");
    }
    dictionary.remove(b"PieceInfo");
    let is_markup = dictionary
        .get(b"Subtype")
        .and_then(Object::as_name)
        .is_ok_and(|kind| MARKUP.contains(&kind));
    if is_markup {
        dictionary.remove(b"T");
    }
    for (_, value) in dictionary.iter_mut() {
        forget_people(value);
    }
}
