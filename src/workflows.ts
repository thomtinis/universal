import { packTools, permissionsOf, type Manifest } from "./packs.ts";
import type { Field, FormTool, Output, Values } from "./tools/tool.ts";

export type Step = { tool: string; values: Values };
export type Workflow = { id: string; name: string; steps: Step[] };
type Find = (id: string) => FormTool | undefined;
type Run = (tool: FormTool, values: Values) => Promise<Output>;

export const INPUT = "{{input}}";
export const PREVIOUS = "{{previous}}";
const FORMAT = "universal-workflow";
const MOST_STEPS = 50;
const LONGEST = 100_000;

const needsPassword = (field: Field) => field.kind === "password" && !/\bonly if\b/i.test(field.label);
const needsPerson = (field: Field) => field.kind === "file" || field.kind === "files" || needsPassword(field) || (!!field.once && field.kind !== "password");

export const runsAlone = (tool: FormTool) => !tool.fields.some(needsPerson);
export const keeps = (field: Field) => !field.once && !["password", "file", "files"].includes(field.kind);
export const takesInput = (field: Field) => ["path", "paths", "lines"].includes(field.kind);

export const inputField = (tool: FormTool) =>
  tool.fields.find((field) => field.kind === "path" || field.kind === "paths") ?? tool.fields.find(takesInput) ?? tool.fields.find((field) => field.kind === "text");

export function newStep(tool: FormTool, first: boolean): Step {
  const values = Object.fromEntries(tool.fields.filter(keeps).map((field) => [field.id, field.initial]));
  const target = inputField(tool);
  if (target) values[target.id] = first ? INPUT : PREVIOUS;
  return { tool: tool.id, values };
}

export function workflowTool(workflow: Workflow, find: Find, run?: Run): FormTool {
  if (!workflow.name.trim()) throw new Error("Enter a name for the workflow.");
  const targets = workflow.steps.map((step) => {
    const tool = find(step.tool);
    if (tool && !runsAlone(tool)) throw new Error(`"${tool.name}" needs a person and cannot be a step.`);
    return tool;
  });
  const usesFiles = workflow.steps.some((step, index) => targets[index]?.fields.some((field) => ["path", "paths", "folder"].includes(field.kind) && step.values[field.id]?.includes(INPUT)));
  const manifest: Manifest = {
    id: "workflow",
    name: workflow.name,
    description: "",
    icon: "",
    category: "Files",
    version: "1.0.0",
    minApp: "0.0.0",
    dependencies: {},
    source: "",
    licence: "",
    permissions: [...new Set(targets.flatMap((tool) => (tool ? permissionsOf(tool) : [])))],
    notes: "",
    tools: [
      {
        id: workflow.id,
        name: workflow.name,
        description: targets.map((tool, index) => `${index + 1}. ${tool?.name ?? workflow.steps[index].tool}`).join("  "),
        action: "Run workflow",
        fields: [{ id: "input", label: usesFiles ? "Files" : "Text", kind: usesFiles ? "paths" : "lines", initial: "" }],
        steps: workflow.steps,
      },
    ],
  };
  return { ...packTools(manifest, find, run)[0], manual: true, cancels: true };
}

export function writeWorkflow({ name, steps }: Workflow, find: Find) {
  const kept = steps.map((step) => {
    const fields = find(step.tool)?.fields.filter(keeps).map((field) => field.id) ?? [];
    return { tool: step.tool, values: Object.fromEntries(Object.entries(step.values).filter(([id]) => fields.includes(id))) };
  });
  return JSON.stringify({ format: FORMAT, version: 1, name, steps: kept }, null, 2);
}

export function readWorkflow(text: string, find: Find): Workflow {
  const wrong = new Error("This is not a UNIVERSAL workflow file.");
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch {
    throw wrong;
  }
  if (!isRecord(data) || data.format !== FORMAT || data.version !== 1 || typeof data.name !== "string" || !Array.isArray(data.steps)) throw wrong;
  if (!data.steps.length || data.steps.length > MOST_STEPS) throw new Error(`A workflow needs 1 to ${MOST_STEPS} steps.`);
  const steps = data.steps.map((step: unknown): Step => {
    if (!isRecord(step) || typeof step.tool !== "string" || !isRecord(step.values)) throw wrong;
    const values = Object.entries(step.values);
    if (!values.every((entry): entry is [string, string] => typeof entry[1] === "string" && entry[1].length <= LONGEST)) throw wrong;
    const secret = find(step.tool)?.fields.filter((field) => !keeps(field)).map((field) => field.id) ?? [];
    if (values.some(([id]) => secret.includes(id))) throw new Error("This workflow contains a password or a confirmation and was refused.");
    for (const [id, value] of values) checkValue(find(step.tool)?.fields.find((field) => field.id === id), value);
    return { tool: step.tool, values: Object.fromEntries(values) };
  });
  const workflow = { id: crypto.randomUUID(), name: data.name.trim().slice(0, 80), steps };
  workflowTool(workflow, find);
  return workflow;
}

function checkValue(field: Field | undefined, value: string) {
  if (!field) return;
  const allowed = field.kind === "choice" ? field.options?.includes(value) : field.kind === "check" ? value === "" || value === "yes" : field.kind === "lines" || !(field.kind === "paths" ? /[^\P{Cc}\n]/u : /\p{Cc}/u).test(value);
  if (!allowed) throw new Error(`The value for "${field.label}" is not allowed.`);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

type Seen = { name: string; bytes: number; changed: number };

export function createWatchList() {
  const done = new Set<string>();
  let waiting = new Set<string>();
  const mark = (file: Seen) => `${file.name}\n${file.bytes}\n${file.changed}`;
  return {
    ignore: (files: readonly Seen[]) => files.forEach((file) => done.add(mark(file))),
    ready(files: readonly Seen[]) {
      const fresh = files.filter((file) => file.bytes > 0 && !done.has(mark(file)));
      const settled = fresh.filter((file) => waiting.has(mark(file)));
      waiting = new Set(fresh.map(mark));
      settled.forEach((file) => done.add(mark(file)));
      return settled.map((file) => file.name);
    },
  };
}
