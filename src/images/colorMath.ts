export type Rgb = [number, number, number];

const toLinear = (channel: number) => (channel <= 10.31475 ? channel / 3294.6 : ((channel / 255 + 0.055) / 1.055) ** 2.4);
const fromLinear = (value: number) => 255 * (value <= 0.0031308 ? value * 12.92 : 1.055 * value ** (1 / 2.4) - 0.055);
const linear = Float32Array.from({ length: 256 }, (_, channel) => toLinear(channel));

export const visions: Record<string, readonly number[]> = {
  "Protanopia (no red)": [0.152286, 1.052583, -0.204868, 0.114503, 0.786281, 0.099216, -0.003882, -0.048116, 1.051998],
  "Deuteranopia (no green)": [0.367322, 0.860646, -0.227968, 0.280085, 0.672501, 0.047413, -0.01182, 0.04294, 0.968881],
  "Tritanopia (no blue)": [1.255528, -0.076749, -0.178779, -0.078411, 0.930809, 0.147602, 0.004733, 0.691367, 0.3039],
  "Achromatopsia (no color)": [0.2126, 0.7152, 0.0722, 0.2126, 0.7152, 0.0722, 0.2126, 0.7152, 0.0722],
};

export function simulateVision(data: Uint8ClampedArray, matrix: readonly number[]) {
  for (let at = 0; at < data.length; at += 4) {
    const [red, green, blue] = [linear[data[at]], linear[data[at + 1]], linear[data[at + 2]]];
    for (let row = 0; row < 3; row++) {
      const value = matrix[row * 3] * red + matrix[row * 3 + 1] * green + matrix[row * 3 + 2] * blue;
      data[at + row] = fromLinear(Math.min(1, Math.max(0, value)));
    }
  }
}

export function dominantColors(data: Uint8ClampedArray, count: number) {
  const pixels: Rgb[] = [];
  for (let at = 0; at < data.length; at += 4) if (data[at + 3] > 127) pixels.push([data[at], data[at + 1], data[at + 2]]);
  if (!pixels.length) return [];
  const spread = (group: Rgb[]) =>
    [0, 1, 2]
      .map((channel) => {
        const values = group.map((pixel) => pixel[channel]);
        return { channel, range: values.reduce((a, b) => Math.max(a, b)) - values.reduce((a, b) => Math.min(a, b)) };
      })
      .sort((a, b) => b.range - a.range)[0];
  const groups = [pixels];
  while (groups.length < count) {
    const widest = groups.map((group, index) => ({ index, ...spread(group) })).sort((a, b) => b.range - a.range)[0];
    if (widest.range === 0) break;
    const [group] = groups.splice(widest.index, 1);
    group.sort((a, b) => a[widest.channel] - b[widest.channel]);
    const middle = (group[0][widest.channel] + group.at(-1)![widest.channel]) / 2;
    const cut = group.findIndex((pixel) => pixel[widest.channel] > middle);
    groups.push(group.slice(0, cut), group.slice(cut));
  }
  return groups
    .sort((a, b) => b.length - a.length)
    .map((group) => ({
      rgb: [0, 1, 2].map((channel) => Math.round(group.reduce((sum, pixel) => sum + pixel[channel], 0) / group.length)) as Rgb,
      share: group.length / pixels.length,
    }));
}
