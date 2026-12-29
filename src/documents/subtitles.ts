export type Cue = { start: number; end: number; text: string };
export type SubtitleKind = "srt" | "vtt" | "ass";

const stamp = /(?:(\d+):)?(\d{1,2}):(\d{1,2})[.,](\d{1,3})/;

function seconds(text: string) {
  const found = stamp.exec(text);
  if (!found) return NaN;
  const [, hours = "0", minutes, whole, part] = found;
  return Number(hours) * 3600 + Number(minutes) * 60 + Number(whole) + Number(part) / 10 ** part.length;
}

function parseAss(source: string): Cue[] {
  let columns: string[] = [];
  let inEvents = false;
  const cues: Cue[] = [];
  for (const line of source.split("\n")) {
    if (line.startsWith("[")) inEvents = /^\[events\]/i.test(line);
    else if (inEvents && /^format:/i.test(line)) columns = line.slice(7).split(",").map((name) => name.trim().toLowerCase());
    else if (inEvents && /^dialogue:/i.test(line)) {
      const parts = line.slice(9).split(",");
      const place = columns.indexOf("text");
      if (place < 0) throw new Error("This ASS file has no text column.");
      const text = parts
        .slice(place)
        .join(",")
        .replace(/\{\\i1\}/g, "<i>")
        .replace(/\{\\i0\}/g, "</i>")
        .replace(/\{\\b1\}/g, "<b>")
        .replace(/\{\\b0\}/g, "</b>")
        .replace(/\{[^}]*\}/g, "")
        .replace(/\\N/gi, "\n")
        .replace(/\\h/g, " ")
        .trim();
      cues.push({ start: seconds(parts[columns.indexOf("start")] ?? ""), end: seconds(parts[columns.indexOf("end")] ?? ""), text });
    }
  }
  return cues.sort((first, second) => first.start - second.start);
}

export function parseSubtitles(raw: string): Cue[] {
  const source = raw.replace(/^\ufeff/, "").replace(/\r\n?/g, "\n");
  const cues = /^\[(script info|v4\+? styles|events)\]/im.test(source)
    ? parseAss(source)
    : source.split(/\n{2,}/).flatMap((block) => {
        const lines = block.split("\n");
        const place = lines.findIndex((line) => line.includes("-->"));
        if (place < 0 || /^(NOTE|STYLE|REGION)\b/.test(lines[0])) return [];
        const [start, end] = lines[place].split("-->").map(seconds);
        const text = lines
          .slice(place + 1)
          .join("\n")
          .replace(/<\/?(?!\/?[bi]>)[^>]+>/g, "")
          .trim();
        return [{ start, end, text }];
      });
  const usable = cues.filter((cue) => Number.isFinite(cue.start) && Number.isFinite(cue.end) && cue.text);
  if (!usable.length) throw new Error("No subtitles were found. Use an SRT, VTT or ASS file.");
  return usable;
}

function time(value: number, separator: string, digits: number) {
  const unit = 10 ** digits;
  const total = Math.max(0, Math.round(value * unit));
  const pad = (part: number, width = 2) => String(part).padStart(width, "0");
  const whole = Math.floor(total / unit);
  const hours = Math.floor(whole / 3600);
  return `${digits === 2 ? hours : pad(hours)}:${pad(Math.floor(whole / 60) % 60)}:${pad(whole % 60)}${separator}${pad(total % unit, digits)}`;
}

const assHeader = `[Script Info]
ScriptType: v4.00+
PlayResX: 1920
PlayResY: 1080

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Arial,64,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,3,1,2,60,60,50,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text`;

export function writeSubtitles(cues: readonly Cue[], kind: SubtitleKind) {
  if (kind === "ass") {
    const styled = (text: string) => text.replace(/<(\/?)([bi])>/g, (_, off, tag) => `{\\${tag}${off ? 0 : 1}}`).replace(/\n/g, "\\N");
    return `${assHeader}\n${cues.map((cue) => `Dialogue: 0,${time(cue.start, ".", 2)},${time(cue.end, ".", 2)},Default,,0,0,0,,${styled(cue.text)}`).join("\n")}\n`;
  }
  const separator = kind === "srt" ? "," : ".";
  const range = (cue: Cue) => `${time(cue.start, separator, 3)} --> ${time(cue.end, separator, 3)}`;
  if (kind === "vtt") return `WEBVTT\n\n${cues.map((cue) => `${range(cue)}\n${cue.text}\n`).join("\n")}`;
  return cues.map((cue, index) => `${index + 1}\n${range(cue)}\n${cue.text}\n`).join("\n");
}

export function shiftSubtitles(cues: readonly Cue[], delay: number, speed: number) {
  const moved = cues.map((cue) => ({ ...cue, start: cue.start * speed + delay, end: cue.end * speed + delay })).filter((cue) => cue.end > 0);
  if (!moved.length) throw new Error("All subtitles would end before the video starts.");
  return moved.map((cue) => ({ ...cue, start: Math.max(0, cue.start) }));
}
