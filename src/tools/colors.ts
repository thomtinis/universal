import { choice, color, number, readNumber, table, text, type FormTool } from "./tool.ts";

const category = "Images";
type Rgb = [number, number, number];

const clamp = (value: number, max = 1) => Math.min(max, Math.max(0, value));
const round = (value: number, places = 0) => Number(value.toFixed(places));

export function parseColor(value: string): Rgb {
  const input = value.trim().toLowerCase();
  const hex = /^#?([0-9a-f]{3}|[0-9a-f]{6})$/.exec(input)?.[1];
  if (hex) {
    const full = hex.length === 3 ? [...hex].map((digit) => digit + digit).join("") : hex;
    return [0, 2, 4].map((at) => parseInt(full.slice(at, at + 2), 16)) as Rgb;
  }
  const match = /^(rgb|hsl|oklch)\(\s*([\d.]+)(%?)[\s,]+([\d.]+)%?[\s,]+([\d.]+)(?:%|deg)?\s*\)$/.exec(input);
  const [a, b, c] = [match?.[2], match?.[4], match?.[5]].map(Number);
  if (match && [a, b, c].every(Number.isFinite)) {
    if (match[1] === "rgb" && !input.includes("%") && Math.max(a, b, c) <= 255) return [a, b, c].map(Math.round) as Rgb;
    if (match[1] === "hsl" && Math.max(b, c) <= 100) return fromHsl(a, b / 100, c / 100);
    if (match[1] === "oklch") return fromOklch(match[3] ? a / 100 : a, b, c);
  }
  throw new Error("Enter a color such as #3457d5, rgb(52, 87, 213), hsl(227, 66%, 52%) or oklch(0.51 0.19 266).");
}

export const toHex = (rgb: Rgb) => "#" + rgb.map((channel) => channel.toString(16).padStart(2, "0")).join("");

function fromHsl(hue: number, saturation: number, lightness: number): Rgb {
  const channel = (offset: number) => {
    const position = (offset + hue / 30) % 12;
    const range = saturation * Math.min(lightness, 1 - lightness);
    return Math.round(255 * (lightness - range * Math.max(-1, Math.min(position - 3, 9 - position, 1))));
  };
  return [channel(0), channel(8), channel(4)];
}

function toHsl(rgb: Rgb) {
  const [r, g, b] = rgb.map((channel) => channel / 255);
  const [max, min] = [Math.max(r, g, b), Math.min(r, g, b)];
  const range = max - min;
  const lightness = (max + min) / 2;
  const saturation = range === 0 ? 0 : range / (1 - Math.abs(2 * lightness - 1));
  const hue =
    range === 0 ? 0 : max === r ? ((g - b) / range + 6) % 6 : max === g ? (b - r) / range + 2 : (r - g) / range + 4;
  return [hue * 60, saturation * 100, lightness * 100].map((part) => round(part, 1));
}

const toLinear = (channel: number) =>
  channel / 255 <= 0.04045 ? channel / 255 / 12.92 : ((channel / 255 + 0.055) / 1.055) ** 2.4;
const fromLinear = (value: number) =>
  Math.round(255 * clamp(value <= 0.0031308 ? value * 12.92 : 1.055 * value ** (1 / 2.4) - 0.055));

function toOklch(rgb: Rgb) {
  const [r, g, b] = rgb.map(toLinear);
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  const lightness = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
  const redGreen = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const yellowBlue = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  const chroma = round(Math.hypot(redGreen, yellowBlue), 4);
  const hue = chroma === 0 ? 0 : ((Math.atan2(yellowBlue, redGreen) * 180) / Math.PI + 360) % 360;
  return [round(lightness, 4), chroma, round(hue, 2)];
}

function fromOklch(lightness: number, chroma: number, hue: number): Rgb {
  const angle = (hue * Math.PI) / 180;
  const [a, b] = [chroma * Math.cos(angle), chroma * Math.sin(angle)];
  const l = (lightness + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (lightness - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (lightness - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ].map(fromLinear) as Rgb;
}

export function describe(rgb: Rgb) {
  const [h, s, l] = toHsl(rgb);
  return table([
    ["HEX", toHex(rgb)],
    ["RGB", `rgb(${rgb.join(", ")})`],
    ["HSL", `hsl(${h}, ${s}%, ${l}%)`],
    ["OKLCH", `oklch(${toOklch(rgb).join(" ")})`],
  ]);
}

const luminance = (rgb: Rgb) => {
  const [r, g, b] = rgb.map(toLinear);
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};

export function contrast(first: Rgb, second: Rgb) {
  const [light, dark] = [luminance(first), luminance(second)].sort((a, b) => b - a);
  return (light + 0.05) / (dark + 0.05);
}

function checkContrast({ front, back }: Record<string, string>) {
  const ratio = contrast(parseColor(front), parseColor(back));
  const verdict = (needed: number) => (ratio >= needed ? "pass" : "fail");
  return table([
    ["Contrast", `${(Math.floor(ratio * 100) / 100).toFixed(2)} to 1`],
    ["Normal text, AA (4.5)", verdict(4.5)],
    ["Normal text, AAA (7)", verdict(7)],
    ["Large text and icons, AA (3)", verdict(3)],
    ["Large text, AAA (4.5)", verdict(4.5)],
  ]);
}

function shades(base: Rgb) {
  const mix = (target: number, share: number) =>
    toHex(base.map((channel) => Math.round(channel + (target - channel) * share)) as Rgb);
  const steps = [0.8, 0.6, 0.4, 0.2];
  return [
    ...steps.map((share) => [`Tint ${share * 100} %`, mix(255, share)] as const),
    ["Base", toHex(base)] as const,
    ...steps.toReversed().map((share) => [`Shade ${share * 100} %`, mix(0, share)] as const),
  ];
}

function gradient({ first, second, shape, angle }: Record<string, string>) {
  const stops = [first, second].map((value) => toHex(parseColor(value))).join(", ");
  return shape === "Linear"
    ? `linear-gradient(${readNumber(angle, "Angle", 0, 360)}deg, ${stops})`
    : `radial-gradient(circle, ${stops})`;
}

const harmonies: Record<string, readonly number[]> = {
  Complementary: [0, 180],
  Analogous: [-30, 0, 30],
  Triadic: [0, 120, 240],
  "Split complementary": [0, 150, 210],
  Square: [0, 90, 180, 270],
};

export function palette(base: Rgb, harmony: string) {
  const [lightness, chroma, hue] = toOklch(base);
  return harmonies[harmony].map((turn) => (turn ? fromOklch(lightness, chroma, (hue + turn + 360) % 360) : base));
}

export const colorTools: FormTool[] = [
  {
    id: "palette",
    name: "Palette generator",
    description: "Build matching colors from one base color.",
    category,
    keywords: "harmony complementary triadic",
    fields: [color("base", "Base color", "#3457d5"), choice("harmony", "Harmony", Object.keys(harmonies), "Triadic")],
    run: ({ base, harmony }) => palette(parseColor(base), harmony).map(toHex).join("\n"),
    background: ({ base, harmony }) => {
      const colors = palette(parseColor(base), harmony).map(toHex);
      const stops = colors.map((value, index) => `${value} ${(index / colors.length) * 100}% ${((index + 1) / colors.length) * 100}%`);
      return `linear-gradient(90deg, ${stops.join(", ")})`;
    },
  },
  {
    id: "color",
    name: "Color converter",
    description: "Convert colors between HEX, RGB, HSL and OKLCH.",
    category,
    note: "Colors outside the normal screen range are moved to the nearest edge of it.",
    fields: [text("input", "Color", "#3457d5")],
    run: ({ input }) => describe(parseColor(input)),
    background: ({ input }) => toHex(parseColor(input)),
  },
  {
    id: "contrast",
    name: "Contrast checker",
    description: "Check whether text is readable on a background, using the WCAG rules.",
    category,
    keywords: "accessibility",
    fields: [color("front", "Text color", "#1a1c21"), color("back", "Background color", "#ffffff")],
    run: checkContrast,
  },
  {
    id: "tints",
    name: "Tints and shades generator",
    description: "Create lighter and darker steps of one color.",
    category,
    keywords: "palette",
    fields: [color("base", "Color", "#3457d5")],
    run: ({ base }) => table(shades(parseColor(base))),
    background: ({ base }) =>
      `linear-gradient(90deg, ${shades(parseColor(base))
        .map(([, hex], index) => `${hex} ${(index * 100) / 9}% ${((index + 1) * 100) / 9}%`)
        .join(", ")})`,
  },
  {
    id: "gradient",
    name: "CSS gradient generator",
    description: "Create a gradient and copy its CSS.",
    category,
    fields: [
      color("first", "First color", "#3457d5"),
      color("second", "Second color", "#8fd3f4"),
      choice("shape", "Shape", ["Linear", "Radial"]),
      number("angle", "Angle in degrees", "90"),
    ],
    run: (values) => `background: ${gradient(values)};`,
    background: gradient,
  },
];
