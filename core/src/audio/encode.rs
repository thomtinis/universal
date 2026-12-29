use super::{Format, Spec, damaged, ogg_opus, refuse, windows_media};
use crate::tool::ToolError;
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::num::{NonZeroU8, NonZeroU32};
use std::path::Path;
use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoder, VorbisEncoderBuilder};

const MAX_DATA_BYTES: u64 = u32::MAX as u64 - 1_000;
const MP3_RATES: &[u32] = &[32_000, 44_100, 48_000];
const COMMON_RATES: &[u32] = &[44_100, 48_000];
const LOSSLESS_RATES: &[u32] = &[44_100, 48_000, 88_200, 96_000];

#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub format: Format,
    pub spec: Spec,
    pub kilobits: u32,
}

impl Format {
    pub fn is_lossless(self) -> bool {
        matches!(self, Self::Wav | Self::Aiff | Self::Flac | Self::Alac)
    }

    fn rates(self) -> &'static [u32] {
        match self {
            Self::Mp3 => MP3_RATES,
            Self::Aac | Self::M4a | Self::Wma => COMMON_RATES,
            Self::Flac | Self::Alac => LOSSLESS_RATES,
            Self::Opus => &[ogg_opus::RATE],
            Self::Wav | Self::Aiff | Self::Ogg => &[],
        }
    }
}

impl Settings {
    pub fn new(
        format: Format,
        source: Spec,
        rate: Option<u32>,
        kilobits: Option<u32>,
    ) -> Result<Self, ToolError> {
        let allowed = format.rates();
        let rate = match rate {
            Some(rate) if !allowed.is_empty() && !allowed.contains(&rate) => {
                let list: Vec<String> = allowed.iter().map(u32::to_string).collect();
                return Err(refuse(format!(
                    "{format:?} files can have these sample rates: {}",
                    list.join(", ")
                )));
            }
            Some(rate) => rate,
            None => allowed
                .iter()
                .copied()
                .find(|&rate| rate >= source.rate)
                .or(allowed.last().copied())
                .unwrap_or(source.rate),
        };
        let channels = if matches!(format, Format::Wav | Format::Aiff) {
            source.channels
        } else {
            source.channels.min(2)
        };
        let bits = if format.is_lossless() && source.bits > 16 {
            24
        } else {
            16
        };
        let kilobits = kilobits.unwrap_or(if format == Format::Opus { 128 } else { 192 });
        if !(16..=512).contains(&kilobits) {
            return Err(refuse("The bitrate must be from 16 to 512 kbit/s"));
        }
        Ok(Self {
            format,
            spec: Spec::new(rate, channels, bits)?,
            kilobits,
        })
    }
}

pub fn to_integers(samples: &[f32], bits: u32, big_endian: bool) -> Vec<u8> {
    let scale = f64::from(1u32 << (bits - 1));
    let size = bits as usize / 8;
    let mut bytes = Vec::with_capacity(samples.len() * size);
    for sample in samples {
        let value = (f64::from(*sample) * scale)
            .round()
            .clamp(-scale, scale - 1.0) as i32;
        if big_endian {
            bytes.extend_from_slice(&value.to_be_bytes()[4 - size..]);
        } else {
            bytes.extend_from_slice(&value.to_le_bytes()[..size]);
        }
    }
    bytes
}

pub enum Encoder {
    Plain(Plain),
    Vorbis(Box<VorbisEncoder<BufWriter<File>>>, usize),
    Opus(Box<ogg_opus::Writer>),
    Windows(Box<windows_media::Writer>),
}

impl Encoder {
    pub fn new(file: File, path: &Path, settings: Settings) -> Result<Self, ToolError> {
        let spec = settings.spec;
        Ok(match settings.format {
            Format::Wav | Format::Aiff => {
                Self::Plain(Plain::new(file, spec, settings.format == Format::Aiff)?)
            }
            Format::Ogg => {
                let invalid = || refuse("This sample rate is not supported");
                let rate = NonZeroU32::new(spec.rate).ok_or_else(invalid)?;
                let channels = NonZeroU8::new(spec.channels as u8).ok_or_else(invalid)?;
                let target_bitrate =
                    NonZeroU32::new(settings.kilobits * 1000).ok_or_else(invalid)?;
                let encoder = VorbisEncoderBuilder::new_with_serial(
                    rate,
                    channels,
                    BufWriter::new(file),
                    1,
                )
                    .bitrate_management_strategy(VorbisBitrateManagementStrategy::Vbr {
                        target_bitrate,
                    })
                    .build()
                    .map_err(|_| refuse("OGG does not support this bitrate for this sample rate and number of channels"))?;
                Self::Vorbis(Box::new(encoder), spec.channels)
            }
            Format::Opus => Self::Opus(Box::new(ogg_opus::Writer::new(
                file,
                spec,
                settings.kilobits,
            )?)),
            _ => {
                drop(file);
                Self::Windows(Box::new(windows_media::Writer::new(path, &settings)?))
            }
        })
    }

    pub fn write(&mut self, samples: &[f32]) -> Result<(), ToolError> {
        match self {
            Self::Plain(writer) => writer.write(samples),
            Self::Vorbis(encoder, channels) => {
                let planes: Vec<Vec<f32>> = (0..*channels)
                    .map(|channel| {
                        samples[channel..]
                            .iter()
                            .step_by(*channels)
                            .copied()
                            .collect()
                    })
                    .collect();
                encoder.encode_audio_block(planes).map_err(damaged)
            }
            Self::Opus(writer) => writer.write(samples),
            Self::Windows(writer) => writer.write(samples),
        }
    }

    pub fn finish(self) -> Result<(), ToolError> {
        match self {
            Self::Plain(writer) => writer.finish(),
            Self::Vorbis(encoder, _) => {
                let file = encoder.finish().map_err(damaged)?;
                file.into_inner().map_err(|error| error.into_error())?;
                Ok(())
            }
            Self::Opus(writer) => writer.finish(),
            Self::Windows(writer) => writer.finish(),
        }
    }
}

pub struct Plain {
    file: BufWriter<File>,
    spec: Spec,
    aiff: bool,
    bytes: u64,
}

impl Plain {
    fn new(file: File, spec: Spec, aiff: bool) -> Result<Self, ToolError> {
        let mut writer = Self {
            file: BufWriter::new(file),
            spec,
            aiff,
            bytes: 0,
        };
        let head = writer.head();
        writer.file.write_all(&head)?;
        Ok(writer)
    }

    fn head(&self) -> Vec<u8> {
        let block = self.spec.channels as u32 * self.spec.bits / 8;
        let data = self.bytes as u32;
        let padded = data + data % 2;
        let mut head = Vec::new();
        if self.aiff {
            head.extend(b"FORM");
            head.extend((padded + 46).to_be_bytes());
            head.extend(b"AIFFCOMM\0\0\0\x12");
            head.extend((self.spec.channels as u16).to_be_bytes());
            head.extend((data / block).to_be_bytes());
            head.extend((self.spec.bits as u16).to_be_bytes());
            let shift = self.spec.rate.leading_zeros();
            head.extend((16_383 + 31 - shift as u16).to_be_bytes());
            head.extend((self.spec.rate << shift).to_be_bytes());
            head.extend([0; 4]);
            head.extend(b"SSND");
            head.extend((data + 8).to_be_bytes());
            head.extend([0; 8]);
        } else {
            head.extend(b"RIFF");
            head.extend((padded + 36).to_le_bytes());
            head.extend(b"WAVEfmt \x10\0\0\0\x01\0");
            head.extend((self.spec.channels as u16).to_le_bytes());
            head.extend(self.spec.rate.to_le_bytes());
            head.extend((block * self.spec.rate).to_le_bytes());
            head.extend((block as u16).to_le_bytes());
            head.extend((self.spec.bits as u16).to_le_bytes());
            head.extend(b"data");
            head.extend(data.to_le_bytes());
        }
        head
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), ToolError> {
        let bytes = to_integers(samples, self.spec.bits, self.aiff);
        self.bytes += bytes.len() as u64;
        if self.bytes > MAX_DATA_BYTES {
            return Err(refuse(
                "WAV and AIFF files cannot be larger than 4 GB. Choose FLAC",
            ));
        }
        Ok(self.file.write_all(&bytes)?)
    }

    fn finish(mut self) -> Result<(), ToolError> {
        if !self.bytes.is_multiple_of(2) {
            self.file.write_all(&[0])?;
        }
        let head = self.head();
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&head)?;
        Ok(self.file.flush()?)
    }
}
