export type Point = readonly [number, number];
export type Mark = {
  kind: "text" | "pen" | "arrow" | "box" | "step" | "blur" | "cover";
  points: readonly Point[];
  text: string;
  color: string;
  size: number;
};
export type Edit = {
  crop: { x: number; y: number; width: number; height: number };
  aspect: string;
  turns: number;
  angle: number;
  flipX: boolean;
  flipY: boolean;
  scale: number;
  brightness: number;
  contrast: number;
  saturation: number;
  hue: number;
  grayscale: number;
  sepia: number;
  blur: number;
  sharpen: number;
  replaceBackground: boolean;
  tolerance: number;
  background: string;
  clearBackground: boolean;
  border: number;
  borderColor: string;
  radius: number;
  watermark: string;
  watermarkPlace: string;
  watermarkOpacity: number;
  marks: readonly Mark[];
};

export const unchanged: Edit = {
  crop: { x: 0, y: 0, width: 1, height: 1 },
  aspect: "Free",
  turns: 0,
  angle: 0,
  flipX: false,
  flipY: false,
  scale: 100,
  brightness: 100,
  contrast: 100,
  saturation: 100,
  hue: 0,
  grayscale: 0,
  sepia: 0,
  blur: 0,
  sharpen: 0,
  replaceBackground: false,
  tolerance: 12,
  background: "#ffffff",
  clearBackground: false,
  border: 0,
  borderColor: "#000000",
  radius: 0,
  watermark: "",
  watermarkPlace: "Bottom right",
  watermarkOpacity: 50,
  marks: [],
};

export const aspects: Record<string, number> = { Free: 0, "1:1": 1, "4:3": 4 / 3, "3:2": 3 / 2, "16:9": 16 / 9, "3:4": 3 / 4, "9:16": 9 / 16 };
export const places = ["Top left", "Top right", "Center", "Bottom left", "Bottom right", "Tiled"] as const;

const MAX_SIDE = 16_384;
const MAX_PIXELS = 100_000_000;

export function cropArea(edit: Edit, width: number, height: number) {
  const { crop } = edit;
  const area = { x: crop.x * width, y: crop.y * height, width: crop.width * width, height: crop.height * height };
  const ratio = aspects[edit.aspect];
  if (ratio) {
    const fitted = Math.min(area.width, area.height * ratio);
    area.x += (area.width - fitted) / 2;
    area.y += (area.height - fitted / ratio) / 2;
    area.width = fitted;
    area.height = fitted / ratio;
  }
  return { x: Math.round(area.x), y: Math.round(area.y), width: Math.max(1, Math.round(area.width)), height: Math.max(1, Math.round(area.height)) };
}

export function outerSize(width: number, height: number, degrees: number) {
  const angle = (degrees * Math.PI) / 180;
  const [sin, cos] = [Math.abs(Math.sin(angle)), Math.abs(Math.cos(angle))];
  const round = (value: number) => Math.max(1, Math.round(value - 1e-6));
  return { width: round(width * cos + height * sin), height: round(width * sin + height * cos) };
}

export function clearFromEdges({ data, width, height }: ImageData, tolerance: number) {
  const [red, green, blue, alpha] = data;
  const limit = (tolerance / 100) * 441.7;
  const seen = new Uint8Array(width * height);
  const waiting: number[] = [];
  const visit = (index: number) => {
    if (seen[index]) return;
    const at = index * 4;
    const near = Math.hypot(data[at] - red, data[at + 1] - green, data[at + 2] - blue) <= limit && Math.abs(data[at + 3] - alpha) <= 2.55 * tolerance;
    if (!near) return;
    seen[index] = 1;
    waiting.push(index);
  };
  for (let x = 0; x < width; x++) {
    visit(x);
    visit((height - 1) * width + x);
  }
  for (let y = 0; y < height; y++) {
    visit(y * width);
    visit(y * width + width - 1);
  }
  while (waiting.length) {
    const index = waiting.pop()!;
    const x = index % width;
    if (x > 0) visit(index - 1);
    if (x < width - 1) visit(index + 1);
    if (index >= width) visit(index - width);
    if (index < width * (height - 1)) visit(index + width);
    data[index * 4 + 3] = 0;
  }
}

export function sharpen(sharp: Uint8ClampedArray, soft: Uint8ClampedArray, amount: number) {
  for (let at = 0; at < sharp.length; at++) {
    if (at % 4 !== 3) sharp[at] += (sharp[at] - soft[at]) * amount;
  }
}

function canvasOf(width: number, height: number) {
  if (Math.max(width, height) > MAX_SIDE || width * height > MAX_PIXELS) throw new Error("The result would be too large.");
  const canvas = new OffscreenCanvas(width, height);
  const context = canvas.getContext("2d", { willReadFrequently: false })!;
  context.imageSmoothingQuality = "high";
  return { canvas, context };
}

function drawWithPaddedEdges(context: OffscreenCanvasRenderingContext2D, source: OffscreenCanvas, pad: number) {
  const { width, height } = source;
  const columns = [[0, 1, -pad, pad], [0, width, 0, width], [width - 1, 1, width, pad]];
  const rows = [[0, 1, -pad, pad], [0, height, 0, height], [height - 1, 1, height, pad]];
  for (const [fromX, takeX, toX, sizeX] of columns) {
    for (const [fromY, takeY, toY, sizeY] of rows) context.drawImage(source, fromX, fromY, takeX, takeY, toX, toY, sizeX, sizeY);
  }
}

function blurred(source: OffscreenCanvas, radius: number) {
  const pad = Math.ceil(radius * 3);
  const padded = canvasOf(source.width + 2 * pad, source.height + 2 * pad);
  padded.context.translate(pad, pad);
  drawWithPaddedEdges(padded.context, source, pad);
  const { canvas, context } = canvasOf(source.width, source.height);
  context.filter = `blur(${radius}px)`;
  context.drawImage(padded.canvas, -pad, -pad);
  return canvas;
}

function drawMark(context: OffscreenCanvasRenderingContext2D, mark: Mark, width: number, height: number) {
  const unit = Math.min(width, height) / 100;
  const points = mark.points.map(([x, y]) => [x * width, y * height] as const);
  const [[startX, startY]] = points;
  const [endX, endY] = points.at(-1)!;
  context.strokeStyle = context.fillStyle = mark.color;
  context.lineWidth = Math.max(1, mark.size * unit * 0.2);
  context.lineCap = context.lineJoin = "round";
  if (mark.kind === "text") {
    context.font = `600 ${mark.size * unit}px "Segoe UI", sans-serif`;
    context.textBaseline = "top";
    mark.text.split("\n").forEach((line, index) => context.fillText(line, startX, startY + index * mark.size * unit * 1.25));
    return;
  }
  const area = [Math.min(startX, endX), Math.min(startY, endY), Math.abs(endX - startX), Math.abs(endY - startY)] as const;
  if (mark.kind === "cover") {
    context.fillStyle = "#000000";
    context.fillRect(Math.floor(area[0]), Math.floor(area[1]), Math.ceil(area[2]) + 1, Math.ceil(area[3]) + 1);
    return;
  }
  if (mark.kind === "blur") {
    if (area[2] < 1 || area[3] < 1) return;
    const cell = Math.max(4, mark.size * unit * 0.5);
    const small = canvasOf(Math.max(1, Math.round(area[2] / cell)), Math.max(1, Math.round(area[3] / cell)));
    small.context.drawImage(context.canvas, ...area, 0, 0, small.canvas.width, small.canvas.height);
    context.drawImage(small.canvas, ...area);
    return;
  }
  if (mark.kind === "step") {
    const radius = Math.max(8, mark.size * unit * 0.6);
    context.beginPath();
    context.arc(startX, startY, radius, 0, Math.PI * 2);
    context.fill();
    const channels = [1, 3, 5].map((at) => parseInt(mark.color.slice(at, at + 2), 16));
    context.fillStyle = channels[0] * 0.299 + channels[1] * 0.587 + channels[2] * 0.114 > 150 ? "#000000" : "#ffffff";
    context.font = `700 ${radius * 1.2}px "Segoe UI", sans-serif`;
    context.textAlign = "center";
    context.textBaseline = "middle";
    context.fillText(mark.text, startX, startY + radius * 0.06);
    context.textAlign = "start";
    return;
  }
  if (mark.kind === "box") {
    context.strokeRect(...area);
    return;
  }
  context.beginPath();
  context.moveTo(startX, startY);
  for (const [x, y] of points) context.lineTo(x, y);
  if (mark.kind === "arrow") {
    const direction = Math.atan2(endY - startY, endX - startX);
    const length = context.lineWidth * 4;
    for (const side of [-0.5, 0.5]) {
      context.moveTo(endX, endY);
      context.lineTo(endX - length * Math.cos(direction + side), endY - length * Math.sin(direction + side));
    }
  }
  context.stroke();
}

function drawWatermark(context: OffscreenCanvasRenderingContext2D, edit: Edit, width: number, height: number) {
  const size = Math.min(width, height) * 0.05;
  const margin = size * 0.6;
  context.save();
  context.globalAlpha = edit.watermarkOpacity / 100;
  context.font = `600 ${size}px "Segoe UI", sans-serif`;
  context.fillStyle = "#ffffff";
  context.shadowColor = "#000000";
  context.shadowBlur = size * 0.15;
  context.textBaseline = "middle";
  const textWidth = context.measureText(edit.watermark).width;
  if (edit.watermarkPlace === "Tiled") {
    context.rotate(-Math.PI / 6);
    for (let y = -height; y < height * 2; y += size * 4) {
      for (let x = -width; x < width * 2; x += textWidth + size * 3) context.fillText(edit.watermark, x, y);
    }
  } else {
    const [right, bottom] = [edit.watermarkPlace.endsWith("right"), edit.watermarkPlace.startsWith("Bottom")];
    const center = edit.watermarkPlace === "Center";
    const x = center ? (width - textWidth) / 2 : right ? width - textWidth - margin : margin;
    const y = center ? height / 2 : bottom ? height - margin - size / 2 : margin + size / 2;
    context.fillText(edit.watermark, x, y);
  }
  context.restore();
}

export function render(image: CanvasImageSource, width: number, height: number, edit: Edit): OffscreenCanvas {
  const area = cropArea(edit, width, height);
  const degrees = edit.turns * 90 + edit.angle;
  const scale = edit.scale / 100;
  const inner = { width: Math.max(1, Math.round(area.width * scale)), height: Math.max(1, Math.round(area.height * scale)) };
  const size = outerSize(inner.width, inner.height, degrees);

  let { canvas, context } = canvasOf(size.width, size.height);
  context.filter = [
    `brightness(${edit.brightness}%)`,
    `contrast(${edit.contrast}%)`,
    `saturate(${edit.saturation}%)`,
    `hue-rotate(${edit.hue}deg)`,
    `grayscale(${edit.grayscale}%)`,
    `sepia(${edit.sepia}%)`,
  ].join(" ");
  context.translate(size.width / 2, size.height / 2);
  context.rotate((degrees * Math.PI) / 180);
  context.scale(edit.flipX ? -1 : 1, edit.flipY ? -1 : 1);
  context.drawImage(image, area.x, area.y, area.width, area.height, -inner.width / 2, -inner.height / 2, inner.width, inner.height);
  context.resetTransform();
  context.filter = "none";

  if (edit.blur) {
    canvas = blurred(canvas, edit.blur);
    context = canvas.getContext("2d")!;
  }
  if (edit.sharpen) {
    const pixels = context.getImageData(0, 0, size.width, size.height);
    const soft = blurred(canvas, 1.5).getContext("2d")!.getImageData(0, 0, size.width, size.height);
    sharpen(pixels.data, soft.data, edit.sharpen / 50);
    context.putImageData(pixels, 0, 0);
  }
  if (edit.replaceBackground) {
    const pixels = context.getImageData(0, 0, size.width, size.height);
    clearFromEdges(pixels, edit.tolerance);
    context.putImageData(pixels, 0, 0);
    if (!edit.clearBackground) {
      context.globalCompositeOperation = "destination-over";
      context.fillStyle = edit.background;
      context.fillRect(0, 0, size.width, size.height);
      context.globalCompositeOperation = "source-over";
    }
  }
  for (const mark of edit.marks) drawMark(context, mark, size.width, size.height);
  if (edit.watermark) drawWatermark(context, edit, size.width, size.height);
  if (!edit.border && !edit.radius) return canvas;

  const shortest = Math.min(size.width, size.height);
  const border = Math.round((shortest * edit.border) / 100);
  const framed = canvasOf(size.width + 2 * border, size.height + 2 * border);
  framed.context.beginPath();
  framed.context.roundRect(0, 0, framed.canvas.width, framed.canvas.height, (shortest * edit.radius) / 200);
  framed.context.clip();
  if (border) {
    framed.context.fillStyle = edit.borderColor;
    framed.context.fillRect(0, 0, framed.canvas.width, framed.canvas.height);
    framed.context.clearRect(border, border, size.width, size.height);
  }
  framed.context.drawImage(canvas, border, border);
  return framed.canvas;
}
