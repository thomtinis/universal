import { zipSync } from "fflate";
import { dataUrl, decodeImage, encodeCanvas, openImage, type Loaded } from "../images/load.ts";
import { pickedFile } from "./textFiles.ts";
import { check, choice, color, file, number, paths, readNumber, readWhole, type FormTool, type Output } from "./tool.ts";

const page = { needsPage: true, category: "Images", action: "Create" } as const;
const MAX_PICTURES = 300;
const MAX_PIXELS = 100_000_000;
const iconSides = [16, 32, 48, 64, 128, 180, 192, 256, 512];

function canvasOf(width: number, height: number, background?: string) {
  if (Math.max(width, height) > 16_000 || width * height > MAX_PIXELS) throw new Error(`The result would be too large: ${width} x ${height} pixels.`);
  const canvas = new OffscreenCanvas(width, height);
  const context = canvas.getContext("2d")!;
  context.imageSmoothingQuality = "high";
  if (background) {
    context.fillStyle = background;
    context.fillRect(0, 0, width, height);
  }
  return { canvas, context };
}

async function withPictures<T>(list: string, use: (name: string, picture: Loaded, index: number) => T) {
  const names = list.split("\n").filter(Boolean);
  if (!names.length) throw new Error("Choose some pictures first.");
  if (names.length > MAX_PICTURES) throw new Error(`Choose at most ${MAX_PICTURES} pictures.`);
  const results: T[] = [];
  for (const [index, name] of names.entries()) {
    const picture = await openImage(name).catch((error) => {
      throw new Error(`${name}: ${error instanceof Error ? error.message : error}`);
    });
    try {
      results.push(use(name.replace(/^.*[\\/]/, ""), picture, index));
    } finally {
      picture.close();
    }
  }
  return results;
}

async function output(canvas: OffscreenCanvas, name: string): Promise<Output> {
  const blob = await canvas.convertToBlob({ type: "image/png" });
  return { text: `${canvas.width} x ${canvas.height} pixels`, image: await dataUrl(blob), file: { name, bytes: new Uint8Array(await blob.arrayBuffer()) } };
}

export function rowsOf(ratios: readonly number[], width: number, wanted: number, gap: number) {
  const rows: { start: number; end: number; height: number }[] = [];
  let start = 0;
  let total = 0;
  ratios.forEach((ratio, index) => {
    total += ratio;
    const height = (width - gap * (index - start)) / total;
    if (height <= wanted || index === ratios.length - 1) {
      rows.push({ start, end: index + 1, height: Math.max(1, Math.min(height, wanted * 1.5)) });
      start = index + 1;
      total = 0;
    }
  });
  return rows;
}

export const sheetTools: FormTool[] = [
  {
    ...page,
    id: "contact-sheet",
    name: "Contact sheet",
    description: "Show many pictures with their names on one page.",
    keywords: "overview thumbnails index print",
    fields: [paths("files", "Pictures"), number("columns", "Columns", "5"), number("side", "Size of each picture in pixels", "300"), check("names", "Write the file names", true), color("background", "Background", "#ffffff")],
    run: async ({ files, columns, side, names, background }) => {
      const across = readWhole(columns, "Columns", 1, 50);
      const cell = readWhole(side, "Size", 32, 2000);
      const gap = Math.round(cell * 0.08);
      const label = names ? Math.round(Math.max(12, cell * 0.07)) : 0;
      const count = files.split("\n").filter(Boolean).length;
      const step = cell + gap;
      const { canvas, context } = canvasOf(across * step + gap, Math.ceil(count / across) * (step + label * 1.6) + gap, background);
      const [red, green, blue] = [1, 3, 5].map((start) => parseInt(background.slice(start, start + 2), 16));
      context.fillStyle = red * 0.299 + green * 0.587 + blue * 0.114 > 140 ? "#222222" : "#eeeeee";
      context.font = `${label}px "Segoe UI", sans-serif`;
      context.textAlign = "center";
      await withPictures(files, (name, picture, index) => {
        const x = gap + (index % across) * step;
        const y = gap + Math.floor(index / across) * (step + label * 1.6);
        const scale = Math.min(cell / picture.width, cell / picture.height);
        const [width, height] = [picture.width * scale, picture.height * scale];
        context.drawImage(picture.image, x + (cell - width) / 2, y + (cell - height) / 2, width, height);
        if (!label) return;
        let shown = name;
        while (shown.length > 4 && context.measureText(shown).width > cell) shown = `${shown.slice(0, -2).trimEnd()}…`;
        context.fillText(shown, x + cell / 2, y + cell + label * 1.2);
      });
      return output(canvas, "contact-sheet.png");
    },
  },
  {
    ...page,
    id: "collage",
    name: "Image collage",
    description: "Arrange pictures in tidy rows that fill the whole width.",
    keywords: "photo grid mosaic",
    note: "Pictures keep their shape and nothing is cut off.",
    fields: [paths("files", "Pictures"), number("width", "Width in pixels", "2000"), number("row", "Row height in pixels", "500"), number("gap", "Space between pictures", "10"), number("corner", "Round corners in pixels", "0"), color("background", "Background", "#ffffff")],
    run: async ({ files, width, row, gap, corner, background }) => {
      const whole = readWhole(width, "Width", 100, 16_000);
      const wanted = readWhole(row, "Row height", 20, 8000);
      const space = readWhole(gap, "Space", 0, 500);
      const radius = readWhole(corner, "Corners", 0, 1000);
      const small = await withPictures(files, (_, picture) => {
        const scale = Math.min(1, (wanted * 1.5) / picture.height);
        const copy = canvasOf(Math.max(1, Math.round(picture.width * scale)), Math.max(1, Math.round(picture.height * scale)));
        copy.context.drawImage(picture.image, 0, 0, copy.canvas.width, copy.canvas.height);
        return copy.canvas;
      });
      const inner = whole - 2 * space;
      if (inner < 50) throw new Error("The space between the pictures is too large.");
      const ratios = small.map((picture) => picture.width / picture.height);
      const rows = rowsOf(ratios, inner, wanted, space);
      const { canvas, context } = canvasOf(whole, Math.ceil(rows.reduce((sum, { height }) => sum + height + space, space)), background);
      let y = space;
      for (const { start, end, height } of rows) {
        let x = space;
        for (let index = start; index < end; index++) {
          const wide = ratios[index] * height;
          context.save();
          context.beginPath();
          context.roundRect(x, y, wide, height, Math.min(radius, wide / 2, height / 2));
          context.clip();
          context.drawImage(small[index], x, y, wide, height);
          context.restore();
          x += wide + space;
        }
        y += height + space;
      }
      return output(canvas, "collage.png");
    },
  },
  {
    ...page,
    id: "icon-set",
    name: "Favicon and app icons",
    description: "Create all icon sizes for websites and apps from one picture.",
    keywords: "favicon ico manifest apple touch android",
    note: "Use a square picture with at least 512 pixels, or an SVG.",
    fields: [file("file", "Picture"), number("space", "Empty border in percent", "0"), choice("fill", "Background", ["Transparent", "Color"]), color("background", "Background color", "#ffffff")],
    run: async ({ space, fill, background }, files) => {
      const border = readNumber(space, "Border", 0, 40) / 100;
      const picture = await decodeImage(pickedFile(files));
      try {
        const draw = (side: number) => {
          const { canvas, context } = canvasOf(side, side, fill === "Color" ? background : undefined);
          const scale = (side * (1 - 2 * border)) / Math.max(picture.width, picture.height);
          const [width, height] = [picture.width * scale, picture.height * scale];
          context.drawImage(picture.image, (side - width) / 2, (side - height) / 2, width, height);
          return canvas;
        };
        const entries: Record<string, Uint8Array> = {};
        for (const side of iconSides) {
          const name = side === 180 ? "apple-touch-icon.png" : `icon-${side}.png`;
          entries[name] = await encodeCanvas(draw(side), "png", "lossless");
        }
        entries["favicon.ico"] = await encodeCanvas(draw(256), "ico", "lossless");
        const icons = [192, 512].map((side) => ({ src: `icon-${side}.png`, sizes: `${side}x${side}`, type: "image/png" }));
        entries["site.webmanifest"] = new TextEncoder().encode(JSON.stringify({ icons }, null, 2));
        const html = '<link rel="icon" href="favicon.ico" sizes="any">\n<link rel="icon" type="image/png" sizes="32x32" href="icon-32.png">\n<link rel="apple-touch-icon" href="apple-touch-icon.png">\n<link rel="manifest" href="site.webmanifest">';
        entries["add-to-head.html"] = new TextEncoder().encode(html);
        const small = Math.max(picture.width, picture.height) < 512 && !/\.svg$/i.test(pickedFile(files).name);
        return {
          text: `${Object.keys(entries).sort().join("\n")}\n\nAdd this to the head of your page:\n${html}`,
          notice: small ? "The picture has fewer than 512 pixels, so the large icons look soft." : undefined,
          image: await dataUrl(await draw(256).convertToBlob({ type: "image/png" })),
          file: { name: "icons.zip", bytes: zipSync(entries) },
        };
      } finally {
        picture.close();
      }
    },
  },
];
