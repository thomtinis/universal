use super::{fill_beside, folder_of, refuse};
use crate::audio::tags::read_tags;
use crate::output;
use crate::pdf::{self, Pdf};
use crate::tool::ToolError;
use exif::{Exif, Field, In, Reader, Tag};
use flate2::Crc;
use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};
use std::fs::{self, File};
use std::io::{BufReader, Cursor, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

const LARGEST: u64 = 1 << 30;
const LARGEST_PART: u64 = 200_000_000;
const LONGEST_VALUE: usize = 300;
const PNG_START: &[u8] = b"\x89PNG\r\n\x1a\n";
const EXIF_START: &[u8] = b"Exif\0\0";
const GPS_POINTER: u16 = 0x8825;
const EXIF_POINTER: u16 = 0x8769;
const SUB_FOLDERS: u16 = 0x014A;
const MAKER_NOTE: u16 = 0x927C;
const MOST_FOLDERS: usize = 64;
const MOST_FOUND: usize = 5000;
const JPEG_KEPT: [(u8, &[u8]); 3] = [
    (0xE0, b"JFIF\0"),
    (0xE2, b"ICC_PROFILE\0"),
    (0xEE, b"Adobe"),
];
const PNG_KEPT: [&[u8]; 20] = [
    b"IHDR", b"PLTE", b"IDAT", b"IEND", b"tRNS", b"cHRM", b"gAMA", b"iCCP", b"sBIT", b"sRGB",
    b"cICP", b"mDCV", b"cLLI", b"bKGD", b"hIST", b"pHYs", b"sPLT", b"acTL", b"fcTL", b"fdAT",
];
const WEBP_KEPT: [&[u8]; 7] = [
    b"VP8 ", b"VP8L", b"VP8X", b"ALPH", b"ANIM", b"ANMF", b"ICCP",
];
const EMPTY_CORE: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties"/>"#;
const EMPTY_APP: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"/>"#;
const EMPTY_CUSTOM: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/custom-properties"/>"#;
const EMPTY_META: &str = r#"<?xml version="1.0" encoding="UTF-8"?><office:document-meta xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" office:version="1.2"><office:meta/></office:document-meta>"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Clean {
    Location,
    Everything,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Trace {
    pub group: String,
    pub name: String,
    pub value: String,
}

struct Tiff<'a> {
    bytes: &'a mut [u8],
    big: bool,
}

fn damaged() -> ToolError {
    refuse("This file is damaged")
}

impl Tiff<'_> {
    fn short(&self, at: usize) -> Option<u16> {
        let pair = self.bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.big {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        })
    }

    fn long(&self, at: usize) -> Option<usize> {
        let four = self.bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        usize::try_from(if self.big {
            u32::from_be_bytes(four)
        } else {
            u32::from_le_bytes(four)
        })
        .ok()
    }

    fn wipe(&mut self, at: usize, length: usize) -> Option<()> {
        self.bytes.get_mut(at..at.checked_add(length)?)?.fill(0);
        Some(())
    }

    fn wipe_folder(&mut self, at: usize) -> Option<()> {
        let count = usize::from(self.short(at)?);
        for index in 0..count {
            let entry = at + 2 + index * 12;
            let size = match self.short(entry + 2)? {
                1 | 2 | 6 | 7 => 1,
                3 | 8 => 2,
                5 | 10 | 12 => 8,
                _ => 4,
            };
            let length = self.long(entry + 4)?.checked_mul(size)?;
            if length > 4 {
                let place = self.long(entry + 8)?;
                self.wipe(place, length)?;
            }
        }
        self.wipe(at, 2 + count * 12)
    }

    fn remove_entry(&mut self, at: usize, index: usize, count: usize) -> Option<()> {
        let entry = at + 2 + index * 12;
        let end = at + 2 + count * 12 + 4;
        self.bytes.get(entry..end)?;
        self.bytes.copy_within(entry + 12..end, entry);
        self.wipe(end - 12, 12)?;
        let left = u16::try_from(count - 1).ok()?;
        let left = if self.big {
            left.to_be_bytes()
        } else {
            left.to_le_bytes()
        };
        self.bytes.get_mut(at..at + 2)?.copy_from_slice(&left);
        Some(())
    }

    fn drop_location(&mut self) -> Option<()> {
        let mut waiting = vec![self.long(4)?];
        let mut seen = HashSet::new();
        while let Some(at) = waiting.pop() {
            if at == 0 || !seen.insert(at) {
                continue;
            }
            if seen.len() > MOST_FOLDERS {
                return None;
            }
            let mut count = usize::from(self.short(at)?);
            let mut index = 0;
            while index < count {
                let entry = at + 2 + index * 12;
                let length = self.long(entry + 4)?;
                let place = self.long(entry + 8)?;
                match self.short(entry)? {
                    GPS_POINTER => self.wipe_folder(place)?,
                    MAKER_NOTE if length > 4 => self.wipe(place, length)?,
                    MAKER_NOTE => {}
                    SUB_FOLDERS if length > 1 => {
                        for number in 0..length.min(MOST_FOLDERS + 1) {
                            waiting.push(self.long(place.checked_add(number * 4)?)?);
                        }
                        index += 1;
                        continue;
                    }
                    EXIF_POINTER | SUB_FOLDERS => {
                        waiting.push(place);
                        index += 1;
                        continue;
                    }
                    _ => {
                        index += 1;
                        continue;
                    }
                }
                self.remove_entry(at, index, count)?;
                count -= 1;
            }
            waiting.push(self.long(at + 2 + count * 12)?);
        }
        Some(())
    }
}

fn without_location(exif: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = exif.to_vec();
    let big = match bytes.get(..4)? {
        b"MM\0*" => true,
        b"II*\0" => false,
        _ => return None,
    };
    Tiff {
        bytes: &mut bytes,
        big,
    }
    .drop_location()?;
    Some(bytes)
}

fn only_turn(turn: u32) -> Vec<u8> {
    let mut exif = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
    exif.push(turn as u8);
    exif.extend_from_slice(&[0; 6]);
    exif
}

fn lenient(
    read: impl FnOnce(&Reader) -> Result<Exif, exif::Error>,
) -> Result<(Exif, bool), exif::Error> {
    let mut reader = Reader::new();
    reader.continue_on_error(true);
    let mut whole = true;
    let found = read(&reader).or_else(|error| error.distill_partial_result(|_| whole = false))?;
    Ok((found, whole))
}

fn read_exif(bytes: &[u8]) -> Result<Option<(Exif, bool)>, ToolError> {
    match lenient(|reader| reader.read_from_container(&mut Cursor::new(bytes))) {
        Ok(found) => Ok(Some(found)),
        Err(exif::Error::NotFound(_)) => Ok(None),
        Err(_) => Err(refuse("The photo details cannot be read")),
    }
}

fn turn_of(bytes: &[u8]) -> u32 {
    read_exif(bytes)
        .ok()
        .flatten()
        .and_then(|(data, _)| {
            data.get_field(Tag::Orientation, In::PRIMARY)?
                .value
                .get_uint(0)
        })
        .filter(|turn| (2..=8).contains(turn))
        .unwrap_or(1)
}

fn kept_exif(exif: &[u8], clean: Clean, turn: u32) -> Option<Vec<u8>> {
    if clean == Clean::Everything {
        return None;
    }
    without_location(exif)
        .filter(|kept| lenient(|reader| reader.read_raw(kept.clone())).is_ok())
        .or_else(|| (turn > 1).then(|| only_turn(turn)))
}

fn jpeg_segment(marker: u8, content: &[u8]) -> Result<Vec<u8>, ToolError> {
    let length = u16::try_from(content.len() + 2).map_err(|_| damaged())?;
    let mut segment = vec![0xFF, marker];
    segment.extend_from_slice(&length.to_be_bytes());
    segment.extend_from_slice(content);
    Ok(segment)
}

fn clean_jpeg(bytes: &[u8], clean: Clean, turn: u32) -> Result<Vec<u8>, ToolError> {
    let mut kept = bytes[..2].to_vec();
    if clean == Clean::Everything && turn > 1 {
        let exif = [EXIF_START, &only_turn(turn)].concat();
        kept.extend(jpeg_segment(0xE1, &exif)?);
    }
    let mut at = 2;
    loop {
        if bytes.get(at) != Some(&0xFF) {
            return Err(damaged());
        }
        let marker = *bytes.get(at + 1).ok_or_else(damaged)?;
        match marker {
            0xFF => {
                at += 1;
                continue;
            }
            0xD9 => {
                kept.extend_from_slice(&[0xFF, 0xD9]);
                return Ok(kept);
            }
            _ => {}
        }
        let length = bytes
            .get(at + 2..at + 4)
            .map(|pair| usize::from(u16::from_be_bytes([pair[0], pair[1]])))
            .filter(|length| *length >= 2)
            .ok_or_else(damaged)?;
        let content = bytes.get(at + 4..at + 2 + length).ok_or_else(damaged)?;
        at += 2 + length;
        match marker {
            0xE1 => {
                if let Some(exif) = content.strip_prefix(EXIF_START)
                    && let Some(exif) = kept_exif(exif, clean, turn)
                {
                    kept.extend(jpeg_segment(0xE1, &[EXIF_START, &exif].concat())?);
                }
            }
            0xE0..=0xEF | 0xFE
                if !JPEG_KEPT
                    .iter()
                    .any(|(kind, start)| *kind == marker && content.starts_with(start)) => {}
            _ => kept.extend(jpeg_segment(marker, content)?),
        }
        if marker == 0xDA {
            let start = at;
            while !matches!(bytes.get(at..at + 2), Some([0xFF, next]) if !matches!(next, 0 | 0xD0..=0xD7))
            {
                if at + 2 > bytes.len() {
                    return Err(damaged());
                }
                at += 1;
            }
            kept.extend_from_slice(&bytes[start..at]);
        }
    }
}

fn png_chunk(kind: &[u8], content: &[u8]) -> Vec<u8> {
    let mut crc = Crc::new();
    crc.update(kind);
    crc.update(content);
    let mut chunk = (content.len() as u32).to_be_bytes().to_vec();
    chunk.extend_from_slice(kind);
    chunk.extend_from_slice(content);
    chunk.extend_from_slice(&crc.sum().to_be_bytes());
    chunk
}

fn clean_png(bytes: &[u8], clean: Clean, turn: u32) -> Result<Vec<u8>, ToolError> {
    let mut kept = PNG_START.to_vec();
    let mut at = PNG_START.len();
    loop {
        let head = bytes.get(at..at + 8).ok_or_else(damaged)?;
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let kind = &head[4..8];
        let end = (at + 12).checked_add(length).ok_or_else(damaged)?;
        let whole = bytes.get(at..end).ok_or_else(damaged)?;
        let content = &whole[8..8 + length];
        at = end;
        match kind {
            b"eXIf" => {
                if let Some(exif) = kept_exif(content, clean, turn) {
                    kept.extend(png_chunk(b"eXIf", &exif));
                }
            }
            b"tIME" if clean == Clean::Location => kept.extend_from_slice(whole),
            _ if PNG_KEPT.contains(&kind) => kept.extend_from_slice(whole),
            _ => {}
        }
        if kind == b"IHDR" && clean == Clean::Everything && turn > 1 {
            kept.extend(png_chunk(b"eXIf", &only_turn(turn)));
        }
        if kind == b"IEND" {
            return Ok(kept);
        }
    }
}

fn clean_webp(bytes: &[u8], clean: Clean, turn: u32) -> Result<Vec<u8>, ToolError> {
    let mut kept = bytes[..12].to_vec();
    let mut place_of_flags = None;
    let mut exif_kept = None;
    let mut at = 12;
    let size = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let end = size.checked_add(8).filter(|end| *end <= bytes.len());
    let end = end.ok_or_else(damaged)?;
    while at + 8 <= end {
        let kind = &bytes[at..at + 4];
        let length = bytes[at + 4..at + 8].try_into().map_err(|_| damaged())?;
        let length = u32::from_le_bytes(length) as usize;
        let content = bytes
            .get(at + 8..(at + 8).checked_add(length).ok_or_else(damaged)?)
            .ok_or_else(damaged)?;
        let next = at + 8 + length + length % 2;
        match kind {
            b"EXIF" => {
                let exif = content.strip_prefix(EXIF_START).unwrap_or(content);
                exif_kept = kept_exif(exif, clean, turn);
            }
            _ if !WEBP_KEPT.contains(&kind) => {}
            _ => {
                if kind == b"VP8X" {
                    place_of_flags = Some(kept.len() + 8);
                }
                kept.extend_from_slice(bytes.get(at..next.min(end)).ok_or_else(damaged)?);
            }
        }
        at = next;
    }
    if clean == Clean::Everything && turn > 1 {
        exif_kept = Some(only_turn(turn));
    }
    if let Some(place) = place_of_flags {
        let flags = kept.get_mut(place).ok_or_else(damaged)?;
        *flags &= !0b1100;
        if let Some(exif) = exif_kept {
            *flags |= 0b1000;
            kept.extend_from_slice(b"EXIF");
            kept.extend_from_slice(&(exif.len() as u32).to_le_bytes());
            kept.extend_from_slice(&exif);
            if exif.len() % 2 == 1 {
                kept.push(0);
            }
        }
    }
    let size = u32::try_from(kept.len() - 8).map_err(|_| damaged())?;
    kept[4..8].copy_from_slice(&size.to_le_bytes());
    Ok(kept)
}

pub fn clean_photo(bytes: &[u8], clean: Clean) -> Result<Vec<u8>, ToolError> {
    let turn = turn_of(bytes);
    let cleaned = if bytes.starts_with(&[0xFF, 0xD8]) {
        clean_jpeg(bytes, clean, turn)?
    } else if bytes.starts_with(PNG_START) {
        clean_png(bytes, clean, turn)?
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        clean_webp(bytes, clean, turn)?
    } else {
        return Err(refuse(
            "Only JPG, PNG and WEBP photos can be cleaned. Convert other photos first",
        ));
    };
    let left = read_exif(&cleaned)?;
    if left.is_some_and(|(data, _)| data.fields().any(is_location)) {
        return Err(refuse("The location could not be removed"));
    }
    Ok(cleaned)
}

const LOCATION: &str = "Location";

fn shortened(value: &str) -> String {
    let one_line = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= LONGEST_VALUE {
        return one_line;
    }
    let start: String = one_line.chars().take(LONGEST_VALUE).collect();
    format!("{start}…")
}

fn trace(group: &str, name: &str, value: &str) -> Trace {
    Trace {
        group: group.into(),
        name: name.into(),
        value: shortened(value),
    }
}

fn is_location(field: &Field) -> bool {
    field.tag.context() == exif::Context::Gps
}

fn exif_of(bytes: &[u8]) -> Vec<Trace> {
    let (data, whole) = match read_exif(bytes) {
        Ok(Some(found)) => found,
        Ok(None) => return Vec::new(),
        Err(error) => return vec![trace("Photo details", "Unreadable", &error.to_string())],
    };
    let unread = trace("Photo details", "Unreadable", "Some details are damaged");
    data.fields()
        .map(|field| {
            let group = if is_location(field) {
                LOCATION
            } else if field.ifd_num == In::PRIMARY {
                "Photo details"
            } else {
                "Preview picture"
            };
            let value = field.display_value().with_unit(&data).to_string();
            trace(group, &field.tag.to_string(), &value)
        })
        .chain((!whole).then_some(unread))
        .collect()
}

fn contains(bytes: &[u8], words: &[u8]) -> bool {
    bytes.windows(words.len()).any(|part| part == words)
}

static AUTHOR: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
    [
        (r#"( w:author=")[^"]*(")"#, "Author"),
        (r#"( w:initials=")[^"]*(")"#, "A"),
        (r#"( w15:userId=")[^"]*(")"#, "Author"),
        (r#"(<w15:person w15:author=")[^"]*(")"#, "Author"),
        (r"(<author>)[^<]*(</author>)", "Author"),
        (r#"(<p:cmAuthor [^>]*?name=")[^"]*(")"#, "Author"),
        (r#"(<p:cmAuthor [^>]*?initials=")[^"]*(")"#, "A"),
        (r#"(<person [^>]*?displayName=")[^"]*(")"#, "Author"),
        (r#"(<person [^>]*?userId=")[^"]*(")"#, "Author"),
        (r#"(<p188:author [^>]*?name=")[^"]*(")"#, "Author"),
        (r#"(<p188:author [^>]*?initials=")[^"]*(")"#, "A"),
        (r#"(<p188:author [^>]*?userId=")[^"]*(")"#, "Author"),
        (r#"(<x15ac:absPath [^>]*?url=")[^"]*(")"#, ""),
        (r#"(<p15:presenceInfo [^>]*?userId=")[^"]*(")"#, "Author"),
        (r#"(<fileSharing [^>]*?userName=")[^"]*(")"#, "Author"),
        (r"(<dc:creator>)[^<]*(</dc:creator>)", ""),
        (
            r"(<meta:creator-initials>)[^<]*(</meta:creator-initials>)",
            "",
        ),
    ]
    .map(|(pattern, word)| (Regex::new(pattern).expect("fixed pattern"), word))
    .into()
});
static THUMBNAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"<Relationship [^>]*metadata/thumbnail"[^>]*/>|<manifest:file-entry [^>]*"Thumbnails/[^>]*/>"#)
        .expect("fixed pattern")
});

static RELATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<(?:\w+:)?Relationship [^>]*>").expect("fixed pattern"));
static TARGET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"( Target=")([^"]*)(")"#).expect("fixed pattern"));

fn targets_of(text: &str, kind: &str) -> Vec<String> {
    RELATION
        .find_iter(text)
        .filter(|relation| relation.as_str().contains(kind))
        .filter_map(|relation| Some(TARGET.captures(relation.as_str())?[2].to_owned()))
        .collect()
}

fn core_parts(archive: &mut ZipArchive<impl Read + Seek>) -> Result<Vec<String>, ToolError> {
    let Some(index) = archive.index_for_name("_rels/.rels") else {
        return Ok(Vec::new());
    };
    let (_, bytes) = read_part(archive, index)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(targets_of(&text, "metadata/core-properties")
        .iter()
        .map(|target| target.trim_start_matches('/').to_ascii_lowercase())
        .collect())
}

fn may_keep_details(lower: &str) -> bool {
    let kinds = [
        ".jpg", ".jpeg", ".png", ".webp", ".tif", ".tiff", ".heic", ".heif", ".avif", ".mp4",
        ".mov", ".mp3", ".m4a",
    ];
    lower.contains("/embeddings/")
        || lower.starts_with("object ")
        || kinds.iter().any(|kind| lower.ends_with(kind))
}

fn clean_part(
    name: &str,
    bytes: Vec<u8>,
    core: &[String],
    left: &mut Vec<String>,
) -> Result<Option<Vec<u8>>, ToolError> {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("docprops/thumbnail") || lower.starts_with("thumbnails/") {
        return Ok(None);
    }
    let fixed = match lower.as_str() {
        "docprops/core.xml" => Some(EMPTY_CORE),
        name if core.iter().any(|part| part == name) => Some(EMPTY_CORE),
        "docprops/app.xml" => Some(EMPTY_APP),
        "docprops/custom.xml" => Some(EMPTY_CUSTOM),
        "meta.xml" => Some(EMPTY_META),
        _ => None,
    };
    if let Some(text) = fixed {
        return Ok(Some(text.into()));
    }
    if lower.ends_with(".xml") || lower.ends_with(".rels") {
        let mut text = String::from_utf8(bytes).map_err(|_| {
            refuse("This document uses an unusual text encoding and was left alone")
        })?;
        for (pattern, word) in AUTHOR.iter() {
            let named = |found: &Captures| format!("{}{word}{}", &found[1], &found[2]);
            text = pattern.replace_all(&text, named).into_owned();
        }
        let text = THUMBNAIL.replace_all(&text, "");
        let text = RELATION.replace_all(&text, |found: &Captures| {
            if found[0].contains("/attachedTemplate\"") {
                TARGET
                    .replace(&found[0], "${1}Normal.dotm${3}")
                    .into_owned()
            } else {
                found[0].to_owned()
            }
        });
        return Ok(Some(text.into_owned().into()));
    }
    if [".jpg", ".jpeg", ".png", ".webp"]
        .iter()
        .any(|kind| lower.ends_with(kind))
        && let Ok(cleaned) = clean_photo(&bytes, Clean::Everything)
    {
        return Ok(Some(cleaned));
    }
    if may_keep_details(&lower) {
        left.push(name.to_owned());
    }
    Ok(Some(bytes))
}

fn read_part(
    archive: &mut ZipArchive<impl Read + Seek>,
    index: usize,
) -> Result<(String, Vec<u8>), ToolError> {
    let part = archive.by_index(index).map_err(|_| damaged())?;
    let name = part.name().map_err(|_| damaged())?.into_owned();
    let mut bytes = Vec::new();
    part.take(LARGEST_PART + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LARGEST_PART {
        return Err(refuse("A part of this document is too large"));
    }
    Ok((name, bytes))
}

fn open_office(path: &Path) -> Result<ZipArchive<BufReader<File>>, ToolError> {
    let wrong = "This is not a DOCX, XLSX, PPTX or OpenDocument file, or it has a password";
    let archive = ZipArchive::new(BufReader::new(File::open(path)?)).map_err(|_| refuse(wrong))?;
    let known = archive
        .file_names()
        .flatten()
        .any(|name| name == "[Content_Types].xml" || name == "META-INF/manifest.xml");
    if !known || archive.len() > 20_000 {
        return Err(refuse(wrong));
    }
    Ok(archive)
}

fn clean_office(path: &Path, target: File) -> Result<Vec<String>, ToolError> {
    let mut archive = open_office(path)?;
    let core = core_parts(&mut archive)?;
    let mut left = Vec::new();
    let mut writer = ZipWriter::new(target);
    let mut total = 0;
    let failed = |error: zip::result::ZipError| refuse(error.to_string());
    for index in 0..archive.len() {
        let (name, bytes) = read_part(&mut archive, index)?;
        total += bytes.len() as u64;
        if total > LARGEST {
            return Err(refuse("This document is too large"));
        }
        if name.ends_with('/') {
            continue;
        }
        if let Some(bytes) = clean_part(&name, bytes, &core, &mut left)? {
            let method = if name == "mimetype" {
                zip::CompressionMethod::Stored
            } else {
                zip::CompressionMethod::Deflated
            };
            let options = SimpleFileOptions::default()
                .compression_method(method)
                .last_modified_time(zip::DateTime::default());
            writer.start_file(name, options).map_err(failed)?;
            writer.write_all(&bytes)?;
        }
    }
    writer.finish().map_err(failed)?;
    Ok(left)
}

fn extension_of(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}

fn read_all(path: &Path) -> Result<Vec<u8>, ToolError> {
    if fs::metadata(path)?.len() > LARGEST {
        return Err(refuse("This file is larger than 1 GB"));
    }
    Ok(fs::read(path)?)
}

pub fn clean_photo_file(path: &Path, clean: Clean) -> Result<PathBuf, ToolError> {
    let cleaned = clean_photo(&read_all(path)?, clean)?;
    let mut stem = path.file_stem().unwrap_or_default().to_owned();
    stem.push("-clean");
    Ok(output::save_new(
        folder_of(path),
        &stem,
        &extension_of(path),
        &cleaned,
    )?)
}

pub fn clean_document(path: &Path, password: &str) -> Result<(PathBuf, Vec<String>), ToolError> {
    let extension = extension_of(path);
    if extension == "pdf" {
        let clear = pdf::Edit::Describe {
            values: Default::default(),
            clear: true,
        };
        return Ok((
            pdf::edit(path, password, &[clear, pdf::Edit::ForgetPeople], "-clean")?,
            Vec::new(),
        ));
    }
    let mut stem = path.file_stem().unwrap_or_default().to_owned();
    stem.push("-clean");
    let mut left = Vec::new();
    let saved = fill_beside(path, stem, &extension, |file| {
        left = clean_office(path, file)?;
        Ok(())
    })?;
    Ok((saved, left))
}

static XML_VALUE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<(?:\w+:)?(\w+)(?: [^>]*)?>([^<]+)</").expect("fixed pattern"));
static NAMES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#" w:author="([^"]+)"|<author>([^<]+)</author>|<p:cmAuthor [^>]*?name="([^"]+)"|<person [^>]*?displayName="([^"]+)"|<p188:author [^>]*?name="([^"]+)"|<dc:creator>([^<]+)</dc:creator>|<p15:presenceInfo [^>]*?userId="([^"]+)"|<fileSharing [^>]*?userName="([^"]+)""#,
    )
    .expect("fixed pattern")
});

static SAVED_AT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"<x15ac:absPath [^>]*?url="([^"]+)""#).expect("fixed pattern"));

fn office_traces(path: &Path) -> Result<Vec<Trace>, ToolError> {
    let mut archive = open_office(path)?;
    let core = core_parts(&mut archive)?;
    let mut found = Vec::new();
    let mut people = BTreeSet::new();
    let mut total = 0;
    for index in 0..archive.len() {
        let (name, bytes) = read_part(&mut archive, index)?;
        total += bytes.len() as u64;
        if total > LARGEST || found.len() > MOST_FOUND || people.len() > MOST_FOUND {
            return Err(refuse("This document is too large"));
        }
        let lower = name.to_ascii_lowercase();
        if lower.starts_with("docprops/thumbnail") || lower.starts_with("thumbnails/") {
            found.push(trace("Document details", "Preview picture", &name));
        }
        if lower.ends_with(".jpg") || lower.ends_with(".jpeg") || lower.ends_with(".png") {
            for mut entry in exif_of(&bytes) {
                entry.name = format!("{name}: {}", entry.name);
                found.push(entry);
            }
        }
        if lower.ends_with(".rels") {
            for target in targets_of(&String::from_utf8_lossy(&bytes), "/attachedTemplate\"") {
                found.push(trace("Document details", "Template", &target));
            }
        }
        let is_core = core.contains(&lower);
        if !lower.ends_with(".xml") && !is_core {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        if let Some(place) = SAVED_AT.captures(&text) {
            found.push(trace("Document details", "Saved in folder", &place[1]));
        }
        if is_core || lower.starts_with("docprops/") || lower == "meta.xml" {
            for value in XML_VALUE.captures_iter(&text) {
                found.push(trace("Document details", &value[1], &value[2]));
            }
        } else {
            for names in NAMES.captures_iter(&text) {
                people.extend(
                    names
                        .iter()
                        .skip(1)
                        .flatten()
                        .map(|name| name.as_str().to_owned()),
                );
            }
            for (tag, label) in [
                ("<w:ins ", "Inserted text"),
                ("<w:del ", "Deleted text, still inside"),
            ] {
                let count = text.matches(tag).count();
                if count > 0 {
                    found.push(trace("Tracked changes", label, &format!("{count} places")));
                }
            }
            let hidden = text.matches(r#"state="hidden""#).count()
                + text.matches(r#"state="veryHidden""#).count();
            if lower == "xl/workbook.xml" && hidden > 0 {
                found.push(trace(
                    "Hidden content",
                    "Hidden sheets",
                    &hidden.to_string(),
                ));
            }
        }
        if lower.contains("comments") && !lower.contains("extended") {
            found.push(trace("Comments", "Comments", &name));
        }
    }
    found.extend(people.iter().map(|name| trace("People", "Name", name)));
    Ok(found)
}

fn pdf_traces(path: &Path, password: &str) -> Result<Vec<Trace>, ToolError> {
    let details = Pdf::open(path, password)?.details()?;
    let mut found: Vec<Trace> = details
        .values
        .iter()
        .map(|(name, value)| trace("Document details", name, value))
        .collect();
    let bytes = read_all(path)?;
    for (mark, name) in [
        (&b"<x:xmpmeta"[..], "XMP details"),
        (b"/EmbeddedFile", "Attached files"),
        (b"/JavaScript", "Scripts"),
        (b"/Annot", "Comments, links or form fields"),
    ] {
        if contains(&bytes, mark) {
            found.push(trace("Hidden content", name, "present"));
        }
    }
    Ok(found)
}

fn origin(path: &Path) -> Vec<Trace> {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    let mut text = Vec::new();
    let read = File::open(stream).and_then(|file| file.take(10_000).read_to_end(&mut text));
    if read.is_err() {
        return Vec::new();
    }
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(name, _)| *name != "ZoneId")
        .map(|(name, value)| trace("Where Windows says it came from", name, value))
        .collect()
}

pub fn report(path: &Path, password: &str) -> Result<Vec<Trace>, ToolError> {
    let mut found = match extension_of(path).as_str() {
        "pdf" => pdf_traces(path, password)?,
        "docx" | "docm" | "dotx" | "xlsx" | "xlsm" | "pptx" | "pptm" | "odt" | "ods" | "odp" => {
            office_traces(path)?
        }
        "mp3" | "flac" | "ogg" | "opus" | "m4a" | "wav" | "aiff" | "aac" => read_tags(path)?
            .iter()
            .filter(|(_, value)| !value.is_empty())
            .map(|(name, value)| trace("Sound file tags", name, value))
            .collect(),
        "jpg" | "jpeg" | "png" | "webp" | "tif" | "tiff" | "heic" | "heif" | "avif" => {
            let bytes = read_all(path)?;
            let mut found = exif_of(&bytes);
            for (mark, name) in [
                (&b"<x:xmpmeta"[..], "XMP details"),
                (b"Photoshop 3.0\0", "IPTC details"),
                (b"c2pa", "Content credentials"),
            ] {
                if contains(&bytes, mark) {
                    found.push(trace("Other details", name, "present"));
                }
            }
            found
        }
        _ => return Err(refuse("This kind of file cannot be checked")),
    };
    found.extend(origin(path));
    Ok(found)
}
