import { invoke } from "@tauri-apps/api/core";
import Papa from "papaparse";
import { pickedFile, readBytes, textInput } from "./textFiles.ts";
import { check, choice, file, folder, lines, number, once, path, readWhole, text, type FormTool, type Output } from "./tool.ts";

const codeFormats = ["QR code", "Data Matrix", "Aztec", "PDF417", "Code 128", "Code 39", "EAN-13", "EAN-8", "UPC-A", "ITF"];

async function makeCode(content: string, format: string): Promise<Output> {
  const code = await invoke<{ svg: string; png: number[] }>("make_code", { text: content, format });
  return {
    text: content,
    image: `data:image/svg+xml,${encodeURIComponent(code.svg)}`,
    file: { name: "code.png", bytes: Uint8Array.from(code.png) },
  };
}

export function wifiCode({ name, password, security, hidden }: Record<string, string>) {
  if (!name) throw new Error("Enter the network name.");
  const escape = (value: string) => value.replace(/[\\;,:"]/g, "\\$&");
  const type = security === "None" ? "nopass" : security === "WEP" ? "WEP" : "WPA";
  return `WIFI:T:${type};S:${escape(name)};${type === "nopass" ? "" : `P:${escape(password)};`}${hidden ? "H:true;" : ""};`;
}

const listPaths = (paths: string[]) => paths.join("\n");
const skippedNotice = (skipped: string[]) => (skipped.length ? ` ${skipped.length} files could not be read:\n${listPaths(skipped.slice(0, 20))}` : "");

async function duplicates({ folder, remove }: Record<string, string>): Promise<Output> {
  if (!folder) throw new Error("Choose a folder first.");
  type Found = { groups: string[][]; unreadable: string[]; extra_bytes: number };
  const found = await invoke<Found>("find_duplicates", { folder, remove: remove === "yes" });
  const size = (found.extra_bytes / 1_000_000).toFixed(1);
  return {
    text: found.groups.map(([kept, ...extra]) => [`Keep   ${kept}`, ...extra.map((copy) => `Extra  ${copy}`)].join("\n")).join("\n\n") || "No duplicate files found.",
    notice: `${found.groups.length} groups, ${size} MB in extra copies${remove ? ", now in the Recycle Bin" : ""}.${skippedNotice(found.unreadable)}`,
  };
}

async function replaceInFiles(values: Record<string, string>): Promise<Output> {
  if (!values.folder) throw new Error("Choose a folder first.");
  const changes = await invoke<{ files: [string, number][]; skipped: string[] }>("replace_in_files", {
    request: {
      folder: values.folder,
      find: values.find,
      replace: values.replace,
      isPattern: values.isPattern === "yes",
      ignoreCase: values.ignoreCase === "yes",
      extensions: values.extensions.split(/[\s,;.]+/).filter(Boolean),
      write: values.write === "yes",
    },
  });
  return {
    text: changes.files.map(([name, count]) => `${count} in ${name}`).join("\n") || "Nothing found.",
    notice: `${values.write ? "Changed" : "Preview: would change"} ${changes.files.length} files.${skippedNotice(changes.skipped)}`,
  };
}

const page = { needsPage: true } as const;

export const nativeTools: FormTool[] = [
  {
    ...page,
    id: "make-code",
    name: "QR code and barcode generator",
    description: "Create QR codes, EAN, Code 128 and other codes.",
    category: "Everyday utilities",
    note: "Saved as a PNG image.",
    fields: [text("input", "Content", "https://example.com"), choice("format", "Format", codeFormats)],
    run: ({ input, format }) => makeCode(input, format),
  },
  {
    ...page,
    id: "wifi-code",
    name: "Wi-Fi QR code generator",
    description: "Let guests join your Wi-Fi by scanning a code.",
    category: "Developer",
    note: "Anyone who can see the code can read the password.",
    fields: [
      text("name", "Network name", "Home"),
      text("password", "Password"),
      choice("security", "Security", ["WPA, WPA2 or WPA3", "WEP", "None"]),
      check("hidden", "Hidden network"),
    ],
    run: (values) => makeCode(wifiCode(values), "QR code"),
  },
  {
    ...page,
    id: "read-code",
    name: "QR code and barcode reader",
    description: "Read codes from a PNG, JPG or WEBP image.",
    category: "Everyday utilities",
    keywords: "scan",
    action: "Read",
    note: "Check links from unknown codes before you open them.",
    fields: [file("file", "Image")],
    run: async (_, picked) => {
      const found = await invoke<[string, string][]>("read_codes", await readBytes(pickedFile(picked)));
      return found.map(([format, content]) => `${format}\n${content}`).join("\n\n") || "No code found in this image.";
    },
  },
  {
    ...page,
    id: "checksum",
    name: "File checksum verifier",
    description: "Calculate a file's checksum and compare it.",
    category: "Everyday utilities",
    keywords: "hash sha256",
    action: "Check",
    fields: [path("path", "File"), choice("algorithm", "Algorithm", ["SHA-256", "SHA-384", "SHA-512"]), text("expected", "Expected checksum")],
    run: async (values) => {
      if (!values.path) throw new Error("Choose a file first.");
      const actual = await invoke<string>("file_hash", { path: values.path, algorithm: values.algorithm });
      const expected = values.expected.trim().toLowerCase();
      return { text: actual, notice: expected ? (expected === actual ? "The checksum matches." : "The checksum does not match.") : undefined };
    },
  },
  {
    ...page,
    id: "duplicates",
    name: "Duplicate file finder",
    description: "Find files with the same content in a folder.",
    category: "Files",
    action: "Search",
    note: "Without the checkbox nothing is changed. Empty files are ignored.",
    fields: [folder("folder", "Folder"), once("remove", "Move extra copies to the Recycle Bin")],
    run: duplicates,
  },
  {
    ...page,
    id: "replace-files",
    name: "Find and replace in files",
    description: "Change text in many files at once, with a preview.",
    category: "Files",
    action: "Run",
    note: "Run it without the last checkbox first to see a preview. Written changes cannot be undone. Only UTF-8 files up to 20 MB are changed.",
    fields: [
      folder("folder", "Folder"),
      text("find", "Find"),
      text("replace", "Replace with"),
      text("extensions", "Only these file types", "txt, md, csv"),
      check("ignoreCase", "Ignore upper and lower case"),
      check("isPattern", "Find is a regular expression"),
      once("write", "Write the changes to the files"),
    ],
    run: replaceInFiles,
  },
  {
    ...page,
    id: "paste-plain",
    name: "Paste as plain text",
    description: "Remove fonts, colors and links from the text on your clipboard.",
    category: "Everyday utilities",
    keywords: "clipboard formatting",
    action: "Clean clipboard",
    manual: true,
    note: "Afterwards, paste as usual in any program.",
    fields: [],
    run: async () => ({ text: await invoke<string>("clipboard_to_plain_text"), notice: "The clipboard now holds plain text only." }),
  },
  {
    ...page,
    id: "xlsx-csv",
    name: "Excel to CSV",
    description: "Turn a sheet of an XLSX file into CSV.",
    category: "Developer",
    keywords: "spreadsheet",
    action: "Convert",
    fileName: "sheet.csv",
    note: "Formulas become their last saved result. Colors and formatting are not kept.",
    fields: [file("file", "XLSX file"), number("sheet", "Sheet number", "1")],
    run: async ({ sheet }, picked) => {
      const index = readWhole(sheet, "Sheet number", 1, 10_000) - 1;
      const result = await invoke<{ names: string[]; csv: string }>("xlsx_to_csv", await readBytes(pickedFile(picked)), { headers: { sheet: String(index) } });
      return { text: result.csv, notice: `Sheets: ${result.names.map((name, i) => `${i + 1}. ${name}`).join(", ")}` };
    },
  },
  {
    ...page,
    id: "csv-xlsx",
    name: "CSV to Excel",
    description: "Turn a CSV file into an XLSX file.",
    category: "Developer",
    keywords: "spreadsheet",
    fields: [
      lines("input", "CSV", "name,amount\nAnna,12.5"),
      file("file", "Or choose a file"),
      check("numbers", "Store numbers as numbers", true),
    ],
    note: "Values such as 01234 stay text, so leading zeros are kept.",
    run: async (values, picked) => {
      const { data } = Papa.parse<string[]>((await textInput(values, picked)).replace(/^\uFEFF/, ""), { skipEmptyLines: "greedy" });
      const bytes = await invoke<ArrayBuffer>("rows_to_xlsx", { rows: data, detectNumbers: values.numbers === "yes" });
      return { text: `${data.length} rows are ready to save.`, file: { name: "table.xlsx", bytes: new Uint8Array(bytes) } };
    },
  },
  {
    ...page,
    id: "sqlite",
    name: "SQLite database viewer",
    description: "Browse tables of a SQLite database and export them as CSV.",
    category: "Developer",
    keywords: "database sql",
    action: "Open",
    fileName: "table.csv",
    note: "The database is opened read-only. Leave the table empty to list all tables.",
    fields: [path("path", "Database file"), text("table", "Table"), number("page", "Page of 100 rows", "1"), check("all", "Read all rows for export")],
    run: async (values) => {
      if (!values.path) throw new Error("Choose a database first.");
      if (!values.table) return listPaths(await invoke<string[]>("list_tables", { path: values.path })) || "The database has no tables.";
      const offset = (readWhole(values.page, "Page", 1, 10_000_000) - 1) * 100;
      const range = values.all ? { offset: 0, limit: null } : { offset, limit: 100 };
      const result = await invoke<{ csv: string; rows: number }>("read_table", { path: values.path, table: values.table, ...range });
      return { text: result.csv, notice: `${result.rows} rows in this table.` };
    },
  },
];
