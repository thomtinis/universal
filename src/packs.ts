import { createRunner } from "./runTool.ts";
import { categories } from "./tools/index.ts";
import type { Category, Field, FormTool, Output, Values } from "./tools/tool.ts";

type Step = { tool: string; values: Values };
type PackTool = { id: string; name: string; description: string; keywords?: string; note?: string; action?: string; fields: Field[]; steps: Step[] };

export type Details = {
  id: string;
  name: string;
  description: string;
  icon: string;
  category: string;
  version: string;
  minApp: string;
  dependencies: Record<string, string>;
  source: string;
  licence: string;
  permissions: string[];
  notes: string;
};

export type Manifest = Details & { tools: PackTool[] };
type Run = (tool: FormTool, values: Values) => Promise<Output>;

const kinds: readonly Field["kind"][] = ["text", "lines", "number", "date", "datetime-local", "color", "check", "choice", "path", "paths", "folder", "password"];
const placeholder = /\{\{([\w-]+)\}\}/g;
export const permissionsOf = (tool: FormTool) => tool.permissions ?? (tool.id === "paste-plain" ? ["clipboard"] : tool.needsPage ? ["files"] : []);
const isText = (value: unknown): value is string => typeof value === "string";

async function runOnce(tool: FormTool, values: Values) {
  const runner = createRunner(tool);
  try {
    return await runner.run(values, {});
  } finally {
    runner.dispose();
  }
}

export function compareVersions(a: string, b: string) {
  const [[coreA, ...preA], [coreB, ...preB]] = [a, b].map((version) => version.split("+")[0].split("-"));
  const order = (left: string, right: string) => left.localeCompare(right, "en", { numeric: true });
  return order(coreA, coreB) || Number(preB.length > 0) - Number(preA.length > 0) || order(preA.join("-"), preB.join("-"));
}

function checkField(field: Field, where: string): Field {
  if (![field.id, field.label, field.initial].every(isText) || !kinds.includes(field.kind)) throw new Error(`${where} has an unknown input.`);
  if (field.kind === "choice" && !field.options?.includes(field.initial)) throw new Error(`${where} has a choice without options.`);
  return { id: field.id, label: field.label, kind: field.kind, initial: field.initial, options: field.options };
}

export function packTools(manifest: Manifest, find: (id: string) => FormTool | undefined, run: Run = runOnce): FormTool[] {
  const category = categories.find((known) => known === manifest.category) ?? ("Everyday utilities" satisfies Category);
  return manifest.tools.map((tool) => {
    const where = `"${tool.name}" in ${manifest.name}`;
    if (![tool.id, tool.name, tool.description].every(isText) || !tool.steps.length) throw new Error(`${where} is incomplete.`);
    const fields = tool.fields.map((field) => checkField(field, where));
    const known = new Set([...fields.map((field) => field.id), "previous"]);
    const steps = tool.steps.map((step) => {
      const target = find(step.tool);
      if (!target) throw new Error(`${where} needs the missing tool ${step.tool}.`);
      const missing = permissionsOf(target).filter((name) => !manifest.permissions.includes(name));
      if (missing.length) throw new Error(`${where} uses ${missing.join(" and ")} without asking for permission.`);
      for (const [id, value] of Object.entries(step.values)) {
        const field = target.fields.find((candidate) => candidate.id === id);
        if (!field || !isText(value)) throw new Error(`${where} sets an unknown value: ${id}.`);
        if (field.once) throw new Error(`${where} tries to confirm a change for you.`);
        for (const [, name] of value.matchAll(placeholder)) if (!known.has(name)) throw new Error(`${where} uses an unknown value: ${name}.`);
      }
      return { target, values: step.values };
    });
    return {
      id: `${manifest.id}/${tool.id}`,
      name: tool.name,
      description: tool.description,
      keywords: tool.keywords,
      note: tool.note,
      action: tool.action || (steps.some(({ target }) => target.action) ? "Run" : undefined),
      manual: steps.some(({ target }) => !!(target.manual || target.action)),
      permissions: manifest.permissions,
      category,
      fields,
      needsPage: true,
      run: async (values) => {
        let output: Output = { text: "" };
        for (const { target, values: templates } of steps) {
          const filled = Object.fromEntries(target.fields.map((field) => [field.id, field.initial]));
          const known: Values = { ...values, previous: output.text };
          for (const [id, template] of Object.entries(templates)) filled[id] = template.replace(placeholder, (_, name: string) => known[name]);
          output = await run(target, filled);
        }
        return output;
      },
    };
  });
}
