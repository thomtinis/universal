use super::{Spec, damaged, refuse};
use crate::tool::ToolError;
use ogg::writing::{PacketWriteEndInfo, PacketWriter};
use std::fs::File;
use std::io::BufWriter;
use unsafe_libopus::{
    OPUS_APPLICATION_AUDIO, OPUS_GET_LOOKAHEAD_REQUEST, OPUS_OK, OPUS_SET_BITRATE_REQUEST,
    OpusDecoder, OpusEncoder, opus_decode_float, opus_decoder_create, opus_decoder_destroy,
    opus_encode_float, opus_encoder_create, opus_encoder_ctl, opus_encoder_destroy,
};

pub const RATE: u32 = 48_000;
const FRAME: usize = 960;
const MAX_PACKET_BYTES: usize = 4_000;
const LONGEST_FRAME: usize = 5_760;
const SERIAL: u32 = 1;

struct State(*mut OpusEncoder);

impl Drop for State {
    fn drop(&mut self) {
        unsafe { opus_encoder_destroy(self.0) };
    }
}

pub struct Writer {
    state: State,
    channels: usize,
    skip: u64,
    waiting: Vec<f32>,
    received: u64,
    encoded: u64,
    held: Option<Vec<u8>>,
    packets: PacketWriter<'static, BufWriter<File>>,
}

impl Writer {
    pub fn new(file: File, spec: Spec, kilobits: u32) -> Result<Self, ToolError> {
        let mut error = OPUS_OK;
        let (channels, bits) = (spec.channels as i32, kilobits as i32 * 1000);
        let state = unsafe {
            opus_encoder_create(RATE as i32, channels, OPUS_APPLICATION_AUDIO, &mut error)
        };
        if state.is_null() || error != OPUS_OK {
            return Err(refuse("The Opus encoder could not start"));
        }
        let state = State(state);
        let mut skip = 0i32;
        let ready = unsafe {
            opus_encoder_ctl!(state.0, OPUS_SET_BITRATE_REQUEST, bits) == OPUS_OK
                && opus_encoder_ctl!(state.0, OPUS_GET_LOOKAHEAD_REQUEST, &mut skip) == OPUS_OK
        };
        if !ready {
            return Err(refuse("The Opus encoder refused this bitrate"));
        }
        let mut head = b"OpusHead\x01".to_vec();
        head.push(spec.channels as u8);
        head.extend((skip as u16).to_le_bytes());
        head.extend(RATE.to_le_bytes());
        head.extend([0, 0, 0]);
        let vendor = b"UNIVERSAL";
        let mut comments = b"OpusTags".to_vec();
        comments.extend((vendor.len() as u32).to_le_bytes());
        comments.extend(vendor);
        comments.extend(0u32.to_le_bytes());
        let mut packets = PacketWriter::new(BufWriter::new(file));
        packets.write_packet(head, SERIAL, PacketWriteEndInfo::EndPage, 0)?;
        packets.write_packet(comments, SERIAL, PacketWriteEndInfo::EndPage, 0)?;
        Ok(Self {
            state,
            channels: spec.channels,
            skip: skip as u64,
            waiting: Vec::new(),
            received: 0,
            encoded: 0,
            held: None,
            packets,
        })
    }

    pub fn write(&mut self, samples: &[f32]) -> Result<(), ToolError> {
        self.received += (samples.len() / self.channels) as u64;
        self.waiting.extend_from_slice(samples);
        self.encode()
    }

    fn encode(&mut self) -> Result<(), ToolError> {
        let size = FRAME * self.channels;
        let waiting = std::mem::take(&mut self.waiting);
        let frames = waiting.chunks_exact(size);
        self.waiting = frames.remainder().to_vec();
        for frame in frames {
            if let Some(packet) = self.held.take() {
                let end = PacketWriteEndInfo::NormalPacket;
                self.packets
                    .write_packet(packet, SERIAL, end, self.encoded)?;
            }
            let mut packet = vec![0; MAX_PACKET_BYTES];
            let length = unsafe {
                opus_encode_float(
                    self.state.0,
                    frame.as_ptr(),
                    FRAME as i32,
                    packet.as_mut_ptr(),
                    MAX_PACKET_BYTES as i32,
                )
            };
            packet.truncate(usize::try_from(length).map_err(damaged)?);
            self.held = Some(packet);
            self.encoded += FRAME as u64;
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<(), ToolError> {
        let total = self.received + self.skip;
        while self.encoded < total {
            self.waiting.resize(FRAME * self.channels, 0.0);
            self.encode()?;
        }
        let last = self.held.take().unwrap_or_default();
        self.packets
            .write_packet(last, SERIAL, PacketWriteEndInfo::EndStream, total)?;
        let file = self.packets.into_inner();
        file.into_inner().map_err(|error| error.into_error())?;
        Ok(())
    }
}

struct DecoderState(*mut OpusDecoder);

impl Drop for DecoderState {
    fn drop(&mut self) {
        unsafe { opus_decoder_destroy(self.0) };
    }
}

pub struct Reader {
    state: DecoderState,
    channels: usize,
    buffer: Vec<f32>,
}

impl Reader {
    pub fn new(head: &[u8]) -> Result<Self, ToolError> {
        let channels = match (head.get(9), head.get(18)) {
            (Some(&channels @ 1..=2), Some(0)) => usize::from(channels),
            _ => {
                return Err(refuse(
                    "Opus files with more than two channels are not supported",
                ));
            }
        };
        let mut error = OPUS_OK;
        let state = unsafe { opus_decoder_create(RATE as i32, channels as i32, &mut error) };
        if state.is_null() || error != OPUS_OK {
            return Err(refuse("The Opus decoder could not start"));
        }
        Ok(Self {
            state: DecoderState(state),
            channels,
            buffer: vec![0.0; LONGEST_FRAME * channels],
        })
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn read(&mut self, packet: &[u8], start: usize, end: usize, out: &mut Vec<f32>) -> bool {
        let Some(length) = i32::try_from(packet.len())
            .ok()
            .filter(|&length| length > 0)
        else {
            return false;
        };
        let frames = unsafe {
            opus_decode_float(
                self.state.0,
                packet.as_ptr(),
                length,
                self.buffer.as_mut_ptr(),
                LONGEST_FRAME as i32,
                0,
            )
        };
        let Ok(frames) = usize::try_from(frames) else {
            return false;
        };
        let to = frames.saturating_sub(end);
        let from = start.min(to);
        out.extend_from_slice(&self.buffer[from * self.channels..to * self.channels]);
        true
    }
}
