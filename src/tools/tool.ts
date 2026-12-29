export type Category = "Images" | "Documents" | "Video" | "Audio" | "Files" | "Developer" | "Everyday utilities";
export type Values = Record<string, string>;
export type Files = Record<string, readonly File[]>;

export type Output = {
  text: string;
  notice?: string;
  image?: string;
  file?: { name: string; bytes: Uint8Array };
  marks?: { text: string; ranges: readonly (readonly [number, number])[] };
};

export type Field = {
  id: string;
  label: string;
  kind: "text" | "lines" | "number" | "date" | "datetime-local" | "color" | "check" | "choice" | "file" | "files" | "path" | "paths" | "folder" | "password";
  once?: boolean;
  initial: string;
  options?: readonly string[];
};

export type FormTool = {
  id: string;
  name: string;
  description: string;
  category: Category;
  keywords?: string;
  note?: string;
  action?: string;
  fields: readonly Field[];
  seconds?: number;
  needsPage?: boolean;
  permissions?: readonly string[];
  manual?: boolean;
  cancels?: boolean;
  fileName?: string;
  run: (values: Values, files: Files) => string | Output | Promise<string | Output>;
  background?: (values: Values) => string;
};

const field =
  (kind: Field["kind"]) =>
  (id: string, label: string, initial = ""): Field => ({ id, label, kind, initial });

export const text = field("text");
export const lines = field("lines");
export const number = field("number");
export const date = field("date");
export const dateTime = field("datetime-local");
export const color = field("color");
export const file = field("file");
export const files = field("files");
export const path = field("path");
export const paths = field("paths");
export const folder = field("folder");
export const password = field("password");
export const once = (id: string, label: string): Field => ({ ...field("check")(id, label), once: true });
export const check = (id: string, label: string, on = false): Field => field("check")(id, label, on ? "yes" : "");
export const choice = (id: string, label: string, options: readonly string[], initial = options[0]): Field => ({
  id,
  label,
  kind: "choice",
  initial,
  options,
});

export function readNumber(value: string, label: string, min = -Infinity, max = Infinity) {
  const parsed = value.trim() === "" ? NaN : Number(value);
  if (!Number.isFinite(parsed)) throw new Error(`Enter a number for ${label}.`);
  if (parsed < min) throw new Error(`${label} must be at least ${min}.`);
  if (parsed > max) throw new Error(`${label} must be at most ${max}.`);
  return parsed;
}

export function readWhole(value: string, label: string, min: number, max: number) {
  const parsed = readNumber(value, label, min, max);
  if (!Number.isInteger(parsed)) throw new Error(`${label} must be a whole number.`);
  return parsed;
}

export const splitLines = (value: string) => value.split(/\r\n|\r|\n/);

export function table(rows: readonly (readonly [string, string | number])[]) {
  const width = Math.max(...rows.map(([label]) => label.length));
  return rows.map(([label, value]) => `${label.padEnd(width)}  ${value}`).join("\n");
}
