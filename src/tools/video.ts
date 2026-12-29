import { invoke } from "@tauri-apps/api/core";
import { dataUrl } from "../images/load.ts";
import { readTime, report, type FileReply } from "./audio.ts";
import { check, choice, number, path, paths, readNumber, readWhole, text, type Field, type FormTool, type Output, type Values } from "./tool.ts";

type Edit = { kind: string } & Record<string, unknown>;

const same = "Same as the original";
const formats: Record<string, string> = { MP4: "mp4", MKV: "mkv", MOV: "mov", AVI: "avi", WEBM: "webm", WMV: "wmv", MPEG: "mpeg", M4V: "m4v", FLV: "flv" };
const automatic = "Best match for the format";
const videoCodecs: Record<string, string | undefined> = { [automatic]: undefined, "Keep as it is, fast": "copy", "H.264": "h264", "H.265": "h265", VP9: "vp9", AV1: "av1", "MPEG-4": "mpeg4", "MPEG-2": "mpeg2", WMV: "wmv", FLV: "flv" };
const audioCodecs: Record<string, string | undefined> = { [automatic]: undefined, "No sound": "none", "Keep as it is": "copy", AAC: "aac", MP3: "mp3", Opus: "opus", Vorbis: "vorbis", FLAC: "flac", MP2: "mp2", WMA: "wma" };
const qualities: Record<string, string> = { Medium: "medium", "High, larger file": "high", "Small file": "small" };
const heights: Record<string, number> = { [same]: 0, "2160 (4K)": 2160, "1440 (QHD)": 1440, "1080 (Full HD)": 1080, "720 (HD)": 720, "480 (SD)": 480, "360 (small)": 360 };
const loopChoices: Record<string, number | undefined> = { [same]: undefined, "Repeat forever": 0, "Play once": 1, "Play 2 times": 2, "Play 3 times": 3, "Play 5 times": 5, "Play 10 times": 10 };

const engineNote = "Needs FFmpeg, which you can set up once on the Store page under Engines.";
const savedNote = "New files are saved beside the originals, which stay unchanged.";
const videosField = paths("files", "Video files");
const videoField = path("file", "Video file");
const gifsField = paths("files", "GIF files");
const formatField = choice("format", "Format", [same, ...Object.keys(formats)]);
const qualityField = choice("quality", "Quality", Object.keys(qualities));
const previewField = text("preview", "Time of the preview picture", "0:01");
const modeField = choice("mode", "Result", ["Save the video", "Only show a preview picture"]);

const list = (values: Values) => (values.files ?? values.file).split("\n").filter(Boolean);
const optional = (value: string, read: (value: string) => number) => (value.trim() ? read(value) : undefined);

async function process(files: readonly string[], job: { kind: string } & Record<string, unknown>) {
  if (!files.length) throw new Error("Choose at least one file first.");
  return report(await invoke<FileReply[]>("process_video", { paths: files, job }));
}

async function preview(file: string | undefined, time: string, edits: readonly Edit[]): Promise<Output> {
  if (!file) throw new Error("Choose a file first.");
  const bytes = await invoke<ArrayBuffer>("preview_video", { path: file, time: readTime(time, "the preview time"), edits });
  return { text: "Preview only. Nothing was saved.", image: await dataUrl(new Blob([bytes], { type: "image/png" })) };
}

const page = { category: "Video", needsPage: true, cancels: true } as const;

type Recipe = Pick<FormTool, "id" | "name" | "description" | "keywords" | "note"> & {
  action: string;
  fields: readonly Field[];
  suffix: string;
  timed?: boolean;
  edits: (values: Values) => Edit[];
};

const recipe = ({ fields, suffix, edits, note, timed, ...tool }: Recipe): FormTool => ({
  ...tool,
  ...page,
  note: [note, savedNote, engineNote].filter(Boolean).join(" "),
  fields: [videosField, ...fields, formatField, qualityField, ...(timed ? [] : [modeField, previewField])],
  run: (values) =>
    values.mode?.startsWith("Only")
      ? preview(list(values)[0], values.preview, edits(values))
      : process(list(values), { kind: "convert", edits: edits(values), output: { format: formats[values.format], quality: qualities[values.quality], suffix } }),
});

const gifEdit = ({ change, note, ...tool }: Omit<FormTool, "run" | "category"> & { change: (values: Values) => Record<string, unknown> }): FormTool => ({
  ...tool,
  ...page,
  note: [note, savedNote].filter(Boolean).join(" "),
  run: (values) => process(list(values), { kind: "gifEdit", edit: change(values) }),
});

const range = (start: string, end: string) => ({ start: readTime(start, "the start"), end: end.trim() ? readTime(end, "the end") : null });

export const videoTools: FormTool[] = [
  {
    ...page,
    id: "convert-video",
    name: "Video converter",
    description: "Convert videos to MP4, MKV, MOV, AVI, WEBM, WMV, MPEG, M4V or FLV.",
    keywords: "codec h264 h265 hevc vp9 av1 resolution frame rate batch gif to video",
    action: "Convert",
    note: `GIF files can be converted too. Only the first picture and sound track are kept, and separate subtitles are left out. H.265 can be missing on some computers. ${savedNote} ${engineNote}`,
    fields: [
      videosField,
      choice("format", "Format", Object.keys(formats)),
      choice("video", "Video codec", Object.keys(videoCodecs)),
      choice("audio", "Audio codec", Object.keys(audioCodecs)),
      choice("height", "Height in pixels", Object.keys(heights)),
      number("fps", "Frames per second, empty to keep"),
      qualityField,
    ],
    run: (values) => {
      const fps = optional(values.fps, (value) => readNumber(value, "Frames per second", 1, 240));
      const height = heights[values.height];
      const edits: Edit[] = [...(height ? [{ kind: "resize", width: 0, height }] : []), ...(fps ? [{ kind: "rate", fps }] : [])];
      const output = { format: formats[values.format], video: videoCodecs[values.video], audio: audioCodecs[values.audio], quality: qualities[values.quality], suffix: "" };
      return process(list(values), { kind: "convert", edits, output });
    },
  },
  {
    ...page,
    id: "compress-video",
    name: "Video compressor",
    description: "Make videos smaller, by quality or to a file size you choose.",
    keywords: "shrink reduce megabytes",
    action: "Compress",
    note: `${savedNote} ${engineNote}`,
    fields: [videosField, number("megabytes", "Largest size in MB, empty to use the quality"), choice("quality", "Quality", ["Small file", "Medium"]), choice("height", "Height in pixels", Object.keys(heights)), formatField],
    run: (values) => {
      const height = heights[values.height];
      const megabytes = optional(values.megabytes, (value) => readNumber(value, "The size", 0.05, 100_000));
      const output = { format: formats[values.format], quality: qualities[values.quality], megabytes, suffix: "-small" };
      return process(list(values), { kind: "convert", edits: height ? [{ kind: "resize", width: 0, height }] : [], output });
    },
  },
  recipe({
    id: "trim-video",
    name: "Video trimmer",
    description: "Keep only one part of a video.",
    keywords: "cut shorten",
    action: "Trim",
    suffix: "-trimmed",
    timed: true,
    fields: [text("start", "Start", "0:00"), text("end", "End, empty for the end of the file", "0:10")],
    edits: ({ start, end }) => [{ kind: "trim", ...range(start, end) }],
  }),
  recipe({
    id: "cut-video",
    name: "Video cutter",
    description: "Remove a part from the middle of a video and join the rest.",
    keywords: "delete section",
    action: "Cut out",
    suffix: "-cut",
    timed: true,
    fields: [text("start", "Remove from", "0:05"), text("end", "Remove until", "0:10")],
    edits: ({ start, end }) => [{ kind: "cut", start: readTime(start, "the start"), end: readTime(end, "the end") }],
  }),
  {
    ...page,
    id: "split-video",
    name: "Video splitter",
    description: "Cut a video into several files.",
    keywords: "parts chapters",
    action: "Split",
    note: `For your own times, separate them with a comma, for example 1:30, 4:05. ${savedNote} ${engineNote}`,
    fields: [videosField, choice("mode", "Cut", ["After equal lengths", "At my times"]), text("times", "Length or times", "1:00"), formatField, qualityField],
    run: (values) => {
      const times = values.times.split(/,\s+|;/).filter((time) => time.trim()).map((time) => readTime(time, "the time"));
      if (!times.length) throw new Error("Enter at least one time.");
      const mine = values.mode === "At my times";
      const output = { format: formats[values.format], quality: qualities[values.quality], suffix: "-part" };
      return process(list(values), { kind: "split", every: mine ? null : times[0], cuts: mine ? times : [], output });
    },
  },
  {
    ...page,
    id: "merge-video",
    name: "Video merger",
    description: "Join several videos into one file.",
    keywords: "combine concatenate",
    action: "Merge",
    note: `Videos are joined in the order shown. The first one sets the picture size, and others get black bars if their shape differs. ${savedNote} ${engineNote}`,
    fields: [videosField, choice("format", "Format", Object.keys(formats)), qualityField],
    run: (values) => {
      if (list(values).length < 2) throw new Error("Choose at least two files.");
      return process(list(values), { kind: "merge", output: { format: formats[values.format], quality: qualities[values.quality], suffix: "-merged" } });
    },
  },
  recipe({
    id: "resize-video",
    name: "Video resizer",
    description: "Change the picture size of a video.",
    keywords: "scale resolution",
    action: "Resize",
    suffix: "-resized",
    fields: [number("width", "Width in pixels, 0 to fit", "1280"), number("height", "Height in pixels, 0 to fit", "0")],
    edits: ({ width, height }) => [{ kind: "resize", width: readWhole(width, "Width", 0, 16384), height: readWhole(height, "Height", 0, 16384) }],
  }),
  recipe({
    id: "crop-video",
    name: "Video cropper",
    description: "Cut away the edges of a video. Check the area with a preview picture first.",
    action: "Crop",
    suffix: "-cropped",
    fields: [number("x", "Left edge", "0"), number("y", "Top edge", "0"), number("width", "Width", "640"), number("height", "Height", "360")],
    edits: (values) => [{ kind: "crop", ...Object.fromEntries(["x", "y", "width", "height"].map((id) => [id, readWhole(values[id], id === "x" ? "Left edge" : id === "y" ? "Top edge" : id, 0, 16384)])) }],
  }),
  recipe({
    id: "rotate-video",
    name: "Video rotation and flip",
    description: "Turn or mirror a video.",
    keywords: "mirror upside down",
    action: "Change",
    suffix: "-turned",
    fields: [choice("degrees", "Turn clockwise", ["90", "180", "270", "0"]), check("mirror", "Mirror left and right"), check("flip", "Flip top and bottom")],
    edits: ({ degrees, mirror, flip }) => [
      ...(degrees === "0" ? [] : [{ kind: "rotate", degrees: Number(degrees) }]),
      ...(mirror ? [{ kind: "flip", vertical: false }] : []),
      ...(flip ? [{ kind: "flip", vertical: true }] : []),
    ],
  }),
  recipe({
    id: "video-speed",
    name: "Video speed",
    description: "Play a video faster or slower. The sound keeps its pitch.",
    keywords: "slow motion time lapse",
    action: "Change",
    suffix: "-speed",
    timed: true,
    fields: [number("speed", "Speed, 1 is normal", "2")],
    edits: ({ speed }) => [{ kind: "speed", factor: readNumber(speed, "Speed", 0.1, 20) }],
  }),
  recipe({
    id: "burn-subtitles",
    name: "Subtitle burner",
    description: "Draw subtitles from an SRT, VTT or ASS file into the picture.",
    keywords: "hardcode captions",
    action: "Add subtitles",
    suffix: "-subtitles",
    note: "The words become part of the picture and cannot be turned off.",
    timed: true,
    fields: [path("subtitles", "Subtitle file")],
    edits: ({ subtitles }) => {
      if (!subtitles) throw new Error("Choose a subtitle file.");
      return [{ kind: "subtitles", path: subtitles }];
    },
  }),
  {
    ...page,
    id: "video-frames",
    name: "Video frame extractor",
    description: "Save pictures from a video as PNG files in a new folder.",
    keywords: "stills images",
    action: "Extract",
    note: engineNote,
    fields: [videosField, number("every", "Seconds between pictures, 0 for every frame", "1")],
    run: (values) => process(list(values), { kind: "frames", every: readNumber(values.every, "The time", 0, 86_400) }),
  },
  {
    ...page,
    id: "video-thumbnail",
    name: "Video thumbnail maker",
    description: "Save one picture from each video.",
    keywords: "cover preview image",
    action: "Create",
    note: engineNote,
    fields: [videosField, text("time", "Time, empty for an early moment"), number("width", "Width in pixels, 0 for full size", "640")],
    run: (values) => process(list(values), { kind: "thumbnail", time: optional(values.time, (time) => readTime(time, "the time")) ?? null, width: readWhole(values.width, "Width", 0, 16384) }),
  },
  {
    ...page,
    id: "extract-subtitles",
    name: "Subtitle extractor",
    description: "Save the subtitle tracks of a video as text files.",
    keywords: "captions srt vtt ass",
    action: "Extract",
    note: `Subtitles that are pictures or part of the video image cannot be extracted. ${engineNote}`,
    fields: [videosField, choice("extension", "Format", ["srt", "vtt", "ass"])],
    run: (values) => process(list(values), { kind: "subtitles", extension: values.extension }),
  },
  {
    ...page,
    id: "extract-sound",
    name: "Sound extractor",
    description: "Save the sound of a video as an audio file.",
    keywords: "audio extraction mp3 music",
    action: "Extract",
    note: engineNote,
    fields: [videosField, choice("extension", "Format", ["mp3", "m4a", "wav", "flac", "opus", "ogg"])],
    run: (values) => process(list(values), { kind: "sound", extension: values.extension }),
  },
  {
    ...page,
    id: "replace-sound",
    name: "Sound replacer",
    description: "Give a video a new sound track. The picture is copied without loss.",
    keywords: "audio replacement music voice",
    action: "Replace",
    note: `Shorter sound ends in silence, and longer sound is cut at the end of the video. ${engineNote}`,
    fields: [videoField, path("sound", "Sound file")],
    run: (values) => {
      if (!values.sound) throw new Error("Choose a sound file.");
      return process(list(values), { kind: "replaceSound", sound: values.sound });
    },
  },
  {
    ...page,
    id: "media-details",
    name: "Video and GIF details",
    description: "Show length, size, frame rate and codecs.",
    keywords: "information codec metadata",
    action: "Show",
    note: `GIF files work without FFmpeg. For other files: ${engineNote}`,
    fields: [path("file", "File")],
    run: async ({ file }) => {
      if (!file) throw new Error("Choose a file first.");
      return invoke<string>("describe_media", { path: file });
    },
  },
  {
    ...page,
    id: "video-to-gif",
    name: "Video to GIF",
    description: "Turn a part of a video into an animated GIF.",
    keywords: "animation",
    action: "Create GIF",
    note: `${savedNote} ${engineNote}`,
    fields: [videosField, text("start", "Start", "0:00"), text("end", "End, empty for the end of the file", "0:05"), number("width", "Width in pixels", "480"), number("fps", "Frames per second", "12"), qualityField],
    run: (values) => {
      const edits = [
        { kind: "trim", ...range(values.start, values.end) },
        { kind: "rate", fps: readNumber(values.fps, "Frames per second", 1, 50) },
        { kind: "resize", width: readWhole(values.width, "Width", 16, 4096), height: 0 },
      ];
      return process(list(values), { kind: "convert", edits, output: { format: "gif", quality: qualities[values.quality], suffix: "" } });
    },
  },
  {
    ...page,
    id: "images-to-gif",
    name: "Images to GIF",
    description: "Make an animated GIF from pictures.",
    keywords: "animation slideshow",
    action: "Create GIF",
    note: "Pictures are used in the order shown. The first one sets the size. Transparent areas are kept.",
    fields: [paths("files", "Images"), number("time", "Time for each picture, ms", "500"), number("width", "Width in pixels, empty to keep"), choice("loops", "Repeat", Object.keys(loopChoices).slice(1))],
    run: (values) =>
      process(list(values), {
        kind: "gifFromImages",
        milliseconds: readNumber(values.time, "The time", 20, 600_000),
        width: optional(values.width, (value) => readWhole(value, "Width", 1, 4096)) ?? null,
        loops: loopChoices[values.loops],
      }),
  },
  gifEdit({
    id: "resize-gif",
    name: "GIF resizer and compressor",
    description: "Make GIF files smaller with fewer pixels, colors and frames.",
    keywords: "compress shrink scale",
    action: "Make smaller",
    fields: [gifsField, number("width", "Width in pixels, empty to keep"), choice("colors", "Colors for each frame", ["128", "256", "64", "32", "16"]), choice("tolerance", "Ignore small color changes", ["A little", "No", "Strongly"]), choice("keep", "Frames to keep", ["All", "Every 2nd", "Every 3rd"])],
    change: (values) => ({
      width: optional(values.width, (value) => readWhole(value, "Width", 1, 4096)) ?? null,
      colors: Number(values.colors),
      tolerance: { No: 0, "A little": 6, Strongly: 16 }[values.tolerance],
      keepEvery: { All: 1, "Every 2nd": 2, "Every 3rd": 3 }[values.keep],
      suffix: "-small",
    }),
  }),
  gifEdit({
    id: "gif-frames-edit",
    name: "GIF frame editor",
    description: "Reorder, remove or reverse the frames of a GIF.",
    keywords: "delete order reverse boomerang",
    action: "Save new GIF",
    note: "Examples: 1-10, 5, 12-8. A range that counts down plays backwards. Use Video and GIF details to see the number of frames.",
    fields: [gifsField, text("order", "New order, empty to keep"), text("remove", "Frames to remove"), check("reverse", "Reverse the result")],
    change: ({ order, remove, reverse }) => ({ order, remove, reverse: !!reverse, suffix: "-edited" }),
  }),
  gifEdit({
    id: "gif-speed",
    name: "GIF speed and looping",
    description: "Change how fast and how often a GIF plays.",
    keywords: "delay loop repeat slow",
    action: "Save new GIF",
    note: "Browsers show each frame for at least 20 ms.",
    fields: [gifsField, number("speed", "Speed, 1 is normal", "1"), number("time", "Time for each frame in ms, empty to keep"), choice("loops", "Repeat", Object.keys(loopChoices))],
    change: ({ speed, time, loops }) => ({
      speed: readNumber(speed, "Speed", 0.05, 50),
      milliseconds: optional(time, (value) => readNumber(value, "The time", 20, 600_000)) ?? null,
      loops: loopChoices[loops] ?? null,
      suffix: "-timed",
    }),
  }),
  {
    ...page,
    id: "gif-frames",
    name: "GIF frame extractor",
    description: "Save the frames of a GIF as PNG files in a new folder.",
    keywords: "stills pictures",
    action: "Extract",
    fields: [gifsField, text("frames", "Frames, empty for all")],
    run: (values) => process(list(values), { kind: "gifFrames", frames: values.frames }),
  },
];
