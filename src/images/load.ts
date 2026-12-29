import { invoke } from "@tauri-apps/api/core";

export type Loaded = { image: CanvasImageSource; width: number; height: number; close: () => void };
export type Kind = "png" | "jpeg" | "webp" | "avif" | "bmp" | "tiff" | "ico";
export type Quality = { percent: number } | { maxBytes: number } | "lossless";

export const imageExtensions = ["png", "jpg", "jpeg", "webp", "avif", "bmp", "gif", "ico", "svg", "tif", "tiff", "heic", "heif", "dng", "cr2", "cr3", "nef", "arw", "raf", "orf", "rw2"];
export const needsPage = (path: string) => /\.(avif|svg)$/i.test(path);

const MAX_PIXELS = 100_000_000;
const SVG_DEFAULT_SIDE = 1024;

export async function decodeImage(blob: Blob): Promise<Loaded> {
  const url = URL.createObjectURL(blob);
  const image = new Image();
  image.src = url;
  try {
    await image.decode();
  } catch {
    URL.revokeObjectURL(url);
    throw new Error("The image is damaged or not supported.");
  }
  const width = image.naturalWidth || SVG_DEFAULT_SIDE;
  const height = image.naturalHeight || SVG_DEFAULT_SIDE;
  if (width * height > MAX_PIXELS) {
    URL.revokeObjectURL(url);
    throw new Error(`The image is too large: ${width} x ${height} pixels.`);
  }
  return { image, width, height, close: () => URL.revokeObjectURL(url) };
}

export async function openImage(path: string) {
  const bytes = await invoke<ArrayBuffer>("open_image", { path });
  return decodeImage(new Blob([bytes], { type: /\.svg$/i.test(path) ? "image/svg+xml" : "" }));
}

function pixelRequest(canvas: OffscreenCanvas, kind: Kind, quality: Quality) {
  const { width, height } = canvas;
  const pixels = canvas.getContext("2d")!.getImageData(0, 0, width, height).data;
  const headers = { size: JSON.stringify([width, height]), kind: JSON.stringify(kind), quality: JSON.stringify(quality) };
  return { bytes: new Uint8Array(pixels.buffer), headers };
}

export async function encodeCanvas(canvas: OffscreenCanvas, kind: Kind, quality: Quality) {
  const { bytes, headers } = pixelRequest(canvas, kind, quality);
  return new Uint8Array(await invoke<ArrayBuffer>("encode_image", bytes, { headers }));
}

export function saveCanvas(canvas: OffscreenCanvas, kind: Kind, quality: Quality, source: string, folder: string | null, suffix: string) {
  const { bytes, headers } = pixelRequest(canvas, kind, quality);
  const paths = { source: encodeURIComponent(JSON.stringify(source)), folder: encodeURIComponent(JSON.stringify(folder)), suffix: JSON.stringify(suffix) };
  return invoke<{ path: string; bytes: number; sourceBytes: number }>("save_image", bytes, { headers: { ...headers, ...paths } });
}

export async function dataUrl(blob: Blob) {
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
}

export async function convertOnPage(path: string, kind: Kind, quality: Quality, folder: string | null, bounds: { width: number; height: number } | null) {
  const { image, width, height, close } = await openImage(path);
  try {
    const scale = bounds ? Math.min(1, bounds.width / width, bounds.height / height) : 1;
    const canvas = new OffscreenCanvas(Math.max(1, Math.round(width * scale)), Math.max(1, Math.round(height * scale)));
    const context = canvas.getContext("2d")!;
    context.imageSmoothingQuality = "high";
    context.drawImage(image, 0, 0, canvas.width, canvas.height);
    return await saveCanvas(canvas, kind, quality, path, folder, "");
  } finally {
    close();
  }
}
