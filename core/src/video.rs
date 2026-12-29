use crate::engines::{self, Finished};
use crate::output;
use crate::screen::{self, Area};
use crate::tool::ToolError;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::AtomicBool;

const MAX_PARTS: usize = 999;
const MAX_FRAMES: usize = 20_000;
const SIZE_TRIES: usize = 3;
const MILLION: f64 = 1_000_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StreamKind {
    Video,
    Audio,
    Subtitle,
}

#[derive(Debug, Clone, Serialize)]
pub struct Stream {
    pub index: usize,
    pub kind: StreamKind,
    pub codec: String,
    pub language: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Info {
    pub seconds: Option<f64>,
    pub streams: Vec<Stream>,
}

impl Info {
    fn first(&self, kind: StreamKind) -> Option<&Stream> {
        self.streams.iter().find(|stream| stream.kind == kind)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Mp4,
    Mkv,
    Mov,
    Avi,
    Webm,
    Wmv,
    Mpeg,
    M4v,
    Flv,
    Gif,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoCodec {
    Copy,
    H264,
    H265,
    Vp9,
    Av1,
    Mpeg4,
    Mpeg2,
    Wmv,
    Flv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioCodec {
    None,
    Copy,
    Aac,
    Mp3,
    Opus,
    Vorbis,
    Flac,
    Mp2,
    Wma,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    High,
    #[default]
    Medium,
    Small,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Edit {
    Trim {
        start: f64,
        end: Option<f64>,
    },
    Cut {
        start: f64,
        end: f64,
    },
    Resize {
        width: u32,
        height: u32,
    },
    Crop {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    Rotate {
        degrees: u32,
    },
    Flip {
        vertical: bool,
    },
    Speed {
        factor: f64,
    },
    Rate {
        fps: f64,
    },
    Subtitles {
        path: PathBuf,
    },
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Output {
    pub format: Option<Format>,
    pub video: Option<VideoCodec>,
    pub audio: Option<AudioCodec>,
    pub quality: Quality,
    pub megabytes: Option<f64>,
    pub suffix: String,
}

fn refuse(reason: impl Into<String>) -> ToolError {
    ToolError::Settings(reason.into())
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Mov => "mov",
            Self::Avi => "avi",
            Self::Webm => "webm",
            Self::Wmv => "wmv",
            Self::Mpeg => "mpg",
            Self::M4v => "m4v",
            Self::Flv => "flv",
            Self::Gif => "gif",
        }
    }

    fn container(self) -> &'static str {
        match self {
            Self::Mp4 | Self::M4v => "mp4",
            Self::Mkv => "matroska",
            Self::Wmv => "asf",
            Self::Mpeg => "mpeg",
            other => other.extension(),
        }
    }

    fn of_file(path: &Path) -> Self {
        let extension = path.extension().unwrap_or_default().to_string_lossy();
        match extension.to_lowercase().as_str() {
            "mkv" => Self::Mkv,
            "mov" => Self::Mov,
            "avi" => Self::Avi,
            "webm" => Self::Webm,
            "wmv" | "asf" => Self::Wmv,
            "mpg" | "mpeg" => Self::Mpeg,
            "m4v" => Self::M4v,
            "flv" => Self::Flv,
            "gif" => Self::Gif,
            _ => Self::Mp4,
        }
    }

    fn video_codecs(self) -> &'static [VideoCodec] {
        use VideoCodec::{Av1, Flv, H264, H265, Mpeg2, Mpeg4, Vp9, Wmv};
        match self {
            Self::Mp4 | Self::M4v => &[H264, H265, Av1, Mpeg4, Vp9],
            Self::Mov => &[H264, H265, Mpeg4],
            Self::Mkv => &[H264, H265, Vp9, Av1, Mpeg4, Mpeg2],
            Self::Avi => &[Mpeg4, H264],
            Self::Webm => &[Vp9, Av1],
            Self::Wmv => &[Wmv],
            Self::Mpeg => &[Mpeg2],
            Self::Flv => &[H264, Flv],
            Self::Gif => &[],
        }
    }

    fn audio_codecs(self) -> &'static [AudioCodec] {
        use AudioCodec::{Aac, Flac, Mp2, Mp3, Opus, Vorbis, Wma};
        match self {
            Self::Mp4 | Self::M4v => &[Aac, Mp3, Opus, Flac],
            Self::Mov => &[Aac, Mp3],
            Self::Mkv => &[Aac, Mp3, Opus, Vorbis, Flac],
            Self::Avi => &[Mp3],
            Self::Webm => &[Opus, Vorbis],
            Self::Wmv => &[Wma],
            Self::Mpeg => &[Mp2],
            Self::Flv => &[Aac, Mp3],
            Self::Gif => &[],
        }
    }
}

impl VideoCodec {
    fn encoders(self) -> &'static [&'static str] {
        match self {
            Self::Copy => &["copy"],
            Self::H264 => &["libx264", "libopenh264", "h264_mf"],
            Self::H265 => &["libx265", "hevc_mf"],
            Self::Vp9 => &["libvpx-vp9"],
            Self::Av1 => &["libsvtav1", "libaom-av1"],
            Self::Mpeg4 => &["mpeg4"],
            Self::Mpeg2 => &["mpeg2video"],
            Self::Wmv => &["wmv2"],
            Self::Flv => &["flv"],
        }
    }
}

impl AudioCodec {
    fn encoder(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Copy => "copy",
            Self::Aac => "aac",
            Self::Mp3 => "libmp3lame",
            Self::Opus => "libopus",
            Self::Vorbis => "libvorbis",
            Self::Flac => "flac",
            Self::Mp2 => "mp2",
            Self::Wma => "wmav2",
        }
    }
}

fn words(items: &[&str]) -> Vec<OsString> {
    items.iter().map(OsString::from).collect()
}

fn input(path: &Path) -> Vec<OsString> {
    let mut address = OsString::from("file:");
    address.push(path);
    let mut arguments = words(&["-protocol_whitelist", "file,pipe", "-i"]);
    arguments.push(address);
    arguments
}

fn seconds(value: f64) -> OsString {
    format!("{value:.6}").into()
}

fn capture<'a>(pattern: &Regex, text: &'a str) -> Option<&'a str> {
    Some(pattern.captures(text)?.get(1)?.as_str())
}

pub fn parse_info(text: &str) -> Info {
    static DURATION: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"Duration: (\d+):(\d+):(\d+(?:\.\d+)?)").unwrap());
    static STREAM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^\s*Stream #0:(\d+)(?:\[\w+\])?(?:\((\w+)\))?: (Video|Audio|Subtitle): (\w+)(.*)$",
        )
        .unwrap()
    });
    static SIZE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r", (\d{1,5})x(\d{1,5})").unwrap());
    static RATE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r", (\d+(?:\.\d+)?k?) (?:fps|tbr)").unwrap());
    static TURN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"rotation of (-?\d+(?:\.\d+)?) degrees").unwrap());
    let mut info = Info::default();
    for line in text.lines() {
        if line.starts_with("Output #") {
            break;
        }
        if info.seconds.is_none()
            && let Some(found) = DURATION.captures(line)
        {
            let part = |index: usize| found[index].parse().unwrap_or(0.0);
            info.seconds = Some(part(1) * 3600.0 + part(2) * 60.0 + part(3));
        }
        if let Some(found) = STREAM.captures(line) {
            let rest = &found[5];
            if rest.contains("(attached pic)") {
                continue;
            }
            let size = SIZE.captures(rest);
            let side = |index: usize| {
                size.as_ref()
                    .and_then(|size| size[index].parse().ok())
                    .unwrap_or(0)
            };
            info.streams.push(Stream {
                index: found[1].parse().unwrap_or(0),
                kind: match &found[3] {
                    "Video" => StreamKind::Video,
                    "Audio" => StreamKind::Audio,
                    _ => StreamKind::Subtitle,
                },
                codec: found[4].to_owned(),
                language: found.get(2).map_or("", |found| found.as_str()).to_owned(),
                width: side(1),
                height: side(2),
                fps: capture(&RATE, rest)
                    .and_then(|rate| rate.parse().ok())
                    .unwrap_or(25.0),
            });
        }
        if let Some(turn) = capture(&TURN, line)
            && let Ok(turn) = turn.parse::<f64>()
            && (turn.abs() - 90.0).abs() < 1.0
            && let Some(stream) = info.streams.last_mut()
        {
            std::mem::swap(&mut stream.width, &mut stream.height);
        }
    }
    info
}

struct Plan {
    before: Vec<OsString>,
    video: Vec<String>,
    audio: Vec<String>,
    width: u32,
    height: u32,
    fps: f64,
    seconds: Option<f64>,
    subtitles: Option<PathBuf>,
    has_audio: bool,
}

fn within(value: f64, low: f64, high: f64, name: &str) -> Result<f64, ToolError> {
    if (low..=high).contains(&value) {
        Ok(value)
    } else {
        Err(refuse(format!("{name} must be from {low} to {high}")))
    }
}

fn plan(info: &Info, edits: &[Edit]) -> Result<Plan, ToolError> {
    let picture = info
        .first(StreamKind::Video)
        .ok_or_else(|| refuse("This file has no video"))?;
    let mut plan = Plan {
        before: Vec::new(),
        video: Vec::new(),
        audio: Vec::new(),
        width: picture.width,
        height: picture.height,
        fps: picture.fps.clamp(1.0, 120.0),
        seconds: info.seconds,
        subtitles: None,
        has_audio: info.first(StreamKind::Audio).is_some(),
    };
    for edit in edits {
        match *edit {
            Edit::Trim { start, end } => {
                let length = info.seconds.unwrap_or(f64::MAX);
                if !(0.0..length).contains(&start) {
                    return Err(refuse("The start is after the end of the video"));
                }
                let end = end.unwrap_or(length).min(length);
                if end <= start {
                    return Err(refuse("The end must be after the start"));
                }
                plan.before = words(&["-ss"]);
                plan.before.push(seconds(start));
                if end < f64::MAX {
                    plan.before.push("-t".into());
                    plan.before.push(seconds(end - start));
                    plan.seconds = Some(end - start);
                }
            }
            Edit::Cut { start, end } => {
                let length = plan.seconds.unwrap_or(f64::MAX);
                if start < 0.0 || end <= start || start >= length {
                    return Err(refuse(
                        "The end must be after the start, and both inside the video",
                    ));
                }
                if start <= 0.0 && end >= length {
                    return Err(refuse("Nothing would be left of this video"));
                }
                let test = format!("not(between(t,{start:.6},{end:.6}))");
                plan.video.push(format!(
                    "fps={fps},select='{test}',setpts=N/({fps})/TB",
                    fps = plan.fps
                ));
                plan.audio.push(format!(
                    "aresample=async=1:first_pts=0,asetnsamples=256,aselect='{test}',asetpts=N/SR/TB"
                ));
                plan.seconds = plan.seconds.map(|all| all - (end.min(all) - start));
            }
            Edit::Resize { width, height } => {
                let fitted = match (width, height) {
                    (0, 0) => return Err(refuse("Enter a width or a height")),
                    (0, high) => (
                        f64::from(plan.width) * f64::from(high) / f64::from(plan.height.max(1)),
                        f64::from(high),
                    ),
                    (wide, 0) => (
                        f64::from(wide),
                        f64::from(plan.height) * f64::from(wide) / f64::from(plan.width.max(1)),
                    ),
                    (wide, high) => (f64::from(wide), f64::from(high)),
                };
                let even = |side: f64| ((side / 2.0).round() as u32 * 2).max(2);
                (plan.width, plan.height) = (even(fitted.0), even(fitted.1));
                if plan.width > 16_384 || plan.height > 16_384 {
                    return Err(refuse("Width and height can be at most 16384 pixels"));
                }
                plan.video.push(format!(
                    "scale={}:{}:flags=lanczos,setsar=1",
                    plan.width, plan.height
                ));
            }
            Edit::Crop {
                x,
                y,
                width,
                height,
            } => {
                let fits = |start: u32, size: u32, all: u32| {
                    size >= 2 && start.checked_add(size).is_some_and(|end| end <= all)
                };
                if !fits(x, width, plan.width) || !fits(y, height, plan.height) {
                    return Err(refuse(format!(
                        "The crop must fit inside {} x {} pixels",
                        plan.width, plan.height
                    )));
                }
                plan.video
                    .push(format!("crop={width}:{height}:{x}:{y}:exact=1"));
                (plan.width, plan.height) = (width, height);
            }
            Edit::Rotate { degrees } => {
                let filter = match degrees {
                    90 => "transpose=clock",
                    180 => "hflip,vflip",
                    270 => "transpose=cclock",
                    _ => return Err(refuse("The angle must be 90, 180 or 270 degrees")),
                };
                plan.video.push(filter.into());
                if degrees != 180 {
                    std::mem::swap(&mut plan.width, &mut plan.height);
                }
            }
            Edit::Flip { vertical } => plan
                .video
                .push(if vertical { "vflip" } else { "hflip" }.into()),
            Edit::Speed { factor } => {
                within(factor, 0.1, 20.0, "The speed")?;
                plan.video.push(format!("setpts=PTS/{factor}"));
                let mut left = factor;
                while left < 0.5 {
                    plan.audio.push("atempo=0.5".into());
                    left *= 2.0;
                }
                plan.audio.push(format!("atempo={left}"));
                plan.video.push(format!("fps={}", plan.fps));
                plan.seconds = plan.seconds.map(|all| all / factor);
            }
            Edit::Rate { fps } => {
                plan.fps = within(fps, 1.0, 240.0, "The frame rate")?;
                plan.video.push(format!("fps={fps}"));
            }
            Edit::Subtitles { ref path } => {
                let extension = path.extension().unwrap_or_default().to_ascii_lowercase();
                let name = match extension.to_str() {
                    Some("srt") => "words.srt",
                    Some("vtt") => "words.vtt",
                    Some("ass" | "ssa") => "words.ass",
                    _ => return Err(refuse("Choose an SRT, VTT or ASS subtitle file")),
                };
                plan.video.push(format!("subtitles=filename={name}"));
                plan.subtitles = Some(path.clone());
            }
        }
    }
    Ok(plan)
}

pub struct Ffmpeg {
    program: PathBuf,
    encoders: HashSet<String>,
}

type Progress<'a> = &'a mut dyn FnMut(f64);

fn last_message(messages: &str) -> String {
    let lines = || {
        messages
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
    };
    let line = lines()
        .find(|line| line.contains("Error") || line.contains("Invalid"))
        .or(lines().next_back())
        .unwrap_or("unknown");
    line.chars().take(300).collect()
}

impl Ffmpeg {
    pub fn open(program: PathBuf, cancel: &AtomicBool) -> Result<Self, ToolError> {
        let mut encoders = HashSet::new();
        let folder = program.parent().unwrap_or(&program).to_owned();
        let list = ["-hide_banner", "-encoders"];
        let done = engines::run(&program, &folder, &list, cancel, &mut |line| {
            if let Some(name) = line.split_whitespace().nth(1) {
                encoders.insert(name.to_owned());
            }
        })?;
        if !done.success || !encoders.contains("mpeg4") {
            return Err(refuse("This FFmpeg program does not work"));
        }
        Ok(Self { program, encoders })
    }

    pub fn without(mut self, encoders: &[&str]) -> Self {
        for encoder in encoders {
            self.encoders.remove(*encoder);
        }
        self
    }

    fn call(
        &self,
        folder: &Path,
        arguments: &[OsString],
        length: Option<f64>,
        cancel: &AtomicBool,
        progress: Progress,
    ) -> Result<Finished, ToolError> {
        let mut all = words(&[
            "-hide_banner",
            "-nostdin",
            "-y",
            "-nostats",
            "-progress",
            "pipe:1",
        ]);
        all.extend_from_slice(arguments);
        engines::run(&self.program, folder, &all, cancel, &mut |line| {
            if let Some(length) = length
                && let Some(time) = line.strip_prefix("out_time_us=")
                && let Ok(time) = time.parse::<f64>()
            {
                progress((time / MILLION / length.max(0.001)).clamp(0.0, 1.0));
            }
        })
    }

    fn work(
        &self,
        folder: &Path,
        arguments: &[OsString],
        length: Option<f64>,
        cancel: &AtomicBool,
        progress: Progress,
    ) -> Result<(), ToolError> {
        let done = self.call(folder, arguments, length, cancel, progress)?;
        if done.success {
            Ok(())
        } else {
            Err(ToolError::Video(
                if arguments.iter().any(|argument| argument == "hevc_mf") {
                    "Windows could not write H.265 on this computer. Choose H.264 or AV1".into()
                } else {
                    last_message(&done.messages)
                },
            ))
        }
    }

    pub fn info(&self, path: &Path, cancel: &AtomicBool) -> Result<Info, ToolError> {
        fs::File::open(path)?;
        let folder = path.parent().unwrap_or(path);
        let mut arguments = words(&["-hide_banner"]);
        arguments.extend(input(path));
        let done = engines::run(&self.program, folder, &arguments, cancel, &mut |_| {})?;
        let info = parse_info(&done.messages);
        if info.streams.is_empty() {
            return Err(ToolError::Video(
                "This is not a video or audio file, or it is damaged".into(),
            ));
        }
        Ok(info)
    }

    fn encoder(&self, codec: VideoCodec) -> Result<&'static str, ToolError> {
        codec
            .encoders()
            .iter()
            .copied()
            .find(|name| *name == "copy" || self.encoders.contains(*name))
            .ok_or_else(|| refuse(format!("This FFmpeg version cannot write {codec:?} video")))
    }

    fn codecs(
        &self,
        format: Format,
        output: &Output,
        plan: &Plan,
        has_audio: bool,
        rate: Option<f64>,
    ) -> Result<Vec<OsString>, ToolError> {
        let allowed = format.video_codecs();
        let codec = output.video.unwrap_or(allowed[0]);
        if codec != VideoCodec::Copy && !allowed.contains(&codec) {
            return Err(refuse(format!(
                "{} files cannot hold {codec:?} video",
                format.extension().to_uppercase()
            )));
        }
        if codec == VideoCodec::Copy && (!plan.video.is_empty() || rate.is_some()) {
            return Err(refuse(
                "Video can only be kept as it is without changes to picture, time or size",
            ));
        }
        let encoder = self.encoder(codec)?;
        let mut arguments = words(&["-c:v", encoder]);
        let level = output.quality as usize;
        let pixels = f64::from(plan.width) * f64::from(plan.height) * plan.fps.min(60.0);
        let guess = pixels * [0.16, 0.09, 0.05][level];
        let crf = |values: [u32; 3]| values[level].to_string();
        let bits = |rate: f64| format!("{}", rate.max(50_000.0) as u64);
        match (rate, encoder) {
            (_, "copy") => {}
            (Some(rate), _) => {
                arguments.extend(words(&["-b:v", &bits(rate)]));
                if !encoder.ends_with("_mf") && encoder != "libsvtav1" {
                    arguments.extend(words(&[
                        "-maxrate",
                        &bits(rate * 1.5),
                        "-bufsize",
                        &bits(rate * 3.0),
                    ]));
                }
            }
            (None, "libx264") => arguments.extend(words(&["-crf", &crf([18, 23, 29])])),
            (None, "libx265") => arguments.extend(words(&["-crf", &crf([21, 26, 32])])),
            (None, "libvpx-vp9") => {
                arguments.extend(words(&["-crf", &crf([24, 32, 41]), "-b:v", "0"]));
            }
            (None, "libsvtav1" | "libaom-av1") => {
                arguments.extend(words(&["-crf", &crf([25, 34, 45])]));
            }
            (None, "libopenh264" | "h264_mf") => arguments.extend(words(&["-b:v", &bits(guess)])),
            (None, "hevc_mf") => arguments.extend(words(&["-b:v", &bits(guess * 0.6)])),
            (None, _) => arguments.extend(words(&["-q:v", &crf([2, 5, 10])])),
        }
        match encoder {
            "libvpx-vp9" => arguments.extend(words(&["-row-mt", "1", "-cpu-used", "4"])),
            "libaom-av1" => arguments.extend(words(&["-row-mt", "1", "-cpu-used", "6"])),
            "libsvtav1" => arguments.extend(words(&["-preset", "8"])),
            _ => {}
        }
        if codec == VideoCodec::H265 && matches!(format, Format::Mp4 | Format::M4v | Format::Mov) {
            arguments.extend(words(&["-tag:v", "hvc1"]));
        }
        if encoder != "copy" {
            arguments.extend(words(&["-pix_fmt", "yuv420p"]));
        }
        let sound = output.audio.unwrap_or(format.audio_codecs()[0]);
        if !has_audio || sound == AudioCodec::None {
            arguments.push("-an".into());
            return Ok(arguments);
        }
        if sound == AudioCodec::Copy {
            if !plan.audio.is_empty() {
                return Err(refuse(
                    "Sound can only be kept as it is without changes to time",
                ));
            }
        } else if !format.audio_codecs().contains(&sound) {
            return Err(refuse(format!(
                "{} files cannot hold {sound:?} sound",
                format.extension().to_uppercase()
            )));
        }
        arguments.extend(words(&["-c:a", sound.encoder()]));
        if !matches!(sound, AudioCodec::Copy | AudioCodec::Flac) {
            let kilobits = ["192k", "160k", "96k"][level];
            arguments.extend(words(&["-b:a", kilobits, "-ac", "2"]));
        }
        if format == Format::Flv && sound != AudioCodec::Copy {
            arguments.extend(words(&["-ar", "44100"]));
        }
        Ok(arguments)
    }

    fn encode(
        &self,
        source: &Path,
        plan: &Plan,
        output: &Output,
        target: &Path,
        cancel: &AtomicBool,
        progress: Progress,
    ) -> Result<(), ToolError> {
        let format = output.format.unwrap_or_else(|| Format::of_file(source));
        let has_audio = plan.has_audio;
        let room = tempfile::tempdir()?;
        if let Some(subtitles) = &plan.subtitles {
            let name = match subtitles.extension().map(|kind| kind.to_ascii_lowercase()) {
                Some(kind) if kind == "srt" => "words.srt",
                Some(kind) if kind == "vtt" => "words.vtt",
                _ => "words.ass",
            };
            fs::copy(subtitles, room.path().join(name))?;
        }
        let mut start = plan.before.clone();
        start.extend(input(source));
        if format == Format::Gif {
            let mut filters = plan.video.clone();
            if !filters.iter().any(|filter| filter.starts_with("fps=")) {
                filters.push(format!("fps={}", plan.fps.min(15.0)));
            }
            let colors = [256, 128, 64][output.quality as usize];
            let graph = format!(
                "[0:v:0]{},split[a][b];[a]palettegen=max_colors={colors}:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle",
                filters.join(",")
            );
            start.extend(words(&[
                "-filter_complex",
                &graph,
                "-an",
                "-loop",
                "0",
                "-f",
                "gif",
            ]));
            start.push(target.into());
            return self.work(room.path(), &start, plan.seconds, cancel, progress);
        }
        start.extend(words(&["-map", "0:v:0", "-map", "0:a:0?"]));
        let copies = output.video == Some(VideoCodec::Copy);
        if !copies {
            let mut filters = plan.video.clone();
            filters.push("scale=trunc(iw/2)*2:trunc(ih/2)*2,setsar=1".into());
            start.extend(words(&["-vf", &filters.join(",")]));
        }
        if has_audio && !plan.audio.is_empty() {
            start.extend(words(&["-af", &plan.audio.join(",")]));
        }
        let goal = output.megabytes.map(|megabytes| megabytes * MILLION);
        let mut rate = match (goal, plan.seconds) {
            (Some(bytes), Some(length)) if bytes > 0.0 && length > 0.0 => {
                let sound = if has_audio {
                    [192e3, 160e3, 96e3][output.quality as usize]
                } else {
                    0.0
                };
                Some(bytes * 8.0 * 0.96 / length - sound)
            }
            (Some(_), _) => return Err(refuse("The length of this video is unknown")),
            _ => None,
        };
        for _ in 0..SIZE_TRIES {
            if rate.is_some_and(|rate| rate < 50_000.0) {
                return Err(refuse("This size is too small for a video of this length"));
            }
            let mut arguments = start.clone();
            arguments.extend(self.codecs(format, output, plan, has_audio, rate)?);
            if matches!(format, Format::Mp4 | Format::M4v | Format::Mov) {
                arguments.extend(words(&["-movflags", "+faststart"]));
            }
            arguments.extend(words(&[
                "-max_muxing_queue_size",
                "4096",
                "-sn",
                "-dn",
                "-f",
                format.container(),
            ]));
            arguments.push(target.into());
            self.work(room.path(), &arguments, plan.seconds, cancel, progress)?;
            let size = fs::metadata(target)?.len() as f64;
            match (goal, &mut rate) {
                (Some(goal), Some(rate)) if size > goal => *rate *= goal / size * 0.94,
                _ => return Ok(()),
            }
        }
        Err(refuse(
            "The video could not be made this small. Choose a smaller picture or a larger size",
        ))
    }

    pub fn convert(
        &self,
        source: &Path,
        edits: &[Edit],
        output: &Output,
        cancel: &AtomicBool,
        progress: Progress,
    ) -> Result<PathBuf, ToolError> {
        let info = self.info(source, cancel)?;
        let plan = plan(&info, edits)?;
        let format = output.format.unwrap_or_else(|| Format::of_file(source));
        fill(source, &output.suffix, format.extension(), |target| {
            self.encode(source, &plan, output, target, cancel, progress)
        })
    }

    pub fn record_screen(
        &self,
        area: Area,
        folder: &Path,
        rate: f64,
        seconds: f64,
        stop: &AtomicBool,
        progress: Progress,
    ) -> Result<PathBuf, ToolError> {
        let area = area.within(screen::everything()?)?;
        let (width, height) = (area.width & !1, area.height & !1);
        if width < 16 || height < 16 {
            return Err(refuse("Choose an area of at least 16 x 16 pixels"));
        }
        within(rate, 1.0, 60.0, "Frames a second")?;
        within(seconds, 1.0, 14_400.0, "Longest time in seconds")?;
        let encoder = self.encoder(VideoCodec::H264)?;
        let mut arguments = words(&["-f", "gdigrab", "-draw_mouse", "1", "-framerate"]);
        arguments.push(format!("{rate}").into());
        arguments.extend(words(&[
            "-offset_x",
            &area.x.to_string(),
            "-offset_y",
            &area.y.to_string(),
            "-video_size",
            &format!("{width}x{height}"),
            "-i",
            "desktop",
            "-t",
        ]));
        arguments.push(self::seconds(seconds));
        arguments.extend(words(&["-an", "-c:v", encoder]));
        if encoder == "libx264" {
            arguments.extend(words(&[
                "-preset",
                "veryfast",
                "-tune",
                "zerolatency",
                "-crf",
                "20",
            ]));
        } else {
            let bits = f64::from(width) * f64::from(height) * rate * 0.16;
            arguments.extend(words(&["-b:v", &format!("{}", bits.max(500_000.0) as u64)]));
        }
        arguments.extend(words(&[
            "-pix_fmt",
            "yuv420p",
            "-g",
            &format!("{}", (rate / 2.0).ceil()),
            "-cluster_time_limit",
            "400",
            "-flush_packets",
            "1",
        ]));
        let raw = screen::recording_path(folder, "mkv")?;
        arguments.push(raw.clone().into());
        let start = std::time::Instant::now();
        let done = self.work(folder, &arguments, None, stop, &mut |_| {});
        progress(start.elapsed().as_secs_f64());
        let recorded = fs::metadata(&raw).map_or(0, |file| file.len());
        match done {
            Ok(()) => {}
            Err(ToolError::Cancelled) if recorded > 0 => {}
            Err(error) => {
                fs::remove_file(&raw)?;
                return Err(match error {
                    ToolError::Cancelled => refuse("The recording was stopped too early"),
                    error => error,
                });
            }
        }
        let output = Output {
            format: Some(Format::Mp4),
            video: Some(VideoCodec::Copy),
            audio: Some(AudioCodec::None),
            ..Output::default()
        };
        let keep = AtomicBool::new(false);
        let video = self.convert(&raw, &[], &output, &keep, &mut |_| {})?;
        fs::remove_file(raw)?;
        Ok(video)
    }

    pub fn split(
        &self,
        source: &Path,
        every: Option<f64>,
        cuts: &[f64],
        output: &Output,
        cancel: &AtomicBool,
        progress: Progress,
    ) -> Result<Vec<PathBuf>, ToolError> {
        let info = self.info(source, cancel)?;
        let length = info
            .seconds
            .ok_or_else(|| refuse("The length of this video is unknown"))?;
        let mut points: Vec<f64> = match every {
            Some(every) if every >= 0.1 => {
                let count = (length / every).ceil() as usize;
                if count > MAX_PARTS {
                    return Err(refuse(format!(
                        "This would make more than {MAX_PARTS} files"
                    )));
                }
                (1..count).map(|index| index as f64 * every).collect()
            }
            Some(_) => return Err(refuse("Each part must be at least 0.1 seconds long")),
            None => cuts.to_vec(),
        };
        points.retain(|point| *point > 0.0 && *point < length - 0.05);
        points.sort_by(f64::total_cmp);
        points.dedup();
        if points.is_empty() {
            return Err(refuse("No cut is inside this video"));
        }
        if points.len() >= MAX_PARTS {
            return Err(refuse(format!(
                "This would make more than {MAX_PARTS} files"
            )));
        }
        let count = points.len() + 1;
        let mut made = Vec::new();
        for index in 0..count {
            let start = if index == 0 { 0.0 } else { points[index - 1] };
            let part = [Edit::Trim {
                start,
                end: points.get(index).copied(),
            }];
            let named = Output {
                suffix: format!("{}-{:03}", output.suffix, index + 1),
                ..output.clone()
            };
            let outcome = self.convert(source, &part, &named, cancel, &mut |done| {
                progress((index as f64 + done) / count as f64);
            });
            match outcome {
                Ok(path) => made.push(path),
                Err(error) => {
                    for path in made {
                        let _ = fs::remove_file(path);
                    }
                    return Err(error);
                }
            }
        }
        Ok(made)
    }

    pub fn merge(
        &self,
        sources: &[PathBuf],
        output: &Output,
        cancel: &AtomicBool,
        progress: Progress,
    ) -> Result<PathBuf, ToolError> {
        if sources.len() < 2 {
            return Err(refuse("Choose at least two videos"));
        }
        let infos = sources
            .iter()
            .map(|path| self.info(path, cancel))
            .collect::<Result<Vec<_>, _>>()?;
        let mut first = plan(&infos[0], &[])?;
        let format = output
            .format
            .unwrap_or_else(|| Format::of_file(&sources[0]));
        if format == Format::Gif || output.video == Some(VideoCodec::Copy) {
            return Err(refuse(
                "Merged videos are always encoded again. Choose a video format",
            ));
        }
        let has_audio = infos
            .iter()
            .any(|info| info.first(StreamKind::Audio).is_some());
        let (width, height) = (first.width.div_ceil(2) * 2, first.height.div_ceil(2) * 2);
        let mut arguments = Vec::new();
        let mut graph = String::new();
        let mut joined = String::new();
        for (index, (path, info)) in sources.iter().zip(&infos).enumerate() {
            plan(info, &[])?;
            arguments.extend(input(path));
            graph += &format!(
                "[{index}:v:0]scale={width}:{height}:force_original_aspect_ratio=decrease,pad={width}:{height}:-1:-1,setsar=1,fps={},format=yuv420p[v{index}];",
                first.fps
            );
            joined += &format!("[v{index}]");
            if has_audio {
                let length = info
                    .seconds
                    .ok_or_else(|| refuse("The length of one video is unknown"))?;
                let sound = if info.first(StreamKind::Audio).is_some() {
                    format!(
                        "[{index}:a:0]aresample=48000:async=1,aformat=sample_fmts=fltp:channel_layouts=stereo,apad"
                    )
                } else {
                    "anullsrc=r=48000:cl=stereo,aformat=sample_fmts=fltp".into()
                };
                graph += &format!("{sound},atrim=0:{length:.6},asetpts=PTS-STARTPTS[a{index}];");
                joined += &format!("[a{index}]");
            }
        }
        let count = sources.len();
        graph += &format!("{joined}concat=n={count}:v=1:a={}[v]", u8::from(has_audio));
        if has_audio {
            graph += "[a]";
        }
        first.seconds = infos.iter().map(|info| info.seconds).sum();
        arguments.extend(words(&["-filter_complex", &graph, "-map", "[v]"]));
        if has_audio {
            arguments.extend(words(&["-map", "[a]"]));
        }
        arguments.extend(self.codecs(format, output, &first, has_audio, None)?);
        arguments.extend(words(&["-f", format.container()]));
        fill(&sources[0], &output.suffix, format.extension(), |target| {
            let mut arguments = arguments.clone();
            arguments.push(target.into());
            self.work(
                folder_of(target),
                &arguments,
                first.seconds,
                cancel,
                progress,
            )
        })
    }

    pub fn frame(
        &self,
        source: &Path,
        time: f64,
        edits: &[Edit],
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, ToolError> {
        let info = self.info(source, cancel)?;
        let plan = plan(&info, edits)?;
        let rate = info
            .first(StreamKind::Video)
            .map_or(25.0, |stream| stream.fps);
        let last = info.seconds.unwrap_or(f64::MAX) - 1.0 / rate.clamp(0.1, 240.0) - 0.002;
        let room = tempfile::tempdir()?;
        let target = room.path().join("frame.png");
        let mut arguments = words(&["-ss"]);
        arguments.push(seconds(time.clamp(0.0, last.max(0.0))));
        arguments.extend(input(source));
        arguments.extend(words(&["-map", "0:v:0", "-frames:v", "1"]));
        if !plan.video.is_empty() {
            arguments.extend(words(&["-vf", &plan.video.join(",")]));
        }
        arguments.extend(words(&["-c:v", "png", "-f", "image2", "-update", "1"]));
        arguments.push(target.clone().into());
        self.work(room.path(), &arguments, None, cancel, &mut |_| {})?;
        fs::read(target).map_err(|_| refuse("There is no picture at this time"))
    }

    pub fn thumbnail(
        &self,
        source: &Path,
        time: Option<f64>,
        width: u32,
        cancel: &AtomicBool,
    ) -> Result<PathBuf, ToolError> {
        let info = self.info(source, cancel)?;
        let length = info.seconds.unwrap_or(0.0);
        let time = time.unwrap_or(length * 0.1);
        if time > length {
            return Err(refuse("This time is after the end of the video"));
        }
        let edits = [Edit::Resize { width, height: 0 }];
        let edits = if width == 0 { &[][..] } else { &edits[..] };
        let bytes = self.frame(source, time, edits, cancel)?;
        let mut stem = source.file_stem().unwrap_or_default().to_owned();
        stem.push("-thumbnail");
        Ok(output::save_new(folder_of(source), &stem, "png", &bytes)?)
    }

    pub fn frames(
        &self,
        source: &Path,
        every: f64,
        cancel: &AtomicBool,
        progress: Progress,
    ) -> Result<(PathBuf, usize), ToolError> {
        let info = self.info(source, cancel)?;
        plan(&info, &[])?;
        within(every, 0.0, 86_400.0, "The time between pictures")?;
        let mut name = source.file_stem().unwrap_or_default().to_owned();
        name.push("-frames");
        let folder = output::create_new_folder(folder_of(source), &name)?;
        let mut arguments = input(source);
        arguments.extend(words(&["-map", "0:v:0"]));
        if every > 0.0 {
            arguments.extend(words(&["-vf", &format!("fps=1/{every}:round=up")]));
        } else {
            arguments.extend(words(&["-fps_mode", "passthrough"]));
        }
        let limit = (MAX_FRAMES + 1).to_string();
        arguments.extend(words(&[
            "-frames:v",
            &limit,
            "-f",
            "image2",
            "frame-%05d.png",
        ]));
        let done = self
            .work(&folder, &arguments, info.seconds, cancel, progress)
            .and_then(|()| match fs::read_dir(&folder)?.count() {
                0 => Err(refuse("No pictures were found")),
                count if count > MAX_FRAMES => Err(refuse(format!(
                    "This would make more than {MAX_FRAMES} pictures. Choose a longer time between them"
                ))),
                count => Ok(count),
            });
        if done.is_err() {
            fs::remove_dir_all(&folder)?;
        }
        Ok((folder, done?))
    }

    pub fn subtitles(
        &self,
        source: &Path,
        extension: &str,
        cancel: &AtomicBool,
    ) -> Result<Vec<PathBuf>, ToolError> {
        let encoder = match extension {
            "srt" => "srt",
            "vtt" => "webvtt",
            "ass" => "ass",
            _ => return Err(refuse("Choose SRT, VTT or ASS")),
        };
        let info = self.info(source, cancel)?;
        let pictures = ["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle", "xsub"];
        let all: Vec<&Stream> = info
            .streams
            .iter()
            .filter(|stream| stream.kind == StreamKind::Subtitle)
            .collect();
        if all.is_empty() {
            return Err(refuse(
                "This video has no subtitle track. Subtitles that are part of the picture cannot be extracted",
            ));
        }
        let texts: Vec<&&Stream> = all
            .iter()
            .filter(|stream| !pictures.contains(&stream.codec.as_str()))
            .collect();
        if texts.is_empty() {
            return Err(refuse("The subtitles of this video are pictures, not text"));
        }
        texts
            .into_iter()
            .map(|stream| {
                let suffix = format!(
                    "-{}{}",
                    stream.index,
                    if stream.language.is_empty() {
                        String::new()
                    } else {
                        format!("-{}", stream.language)
                    }
                );
                fill(source, &suffix, extension, |target| {
                    let mut arguments = input(source);
                    let map = format!("0:{}", stream.index);
                    arguments.extend(words(&["-map", &map, "-c:s", encoder, "-f", encoder]));
                    arguments.push(target.into());
                    self.work(folder_of(target), &arguments, None, cancel, &mut |_| {})
                })
            })
            .collect()
    }

    pub fn sound(
        &self,
        source: &Path,
        extension: &str,
        cancel: &AtomicBool,
        progress: Progress,
    ) -> Result<PathBuf, ToolError> {
        let (encoder, container) = match extension {
            "mp3" => ("libmp3lame", "mp3"),
            "m4a" => ("aac", "mp4"),
            "wav" => ("pcm_s16le", "wav"),
            "flac" => ("flac", "flac"),
            "opus" => ("libopus", "opus"),
            "ogg" => ("libvorbis", "ogg"),
            _ => return Err(refuse("This sound format is not supported")),
        };
        let info = self.info(source, cancel)?;
        if info.first(StreamKind::Audio).is_none() {
            return Err(refuse("This video has no sound"));
        }
        fill(source, "-sound", extension, |target| {
            let mut arguments = input(source);
            arguments.extend(words(&["-map", "0:a:0", "-vn", "-c:a", encoder]));
            if !matches!(extension, "wav" | "flac") {
                arguments.extend(words(&["-b:a", "192k"]));
            }
            arguments.extend(words(&["-f", container]));
            arguments.push(target.into());
            self.work(
                folder_of(target),
                &arguments,
                info.seconds,
                cancel,
                progress,
            )
        })
    }

    pub fn replace_sound(
        &self,
        source: &Path,
        sound: &Path,
        cancel: &AtomicBool,
        progress: Progress,
    ) -> Result<PathBuf, ToolError> {
        let info = self.info(source, cancel)?;
        let mut plan = plan(&info, &[])?;
        if self.info(sound, cancel)?.first(StreamKind::Audio).is_none() {
            return Err(refuse("The second file has no sound"));
        }
        let length = info
            .seconds
            .ok_or_else(|| refuse("The length of this video is unknown"))?;
        plan.audio.push("apad".into());
        let format = Format::of_file(source);
        let output = Output {
            video: Some(VideoCodec::Copy),
            ..Output::default()
        };
        let codecs = self.codecs(format, &output, &plan, true, None)?;
        fill(source, "-new-sound", format.extension(), |target| {
            let mut arguments = input(source);
            arguments.extend(input(sound));
            arguments.extend(words(&[
                "-map", "0:v:0", "-map", "1:a:0", "-af", "apad", "-t",
            ]));
            arguments.push(seconds(length));
            arguments.extend(codecs.clone());
            arguments.extend(words(&["-f", format.container()]));
            arguments.push(target.into());
            self.work(
                folder_of(target),
                &arguments,
                Some(length),
                cancel,
                progress,
            )
        })
    }
}

fn folder_of(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

fn fill(
    source: &Path,
    suffix: &str,
    extension: &str,
    work: impl FnOnce(&Path) -> Result<(), ToolError>,
) -> Result<PathBuf, ToolError> {
    let mut stem = source.file_stem().unwrap_or_default().to_owned();
    stem.push(suffix);
    let (file, target) = output::create_unused(folder_of(source), &stem, extension)?;
    drop(file);
    let done = work(&target).and_then(|()| {
        if fs::metadata(&target)?.len() == 0 {
            return Err(refuse("The result was empty"));
        }
        Ok(())
    });
    if let Err(error) = done {
        fs::remove_file(&target)?;
        return Err(error);
    }
    Ok(target)
}
