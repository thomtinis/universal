import { invoke } from "@tauri-apps/api/core";
import { choice, number, paths, readNumber, text, type Field, type FormTool, type Output, type Values } from "./tool.ts";

const same = "Same as the original";
const formats: Record<string, string> = { MP3: "mp3", WAV: "wav", FLAC: "flac", "AAC (.aac)": "aac", "AAC (.m4a)": "m4a", "OGG Vorbis": "ogg", OPUS: "opus", "ALAC (.m4a)": "alac", AIFF: "aiff", WMA: "wma" };
const rates = [same, "48000", "44100", "32000", "22050", "16000", "96000"];
const channelEffects: Record<string, Effect[]> = { [same]: [], Mono: [{ kind: "mono" }], Stereo: [{ kind: "stereo" }] };

export type Effect = { kind: string } & Record<string, unknown>;
type AudioOutput = { format?: string; kilobits?: number; rate?: number; suffix: string; every?: number; cuts?: number[] };
export type FileReply = { input: string; outputs: string[]; error: string | null };

export function readTime(value: string, label: string) {
  const parts = value.trim().split(":");
  const valid = parts.length <= 3 && parts.every((part, index) => (index === parts.length - 1 ? /^\d+([.,]\d+)?$/ : /^\d+$/).test(part));
  if (!valid) throw new Error(`Enter ${label} as seconds or as minutes:seconds, for example 1:30.`);
  return parts.reduce((sum, part) => sum * 60 + Number(part.replace(",", ".")), 0);
}

export async function processAudio(files: readonly string[], effects: readonly Effect[], output: AudioOutput, merge = false): Promise<Output> {
  if (!files.length) throw new Error("Choose at least one file first.");
  return report(await invoke<FileReply[]>("process_audio", { paths: files, effects, output, merge }));
}

export function report(replies: readonly FileReply[]): Output {
  const saved = replies.flatMap((reply) => reply.outputs);
  const failed = replies.filter((reply) => reply.error);
  if (!saved.length) throw new Error(failed.map((reply) => `${reply.input}: ${reply.error}`).join("\n"));
  return {
    text: saved.join("\n"),
    notice: `${saved.length} files saved.${failed.map((reply) => `\nFailed: ${reply.input}: ${reply.error}`).join("")}`,
  };
}

const filesField = paths("files", "Audio files");
const formatField = choice("format", "Format", [same, ...Object.keys(formats)]);
const bitrateField = choice("bitrate", "Bitrate in kbit/s, for formats that lose quality", ["192", "320", "256", "160", "128", "96", "64", "48"]);
const formatNote = "New files are saved beside the originals, which stay unchanged. WAV is used if the original format cannot be written.";
const list = (values: Values) => values.files.split("\n").filter(Boolean);
const target = (values: Values, suffix: string): AudioOutput => ({ format: formats[values.format], kilobits: Number(values.bitrate), suffix });

type Recipe = Pick<FormTool, "id" | "name" | "description" | "keywords" | "note"> & {
  action: string;
  fields: readonly Field[];
  suffix: string;
  effects: (values: Values) => Effect[];
};

const recipe = ({ fields, suffix, effects, note, ...tool }: Recipe): FormTool => ({
  ...tool,
  category: "Audio",
  needsPage: true,
  cancels: true,
  note: [note, formatNote].filter(Boolean).join(" "),
  fields: [filesField, ...fields, formatField, bitrateField],
  run: (values) => processAudio(list(values), effects(values), target(values, suffix)),
});

const tagFields = { title: "Title", artist: "Artist", album: "Album", albumArtist: "Album artist", date: "Year or date", track: "Track number", genre: "Genre", comment: "Comment" };

export const audioTools: FormTool[] = [
  {
    ...recipe({
      id: "convert-audio",
      name: "Audio converter",
      description: "Convert audio files to MP3, WAV, FLAC, AAC, OGG, OPUS, M4A, AIFF, WMA or ALAC.",
      keywords: "bitrate sample rate mono stereo batch aac ogg opus m4a aiff wma alac",
      action: "Convert",
      note: "Titles and covers are copied where the format allows it.",
      suffix: "",
      effects: (values) => channelEffects[values.channels],
      fields: [choice("rate", "Sample rate in Hz", rates), choice("channels", "Channels", Object.keys(channelEffects))],
    }),
    run: (values) => processAudio(list(values), channelEffects[values.channels], { ...target(values, ""), rate: values.rate === same ? undefined : Number(values.rate) }),
  },
  recipe({
    id: "trim-audio",
    name: "Audio trimmer",
    description: "Keep only one part of a recording.",
    keywords: "cut",
    action: "Trim",
    suffix: "-trimmed",
    fields: [text("start", "Start", "0:00"), text("end", "End, empty for the end of the file", "0:30")],
    effects: ({ start, end }) => [{ kind: "trim", start: readTime(start, "the start"), end: end.trim() ? readTime(end, "the end") : null }],
  }),
  {
    ...recipe({
      id: "split-audio",
      name: "Audio splitter",
      description: "Cut a recording into several files.",
      keywords: "parts chapters",
      action: "Split",
      note: "For your own times, enter one time per comma, for example 1:30, 4:05.",
      suffix: "-part",
      effects: () => [],
      fields: [choice("mode", "Cut", ["After equal lengths", "At my times"]), text("times", "Length or times", "5:00")],
    }),
    run: (values) => {
      const times = values.times.split(/,\s+|;/).filter((time) => time.trim()).map((time) => readTime(time, "the time"));
      if (!times.length) throw new Error("Enter at least one time.");
      const cut = values.mode === "At my times" ? { cuts: times } : { every: times[0] };
      return processAudio(list(values), [], { ...target(values, "-part"), ...cut });
    },
  },
  {
    ...recipe({
      id: "merge-audio",
      name: "Audio merger",
      description: "Join several recordings into one file.",
      keywords: "combine concatenate",
      action: "Merge",
      note: "Files are joined in the order shown. The first file sets the sample rate and channels.",
      suffix: "-merged",
      effects: () => [],
      fields: [],
    }),
    run: (values) => {
      if (list(values).length < 2) throw new Error("Choose at least two files.");
      return processAudio(list(values), [], target(values, "-merged"), true);
    },
  },
  recipe({
    id: "compress-audio",
    name: "Audio compressor",
    description: "Make loud parts quieter, so speech and music sound more even.",
    keywords: "dynamics compression",
    action: "Compress",
    note: "To make a file smaller, use the audio converter with a lower bitrate.",
    suffix: "-even",
    fields: [number("limit", "Starts above, in dB", "-20"), number("ratio", "Ratio", "3")],
    effects: ({ limit, ratio }) => [{ kind: "compress", decibels: readNumber(limit, "Starts above", -60, 0), ratio: readNumber(ratio, "Ratio", 1, 20) }],
  }),
  recipe({
    id: "normalize-volume",
    name: "Volume normalizer",
    description: "Raise or lower the volume until the loudest point reaches a level.",
    keywords: "peak gain louder",
    action: "Normalize",
    suffix: "-volume",
    fields: [number("level", "Loudest point in dB", "-1")],
    effects: ({ level }) => [{ kind: "peak", decibels: readNumber(level, "Loudest point", -60, 0) }],
  }),
  recipe({
    id: "normalize-loudness",
    name: "Loudness normalizer",
    description: "Bring recordings to the same perceived loudness.",
    keywords: "lufs ebu r128 podcast streaming",
    action: "Normalize",
    note: "Measured with EBU R128. The peaks stay below -1 dB, so quiet recordings with loud peaks can end up below the target.",
    suffix: "-loudness",
    fields: [choice("lufs", "Target in LUFS", ["-14", "-16", "-18", "-23"])],
    effects: ({ lufs }) => [{ kind: "loudness", lufs: Number(lufs) }],
  }),
  recipe({
    id: "fade-audio",
    name: "Fade in and fade out",
    description: "Let a recording start and end softly.",
    action: "Fade",
    suffix: "-faded",
    fields: [number("fadeIn", "Fade in, seconds", "2"), number("fadeOut", "Fade out, seconds", "3")],
    effects: ({ fadeIn, fadeOut }) => [
      { kind: "fadeIn", seconds: readNumber(fadeIn, "Fade in", 0, 600) },
      { kind: "fadeOut", seconds: readNumber(fadeOut, "Fade out", 0, 600) },
    ],
  }),
  recipe({
    id: "remove-silence",
    name: "Silence remover",
    description: "Shorten long pauses in a recording.",
    keywords: "pause gap",
    action: "Remove",
    suffix: "-short",
    fields: [number("limit", "Silence is below, in dB", "-45"), number("keep", "Longest pause to keep, seconds", "0.5")],
    effects: ({ limit, keep }) => [{ kind: "silence", decibels: readNumber(limit, "The limit", -90, 0), keep: readNumber(keep, "The pause", 0, 60) }],
  }),
  recipe({
    id: "audio-speed",
    name: "Audio speed and pitch",
    description: "Play faster or slower, or higher or lower, each on its own.",
    keywords: "tempo semitones transpose slow down",
    action: "Change",
    suffix: "-changed",
    fields: [number("speed", "Speed, 1 is normal", "1.25"), number("pitch", "Pitch in semitones, 0 is normal", "0")],
    effects: ({ speed, pitch }) => {
      const factor = readNumber(speed, "Speed", 0.25, 4);
      const semitones = readNumber(pitch, "Pitch", -24, 24);
      return [...(factor === 1 ? [] : [{ kind: "speed", factor }]), ...(semitones ? [{ kind: "pitch", semitones }] : [])];
    },
  }),
  recipe({
    id: "reduce-noise",
    name: "Noise reducer",
    description: "Lower background noise in speech recordings.",
    keywords: "denoise hiss voice",
    action: "Reduce",
    note: "Made for speech. Music can be damaged. It runs on this computer only.",
    suffix: "-clean",
    fields: [],
    effects: () => [{ kind: "denoise" }],
  }),
  recipe({
    id: "extract-channel",
    name: "Channel extractor",
    description: "Save one channel of a recording as a mono file.",
    keywords: "left right",
    action: "Extract",
    suffix: "-channel",
    fields: [choice("channel", "Channel", ["1 (left)", "2 (right)", "3", "4", "5", "6", "7", "8"])],
    effects: ({ channel }) => [{ kind: "pick", channel: Number.parseInt(channel) }],
  }),
  {
    id: "audio-tags",
    name: "Audio tag editor",
    description: "Read and change title, artist, album and other details.",
    keywords: "metadata id3",
    category: "Audio",
    needsPage: true,
    action: "Run",
    note: "Empty fields stay as they are. Enter a single - to remove a detail. Changes are saved in a new copy. WMA files are not supported.",
    fields: [filesField, ...Object.entries(tagFields).map(([id, label]) => text(id, label))],
    run: async (values) => {
      const entries = Object.keys(tagFields).filter((id) => values[id].trim()).map((id) => [id, values[id].trim() === "-" ? "" : values[id].trim()]);
      const files = list(values);
      if (!files.length) throw new Error("Choose at least one file first.");
      const results = [];
      for (const path of files) {
        const saved = entries.length ? await invoke<string>("write_audio_tags", { path, changes: Object.fromEntries(entries) }) : path;
        const tags = await invoke<Record<string, string>>("read_audio_tags", { path: saved });
        const lines = Object.entries(tagFields).flatMap(([id, label]) => (tags[id] ? [`${label}: ${tags[id]}`] : []));
        results.push([saved, ...(lines.length ? lines : ["No details found"])].join("\n"));
      }
      return { text: results.join("\n\n"), notice: entries.length ? "Saved as new copies." : "Nothing was changed." };
    },
  },
];
