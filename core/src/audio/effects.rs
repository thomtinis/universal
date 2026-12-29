use super::resample::Resampler;
use super::stretch::Stretcher;
use super::{Effect, Spec, damaged, refuse};
use crate::tool::ToolError;
use ebur128::{EbuR128, Mode};
use nnnoiseless::DenoiseState;
use std::collections::VecDeque;

const SILENCE_BLOCK_SECONDS: f64 = 0.01;
const ATTACK_SECONDS: f64 = 0.01;
const RELEASE_SECONDS: f64 = 0.15;
const SIDE_WEIGHT: f32 = std::f32::consts::FRAC_1_SQRT_2;
const DENOISE_RATE: u32 = 48_000;
const MAX_HELD_SAMPLES: usize = 1 << 26;
const MAX_FADE_SECONDS: f64 = 600.0;

pub trait Stage {
    fn feed(&mut self, input: &[f32], out: &mut Vec<f32>);
    fn end(&mut self, _out: &mut Vec<f32>) {}
    fn finished(&self) -> bool {
        false
    }
}

pub fn build(effect: &Effect, spec: Spec) -> Result<(Box<dyn Stage>, Spec), ToolError> {
    let within = |value: f64, low: f64, high: f64, what: &str| {
        if (low..=high).contains(&value) {
            Ok(value)
        } else {
            Err(ToolError::Settings(format!(
                "{what} must be from {low} to {high}"
            )))
        }
    };
    let stage: Box<dyn Stage> = match *effect {
        Effect::Trim { start, end } => {
            within(start, 0.0, 1e6, "The start")?;
            let end = end.map_or(usize::MAX, |end| spec.frames(end));
            let start = spec.frames(start);
            if end <= start {
                return Err(refuse("The end must be after the start"));
            }
            Box::new(Trim {
                start: start * spec.channels,
                end: end.saturating_mul(spec.channels),
                seen: 0,
            })
        }
        Effect::Gain { decibels } => Box::new(Gain {
            factor: from_decibels(within(decibels, -120.0, 120.0, "The volume")?),
        }),
        Effect::Peak { .. } | Effect::Loudness { .. } => {
            return Err(refuse("The volume was not measured"));
        }
        Effect::FadeIn { seconds } => Box::new(FadeIn {
            frames: spec.frames(within(seconds, 0.0, MAX_FADE_SECONDS, "The fade")?),
            channels: spec.channels,
            seen: 0,
        }),
        Effect::FadeOut { seconds } => {
            let frames = spec.frames(within(seconds, 0.0, MAX_FADE_SECONDS, "The fade")?);
            let size = frames * spec.channels;
            if size > MAX_HELD_SAMPLES {
                return Err(refuse(
                    "This fade out is too long for a recording of this quality",
                ));
            }
            Box::new(FadeOut {
                size,
                channels: spec.channels,
                held: VecDeque::new(),
            })
        }
        Effect::Silence { decibels, keep } => Box::new(Silence {
            limit: from_decibels(within(decibels, -90.0, 0.0, "The limit")?),
            block: spec.frames(SILENCE_BLOCK_SECONDS).max(1) * spec.channels,
            keep: spec.frames(within(keep, 0.0, 60.0, "The kept silence")?) * spec.channels,
            waiting: Vec::new(),
            quiet: Vec::new(),
        }),
        Effect::Speed { factor } => Box::new(Stretcher::new(
            within(factor, 0.25, 4.0, "The speed")?,
            spec,
        )),
        Effect::Pitch { semitones } => {
            let ratio = 2f64.powf(within(semitones, -24.0, 24.0, "The pitch")? / 12.0);
            Box::new(Pair(
                Box::new(Stretcher::new(1.0 / ratio, spec)),
                Box::new(Resampler::new(ratio, spec.channels)),
            ))
        }
        Effect::Compress { decibels, ratio } => {
            let speed = |seconds: f64| (-1.0 / (seconds * f64::from(spec.rate))).exp() as f32;
            Box::new(Compressor {
                limit: within(decibels, -60.0, 0.0, "The limit")? as f32,
                slope: 1.0 - 1.0 / within(ratio, 1.0, 20.0, "The ratio")? as f32,
                attack: speed(ATTACK_SECONDS),
                release: speed(RELEASE_SECONDS),
                channels: spec.channels,
                level: 0.0,
            })
        }
        Effect::Denoise => return Ok(denoise(spec)),
        Effect::Mono => return Ok(remix(spec, 1)),
        Effect::Stereo => return Ok(remix(spec, 2)),
        Effect::Pick { channel } => {
            if !(1..=spec.channels).contains(&channel) {
                return Err(refuse(format!(
                    "The recording has {} channels",
                    spec.channels
                )));
            }
            let mut weights = vec![0.0; spec.channels];
            weights[channel - 1] = 1.0;
            let stage = Remix {
                weights: vec![weights],
            };
            return Ok((
                Box::new(stage),
                Spec {
                    channels: 1,
                    ..spec
                },
            ));
        }
    };
    Ok((stage, spec))
}

fn from_decibels(decibels: f64) -> f32 {
    10f64.powf(decibels / 20.0) as f32
}

struct Pair(Box<dyn Stage>, Box<dyn Stage>);

impl Stage for Pair {
    fn feed(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let mut middle = Vec::new();
        self.0.feed(input, &mut middle);
        self.1.feed(&middle, out);
    }

    fn end(&mut self, out: &mut Vec<f32>) {
        let mut middle = Vec::new();
        self.0.end(&mut middle);
        self.1.feed(&middle, out);
        self.1.end(out);
    }
}

struct Trim {
    start: usize,
    end: usize,
    seen: usize,
}

impl Stage for Trim {
    fn feed(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let from = self.start.saturating_sub(self.seen).min(input.len());
        let to = self.end.saturating_sub(self.seen).min(input.len());
        out.extend_from_slice(&input[from..to.max(from)]);
        self.seen += input.len();
    }

    fn finished(&self) -> bool {
        self.seen >= self.end
    }
}

struct Gain {
    factor: f32,
}

impl Stage for Gain {
    fn feed(&mut self, input: &[f32], out: &mut Vec<f32>) {
        out.extend(input.iter().map(|sample| sample * self.factor));
    }
}

struct FadeIn {
    frames: usize,
    channels: usize,
    seen: usize,
}

impl Stage for FadeIn {
    fn feed(&mut self, input: &[f32], out: &mut Vec<f32>) {
        for frame in input.chunks_exact(self.channels) {
            let part = if self.seen < self.frames {
                self.seen as f32 / self.frames as f32
            } else {
                1.0
            };
            out.extend(frame.iter().map(|sample| sample * part));
            self.seen += 1;
        }
    }
}

struct FadeOut {
    size: usize,
    channels: usize,
    held: VecDeque<f32>,
}

impl Stage for FadeOut {
    fn feed(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.held.extend(input);
        let ready = self.held.len().saturating_sub(self.size);
        out.extend(self.held.drain(..ready));
    }

    fn end(&mut self, out: &mut Vec<f32>) {
        let frames = self.held.len() / self.channels;
        for (index, sample) in self.held.drain(..).enumerate() {
            let left = frames - 1 - index / self.channels;
            out.push(sample * left as f32 / frames as f32);
        }
    }
}

struct Silence {
    limit: f32,
    block: usize,
    keep: usize,
    waiting: Vec<f32>,
    quiet: Vec<f32>,
}

impl Silence {
    fn sort(&mut self, block: &[f32], out: &mut Vec<f32>) {
        if block.iter().all(|sample| sample.abs() < self.limit) {
            let room = self.keep.saturating_sub(self.quiet.len());
            self.quiet
                .extend_from_slice(&block[..room.min(block.len())]);
        } else {
            out.append(&mut self.quiet);
            out.extend_from_slice(block);
        }
    }
}

impl Stage for Silence {
    fn feed(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let mut waiting = std::mem::take(&mut self.waiting);
        waiting.extend_from_slice(input);
        let blocks = waiting.chunks_exact(self.block);
        self.waiting = blocks.remainder().to_vec();
        for block in blocks {
            self.sort(block, out);
        }
    }

    fn end(&mut self, out: &mut Vec<f32>) {
        let last = std::mem::take(&mut self.waiting);
        if !last.is_empty() {
            self.sort(&last, out);
        }
        out.append(&mut self.quiet);
    }
}

struct Compressor {
    limit: f32,
    slope: f32,
    attack: f32,
    release: f32,
    channels: usize,
    level: f32,
}

impl Stage for Compressor {
    fn feed(&mut self, input: &[f32], out: &mut Vec<f32>) {
        for frame in input.chunks_exact(self.channels) {
            let peak = frame
                .iter()
                .fold(0f32, |peak, sample| peak.max(sample.abs()));
            let speed = if peak > self.level {
                self.attack
            } else {
                self.release
            };
            self.level = peak + speed * (self.level - peak);
            let over = 20.0 * self.level.max(1e-9).log10() - self.limit;
            let gain = 10f32.powf(-over.max(0.0) * self.slope / 20.0);
            out.extend(frame.iter().map(|sample| sample * gain));
        }
    }
}

struct Remix {
    weights: Vec<Vec<f32>>,
}

pub fn remix(spec: Spec, channels: usize) -> (Box<dyn Stage>, Spec) {
    let side = |weights: &[(usize, f32)]| {
        let mut row = vec![0.0; spec.channels];
        for &(channel, weight) in weights
            .iter()
            .filter(|(channel, _)| *channel < spec.channels)
        {
            row[channel] = weight;
        }
        let total: f32 = row.iter().sum();
        row.iter().map(|weight| weight / total).collect::<Vec<_>>()
    };
    let weights = match (spec.channels, channels) {
        (_, 1) => vec![vec![1.0 / spec.channels as f32; spec.channels]],
        (1, _) => vec![vec![1.0]; channels],
        (_, 2) => vec![
            side(&[
                (0, 1.0),
                (2, SIDE_WEIGHT),
                (4, SIDE_WEIGHT),
                (6, SIDE_WEIGHT),
            ]),
            side(&[
                (1, 1.0),
                (2, SIDE_WEIGHT),
                (5, SIDE_WEIGHT),
                (7, SIDE_WEIGHT),
            ]),
        ],
        (_, wanted) => (0..wanted)
            .map(|channel| side(&[(channel.min(spec.channels - 1), 1.0)]))
            .collect(),
    };
    (Box::new(Remix { weights }), Spec { channels, ..spec })
}

impl Stage for Remix {
    fn feed(&mut self, input: &[f32], out: &mut Vec<f32>) {
        for frame in input.chunks_exact(self.weights[0].len()) {
            for weights in &self.weights {
                out.push(frame.iter().zip(weights).map(|(a, b)| a * b).sum());
            }
        }
    }
}

struct Denoise {
    states: Vec<Box<DenoiseState<'static>>>,
    waiting: Vec<f32>,
    skip: usize,
    received: usize,
    made: usize,
}

fn denoise(spec: Spec) -> (Box<dyn Stage>, Spec) {
    let stage = Denoise {
        states: (0..spec.channels).map(|_| DenoiseState::new()).collect(),
        waiting: Vec::new(),
        skip: DenoiseState::FRAME_SIZE * spec.channels,
        received: 0,
        made: 0,
    };
    if spec.rate == DENOISE_RATE {
        return (Box::new(stage), spec);
    }
    let ratio = f64::from(spec.rate) / f64::from(DENOISE_RATE);
    let first = Resampler::new(ratio, spec.channels);
    let spec = Spec {
        rate: DENOISE_RATE,
        ..spec
    };
    (Box::new(Pair(Box::new(first), Box::new(stage))), spec)
}

impl Denoise {
    fn make(&mut self, out: &mut Vec<f32>) {
        let channels = self.states.len();
        let size = DenoiseState::FRAME_SIZE * channels;
        let scale = f32::from(i16::MAX);
        while self.waiting.len() >= size {
            let frame: Vec<f32> = self.waiting.drain(..size).collect();
            let mut cleaned = vec![0.0; size];
            for (channel, state) in self.states.iter_mut().enumerate() {
                let input: Vec<f32> = frame[channel..]
                    .iter()
                    .step_by(channels)
                    .map(|sample| sample * scale)
                    .collect();
                let mut output = [0.0; DenoiseState::FRAME_SIZE];
                state.process_frame(&mut output, &input);
                for (place, sample) in cleaned[channel..].iter_mut().step_by(channels).zip(output) {
                    *place = sample / scale;
                }
            }
            let skipped = self.skip.min(size);
            self.skip -= skipped;
            self.made += size - skipped;
            out.extend_from_slice(&cleaned[skipped..]);
        }
    }
}

impl Stage for Denoise {
    fn feed(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.received += input.len();
        self.waiting.extend_from_slice(input);
        self.make(out);
    }

    fn end(&mut self, out: &mut Vec<f32>) {
        let size = DenoiseState::FRAME_SIZE * self.states.len();
        let missing = self.received - self.made;
        let before = out.len();
        self.waiting.resize(self.waiting.len() + 2 * size, 0.0);
        self.make(out);
        out.truncate(before + missing);
    }
}

pub struct Loudness {
    meter: EbuR128,
    channels: u32,
}

impl Loudness {
    pub fn new(spec: Spec) -> Result<Self, ToolError> {
        let channels = spec.channels as u32;
        let meter =
            EbuR128::new(channels, spec.rate, Mode::I | Mode::TRUE_PEAK).map_err(damaged)?;
        Ok(Self { meter, channels })
    }

    pub fn feed(&mut self, samples: &[f32]) -> Result<(), ToolError> {
        self.meter.add_frames_f32(samples).map_err(damaged)
    }

    pub fn result(&self) -> Result<(f64, f64), ToolError> {
        let mut peak = 0f64;
        for channel in 0..self.channels {
            peak = peak.max(self.meter.true_peak(channel).map_err(damaged)?);
        }
        let lufs = self.meter.loudness_global().map_err(damaged)?;
        Ok((20.0 * peak.log10(), lufs))
    }
}
