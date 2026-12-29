use crate::tool::ToolError;
use allsorts::binary::read::ReadScope;
use allsorts::font_data::FontData;
use allsorts::subset::{CmapTarget, SubsetProfile, subset, whole_font};
use allsorts::tables::FontTableProvider;
use allsorts::tag;
use std::collections::{BTreeMap, BTreeSet};
use ttf_parser::{Face, Permissions, name_id};

const MAX_FOUND: usize = 500;
const SIGNATURE_TABLE: u32 = u32::from_be_bytes(*b"DSIG");

fn damaged(error: impl std::fmt::Display) -> ToolError {
    ToolError::Font(error.to_string())
}

pub struct Family {
    pub name: String,
    pub styles: usize,
    pub monospaced: bool,
}

pub fn installed_fonts() -> Vec<Family> {
    let mut database = fontdb::Database::new();
    database.load_system_fonts();
    let mut families: BTreeMap<String, Family> = BTreeMap::new();
    for face in database.faces() {
        if let Some((name, _)) = face.families.first() {
            families
                .entry(name.to_lowercase())
                .or_insert_with(|| Family {
                    name: name.clone(),
                    styles: 0,
                    monospaced: face.monospaced,
                })
                .styles += 1;
        }
    }
    families.into_values().collect()
}

pub fn unwrap_font(bytes: &[u8]) -> Result<Vec<u8>, ToolError> {
    if !bytes.starts_with(b"wOF") {
        Face::parse(bytes, 0).map_err(damaged)?;
        return Ok(bytes.to_vec());
    }
    let font = ReadScope::new(bytes).read::<FontData>().map_err(damaged)?;
    let provider = font.table_provider(0).map_err(damaged)?;
    let tags: Vec<u32> = provider
        .table_tags()
        .unwrap_or_default()
        .into_iter()
        .filter(|&tag| tag != SIGNATURE_TABLE)
        .collect();
    let plain = whole_font(&provider, &tags).map_err(damaged)?;
    Face::parse(&plain, 0).map_err(damaged)?;
    Ok(plain)
}

pub struct FontFile {
    pub extension: &'static str,
    pub bytes: Vec<u8>,
}

pub fn convert_font(bytes: &[u8], to_woff2: bool) -> Result<FontFile, ToolError> {
    let plain = unwrap_font(bytes)?;
    check_permission(&Face::parse(&plain, 0).map_err(damaged)?, false)?;
    pack(plain, to_woff2)
}

fn pack(plain: Vec<u8>, to_woff2: bool) -> Result<FontFile, ToolError> {
    if to_woff2 {
        let bytes =
            ttf2woff2::encode(&plain, ttf2woff2::BrotliQuality::default()).map_err(damaged)?;
        return Ok(FontFile {
            extension: "woff2",
            bytes,
        });
    }
    let extension = if plain.starts_with(b"OTTO") {
        "otf"
    } else {
        "ttf"
    };
    Ok(FontFile {
        extension,
        bytes: plain,
    })
}

fn check_permission(face: &Face, subsetting: bool) -> Result<(), ToolError> {
    if face.permissions() == Some(Permissions::Restricted) {
        return Err(ToolError::Settings(
            "The font's embedding flag forbids conversion".into(),
        ));
    }
    if subsetting && !face.is_subsetting_allowed() {
        return Err(ToolError::Settings(
            "The font's embedding flag forbids subsetting".into(),
        ));
    }
    Ok(())
}

pub struct Subset {
    pub file: FontFile,
    pub kept: usize,
    pub missing: String,
}

pub fn subset_font(bytes: &[u8], text: &str, to_woff2: bool) -> Result<Subset, ToolError> {
    let plain = unwrap_font(bytes)?;
    let face = Face::parse(&plain, 0).map_err(damaged)?;
    check_permission(&face, true)?;
    let wanted: BTreeSet<char> = text.chars().filter(|char| !char.is_control()).collect();
    let mut glyphs = BTreeSet::from([0]);
    let mut missing = String::new();
    for &character in &wanted {
        match face.glyph_index(character) {
            Some(glyph) => {
                glyphs.insert(glyph.0);
            }
            None => missing.push(character),
        }
    }
    if glyphs.len() == 1 {
        return Err(ToolError::Settings(
            "The font has none of these characters".into(),
        ));
    }
    let font = ReadScope::new(&plain).read::<FontData>().map_err(damaged)?;
    let provider = font.table_provider(0).map_err(damaged)?;
    let glyphs: Vec<u16> = glyphs.into_iter().collect();
    let profile = SubsetProfile::Custom(vec![
        tag::CMAP,
        tag::HEAD,
        tag::HHEA,
        tag::HMTX,
        tag::MAXP,
        tag::NAME,
        tag::OS_2,
        tag::POST,
        tag::CVT,
        tag::FPGM,
        tag::PREP,
    ]);
    let small = subset(&provider, &glyphs, &profile, CmapTarget::Unicode).map_err(damaged)?;
    Ok(Subset {
        file: pack(small, to_woff2)?,
        kept: wanted.len() - missing.chars().count(),
        missing,
    })
}

pub fn inspect_font(bytes: &[u8]) -> Result<Vec<(String, String)>, ToolError> {
    let plain = unwrap_font(bytes)?;
    let face = Face::parse(&plain, 0).map_err(damaged)?;
    let named = |id: u16| {
        face.names()
            .into_iter()
            .filter(|name| name.name_id == id)
            .find_map(|name| name.to_string())
            .unwrap_or_default()
    };
    let mut rows = [
        ("Family", name_id::FAMILY),
        ("Style", name_id::SUBFAMILY),
        ("Full name", name_id::FULL_NAME),
        ("Version", name_id::VERSION),
        ("Designer", name_id::DESIGNER),
        ("Manufacturer", name_id::MANUFACTURER),
        ("Copyright", name_id::COPYRIGHT_NOTICE),
        ("Licence", name_id::LICENSE),
        ("Licence link", name_id::LICENSE_URL),
    ]
    .map(|(label, id)| (label.to_owned(), named(id)))
    .into_iter()
    .filter(|(_, value)| !value.is_empty())
    .collect::<Vec<_>>();
    let axes: Vec<String> = face
        .variation_axes()
        .into_iter()
        .map(|axis| format!("{} {} to {}", axis.tag, axis.min_value, axis.max_value))
        .collect();
    let mut features = BTreeSet::new();
    for table in [face.tables().gsub, face.tables().gpos]
        .into_iter()
        .flatten()
    {
        features.extend(
            table
                .features
                .into_iter()
                .map(|feature| feature.tag.to_string()),
        );
    }
    let embedding = match face.permissions() {
        Some(Permissions::Installable) => "Allowed",
        Some(Permissions::Restricted) => "Forbidden",
        Some(Permissions::PreviewAndPrint) => "Preview and print only",
        Some(Permissions::Editable) => "Editable documents",
        None => "Not stated",
    };
    let subsetting = if face.is_subsetting_allowed() {
        "Allowed"
    } else {
        "Forbidden"
    };
    rows.extend(
        [
            ("Weight", face.weight().to_number().to_string()),
            ("Glyphs", face.number_of_glyphs().to_string()),
            ("Units per em", face.units_per_em().to_string()),
            ("Embedding", embedding.to_owned()),
            ("Subsetting", subsetting.to_owned()),
            ("Variable axes", axes.join(", ")),
            (
                "Layout features",
                features.into_iter().collect::<Vec<_>>().join(", "),
            ),
        ]
        .map(|(label, value)| (label.to_owned(), value)),
    );
    Ok(rows)
}

pub fn find_characters(query: &str) -> Vec<(u32, String)> {
    let words: Vec<String> = query.split_whitespace().map(str::to_uppercase).collect();
    let named = |character: char| {
        Some((
            character as u32,
            unicode_names2::name(character)?.to_string(),
        ))
    };
    let typed = query.chars().next().filter(|_| query.chars().count() == 1);
    let code = query
        .trim()
        .to_uppercase()
        .strip_prefix("U+")
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
        .and_then(char::from_u32);
    if let Some(character) = typed.or(code) {
        return named(character).into_iter().collect();
    }
    if words.is_empty() {
        return Vec::new();
    }
    (' '..=char::MAX)
        .filter_map(named)
        .filter(|(_, name)| words.iter().all(|word| name.contains(word.as_str())))
        .take(MAX_FOUND)
        .collect()
}
