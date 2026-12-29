use super::encode::{Settings, to_integers};
use super::{Format, Source, Spec, refuse};
use crate::tool::ToolError;
use crate::windows_codec::ComSession;
use std::path::Path;
use std::ptr::null_mut;
use std::slice;
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaType, IMFSample, IMFSinkWriter, IMFSourceReader, MF_MT_AAC_PAYLOAD_TYPE,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READERF_ERROR, MF_TRANSCODE_CONTAINERTYPE, MF_VERSION, MFAudioFormat_AAC,
    MFAudioFormat_ALAC, MFAudioFormat_FLAC, MFAudioFormat_Float, MFAudioFormat_MP3,
    MFAudioFormat_PCM, MFAudioFormat_WMAudioV8, MFCreateAttributes, MFCreateMediaType,
    MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL, MFCreateSourceReaderFromURL,
    MFMediaType_Audio, MFSTARTUP_LITE, MFShutdown, MFStartup, MFT_ENUM_FLAG_ALL,
    MFTranscodeContainerType_ADTS, MFTranscodeContainerType_ASF, MFTranscodeContainerType_FLAC,
    MFTranscodeContainerType_MP3, MFTranscodeContainerType_MPEG4,
    MFTranscodeGetAudioOutputAvailableTypes,
};
use windows::core::{Error, GUID, HSTRING, Interface, Result};

const FIRST_AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
const TICKS_PER_SECOND: u64 = 10_000_000;

fn explain(error: Error) -> ToolError {
    refuse(format!("Windows reported: {}", error.message()))
}

struct Session {
    _com: ComSession,
}

impl Session {
    fn start() -> Result<Self> {
        let com = ComSession::start();
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) }?;
        Ok(Self { _com: com })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = unsafe { MFShutdown() };
    }
}

pub struct Reader {
    reader: IMFSourceReader,
    spec: Spec,
    _session: Session,
}

fn read_spec(reader: &IMFSourceReader) -> Result<(u32, u32)> {
    unsafe {
        let kind = reader.GetCurrentMediaType(FIRST_AUDIO)?;
        Ok((
            kind.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?,
            kind.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?,
        ))
    }
}

impl Reader {
    pub fn open(path: &Path) -> std::result::Result<Self, ToolError> {
        let missing = |_| refuse("Windows cannot open this file. It may be damaged");
        let session = Session::start().map_err(explain)?;
        let reader = Self::prepare(path).map_err(missing)?;
        let (rate, channels) = read_spec(&reader).map_err(missing)?;
        Ok(Self {
            reader,
            spec: Spec::new(rate, channels as usize, 16)?,
            _session: session,
        })
    }

    fn prepare(path: &Path) -> Result<IMFSourceReader> {
        unsafe {
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), None)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(FIRST_AUDIO, true)?;
            let kind = MFCreateMediaType()?;
            kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            kind.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
            reader.SetCurrentMediaType(FIRST_AUDIO, None, &kind)?;
            Ok(reader)
        }
    }

    fn next(&mut self) -> Result<(u32, Option<IMFSample>)> {
        let (mut flags, mut sample) = (0, None);
        unsafe {
            self.reader.ReadSample(
                FIRST_AUDIO,
                0,
                None,
                Some(&mut flags),
                None,
                Some(&mut sample),
            )?;
        }
        Ok((flags, sample))
    }
}

fn copy_samples(sample: &IMFSample, out: &mut Vec<f32>) -> Result<()> {
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut start, mut length) = (null_mut(), 0);
        buffer.Lock(&mut start, None, Some(&mut length))?;
        if !start.is_null() {
            let bytes = slice::from_raw_parts(start, length as usize);
            let values = bytes.as_chunks::<4>().0;
            out.extend(values.iter().map(|value| f32::from_le_bytes(*value)));
        }
        buffer.Unlock()
    }
}

impl Source for Reader {
    fn spec(&self) -> Spec {
        self.spec
    }

    fn read(&mut self, out: &mut Vec<f32>) -> std::result::Result<bool, ToolError> {
        loop {
            let (flags, sample) = self.next().map_err(explain)?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err(refuse(
                    "Windows cannot read the rest of this file. It may be damaged",
                ));
            }
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                let (rate, channels) = read_spec(&self.reader).map_err(explain)?;
                if (rate, channels as usize) != (self.spec.rate, self.spec.channels) {
                    return Err(refuse("The sound format changes in the middle of the file"));
                }
            }
            if let Some(sample) = sample {
                copy_samples(&sample, out).map_err(explain)?;
                return Ok(true);
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(false);
            }
        }
    }
}

pub struct Writer {
    writer: IMFSinkWriter,
    stream: u32,
    spec: Spec,
    frames: u64,
    _session: Session,
}

fn kinds(format: Format) -> Option<(GUID, GUID)> {
    Some(match format {
        Format::Mp3 => (MFAudioFormat_MP3, MFTranscodeContainerType_MP3),
        Format::Aac => (MFAudioFormat_AAC, MFTranscodeContainerType_ADTS),
        Format::M4a => (MFAudioFormat_AAC, MFTranscodeContainerType_MPEG4),
        Format::Alac => (MFAudioFormat_ALAC, MFTranscodeContainerType_MPEG4),
        Format::Flac => (MFAudioFormat_FLAC, MFTranscodeContainerType_FLAC),
        Format::Wma => (MFAudioFormat_WMAudioV8, MFTranscodeContainerType_ASF),
        Format::Wav | Format::Aiff | Format::Ogg | Format::Opus => return None,
    })
}

fn output_types(sound: &GUID) -> Result<Vec<IMFMediaType>> {
    unsafe {
        let found =
            MFTranscodeGetAudioOutputAvailableTypes(sound, MFT_ENUM_FLAG_ALL.0 as u32, None)?;
        (0..found.GetElementCount()?)
            .map(|index| found.GetElement(index)?.cast())
            .collect()
    }
}

fn number(kind: &IMFMediaType, key: &GUID) -> u32 {
    unsafe { kind.GetUINT32(key) }.unwrap_or(0)
}

fn choose_type(sound: &GUID, settings: &Settings) -> Result<Option<IMFMediaType>> {
    let spec = settings.spec;
    let wanted = settings.kilobits * 1000;
    Ok(output_types(sound)?
        .into_iter()
        .filter(|kind| {
            number(kind, &MF_MT_AUDIO_SAMPLES_PER_SECOND) == spec.rate
                && number(kind, &MF_MT_AUDIO_NUM_CHANNELS) as usize == spec.channels
                && number(kind, &MF_MT_AAC_PAYLOAD_TYPE) == 0
                && (!settings.format.is_lossless()
                    || number(kind, &MF_MT_AUDIO_BITS_PER_SAMPLE) == spec.bits)
        })
        .min_by_key(|kind| (number(kind, &MF_MT_AUDIO_AVG_BYTES_PER_SECOND) * 8).abs_diff(wanted)))
}

impl Writer {
    pub fn new(path: &Path, settings: &Settings) -> std::result::Result<Self, ToolError> {
        let spec = settings.spec;
        let (sound, container) =
            kinds(settings.format).ok_or_else(|| refuse("This format is not supported"))?;
        let session = Session::start().map_err(explain)?;
        let output = choose_type(&sound, settings)
            .map_err(|_| refuse("Windows has no encoder for this format"))?
            .ok_or_else(|| {
                refuse(format!(
                    "Windows cannot save this format with {} Hz and {} channels",
                    spec.rate, spec.channels
                ))
            })?;
        let (writer, stream) = Self::prepare(path, &container, &output, spec).map_err(explain)?;
        Ok(Self {
            writer,
            stream,
            spec,
            frames: 0,
            _session: session,
        })
    }

    fn prepare(
        path: &Path,
        container: &GUID,
        output: &IMFMediaType,
        spec: Spec,
    ) -> Result<(IMFSinkWriter, u32)> {
        let block = spec.channels as u32 * spec.bits / 8;
        unsafe {
            let mut options: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut options, 1)?;
            if let Some(options) = &options {
                options.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, container)?;
            }
            let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path), None, options.as_ref())?;
            let stream = writer.AddStream(output)?;
            let input = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            input.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            input.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, spec.rate)?;
            input.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, spec.channels as u32)?;
            input.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, spec.bits)?;
            input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, block)?;
            input.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, block * spec.rate)?;
            writer.SetInputMediaType(stream, &input, None)?;
            writer.BeginWriting()?;
            Ok((writer, stream))
        }
    }

    pub fn write(&mut self, samples: &[f32]) -> std::result::Result<(), ToolError> {
        let second = self.spec.rate as usize * self.spec.channels;
        samples
            .chunks(second)
            .try_for_each(|part| self.write_part(part))
            .map_err(explain)
    }

    fn write_part(&mut self, samples: &[f32]) -> Result<()> {
        let bytes = to_integers(samples, self.spec.bits, false);
        let rate = u64::from(self.spec.rate);
        let time = |frames: u64| (frames * TICKS_PER_SECOND / rate) as i64;
        let next = self.frames + (samples.len() / self.spec.channels) as u64;
        unsafe {
            let buffer = MFCreateMemoryBuffer(bytes.len() as u32)?;
            let mut start = null_mut();
            buffer.Lock(&mut start, None, None)?;
            start.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(bytes.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(time(self.frames))?;
            sample.SetSampleDuration(time(next) - time(self.frames))?;
            self.writer.WriteSample(self.stream, &sample)?;
        }
        self.frames = next;
        Ok(())
    }

    pub fn finish(self) -> std::result::Result<(), ToolError> {
        unsafe { self.writer.Finalize() }.map_err(explain)
    }
}
