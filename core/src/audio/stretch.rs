use super::Spec;
use super::effects::Stage;

const HOP_SECONDS: f64 = 0.02;
const SEARCH_SECONDS: f64 = 0.012;
const COARSE: usize = 4;

pub struct Stretcher {
    factor: f64,
    channels: usize,
    hop: usize,
    search: usize,
    buffer: Vec<f32>,
    dropped: usize,
    position: f64,
    tail: Vec<f32>,
    received: usize,
    made: usize,
}

impl Stretcher {
    pub fn new(factor: f64, spec: Spec) -> Self {
        Self {
            factor,
            channels: spec.channels,
            hop: spec.frames(HOP_SECONDS).max(8),
            search: spec.frames(SEARCH_SECONDS).max(4),
            buffer: Vec::new(),
            dropped: 0,
            position: 0.0,
            tail: Vec::new(),
            received: 0,
            made: 0,
        }
    }

    fn likeness(&self, start: usize, step: usize) -> f32 {
        let piece = &self.buffer[start * self.channels..][..self.hop * self.channels];
        let (mut product, mut energy) = (0.0, 1e-9f32);
        let frames = piece
            .chunks_exact(self.channels)
            .zip(self.tail.chunks_exact(self.channels));
        for (frame, wanted) in frames.step_by(step) {
            let (a, b): (f32, f32) = (frame.iter().sum(), wanted.iter().sum());
            product += a * b;
            energy += a * a;
        }
        product / energy.sqrt()
    }

    fn best(&self, first: usize, last: usize, step: usize) -> usize {
        (first..=last)
            .step_by(step)
            .map(|start| (start, self.likeness(start, step)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(first, |(start, _)| start)
    }

    fn make(&mut self, out: &mut Vec<f32>) {
        loop {
            let target = self.position.round() as usize - self.dropped;
            let frames = self.buffer.len() / self.channels;
            if target + self.search + 2 * self.hop > frames {
                return;
            }
            let size = self.hop * self.channels;
            let start = if self.tail.is_empty() {
                target
            } else {
                let low = target.saturating_sub(self.search);
                let high = target + self.search;
                let near = self.best(low, high, COARSE);
                self.best(
                    near.saturating_sub(COARSE).max(low),
                    (near + COARSE).min(high),
                    1,
                )
            };
            let piece = &self.buffer[start * self.channels..][..2 * size];
            if self.tail.is_empty() {
                out.extend_from_slice(&piece[..size]);
            } else {
                for (index, (old, new)) in self.tail.iter().zip(piece).enumerate() {
                    let part = (index / self.channels) as f32 / self.hop as f32;
                    out.push(old * (1.0 - part) + new * part);
                }
            }
            self.tail = piece[size..].to_vec();
            self.made += self.hop;
            self.position += self.hop as f64 * self.factor;
            let next = self.position.round() as usize - self.dropped;
            let unused = next.saturating_sub(self.search).min(frames);
            self.buffer.drain(..unused * self.channels);
            self.dropped += unused;
        }
    }
}

impl Stage for Stretcher {
    fn feed(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.received += input.len() / self.channels;
        self.buffer.extend_from_slice(input);
        self.make(out);
    }

    fn end(&mut self, out: &mut Vec<f32>) {
        let wanted = (self.received as f64 / self.factor).round() as usize;
        let before = (self.made, out.len());
        let silence = self.search + 3 * self.hop + (self.hop as f64 * self.factor) as usize;
        while self.made < wanted {
            self.buffer
                .resize(self.buffer.len() + silence * self.channels, 0.0);
            self.make(out);
        }
        let missing = wanted.saturating_sub(before.0) * self.channels;
        out.truncate(before.1 + missing);
    }
}
