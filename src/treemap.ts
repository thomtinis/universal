type Box<T> = { item: T; x: number; y: number; width: number; height: number };

export function arrange<T extends { bytes: number }>(items: readonly T[], width: number, height: number): Box<T>[] {
  const boxes: Box<T>[] = [];
  let left = items.toSorted((a, b) => b.bytes - a.bytes);
  let area = { x: 0, y: 0, width, height };
  while (left.length) {
    const total = left.reduce((sum, item) => sum + item.bytes, 0);
    const scale = (area.width * area.height) / total;
    const side = Math.min(area.width, area.height);
    let count = 1;
    let sum = left[0].bytes;
    const worst = (size: number, smallest: number) => {
      const depth = (size * scale) / side;
      return Math.max(depth / ((left[0].bytes * scale) / depth), (left[0].bytes * scale) / depth / depth, depth / ((smallest * scale) / depth));
    };
    while (count < left.length && worst(sum + left[count].bytes, left[count].bytes) <= worst(sum, left[count - 1].bytes)) sum += left[count++].bytes;
    const depth = (sum * scale) / side;
    let offset = 0;
    for (const item of left.slice(0, count)) {
      const length = (item.bytes / sum) * side;
      boxes.push(
        area.width >= area.height
          ? { item, x: area.x, y: area.y + offset, width: depth, height: length }
          : { item, x: area.x + offset, y: area.y, width: length, height: depth },
      );
      offset += length;
    }
    area =
      area.width >= area.height
        ? { ...area, x: area.x + depth, width: area.width - depth }
        : { ...area, y: area.y + depth, height: area.height - depth };
    left = left.slice(count);
  }
  return boxes;
}
