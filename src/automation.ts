import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Cron } from "croner";
import { createSignal } from "solid-js";
import { openTool } from "./navigation.ts";
import { createRunner } from "./runTool.ts";
import { createSaved } from "./saved.ts";
import { activeTools } from "./store.ts";
import type { FormTool, Output, Values } from "./tools/tool.ts";
import { createWatchList, workflowTool, type Workflow } from "./workflows.ts";

export type Watch = { id: string; workflow: string; folder: string; results: string; on: boolean };
export type Schedule = { id: string; workflow: string; pattern: string; input: string; on: boolean };
export type Shortcut = { keys: string; tool: string };
export type LogEntry = { time: number; workflow: string; reason: string; result: string; failed: boolean };
type Job = { workflow: string; reason: string; prepare: () => Promise<string> };
type Queued = Job & { done: (output: Output) => void; failed: (error: unknown) => void };

const MOST_ENTRIES = 200;
const EVERY = 3000;

export const [workflows, saveWorkflows] = createSaved<Workflow[]>("workflows", []);
export const [watches, saveWatches] = createSaved<Watch[]>("watched-folders", []);
export const [schedules, saveSchedules] = createSaved<Schedule[]>("schedules", []);
export const [shortcuts, saveShortcuts] = createSaved<Shortcut[]>("shortcuts", []);
export const [log, saveLog] = createSaved<LogEntry[]>("automation-log", []);
const [current, setCurrent] = createSignal<string>();
const [waiting, setWaiting] = createSignal(0);
const [elsewhere, setElsewhere] = createSignal(false);
const [shortcutProblems, setShortcutProblems] = createSignal<string[]>([]);
export { current, elsewhere, shortcutProblems, waiting };

const message = (error: unknown) => (error instanceof Error ? error.message : String(error));
export const findForm = (id: string): FormTool | undefined => activeTools().find((tool) => tool.id === id)?.form;
export const workflowName = (id: string) => workflows().find((workflow) => workflow.id === id)?.name ?? "Deleted workflow";

const jobs: Queued[] = [];
const watchLists = new Map<string, ReturnType<typeof createWatchList>>();
const clocks = new Map<string, Cron>();
let stopped = false;
let runner: ReturnType<typeof createRunner> | undefined;

async function runStep(tool: FormTool, values: Values): Promise<Output> {
  if (stopped) throw new Error("Stopped.");
  runner = createRunner(tool);
  try {
    const output = await runner.run(values, {});
    if (stopped) throw new Error("Stopped.");
    return output;
  } finally {
    runner.dispose();
  }
}

export const toolOf = (workflow: Workflow) => workflowTool(workflow, findForm, runStep);

function record(entry: Omit<LogEntry, "time">) {
  saveLog([{ ...entry, time: Date.now(), result: entry.result.slice(0, 2000) }, ...log()].slice(0, MOST_ENTRIES));
}

async function work() {
  if (current()) return;
  for (let job = jobs.shift(); job; job = jobs.shift()) {
    setWaiting(jobs.length);
    const name = workflowName(job.workflow);
    setCurrent(name);
    try {
      const workflow = workflows().find(({ id }) => id === job.workflow);
      if (!workflow) throw new Error("The workflow was deleted.");
      stopped = false;
      const output = (await toolOf(workflow).run({ input: await job.prepare() }, {})) as Output;
      const { text, notice } = output;
      record({ workflow: name, reason: job.reason, result: [text, notice].filter(Boolean).join("\n") || "Done", failed: false });
      job.done(output);
    } catch (error) {
      record({ workflow: name, reason: job.reason, result: message(error), failed: true });
      job.failed(error);
    }
    setCurrent(undefined);
  }
}

export function enqueue(job: Job): Promise<Output> {
  return new Promise((done, failed) => {
    jobs.push({ ...job, done, failed });
    setWaiting(jobs.length);
    void work();
  });
}

const enqueueQuietly = (job: Job) => void enqueue(job).catch(() => {});

export function stopAll() {
  stopped = true;
  for (const job of jobs.splice(0)) job.failed(new Error("Stopped."));
  setWaiting(0);
  runner?.dispose();
  void invoke("cancel_work");
}

async function lookAt(watch: Watch) {
  const files = await invoke<{ name: string; bytes: number; changed: number }[]>("watched_files", { folder: watch.folder });
  let list = watchLists.get(watch.id);
  if (!list) {
    list = createWatchList();
    watchLists.set(watch.id, list);
    list.ignore(files);
    return;
  }
  for (const name of list.ready(files))
    enqueueQuietly({ workflow: watch.workflow, reason: `New file ${name} in ${watch.folder}`, prepare: () => invoke<string>("take_watched", { watched: watch.folder, name, results: watch.results }) });
}

async function lookAtAll() {
  for (const watch of watches().filter(({ on }) => on)) {
    try {
      await lookAt(watch);
    } catch (error) {
      changeWatches(watches().map((other) => (other.id === watch.id ? { ...other, on: false } : other)));
      record({ workflow: workflowName(watch.workflow), reason: `Watching ${watch.folder} was turned off`, result: message(error), failed: true });
    }
  }
}

export function changeWatches(next: Watch[]) {
  for (const id of watchLists.keys()) if (!next.some((watch) => watch.id === id && watch.on)) watchLists.delete(id);
  saveWatches(next);
}

export function changeSchedules(next: Schedule[]) {
  saveSchedules(next);
  startClocks();
}

export const nextTime = (pattern: string) => new Cron(pattern, { paused: true }).nextRun();

function startClocks() {
  for (const clock of clocks.values()) clock.stop();
  clocks.clear();
  if (elsewhere()) return;
  for (const schedule of schedules().filter(({ on }) => on)) {
    try {
      clocks.set(schedule.id, new Cron(schedule.pattern, () => enqueueQuietly({ workflow: schedule.workflow, reason: `Schedule ${schedule.pattern}`, prepare: async () => schedule.input })));
    } catch (error) {
      record({ workflow: workflowName(schedule.workflow), reason: "The schedule could not start", result: message(error), failed: true });
    }
  }
}

export async function changeShortcuts(next: Shortcut[]) {
  saveShortcuts(next);
  setShortcutProblems(await invoke<string[]>("set_shortcuts", { shortcuts: next }).catch((error) => [String(error)]));
}

export async function startAutomation() {
  setElsewhere(!(await invoke<boolean>("claim_automation")));
  if (elsewhere()) return;
  void listen<string>("open-tool", ({ payload }) => activeTools().some((tool) => tool.id === payload) && openTool(payload));
  if (shortcuts().length) await changeShortcuts(shortcuts());
  startClocks();
  const look = async () => {
    await lookAtAll();
    setTimeout(look, EVERY);
  };
  await look();
}
