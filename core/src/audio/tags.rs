use super::damaged;
use crate::output;
use crate::tool::ToolError;
use lofty::config::WriteOptions;
use lofty::file::TaggedFileExt;
use lofty::tag::{ItemKey, Tag, TagExt};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

pub type Tags = BTreeMap<String, String>;

const FIELDS: [(&str, ItemKey); 8] = [
    ("title", ItemKey::TrackTitle),
    ("artist", ItemKey::TrackArtist),
    ("album", ItemKey::AlbumTitle),
    ("albumArtist", ItemKey::AlbumArtist),
    ("date", ItemKey::RecordingDate),
    ("track", ItemKey::TrackNumber),
    ("genre", ItemKey::Genre),
    ("comment", ItemKey::Comment),
];
const OUTDATED: [ItemKey; 6] = [
    ItemKey::EncoderSettings,
    ItemKey::EncoderSoftware,
    ItemKey::ReplayGainAlbumGain,
    ItemKey::ReplayGainAlbumPeak,
    ItemKey::ReplayGainTrackGain,
    ItemKey::ReplayGainTrackPeak,
];

fn read(path: &Path) -> Result<Option<Tag>, ToolError> {
    let file = lofty::read_from_path(path).map_err(damaged)?;
    Ok(file.primary_tag().or(file.first_tag()).cloned())
}

pub fn read_tags(path: &Path) -> Result<Tags, ToolError> {
    let Some(tag) = read(path)? else {
        return Ok(Tags::new());
    };
    Ok(FIELDS
        .iter()
        .filter_map(|(name, key)| Some(((*name).to_owned(), tag.get_string(*key)?.to_owned())))
        .collect())
}

pub fn write_tags(path: &Path, changes: &Tags) -> Result<PathBuf, ToolError> {
    let kind = lofty::read_from_path(path)
        .map_err(damaged)?
        .primary_tag_type();
    let mut tag = read(path)?.unwrap_or_else(|| Tag::new(kind));
    tag.re_map(kind);
    for (name, key) in FIELDS {
        match changes.get(name).map(|value| value.trim()) {
            Some("") => tag.remove_key(key),
            Some(value) => {
                tag.insert_text(key, value.to_owned());
            }
            None => {}
        }
    }
    let (mut copy, output) = output::create_like_named(path)?;
    let written = File::open(path)
        .and_then(|mut source| io::copy(&mut source, &mut copy))
        .map_err(ToolError::from)
        .and_then(|_| {
            drop(copy);
            tag.save_to_path(&output, WriteOptions::default())
                .map_err(damaged)
        });
    if let Err(error) = written {
        fs::remove_file(&output)?;
        return Err(error);
    }
    Ok(output)
}

fn tag_for(from: &Path, to: &Path) -> Option<Tag> {
    let mut tag = read(from).ok()??;
    for key in OUTDATED {
        tag.remove_key(key);
    }
    tag.re_map(lofty::read_from_path(to).ok()?.primary_tag_type());
    Some(tag)
}

pub fn copy_tags(from: &Path, to: &Path) -> Result<(), ToolError> {
    let Some(tag) = tag_for(from, to) else {
        return Ok(());
    };
    let before = fs::metadata(to)?.len();
    match tag.save_to_path(to, WriteOptions::default()) {
        Err(error) if fs::metadata(to)?.len() != before => Err(damaged(error)),
        _ => Ok(()),
    }
}
