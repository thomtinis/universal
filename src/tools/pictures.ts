import { invoke } from "@tauri-apps/api/core";
import { dominantColors, simulateVision, visions } from "../images/colorMath.ts";
import { dataUrl, decodeImage } from "../images/load.ts";
import { toHex } from "./colors.ts";
import { pickedFile, readBytes } from "./textFiles.ts";
import { choice, file, lines, readWhole, number, type Files, type FormTool, type Output } from "./tool.ts";

const page = { needsPage: true, category: "Images" } as const;

async function drawPicked(files: Files, side: (width: number, height: number) => number) {
  const loaded = await decodeImage(pickedFile(files));
  try {
    const factor = side(loaded.width, loaded.height);
    const canvas = new OffscreenCanvas(Math.max(1, Math.round(loaded.width * factor)), Math.max(1, Math.round(loaded.height * factor)));
    const context = canvas.getContext("2d")!;
    context.imageSmoothingQuality = "high";
    context.drawImage(loaded.image, 0, 0, canvas.width, canvas.height);
    return { canvas, context };
  } finally {
    loaded.close();
  }
}

async function pictureOutput(canvas: OffscreenCanvas, name: string, text: string): Promise<Output> {
  const blob = await canvas.convertToBlob({ type: "image/png" });
  return { text, image: await dataUrl(blob), file: { name, bytes: new Uint8Array(await blob.arrayBuffer()) } };
}

const baseName = (files: Files) => pickedFile(files).name.replace(/\.[^.]*$/, "");

type FontReply = { extension: string; bytes: number[]; kept: number; missing: string };

async function changeFont(files: Files, target: string, wanted: string | null): Promise<Output> {
  const headers = { woff2: JSON.stringify(target === "WOFF2"), text: encodeURIComponent(JSON.stringify(wanted)) };
  const source = await readBytes(pickedFile(files));
  const font = await invoke<FontReply>("convert_font", source, { headers });
  const suffix = wanted === null ? "" : "-subset";
  const sizes = `${(source.length / 1000).toFixed(1)} KB to ${(font.bytes.length / 1000).toFixed(1)} KB`;
  return {
    text: wanted === null ? sizes : `${sizes}\n${font.kept} characters kept${font.missing ? `\nNot in this font: ${font.missing}` : ""}`,
    file: { name: `${baseName(files)}${suffix}.${font.extension}`, bytes: Uint8Array.from(font.bytes) },
  };
}

const fontNote = "Check the font's licence before you use or share the result. Fonts whose embedding flags forbid this are refused.";

export const pictureTools: FormTool[] = [
  {
    ...page,
    id: "svg-png",
    name: "SVG to PNG",
    description: "Turn an SVG drawing into a sharp PNG of any width.",
    keywords: "rasterize vector",
    action: "Convert",
    fields: [file("file", "SVG file"), number("width", "Width in pixels", "1024")],
    note: "Scripts and web content inside the SVG are not loaded.",
    run: async ({ width }, files) => {
      const wanted = readWhole(width, "Width", 1, 16_384);
      const { canvas } = await drawPicked(files, (natural) => wanted / natural);
      return pictureOutput(canvas, `${baseName(files)}.png`, `${canvas.width} x ${canvas.height} pixels`);
    },
  },
  {
    ...page,
    id: "image-palette",
    name: "Palette from an image",
    description: "Find the main colors of a picture.",
    keywords: "extract colors",
    action: "Find colors",
    fields: [file("file", "Image"), number("count", "Number of colors", "6")],
    run: async ({ count }, files) => {
      const wanted = readWhole(count, "Number of colors", 1, 32);
      const { canvas, context } = await drawPicked(files, (width, height) => Math.min(1, 160 / Math.max(width, height)));
      const colors = dominantColors(context.getImageData(0, 0, canvas.width, canvas.height).data, wanted);
      if (!colors.length) throw new Error("The image is fully transparent.");
      const strip = new OffscreenCanvas(colors.length * 60, 60);
      const painter = strip.getContext("2d")!;
      colors.forEach(({ rgb }, index) => {
        painter.fillStyle = toHex(rgb);
        painter.fillRect(index * 60, 0, 60, 60);
      });
      return pictureOutput(strip, "palette.png", colors.map(({ rgb, share }) => `${toHex(rgb)}  ${(share * 100).toFixed(1)}%`).join("\n"));
    },
  },
  {
    ...page,
    id: "color-vision",
    name: "Color blindness simulator",
    description: "See a picture the way people with color blindness may see it.",
    keywords: "accessibility protanopia deuteranopia tritanopia",
    action: "Simulate",
    fields: [file("file", "Image"), choice("vision", "Type", Object.keys(visions))],
    note: "This is an approximation. Real perception differs from person to person.",
    run: async ({ vision }, files) => {
      const { canvas, context } = await drawPicked(files, (width, height) => Math.min(1, 2000 / Math.max(width, height)));
      const pixels = context.getImageData(0, 0, canvas.width, canvas.height);
      simulateVision(pixels.data, visions[vision]);
      context.putImageData(pixels, 0, 0);
      return pictureOutput(canvas, `${baseName(files)}-simulated.png`, vision);
    },
  },
  {
    ...page,
    id: "font-inspector",
    name: "Font file inspector",
    description: "Show names, licence, features and embedding rights of a font.",
    keywords: "ttf otf woff2",
    action: "Inspect",
    fields: [file("file", "TTF, OTF, WOFF or WOFF2 file")],
    run: async (_, files) => {
      const rows = await invoke<[string, string][]>("inspect_font", await readBytes(pickedFile(files)));
      return rows.map(([label, value]) => `${label}: ${value || "none"}`).join("\n");
    },
  },
  {
    ...page,
    id: "font-converter",
    name: "Font converter",
    description: "Convert between TTF or OTF and the smaller WOFF2 for websites.",
    keywords: "woff ttf otf woff2",
    action: "Convert",
    fields: [file("file", "Font file"), choice("target", "Convert to", ["WOFF2", "TTF or OTF"])],
    note: `The letter shapes keep their TrueType or OpenType kind. ${fontNote}`,
    run: ({ target }, files) => changeFont(files, target, null),
  },
  {
    ...page,
    id: "font-subset",
    name: "Font subsetter",
    description: "Keep only the characters you need, for much smaller font files.",
    keywords: "woff2 reduce",
    action: "Create subset",
    fields: [
      file("file", "Font file"),
      lines("text", "Characters to keep", "ABCDEFGHIJKLMNOPQRSTUVWXYZ\nabcdefghijklmnopqrstuvwxyz\n0123456789 .,:;!?'\"()-"),
      choice("target", "Save as", ["WOFF2", "TTF or OTF"]),
    ],
    note: `Ligatures, kerning and other layout features are removed. ${fontNote}`,
    run: ({ text, target }, files) => changeFont(files, target, text),
  },
];
