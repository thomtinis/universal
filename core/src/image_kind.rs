use crate::tool::ToolError;
use serde::Deserialize;
use std::fs::File;
use std::io::Read;
use std::path::Path;

const HEADER_LENGTH: u64 = 64;
const TIFF_RAW_EXTENSIONS: [&str; 10] = [
    "dng", "cr2", "nef", "nrw", "arw", "sr2", "srw", "pef", "3fr", "iiq",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageKind {
    Png,
    Jpeg,
    Webp,
    Bmp,
    Tiff,
    Gif,
    Ico,
    Avif,
    Heic,
    Raw,
}

impl ImageKind {
    pub fn of_file(path: &Path) -> Result<Self, ToolError> {
        let mut header = Vec::new();
        File::open(path)?
            .take(HEADER_LENGTH)
            .read_to_end(&mut header)?;
        let kind = Self::of_header(&header).ok_or(ToolError::UnsupportedFile)?;
        Ok(if kind == Self::Tiff && has_raw_extension(path) {
            Self::Raw
        } else {
            kind
        })
    }

    fn of_header(header: &[u8]) -> Option<Self> {
        let brand = (header.get(4..8) == Some(b"ftyp"))
            .then(|| header.get(8..))
            .flatten();
        if let Some(brands) = brand {
            return Self::of_brands(brands);
        }
        const SIGNATURES: [(&[u8], ImageKind); 11] = [
            (b"\x89PNG\r\n\x1a\n", ImageKind::Png),
            (&[0xFF, 0xD8, 0xFF], ImageKind::Jpeg),
            (b"GIF87a", ImageKind::Gif),
            (b"GIF89a", ImageKind::Gif),
            (b"BM", ImageKind::Bmp),
            (&[0, 0, 1, 0], ImageKind::Ico),
            (b"II*\0", ImageKind::Tiff),
            (b"MM\0*", ImageKind::Tiff),
            (b"FUJIFILMCCD-RAW", ImageKind::Raw),
            (b"IIU\0", ImageKind::Raw),
            (b"IIRO", ImageKind::Raw),
        ];
        if header.starts_with(b"RIFF") && header.get(8..12) == Some(b"WEBP") {
            return Some(Self::Webp);
        }
        SIGNATURES
            .iter()
            .find(|(signature, _)| header.starts_with(signature))
            .map(|&(_, kind)| kind)
    }

    fn of_brands(brands: &[u8]) -> Option<Self> {
        brands
            .as_chunks::<4>()
            .0
            .iter()
            .find_map(|brand| match brand {
                b"avif" => Some(Self::Avif),
                b"heic" | b"heix" | b"heim" | b"heis" => Some(Self::Heic),
                b"crx " => Some(Self::Raw),
                _ => None,
            })
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
            Self::Tiff => "tiff",
            Self::Gif => "gif",
            Self::Ico => "ico",
            Self::Avif => "avif",
            Self::Heic => "heic",
            Self::Raw => "dng",
        }
    }

    pub fn can_be_written(self) -> bool {
        !matches!(self, Self::Gif | Self::Heic | Self::Raw)
    }

    pub fn is_lossy(self) -> bool {
        matches!(self, Self::Jpeg | Self::Webp | Self::Avif)
    }
}

fn has_raw_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            TIFF_RAW_EXTENSIONS
                .iter()
                .any(|raw| raw.eq_ignore_ascii_case(extension))
        })
}
