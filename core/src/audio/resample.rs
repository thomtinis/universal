use super::effects::Stage;
use std::f64::consts::PI;

const CROSSINGS: f64 = 32.0;
const PHASES: usize = 512;
const PASSBAND: f64 = 0.95;

pub struct Resampler {
    ratio: f64,
    channels: usize,
    half: usize,
    table: Vec<f32>,
    buffer: Vec<f32>,
    position: f64,
    received: usize,
    made: usize,
}

impl Resampler {
    pub fn new(ratio: f64, channels: usize) -> Self {
        let cutoff = PASSBAND / ratio.max(1.0);
        let half = (CROSSINGS / cutoff).ceil() as usize;
        let mut table = Vec::with_capacity((half + 1) * PHASES + 1);
        for step in 0..=(half + 1) * PHASES {
            let distance = step as f64 / PHASES as f64;
            let reach = (distance / half as f64).min(1.0);
            let window = 0.42 + 0.5 * (PI * reach).cos() + 0.08 * (2.0 * PI * reach).cos();
            let angle = PI * distance * cutoff;
            let sinc = if step == 0 { 1.0 } else { angle.sin() / angle };
            table.push((sinc * window * cutoff) as f32);
        }
        Self {
            ratio,
            channels,
            half,
            table,
            buffer: vec![0.0; half * channels],
            position: half as f64,
            received: 0,
            made: 0,
        }
    }

    fn weight(&self, distance: f64) -> f32 {
        let place = distance.abs() * PHASES as f64;
        let index = place as usize;
        let part = (place - index as f64) as f32;
        self.table[index] * (1.0 - part) + self.table[index + 1] * part
    }

    fn make(&mut self, out: &mut Vec<f32>, limit: usize) {
        let frames = self.buffer.len() / self.channels;
        while self.position as usize + self.half < frames && self.made < limit {
            let center = self.position as usize;
            let part = self.position - center as f64;
            let start = out.len();
            out.resize(start + self.channels, 0.0);
            for frame in center + 1 - self.half..=center + self.half {
                let weight = self.weight(frame as f64 - center as f64 - part);
                let samples = &self.buffer[frame * self.channels..][..self.channels];
                for (sum, sample) in out[start..].iter_mut().zip(samples) {
                    *sum += sample * weight;
                }
            }
            self.position += self.ratio;
            self.made += 1;
        }
        let unused = (self.position as usize)
            .saturating_sub(self.half)
            .min(frames);
        self.buffer.drain(..unused * self.channels);
        self.position -= unused as f64;
    }
}

impl Stage for Resampler {
    fn feed(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.received += input.len() / self.channels;
        self.buffer.extend_from_slice(input);
        self.make(out, usize::MAX);
    }

    fn end(&mut self, out: &mut Vec<f32>) {
        let silence = (self.half + self.ratio.ceil() as usize + 1) * self.channels;
        self.buffer.resize(self.buffer.len() + silence, 0.0);
        self.make(out, (self.received as f64 / self.ratio).round() as usize);
    }
}
