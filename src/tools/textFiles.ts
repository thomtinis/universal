import type { Files, Values } from "./tool.ts";

const MAX_TEXT_BYTES = 200_000_000;

export function pickedFile(files: Files, id = "file") {
  const picked = files[id]?.[0];
  if (!picked) throw new Error("Choose a file first.");
  return picked;
}

export async function readBytes(source: File) {
  if (source.size > MAX_TEXT_BYTES) throw new Error("Files over 200 MB are not supported by this tool.");
  return new Uint8Array(await source.arrayBuffer());
}

export function detectEncoding(bytes: Uint8Array) {
  if (bytes[0] === 0xff && bytes[1] === 0xfe) return "utf-16le";
  if (bytes[0] === 0xfe && bytes[1] === 0xff) return "utf-16be";
  try {
    new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    return "utf-8";
  } catch {
    return "windows-1252";
  }
}

export const decodeText = (bytes: Uint8Array) => new TextDecoder(detectEncoding(bytes)).decode(bytes);

export async function textInput(values: Values, files: Files) {
  const picked = files.file?.[0];
  return picked ? decodeText(await readBytes(picked)) : values.input;
}
