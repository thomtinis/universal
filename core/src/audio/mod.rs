mod decode;
mod effects;
mod encode;
mod ogg_opus;
mod resample;
mod stretch;
pub mod tags;
mod windows_media;

use crate::output;
use crate::tool::{ToolError, stop_if_cancelled};
use effects::{Loudness, Stage, build};
use encode::{Encoder, Settings};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub use tags::{Tags, read_tags, write_tags};

const MAX_CHANNELS: usize = 8;
const RATES: std::ops::RangeInclusive<u32> = 4_000..=384_000;
const PEAK_CEILING: f64 = -1.0;
const LOUDEST_SAMPLE: f32 = 1e6;
const PIECE_SAMPLES: usize = 84_000;
const MAX_PARTS: usize = 999;
const PEAKS_PER_SECOND: u32 = 100;
const SHOWN_PEAKS: usize = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spec {
    pub rate: u32,
    pub channels: usize,
    pub bits: u32,
}

impl Spec {
    fn new(rate: u32, channels: usize, bits: u32) -> Result<Self, ToolError> {
        if !RATES.contains(&rate) || !(1..=MAX_CHANNELS).contains(&channels) {
            return Err(refuse(
                "This sample rate or number of channels is not supported",
            ));
        }
        Ok(Self {
            rate,
            channels,
            bits,
        })
    }

    fn frames(&self, seconds: f64) -> usize {
        (seconds.max(0.0) * f64::from(self.rate)).round() as usize
    }
}

trait Source {
    fn spec(&self) -> Spec;
    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, ToolError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Mp3,
    Wav,
    Flac,
    Aac,
    Ogg,
    Opus,
    M4a,
    Aiff,
    Wma,
    Alac,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::Aac => "aac",
            Self::Ogg => "ogg",
            Self::Opus => "opus",
            Self::M4a | Self::Alac => "m4a",
            Self::Aiff => "aiff",
            Self::Wma => "wma",
        }
    }

    fn of_file(path: &Path) -> Self {
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default()
            .to_lowercase();
        match extension.as_str() {
            "mp3" => Self::Mp3,
            "flac" => Self::Flac,
            "aac" => Self::Aac,
            "ogg" | "oga" => Self::Ogg,
            "opus" => Self::Opus,
            "m4a" | "mp4" => Self::M4a,
            "aif" | "aiff" => Self::Aiff,
            "wma" => Self::Wma,
            _ => Self::Wav,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Effect {
    Trim { start: f64, end: Option<f64> },
    Gain { decibels: f64 },
    Peak { decibels: f64 },
    Loudness { lufs: f64 },
    FadeIn { seconds: f64 },
    FadeOut { seconds: f64 },
    Silence { decibels: f64, keep: f64 },
    Speed { factor: f64 },
    Pitch { semitones: f64 },
    Compress { decibels: f64, ratio: f64 },
    Denoise,
    Mono,
    Stereo,
    Pick { channel: usize },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Output {
    pub format: Option<Format>,
    pub kilobits: Option<u32>,
    pub rate: Option<u32>,
    pub suffix: String,
    #[serde(default)]
    pub every: Option<f64>,
    #[serde(default)]
    pub cuts: Vec<f64>,
}

fn refuse(reason: impl Into<String>) -> ToolError {
    ToolError::Audio(reason.into())
}

fn damaged(error: impl std::fmt::Display) -> ToolError {
    ToolError::Audio(error.to_string())
}

struct Chain {
    stages: Vec<Box<dyn Stage>>,
    spec: Spec,
}

impl Chain {
    fn new(mut spec: Spec, effects: &[Effect]) -> Result<Self, ToolError> {
        let mut stages = Vec::new();
        for effect in effects {
            let (stage, next) = build(effect, spec)?;
            stages.push(stage);
            spec = next;
        }
        Ok(Self { stages, spec })
    }

    fn convert(&mut self, target: Spec) {
        if target.channels != self.spec.channels {
            let (stage, spec) = effects::remix(self.spec, target.channels);
            self.stages.push(stage);
            self.spec = spec;
        }
        if target.rate != self.spec.rate {
            let ratio = f64::from(self.spec.rate) / f64::from(target.rate);
            let stage = resample::Resampler::new(ratio, self.spec.channels);
            self.stages.push(Box::new(stage));
        }
        self.spec = target;
    }

    fn pass(&mut self, from: usize, mut samples: Vec<f32>) -> Vec<f32> {
        for stage in &mut self.stages[from..] {
            let mut next = Vec::with_capacity(samples.len());
            stage.feed(&samples, &mut next);
            samples = next;
        }
        samples
    }

    fn finished(&self) -> bool {
        self.stages.iter().any(|stage| stage.finished())
    }

    fn run(
        mut self,
        source: &mut dyn Source,
        cancel: &AtomicBool,
        sink: &mut dyn FnMut(&[f32]) -> Result<(), ToolError>,
    ) -> Result<(), ToolError> {
        let mut samples = Vec::new();
        while !self.finished() {
            stop_if_cancelled(cancel)?;
            samples.clear();
            if !source.read(&mut samples)? {
                break;
            }
            for sample in &mut samples {
                *sample = if sample.is_nan() {
                    0.0
                } else {
                    sample.clamp(-LOUDEST_SAMPLE, LOUDEST_SAMPLE)
                };
            }
            let made = self.pass(0, std::mem::take(&mut samples));
            sink(&made)?;
        }
        for index in 0..self.stages.len() {
            stop_if_cancelled(cancel)?;
            let mut rest = Vec::new();
            self.stages[index].end(&mut rest);
            for piece in rest.chunks(PIECE_SAMPLES) {
                stop_if_cancelled(cancel)?;
                let made = self.pass(index + 1, piece.to_vec());
                sink(&made)?;
            }
        }
        Ok(())
    }
}

fn settle(path: &Path, effects: &[Effect], cancel: &AtomicBool) -> Result<Vec<Effect>, ToolError> {
    let mut settled: Vec<Effect> = Vec::new();
    for effect in effects {
        let next = match effect {
            Effect::Peak { decibels } => {
                let found = measure(path, &settled, cancel)?;
                Effect::Gain {
                    decibels: decibels - found.peak,
                }
            }
            Effect::Loudness { lufs } => {
                let found = measure(path, &settled, cancel)?;
                Effect::Gain {
                    decibels: (lufs - found.lufs).min(PEAK_CEILING - found.peak),
                }
            }
            other => other.clone(),
        };
        settled.push(next);
    }
    Ok(settled)
}

struct Measured {
    peak: f64,
    lufs: f64,
}

fn measure(path: &Path, effects: &[Effect], cancel: &AtomicBool) -> Result<Measured, ToolError> {
    let mut source = decode::open(path)?;
    let chain = Chain::new(source.spec(), effects)?;
    let mut loudness = Loudness::new(chain.spec)?;
    chain.run(source.as_mut(), cancel, &mut |samples| {
        loudness.feed(samples)
    })?;
    let (peak, lufs) = loudness.result()?;
    if !peak.is_finite() || !lufs.is_finite() {
        return Err(refuse("The recording is silent or too short to measure"));
    }
    Ok(Measured { peak, lufs })
}

struct Parts<'a> {
    folder: &'a Path,
    stem: OsString,
    settings: Settings,
    cuts: Vec<usize>,
    every: Option<usize>,
    done: usize,
    encoder: Option<Encoder>,
    paths: Vec<PathBuf>,
}

impl Drop for Parts<'_> {
    fn drop(&mut self) {
        self.encoder = None;
        for path in &self.paths {
            let _ = fs::remove_file(path);
        }
    }
}

impl Parts<'_> {
    fn splits(&self) -> bool {
        self.every.is_some() || !self.cuts.is_empty()
    }

    fn room(&self) -> Option<usize> {
        match self.every {
            Some(every) => Some(every - self.done % every),
            None => self
                .cuts
                .iter()
                .find(|&&cut| cut > self.done)
                .map(|cut| cut - self.done),
        }
    }

    fn open(&mut self) -> Result<(), ToolError> {
        if self.paths.len() == MAX_PARTS {
            return Err(refuse(format!(
                "This would make more than {MAX_PARTS} files"
            )));
        }
        let mut stem = self.stem.clone();
        if self.splits() {
            stem.push(format!("-{:03}", self.paths.len() + 1));
        }
        let extension = self.settings.format.extension();
        let (file, path) = output::create_unused(self.folder, &stem, extension)?;
        self.paths.push(path.clone());
        self.encoder = Some(Encoder::new(file, &path, self.settings)?);
        Ok(())
    }

    fn close(&mut self) -> Result<(), ToolError> {
        match self.encoder.take() {
            Some(encoder) => encoder.finish(),
            None => Ok(()),
        }
    }

    fn write(&mut self, mut samples: &[f32]) -> Result<(), ToolError> {
        let channels = self.settings.spec.channels;
        while !samples.is_empty() {
            if self.encoder.is_none() {
                self.open()?;
            }
            let frames = samples.len() / channels;
            let room = self.room();
            let taken = room.map_or(frames, |room| room.min(frames));
            let (now, later) = samples.split_at(taken * channels);
            if let Some(encoder) = &mut self.encoder {
                encoder.write(now)?;
            }
            self.done += taken;
            if room == Some(taken) {
                self.close()?;
            }
            samples = later;
        }
        Ok(())
    }
}

pub fn process(
    inputs: &[PathBuf],
    effects: &[Effect],
    output: &Output,
    cancel: &AtomicBool,
) -> Result<Vec<PathBuf>, ToolError> {
    let first = inputs
        .first()
        .ok_or_else(|| ToolError::Settings("Choose a file first".into()))?;
    let format = output.format.unwrap_or_else(|| Format::of_file(first));
    let plans = inputs
        .iter()
        .map(|path| settle(path, effects, cancel))
        .collect::<Result<Vec<_>, _>>()?;
    let start = Chain::new(decode::open(first)?.spec(), &plans[0])?.spec;
    let settings = Settings::new(format, start, output.rate, output.kilobits)?;
    let spec = settings.spec;
    if output.every.is_some_and(|every| spec.frames(every) == 0) {
        return Err(refuse("Each part must be longer than zero seconds"));
    }
    let mut stem = first.file_stem().unwrap_or_default().to_owned();
    stem.push(&output.suffix);
    let mut cuts: Vec<usize> = output.cuts.iter().map(|&cut| spec.frames(cut)).collect();
    cuts.sort_unstable();
    let mut parts = Parts {
        folder: first.parent().unwrap_or(first),
        stem,
        settings,
        cuts,
        every: output.every.map(|every| spec.frames(every)),
        done: 0,
        encoder: None,
        paths: Vec::new(),
    };
    let mut work = || -> Result<(), ToolError> {
        for (path, effects) in inputs.iter().zip(&plans) {
            let mut source = decode::open(path)?;
            let mut chain = Chain::new(source.spec(), effects)?;
            chain.convert(spec);
            chain.run(source.as_mut(), cancel, &mut |samples| parts.write(samples))?;
        }
        parts.close()?;
        if parts.paths.is_empty() {
            return Err(refuse("Nothing would be left of this recording"));
        }
        for path in &parts.paths {
            tags::copy_tags(first, path)?;
        }
        Ok(())
    };
    work()?;
    Ok(std::mem::take(&mut parts.paths))
}

#[derive(Serialize)]
pub struct Waveform {
    pub seconds: f64,
    pub rate: u32,
    pub channels: usize,
    pub bits: u32,
    pub peak: f64,
    pub lufs: Option<f64>,
    pub peaks: Vec<f32>,
}

pub fn waveform(path: &Path, cancel: &AtomicBool) -> Result<Waveform, ToolError> {
    let mut source = decode::open(path)?;
    let spec = source.spec();
    let block = (spec.rate / PEAKS_PER_SECOND) as usize * spec.channels;
    let mut loudness = Loudness::new(spec)?;
    let (mut peaks, mut count, mut highest) = (Vec::new(), 0usize, 0f32);
    let chain = Chain::new(spec, &[])?;
    chain.run(source.as_mut(), cancel, &mut |samples| {
        for sample in samples {
            highest = highest.max(sample.abs());
            count += 1;
            if count.is_multiple_of(block) {
                peaks.push(std::mem::take(&mut highest));
            }
        }
        loudness.feed(samples)
    })?;
    peaks.push(highest);
    let size = peaks.len().div_ceil(SHOWN_PEAKS);
    let (peak, lufs) = loudness.result()?;
    Ok(Waveform {
        seconds: (count / spec.channels) as f64 / f64::from(spec.rate),
        rate: spec.rate,
        channels: spec.channels,
        bits: spec.bits,
        peak: peak.max(-120.0),
        lufs: lufs.is_finite().then_some(lufs),
        peaks: peaks
            .chunks(size)
            .map(|chunk| chunk.iter().copied().fold(0.0, f32::max))
            .collect(),
    })
}
