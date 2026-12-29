import { invoke } from "@tauri-apps/api/core";
import Papa from "papaparse";
import { check, choice, dateTime, folder, once, password, path, paths, readNumber, readWhole, number, text, type FormTool, type Output, type Values } from "./tool.ts";

const page = { needsPage: true, category: "Files" } as const;
export const archiveFormats: Record<string, string> = { ZIP: "zip", "7Z": "7z", "TAR.GZ": "tar.gz", "TAR.ZST": "tar.zst" };
export const formatBytes = (bytes: number) =>
  bytes < 1000 ? `${bytes} B` : bytes < 1e6 ? `${(bytes / 1e3).toFixed(1)} KB` : bytes < 1e9 ? `${(bytes / 1e6).toFixed(1)} MB` : `${(bytes / 1e9).toFixed(2)} GB`;

const types = (value: string) => value.split(/[\s,;.]+/).filter(Boolean);
const needed = (value: string, what: string) => {
  if (!value) throw new Error(`Choose ${what} first.`);
  return value;
};
const inside = (file: string, root: string) => (file.startsWith(root) ? file.slice(root.length).replace(/^[\\/]/, "") : file);
const typeField = text("extensions", "Only these file types");
const nestedField = check("nested", "Include folders inside");
const writeField = once("write", "Apply the changes");
const previewNote = "Run it once to see a preview. Then tick the last checkbox and run it again.";

type Move = { from: string; to: string };

function showMoves(moves: Move[], root: string) {
  return moves.map(({ from, to }) => `${inside(from, root)}  ->  ${inside(to, root)}`).join("\n");
}

async function moveFiles(values: Values, rule: Record<string, unknown>, skippedReason: string): Promise<Output> {
  const root = needed(values.folder, "a folder");
  const write = values.write === "yes";
  const { moves, skipped } = await invoke<{ moves: Move[]; skipped: string[] }>("move_files", {
    folder: root,
    nested: values.nested === "yes",
    extensions: types(values.extensions ?? ""),
    rule,
    write,
  });
  const left = skipped.length ? ` ${skipped.length} files left out: ${skippedReason}.` : "";
  return {
    text: showMoves(moves, root) || "Nothing to change.",
    notice: `${write ? "Changed" : "Preview: would change"} ${moves.length} files.${left}`,
  };
}

type Difference = { onlyFirst: string[]; onlySecond: string[]; changed: string[]; same: number };

function showDifference(found: Difference, labels: readonly [string, string, string]) {
  const groups = [found.onlyFirst, found.changed, found.onlySecond];
  return groups
    .map((files, index) => (files.length ? `${labels[index]} (${files.length})\n${files.map((name) => `  ${name}`).join("\n")}` : ""))
    .filter(Boolean)
    .join("\n\n");
}

const tokens = "Use {name} for the old name, {n} or {n:3} for a number and {date} for the date of the last change. The file type is kept.";

export const fileTools: FormTool[] = [
  {
    ...page,
    id: "rename",
    name: "Rename files",
    description: "Rename many files with a pattern and numbers.",
    keywords: "bulk batch numbering",
    action: "Run",
    note: `${tokens} ${previewNote} Renames can be undone with "Undo renames and moves".`,
    fields: [folder("folder", "Folder"), text("pattern", "New name", "{name}-{n:3}"), number("start", "First number", "1"), typeField, nestedField, writeField],
    run: (values) => moveFiles(values, { kind: "pattern", pattern: values.pattern, start: readWhole(values.start, "First number", 0, 4_000_000_000) }, "the pattern has an unknown part"),
  },
  {
    ...page,
    id: "rename-regex",
    name: "Rename files with regular expressions",
    description: "Find and replace parts of many file names.",
    keywords: "bulk batch regex",
    action: "Run",
    note: `The expression sees the whole name with its file type. Use $1 for the first group. ${previewNote}`,
    fields: [folder("folder", "Folder"), text("find", "Find", " "), text("replace", "Replace with", "_"), typeField, nestedField, writeField],
    run: (values) => moveFiles(values, { kind: "expression", find: values.find, replace: values.replace }, "their names cannot be read"),
  },
  {
    ...page,
    id: "rename-photos",
    name: "Rename photos by date taken",
    description: "Name photos after the moment they were taken.",
    keywords: "exif camera",
    action: "Run",
    note: `Use {taken} for the date and time, {name} for the old name and {n} for a number. Photos without a date are left out. ${previewNote}`,
    fields: [folder("folder", "Folder"), text("pattern", "New name", "{taken}_{n:3}"), text("extensions", "Only these file types", "jpg, jpeg, heic, tif, tiff, png, webp"), nestedField, writeField],
    run: (values) => moveFiles(values, { kind: "taken", pattern: values.pattern }, "they have no date"),
  },
  {
    ...page,
    id: "sort-files",
    name: "Sort files into folders",
    description: "Move files into folders by type or date.",
    keywords: "organize tidy downloads",
    action: "Run",
    note: `Only files directly in the folder are moved. ${previewNote}`,
    fields: [folder("folder", "Folder"), choice("by", "Sort by", ["File type", "Year", "Year and month"]), typeField, writeField],
    run: (values) => moveFiles(values, values.by === "File type" ? { kind: "sortByType" } : { kind: "sortByDate", months: values.by !== "Year" }, "their names cannot be read"),
  },
  {
    ...page,
    id: "undo-moves",
    name: "Undo renames and moves",
    description: "Take back the last rename or sort.",
    keywords: "revert restore",
    action: "Run",
    manual: true,
    note: `The last 20 changes can be undone, newest first. ${previewNote}`,
    fields: [writeField],
    run: async ({ write }) => {
      const moves = await invoke<Move[]>("undo_move", { write: write === "yes" });
      return { text: showMoves(moves, "") || "There is nothing to undo.", notice: `${write ? "Restored" : "Preview: would restore"} ${moves.length} files.` };
    },
  },
  {
    ...page,
    id: "large-files",
    name: "Large file finder",
    description: "List the biggest files in a folder.",
    keywords: "disk space",
    action: "Search",
    fields: [folder("folder", "Folder"), number("count", "Number of files", "50")],
    run: async ({ folder: root, count }) => {
      const found = await invoke<[string, number][]>("largest_files", { folder: needed(root, "a folder"), count: readWhole(count, "Number of files", 1, 10_000) });
      return found.map(([name, bytes]) => `${formatBytes(bytes).padStart(10)}  ${inside(name, root)}`).join("\n") || "The folder has no files.";
    },
  },
  {
    ...page,
    id: "empty-folders",
    name: "Empty folder finder",
    description: "Find folders that hold no files.",
    action: "Search",
    fields: [folder("folder", "Folder"), once("remove", "Move them to the Recycle Bin")],
    run: async ({ folder: root, remove }) => {
      const found = await invoke<string[]>("empty_folders", { folder: needed(root, "a folder"), remove: remove === "yes" });
      return { text: found.map((name) => inside(name, root)).join("\n") || "No empty folders found.", notice: `${found.length} folders${remove ? ", now in the Recycle Bin" : ""}.` };
    },
  },
  {
    ...page,
    id: "compare-folders",
    name: "Folder comparison",
    description: "Show which files differ between two folders.",
    keywords: "diff",
    action: "Compare",
    cancels: true,
    note: "Files of the same size are compared by content, so large folders take a while. Folders with links are not supported.",
    fields: [folder("first", "First folder"), folder("second", "Second folder")],
    run: async ({ first, second }) => {
      const found = await invoke<Difference>("compare_folders", { first: needed(first, "both folders"), second: needed(second, "both folders") });
      return { text: showDifference(found, ["Only in the first folder", "Different", "Only in the second folder"]) || "Both folders hold the same files.", notice: `${found.same} files are the same.` };
    },
  },
  {
    ...page,
    id: "sync-folders",
    name: "One-way folder sync",
    description: "Copy new and changed files from one folder to another.",
    keywords: "backup mirror",
    action: "Run",
    cancels: true,
    note: `The source is never changed. Files are compared by content. Empty folders are not copied. Replaced and removed files go to the Recycle Bin. ${previewNote}`,
    fields: [folder("source", "Source folder"), folder("target", "Target folder"), check("removeExtra", "Also remove files that are only in the target"), writeField],
    run: async ({ source, target, removeExtra, write }) => {
      const found = await invoke<Difference>("sync_folders", {
        source: needed(source, "both folders"),
        target: needed(target, "both folders"),
        removeExtra: removeExtra === "yes",
        write: write === "yes",
      });
      const shown = removeExtra ? found : { ...found, onlySecond: [] };
      return { text: showDifference(shown, ["Copy", "Replace", "Remove"]) || "Nothing to change.", notice: `${write ? "Done" : "Preview"}. ${found.same} files are already the same.` };
    },
  },
  {
    ...page,
    id: "split-file",
    name: "File splitter",
    description: "Cut a large file into parts.",
    action: "Split",
    cancels: true,
    note: "The parts are saved beside the file. The original stays.",
    fields: [path("path", "File"), number("size", "Part size in MB", "100")],
    run: async ({ path: source, size }) => {
      const partBytes = Math.round(readNumber(size, "Part size", 0.001, 1_000_000) * 1e6);
      return (await invoke<string[]>("split_file", { path: needed(source, "a file"), partBytes })).join("\n");
    },
  },
  {
    ...page,
    id: "join-files",
    name: "File joiner",
    description: "Put split parts back together.",
    action: "Join",
    cancels: true,
    note: "Choose the part that ends with .001. All parts must be in the same folder.",
    fields: [path("path", "First part")],
    run: async ({ path: source }) => {
      const [saved, count] = await invoke<[string, number]>("join_files", { path: needed(source, "a file") });
      return { text: `Saved as ${saved}`, notice: `${count} parts joined. Check that this is the full number.` };
    },
  },
  {
    ...page,
    id: "file-times",
    name: "Change file dates",
    description: "Set the date of many files at once.",
    keywords: "timestamp modified created",
    action: "Run",
    note: `Old dates cannot be restored. ${previewNote}`,
    fields: [folder("folder", "Folder"), dateTime("moment", "New date", "2026-01-01T12:00"), check("created", "Also change the creation date"), typeField, writeField],
    run: async ({ folder: root, moment, created, extensions, write }) => {
      const files = await invoke<string[]>("set_file_times", { folder: needed(root, "a folder"), moment, created: created === "yes", extensions: types(extensions), write: write === "yes" });
      return { text: files.map((name) => inside(name, root)).join("\n") || "No files found.", notice: `${write ? "Changed" : "Preview: would change"} ${files.length} files.` };
    },
  },
  {
    ...page,
    id: "folder-listing",
    name: "Folder listing",
    description: "Export the names, sizes and dates of all files.",
    keywords: "export csv directory",
    action: "List",
    fields: [folder("folder", "Folder"), choice("format", "Format", ["CSV", "Text"])],
    run: async ({ folder: root, format }) => {
      const files = await invoke<[string, number, string][]>("list_folder", { folder: needed(root, "a folder") });
      const csv = format === "CSV";
      const listing = csv ? Papa.unparse([["path", "bytes", "modified"], ...files], { escapeFormulae: true }) : files.map(([name]) => name).join("\n");
      return { text: listing || "The folder has no files.", notice: `${files.length} files.`, file: { name: csv ? "files.csv" : "files.txt", bytes: new TextEncoder().encode(listing) } };
    },
  },
  {
    ...page,
    id: "wrong-types",
    name: "Wrong file type finder",
    description: "Find files whose ending does not match their content.",
    keywords: "extension mismatch detect",
    action: "Search",
    note: "Only common file types with a recognizable start can be checked.",
    fields: [folder("folder", "Folder")],
    run: async ({ folder: root }) => {
      const found = await invoke<[string, string][]>("wrong_extensions", { folder: needed(root, "a folder") });
      return found.map(([name, actual]) => `${inside(name, root)}  is really ${actual}`).join("\n") || "No wrong endings found.";
    },
  },
  {
    ...page,
    id: "create-archive",
    name: "Create archive",
    description: "Pack files or a folder as ZIP, 7Z, TAR.GZ or TAR.ZST.",
    keywords: "compress zip encrypt aes",
    action: "Create",
    cancels: true,
    note: "The archive is saved beside the first file. A password encrypts ZIP and 7Z archives with AES-256. ZIP archives still show the file names. A lost password cannot be recovered.",
    fields: [paths("files", "Files"), folder("folder", "Folder"), choice("format", "Format", Object.keys(archiveFormats)), password("password", "Password"), password("repeated", "Repeat password")],
    run: async (values) => {
      const inputs = [...values.files.split("\n"), values.folder].filter(Boolean);
      if (!inputs.length) throw new Error("Choose files or a folder first.");
      if (values.password !== values.repeated) throw new Error("The passwords are not the same.");
      const result = await invoke<{ path: string; skipped: string[] }>("create_archive", { inputs, extension: archiveFormats[values.format], password: values.password });
      return { text: `Saved as ${result.path}`, notice: result.skipped.length ? `Links were left out:\n${result.skipped.join("\n")}` : undefined };
    },
  },
  {
    ...page,
    id: "convert-archive",
    name: "Convert archive",
    description: "Turn an archive into another format.",
    keywords: "zip 7z rar tar",
    action: "Convert",
    cancels: true,
    note: "Reads ZIP, 7Z, TAR, TAR.GZ, TAR.ZST, GZ, ZST and RAR. Links are left out.",
    fields: [path("path", "Archive"), password("password", "Its password"), choice("format", "New format", Object.keys(archiveFormats)), password("newPassword", "New password")],
    run: async (values) => {
      const result = await invoke<{ path: string; skipped: string[] }>("convert_archive", {
        path: needed(values.path, "an archive"),
        password: values.password,
        extension: archiveFormats[values.format],
        newPassword: values.newPassword,
      });
      return { text: `Saved as ${result.path}`, notice: result.skipped.length ? `Left out because they are unsafe:\n${result.skipped.join("\n")}` : undefined };
    },
  },
];
