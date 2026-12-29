use super::{Source, Spec, damaged, ogg_opus, refuse, windows_media};
use crate::tool::ToolError;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;
use symphonia::core::codecs::audio::{
    AudioDecoder, AudioDecoderOptions, well_known::CODEC_ID_OPUS,
};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

const WMA_START: [u8; 8] = [0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11];
const MAX_DAMAGED_PACKETS: usize = 1_000;

enum Decoder {
    Common(Box<dyn AudioDecoder>),
    Opus(ogg_opus::Reader),
}

struct Decoded {
    format: Box<dyn FormatReader>,
    decoder: Decoder,
    track: u32,
    spec: Spec,
    waiting: Vec<f32>,
    damaged: usize,
}

pub fn open(path: &Path) -> Result<Box<dyn Source>, ToolError> {
    let mut start = Vec::new();
    File::open(path)?.take(8).read_to_end(&mut start)?;
    if start == WMA_START {
        return Ok(Box::new(windows_media::Reader::open(path)?));
    }
    Ok(Box::new(open_file(path)?))
}

fn open_file(path: &Path) -> Result<Decoded, ToolError> {
    let unknown = |_| refuse("The format is not supported or the file is damaged");
    let stream = MediaSourceStream::new(Box::new(File::open(path)?), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|extension| extension.to_str()) {
        hint.with_extension(extension);
    }
    let format = symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(unknown)?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| refuse("The file has no sound"))?;
    let parameters = track
        .codec_params
        .as_ref()
        .and_then(|parameters| parameters.audio())
        .ok_or_else(|| refuse("The file has no sound"))?;
    let decoder = if parameters.codec == CODEC_ID_OPUS {
        let head = parameters.extra_data.as_deref().unwrap_or_default();
        Decoder::Opus(ogg_opus::Reader::new(head)?)
    } else {
        let options = AudioDecoderOptions::default();
        let made = symphonia::default::get_codecs().make_audio_decoder(parameters, &options);
        Decoder::Common(made.map_err(unknown)?)
    };
    let bits = parameters.bits_per_sample.unwrap_or(16);
    let track = track.id;
    let mut decoded = Decoded {
        format,
        decoder,
        track,
        spec: Spec::new(48_000, 1, bits)?,
        waiting: Vec::new(),
        damaged: 0,
    };
    let mut waiting = Vec::new();
    let Some((rate, channels)) = decoded.next(&mut waiting)? else {
        return Err(refuse("The file has no sound"));
    };
    decoded.spec = Spec::new(rate, channels, bits)?;
    decoded.waiting = waiting;
    Ok(decoded)
}

impl Decoded {
    fn count_damage(&mut self) -> Result<(), ToolError> {
        self.damaged += 1;
        if self.damaged > MAX_DAMAGED_PACKETS {
            return Err(refuse("Too much of the file is damaged"));
        }
        Ok(())
    }

    fn next(&mut self, out: &mut Vec<f32>) -> Result<Option<(u32, usize)>, ToolError> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => return Ok(None),
                Err(Error::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof => {
                    return Ok(None);
                }
                Err(error) => return Err(damaged(error)),
            };
            if packet.track_id != self.track {
                continue;
            }
            let decoder = match &mut self.decoder {
                Decoder::Common(decoder) => decoder,
                Decoder::Opus(decoder) => {
                    let start = packet.trim_start.get() as usize;
                    let end = packet.trim_end.get() as usize;
                    if decoder.read(&packet.data, start, end, out) {
                        return Ok(Some((ogg_opus::RATE, decoder.channels())));
                    }
                    self.count_damage()?;
                    continue;
                }
            };
            match decoder.decode(&packet) {
                Ok(buffer) if buffer.frames() == 0 => {}
                Ok(buffer) => {
                    let spec = buffer.spec();
                    let found = (spec.rate(), spec.channels().count());
                    buffer.copy_to_vec_interleaved(out);
                    return Ok(Some(found));
                }
                Err(Error::DecodeError(_) | Error::IoError(_)) => {
                    self.count_damage()?;
                }
                Err(error) => return Err(damaged(error)),
            }
        }
    }
}

impl Source for Decoded {
    fn spec(&self) -> Spec {
        self.spec
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, ToolError> {
        if !self.waiting.is_empty() {
            out.append(&mut self.waiting);
            return Ok(true);
        }
        match self.next(out)? {
            None => Ok(false),
            Some(found) if found == (self.spec.rate, self.spec.channels) => Ok(true),
            Some(_) => Err(refuse("The sound format changes in the middle of the file")),
        }
    }
}
