import { XMLBuilder, XMLParser, XMLValidator } from "fast-xml-parser";
import { strToU8, zipSync } from "fflate";
import Papa from "papaparse";
import * as toml from "smol-toml";
import * as yaml from "yaml";
import { decodeText, detectEncoding, pickedFile, readBytes, textInput } from "./textFiles.ts";
import { check, choice, file, files, lines, number, readWhole, type FormTool, type Output } from "./tool.ts";

const category = "Developer";
type Json = string | number | boolean | null | Json[] | { [key: string]: Json };
type Row = Record<string, string>;

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

function exactNumber(_: string, value: unknown, context?: { source?: string }) {
  if (typeof value === "number" && context?.source) {
    const digits = context.source.replace(/e.*$/i, "").replace(/[-.]/g, "").replace(/^0+/, "");
    const inexact = /^-?\d+$/.test(context.source) ? !Number.isSafeInteger(value) : digits.length > 17;
    if (inexact || !Number.isFinite(value)) throw new Error(`The number ${context.source} cannot be converted exactly.`);
  }
  return value;
}

export const parseExactJson = (value: string) => JSON.parse(value, exactNumber as (key: string, value: unknown) => unknown) as Json;

function toJson(value: unknown): Json {
  if (value === null || typeof value === "string" || typeof value === "boolean") return value;
  if (typeof value === "bigint") {
    if (!Number.isSafeInteger(Number(value))) throw new Error(`The number ${value} cannot be converted exactly.`);
    return Number(value);
  }
  if (typeof value === "number") {
    if (!Number.isFinite(value)) throw new Error(`JSON has no way to write ${value}.`);
    return value;
  }
  if (value instanceof Date) return value.toISOString();
  if (Array.isArray(value)) return value.map(toJson);
  if (isObject(value)) return Object.fromEntries(Object.entries(value).map(([key, part]) => [key, toJson(part)]));
  throw new Error("The input contains a value that JSON cannot hold.");
}

const pretty = (value: Json) => JSON.stringify(value, null, 2);

function assertNoNull(value: Json, path = "") {
  if (value === null) throw new Error(`TOML has no empty value, but ${path || "the input"} is null.`);
  if (typeof value === "object") for (const [key, part] of Object.entries(value)) assertNoNull(part, path ? `${path}.${key}` : key);
}

function toToml(value: Json) {
  if (!isObject(value)) throw new Error("TOML needs an object at the top level.");
  assertNoNull(value as Json);
  return toml.stringify(value);
}

const xmlOptions = {
  ignoreAttributes: false,
  parseTagValue: false,
  parseAttributeValue: false,
};

function assertXml(value: string) {
  const verdict = XMLValidator.validate(value);
  if (verdict !== true) throw new Error(`Line ${verdict.err.line}: ${verdict.err.msg}`);
}

function xmlToJson(value: string) {
  assertXml(value);
  const parsed = new XMLParser(xmlOptions).parse(value);
  delete parsed["?xml"];
  return pretty(parsed);
}

function assertXmlNames(value: Json) {
  if (Array.isArray(value)) return value.forEach(assertXmlNames);
  if (!isObject(value)) return;
  for (const [key, part] of Object.entries(value)) {
    if (key !== "#text" && !/^(@_)?[\p{L}_][\p{L}\p{N}._:-]*$/u.test(key)) throw new Error(`"${key}" cannot be used as an XML name.`);
    assertXmlNames(part as Json);
  }
}

function jsonToXml(value: Json) {
  assertXmlNames(value);
  const entries = isObject(value) ? Object.entries(value) : [];
  const single = entries.length === 1 && !Array.isArray(entries[0][1]);
  const root = single ? value : { root: Array.isArray(value) ? { item: value } : isObject(value) ? value : { "#text": value } };
  return new XMLBuilder({ ...xmlOptions, format: true, suppressEmptyNode: true }).build(root).trim();
}

export function formatXml(value: string) {
  assertXml(value);
  const options = { ...xmlOptions, preserveOrder: true, processEntities: false, commentPropName: "#comment", cdataPropName: "#cdata" };
  return new XMLBuilder({ ...options, format: true }).build(new XMLParser(options).parse(value)).trim();
}

function parseCsv(value: string, delimiter = "") {
  const { data, errors } = Papa.parse<string[]>(value.replace(/^\uFEFF/, ""), { delimiter, skipEmptyLines: "greedy" });
  const problem = errors.find((error) => error.type === "Quotes");
  if (problem) throw new Error(`Row ${(problem.row ?? 0) + 1}: ${problem.message}`);
  return data;
}

function readTable(value: string) {
  const [header, ...rows] = parseCsv(value);
  if (!header) throw new Error("The CSV is empty.");
  const repeated = header.find((name, index) => header.indexOf(name) !== index);
  if (repeated !== undefined) throw new Error(`The column "${repeated}" appears more than once.`);
  return { header, rows };
}

function csvToJson(value: string, detectNumbers: boolean): Output {
  const { header, rows } = readTable(value);
  const typed = (cell: string) => (detectNumbers && cell !== "" && String(Number(cell)) === cell ? Number(cell) : cell);
  const uneven = rows.flatMap((row, index) => (row.length === header.length ? [] : [index + 2]));
  const records = rows.map((row) => Object.fromEntries(header.map((name, i) => [name, typed(row[i] ?? "")])));
  return {
    text: pretty(records),
    notice: uneven.length ? `Rows with missing or extra cells: ${uneven.slice(0, 20).join(", ")}. Extra cells were left out.` : undefined,
  };
}

function jsonToCsv(value: Json): Output {
  const records: unknown[] = Array.isArray(value) ? value : [];
  if (!records.length || !records.every(isObject)) throw new Error("CSV needs a list of objects.");
  const header = [...new Set(records.flatMap((row) => Object.keys(row)))];
  const nested = header.filter((name) => records.some((row) => typeof row[name] === "object" && row[name] !== null));
  const cell = (part: unknown) => (part === null || part === undefined ? "" : typeof part === "object" ? JSON.stringify(part) : String(part));
  return {
    text: Papa.unparse({ fields: header, data: records.map((row) => header.map((name) => cell(row[name]))) }),
    notice: nested.length ? `Nested values were kept as JSON text in: ${nested.join(", ")}.` : undefined,
  };
}

const delimiters: Record<string, string> = { Comma: ",", Semicolon: ";", Tab: "\t", Pipe: "|" };

function cleanCsv(value: string, options: Row): Output {
  const all = parseCsv(value).map((row) => (options.trim ? row.map((cell) => cell.trim()) : row));
  const seen = new Set<string>();
  const kept = all.filter((row) => {
    const key = JSON.stringify(row);
    return !options.duplicates || (!seen.has(key) && seen.add(key));
  });
  return {
    text: Papa.unparse(kept, { delimiter: delimiters[options.delimiter] }),
    notice: `${kept.length} rows kept, ${all.length - kept.length} duplicates removed. Blank rows are always removed.`,
  };
}

async function mergeCsv(sources: readonly File[]): Promise<Output> {
  if (sources.length < 2) throw new Error("Choose at least two CSV files.");
  const tables = [];
  for (const source of sources) tables.push(readTable(decodeText(await readBytes(source))));
  const header = [...new Set(tables.flatMap((part) => part.header))];
  const data = tables.flatMap((part) => part.rows.map((row) => header.map((name) => row[part.header.indexOf(name)] ?? "")));
  return { text: Papa.unparse({ fields: header, data }), notice: `${data.length} rows from ${sources.length} files.` };
}

function splitCsv(value: string, size: number): Output {
  const { header, rows } = readTable(value);
  const parts: Record<string, Uint8Array> = {};
  for (let start = 0; start < rows.length; start += size) {
    const name = `part-${String(start / size + 1).padStart(3, "0")}.csv`;
    parts[name] = strToU8(Papa.unparse({ fields: header, data: rows.slice(start, start + size) }));
  }
  const names = Object.keys(parts);
  return { text: names.join("\n"), notice: `${rows.length} rows in ${names.length} files.`, file: { name: "parts.zip", bytes: zipSync(parts) } };
}

const encodings = ["UTF-8", "UTF-8 with BOM", "UTF-16 LE", "UTF-16 BE", "windows-1252", "iso-8859-2", "iso-8859-15", "windows-1250", "windows-1251"];

export function encodeText(value: string, encoding: string) {
  if (encoding.startsWith("UTF-8")) return new TextEncoder().encode((encoding.endsWith("BOM") ? "\uFEFF" : "") + value);
  if (encoding.startsWith("UTF-16")) {
    const bytes = new Uint8Array(value.length * 2 + 2);
    const view = new DataView(bytes.buffer);
    [0xfeff, ...Array.from({ length: value.length }, (_, i) => value.charCodeAt(i))].forEach((unit, i) =>
      view.setUint16(i * 2, unit, encoding.endsWith("LE")),
    );
    return bytes;
  }
  const decoder = new TextDecoder(encoding);
  const codes = new Map(Array.from({ length: 256 }, (_, byte) => [decoder.decode(Uint8Array.of(byte)), byte]));
  return Uint8Array.from([...value], (character) => {
    const code = codes.get(character);
    if (code === undefined) throw new Error(`"${character}" does not exist in ${encoding}.`);
    return code;
  });
}

async function convertEncoding(source: File, from: string, to: string): Promise<Output> {
  const bytes = await readBytes(source);
  const encoding = from === "Detect" ? detectEncoding(bytes) : from.replace(" with BOM", "").replace("UTF-16 ", "utf-16");
  const text = new TextDecoder(encoding, { fatal: true }).decode(bytes);
  return { text: text.slice(0, 2000), notice: `Read as ${encoding}.`, file: { name: source.name, bytes: encodeText(text, to) } };
}

const endings: Record<string, number[]> = { "Windows (CRLF)": [13, 10], "Linux and macOS (LF)": [10], "Classic Mac OS (CR)": [13] };

export function changeLineEndings(bytes: Uint8Array, ending: readonly number[]) {
  const result: number[] | Uint8Array = new Uint8Array(bytes.length * 2);
  let length = 0;
  let changed = 0;
  for (let i = 0; i < bytes.length; i++) {
    if (bytes[i] !== 10 && bytes[i] !== 13) {
      result[length++] = bytes[i];
      continue;
    }
    if (bytes[i] === 13 && bytes[i + 1] === 10) i++;
    for (const byte of ending) result[length++] = byte;
    changed++;
  }
  return { bytes: result.slice(0, length), changed };
}

const sampleCsv = "name,city\nAnna,Vienna\nBen,Berlin";
const optionalFile = file("file", "Or choose a file");

export const dataTools: FormTool[] = [
  {
    id: "csv-json",
    name: "CSV and JSON converter",
    description: "Convert tables between CSV and JSON.",
    category,
    seconds: 60,
    fields: [
      lines("input", "Input", sampleCsv),
      optionalFile,
      choice("direction", "Direction", ["CSV to JSON", "JSON to CSV"]),
      check("numbers", "Turn numbers in CSV into JSON numbers"),
    ],
    run: async (values, picked) => {
      const input = await textInput(values, picked);
      return values.direction === "CSV to JSON" ? csvToJson(input, values.numbers === "yes") : jsonToCsv(parseExactJson(input));
    },
  },
  {
    id: "yaml-json",
    name: "YAML and JSON converter",
    description: "Convert configuration between YAML and JSON.",
    category,
    note: "Comments are not kept, because JSON has none.",
    fields: [lines("input", "Input", "name: UNIVERSAL\nads: false"), optionalFile, choice("direction", "Direction", ["YAML to JSON", "JSON to YAML"])],
    run: async (values, picked) => {
      const input = await textInput(values, picked);
      return values.direction === "YAML to JSON" ? pretty(toJson(yaml.parse(input, { intAsBigInt: true }))) : yaml.stringify(parseExactJson(input));
    },
  },
  {
    id: "toml-json",
    name: "TOML and JSON converter",
    description: "Convert configuration between TOML and JSON.",
    category,
    note: "Comments are not kept. Dates become text in JSON.",
    fields: [lines("input", "Input", '[app]\nname = "UNIVERSAL"'), optionalFile, choice("direction", "Direction", ["TOML to JSON", "JSON to TOML"])],
    run: async (values, picked) => {
      const input = await textInput(values, picked);
      return values.direction === "TOML to JSON" ? pretty(toJson(toml.parse(input))) : toToml(parseExactJson(input));
    },
  },
  {
    id: "xml-json",
    name: "XML and JSON converter",
    description: "Convert data between XML and JSON.",
    category,
    note: "Attributes start with @_ in JSON. Comments and the order of mixed text and tags are not kept.",
    fields: [lines("input", "Input", '<app free="yes"><name>UNIVERSAL</name></app>'), optionalFile, choice("direction", "Direction", ["XML to JSON", "JSON to XML"])],
    run: async (values, picked) => {
      const input = await textInput(values, picked);
      return values.direction === "XML to JSON" ? xmlToJson(input) : jsonToXml(parseExactJson(input));
    },
  },
  {
    id: "csv-clean",
    name: "CSV cleaner",
    description: "Change the separator and remove duplicate or blank rows.",
    category,
    seconds: 60,
    fileName: "clean.csv",
    fields: [
      lines("input", "CSV", "name;city\nAnna; Vienna\n\nAnna; Vienna"),
      optionalFile,
      choice("delimiter", "Separator in the result", Object.keys(delimiters)),
      check("duplicates", "Remove duplicate rows", true),
      check("trim", "Remove spaces around values", true),
    ],
    run: async (values, picked) => cleanCsv(await textInput(values, picked), values),
  },
  {
    id: "csv-merge",
    name: "Merge CSV files",
    description: "Join several CSV files and match their columns by name.",
    category,
    seconds: 60,
    action: "Merge",
    fileName: "merged.csv",
    fields: [files("files", "CSV files")],
    run: (_, picked) => mergeCsv(picked.files ?? []),
  },
  {
    id: "csv-split",
    name: "Split a CSV file",
    description: "Cut a large CSV into smaller files that keep the header.",
    category,
    seconds: 60,
    fields: [lines("input", "CSV", sampleCsv), optionalFile, number("size", "Rows per file", "1000")],
    run: async (values, picked) => splitCsv(await textInput(values, picked), readWhole(values.size, "Rows per file", 1, 10_000_000)),
  },
  {
    id: "encoding",
    name: "Text encoding converter",
    description: "Convert a text file between UTF-8, UTF-16 and older encodings.",
    category,
    seconds: 60,
    action: "Convert",
    note: "Detection cannot tell older encodings apart and assumes windows-1252. Conversion stops if a character does not exist in the target.",
    fields: [file("file", "Text file"), choice("from", "From", ["Detect", ...encodings]), choice("to", "To", encodings)],
    run: ({ from, to }, picked) => convertEncoding(pickedFile(picked), from, to),
  },
  {
    id: "line-endings",
    name: "Line ending converter",
    description: "Switch a text file between Windows and Linux line endings.",
    category,
    seconds: 60,
    action: "Convert",
    fields: [file("file", "Text file"), choice("ending", "Line ending", Object.keys(endings))],
    run: async ({ ending }, picked) => {
      const source = pickedFile(picked);
      const bytes = await readBytes(source);
      if (detectEncoding(bytes).startsWith("utf-16")) throw new Error("Convert this UTF-16 file to UTF-8 first.");
      const result = changeLineEndings(bytes, endings[ending]);
      return { text: `${result.changed} line endings written.`, file: { name: source.name, bytes: result.bytes } };
    },
  },
];
