import { invoke } from "@tauri-apps/api/core";
import { findForm, toolOf, workflows } from "./automation.ts";
import { createRunner } from "./runTool.ts";
import { activeTools, loadStore } from "./store.ts";
import type { Field, Files, FormTool, Values } from "./tools/tool.ts";

type Reply = { text: string; notice?: string };

const usage = `UNIVERSAL command line

  universal-cli list [words]                 Show the tools
  universal-cli help TOOL                    Show the settings of a tool
  universal-cli run TOOL [--NAME VALUE]...   Run a tool

Add --save FILE to save a result that is not text. Existing files are never replaced.
Repeat a setting to pass several files. Use yes or no for settings that are on or off.
Passwords are read from the environment variable UNIVERSAL_PASSWORD, not from the command.`;

const forms = () => [...activeTools().flatMap(({ form }) => form ?? []), ...workflows().map(toolOf)];

export function readArguments(rest: readonly string[], fields: readonly Field[]) {
  const given = new Map<string, string[]>();
  for (let at = 0; at < rest.length; at += 2) {
    const name = rest[at].replace(/^--/, "");
    if (!rest[at].startsWith("--") || rest[at + 1] === undefined) throw new Error(`Expected --NAME VALUE instead of "${rest[at]}".`);
    const field = fields.find((candidate) => candidate.id === name);
    if (!field && name !== "save") throw new Error(`There is no setting --${name}. ${fields.length ? `Known: ${fields.map(({ id }) => `--${id}`).join(", ")}` : "This tool has no settings."}`);
    if (field?.kind === "password") throw new Error("Put the password into the environment variable UNIVERSAL_PASSWORD.");
    const value = rest[at + 1];
    if (field?.kind === "choice" && !field.options?.includes(value)) throw new Error(`--${name} must be one of: ${field.options?.join(", ")}`);
    if (field?.kind === "check" && value !== "yes" && value !== "no") throw new Error(`--${name} must be yes or no.`);
    const several = field?.kind === "paths" || field?.kind === "files";
    if (given.has(name) && !several) throw new Error(`--${name} was given twice.`);
    given.set(name, [...(given.get(name) ?? []), field?.kind === "check" && value === "no" ? "" : value]);
  }
  return given;
}

export function describe(tool: FormTool) {
  const lines = tool.fields.map((field) => {
    const values = field.options?.join(" | ") ?? { check: "yes | no", path: "file", paths: "file, can be repeated", file: "file", files: "file, can be repeated", folder: "folder", password: "from UNIVERSAL_PASSWORD" }[field.kind as string] ?? field.kind;
    return `  --${field.id}  ${field.label}\n      ${values}${field.initial ? `, normally ${field.initial}` : ""}`;
  });
  return [`${tool.name} (${tool.id})`, tool.description, ...(lines.length ? ["", ...lines] : []), ...(tool.note ? ["", tool.note] : [])].join("\n");
}

async function runTool(tool: FormTool, rest: readonly string[]): Promise<Reply> {
  const given = readArguments(rest, tool.fields);
  const values: Values = {};
  const files: Files = {};
  const secret = tool.fields.some((field) => field.kind === "password") ? await invoke<string | null>("cli_password") : null;
  for (const field of tool.fields) {
    const typed = given.get(field.id);
    values[field.id] = field.kind === "password" ? (secret ?? "") : (typed?.join("\n") ?? field.initial);
    if (!typed || !["path", "paths", "folder", "file", "files"].includes(field.kind)) continue;
    const paths = await Promise.all(typed.map((path) => invoke<string>("cli_path", { path })));
    if (field.kind.startsWith("path") || field.kind === "folder") values[field.id] = paths.join("\n");
    else files[field.id] = await Promise.all(paths.map(async (path) => new File([await invoke<ArrayBuffer>("cli_read", { path })], path.split("\\").pop()!, { type: /\.svg$/i.test(path) ? "image/svg+xml" : "" })));
  }
  const runner = createRunner(tool);
  try {
    const { text, notice, file } = await runner.run(values, files);
    const target = given.get("save")?.[0];
    if (!target) return { text, notice: [notice, file ? "This tool also made a file. Add --save FILE to keep it." : ""].filter(Boolean).join("\n") };
    const saved = await invoke<string>("cli_save", file?.bytes ?? new TextEncoder().encode(text), { headers: { path: encodeURIComponent(target) } });
    return { text: saved, notice };
  } finally {
    runner.dispose();
  }
}

async function answer([command, name, ...rest]: readonly string[]): Promise<Reply> {
  if (!command || command === "--help" || (command === "help" && !name)) return { text: usage };
  await loadStore();
  if (command === "list") {
    const words = [name, ...rest].filter(Boolean).map((word) => word.toLowerCase());
    const found = forms().filter((tool) => words.every((word) => `${tool.id} ${tool.name} ${tool.description} ${tool.keywords ?? ""}`.toLowerCase().includes(word)));
    return { text: found.map((tool) => `${tool.id.padEnd(28)} ${tool.name}`).join("\n") };
  }
  if (command !== "run" && command !== "help") throw new Error(`Unknown command "${command}".\n\n${usage}`);
  const tool = findForm(name) ?? forms().find((candidate) => candidate.id === name);
  if (!tool) throw new Error(`There is no tool "${name ?? ""}" for the command line. Use "universal-cli list".`);
  return command === "help" ? { text: describe(tool) } : runTool(tool, rest);
}

export async function runCommand(command: readonly string[]) {
  try {
    const { text, notice } = await answer(command);
    await invoke("cli_finish", { text, notice: notice ?? "", code: 0 });
  } catch (error) {
    await invoke("cli_finish", { text: "", notice: error instanceof Error ? error.message : String(error), code: 1 });
  }
}
