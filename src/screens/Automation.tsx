import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { createResource, createSignal, For, onCleanup, Show, type JSX } from "solid-js";
import { createStore, produce, unwrap } from "solid-js/store";
import { changeSchedules, changeShortcuts, changeWatches, current, elsewhere, enqueue, findForm, log, nextTime, saveLog, saveWorkflows, schedules, shortcutProblems, shortcuts, stopAll, toolOf, waiting, watches, workflowName, workflows } from "../automation";
import { FormToolView } from "../FormToolView";
import { favouriteTools } from "../savedTools";
import { activeTools } from "../store";
import type { Field } from "../tools/tool.ts";
import { INPUT, inputField, keeps, newStep, PREVIOUS, readWorkflow, runsAlone, takesInput, writeWorkflow, type Workflow } from "../workflows";
import { createTask } from "./Screen";

const usable = () => activeTools().filter((tool) => tool.form && runsAlone(tool.form));
const when = (time: number | Date) => new Date(time).toLocaleString();

function Log() {
  return (
    <section aria-label="Log">
      <h2>Log</h2>
      <Show when={elsewhere()}>
        <p role="status">Another UNIVERSAL window is open and takes care of watched folders, schedules and shortcuts.</p>
      </Show>
      <div class="row">
        <Show when={current()} fallback={<span>Nothing is running.</span>}>
          <span role="status">
            Running {current()}, {waiting()} waiting
          </span>
          <button onClick={stopAll}>Stop everything</button>
        </Show>
        <button disabled={!log().length} onClick={() => saveLog([])}>
          Clear log
        </button>
      </div>
      <ul class="log">
        <For each={log().slice(0, 50)}>
          {(entry) => (
            <li>
              <span>
                <strong>{entry.failed ? "Failed" : "Done"}</strong> {entry.workflow}, {when(entry.time)}. {entry.reason}
              </span>
              <span class="path">{entry.result}</span>
            </li>
          )}
        </For>
      </ul>
    </section>
  );
}

function OwnValue(props: { field: Field; value: string; onInput: (value: string) => void }) {
  const isPath = () => ["path", "paths", "folder"].includes(props.field.kind);
  const choose = async () => {
    const picked = await open({ directory: props.field.kind === "folder", multiple: props.field.kind === "paths" });
    if (picked) props.onInput([picked].flat().join("\n"));
  };
  return (
    <>
      <Show
        when={props.field.kind === "lines" || props.field.kind === "paths"}
        fallback={<input type="text" aria-label={props.field.label} spellcheck={false} value={props.value} onInput={(event) => props.onInput(event.target.value)} />}
      >
        <textarea aria-label={props.field.label} spellcheck={false} value={props.value} onInput={(event) => props.onInput(event.target.value)} />
      </Show>
      <Show when={isPath()}>
        <button onClick={choose}>{props.field.kind === "folder" ? "Choose folder" : "Choose file"}</button>
      </Show>
    </>
  );
}

function StepValue(props: { field: Field; source: boolean; first: boolean; value: string; onInput: (value: string) => void }) {
  const linked = () => props.source && (props.value === INPUT || props.value === PREVIOUS);
  const options = () =>
    props.field.kind === "choice"
      ? props.field.options!.map((option) => [option, option])
      : props.field.kind === "check"
        ? [["", "No"], ["yes", "Yes"]]
        : [[INPUT, "What the workflow is given"], ...(props.first ? [] : [[PREVIOUS, "Result of the step before"]]), ["", "Something else"]];
  const picks = () => props.source || props.field.kind === "choice" || props.field.kind === "check";
  return (
    <div class="field">
      <span>{props.field.label}</span>
      <Show when={picks()}>
        <select aria-label={props.field.label} onChange={(event) => props.onInput(event.target.value)}>
          <For each={options()}>{([value, label]) => <option value={value} selected={value === (props.source && !linked() ? "" : props.value)}>{label}</option>}</For>
        </select>
      </Show>
      <Show when={props.source ? !linked() : !picks()}>
        <OwnValue field={props.field} value={props.value} onInput={props.onInput} />
      </Show>
    </div>
  );
}

function fixFirstStep(workflow: Workflow) {
  const values = workflow.steps[0]?.values ?? {};
  for (const id of Object.keys(values)) if (values[id] === PREVIOUS) values[id] = INPUT;
}

export function Workflows() {
  const [draft, setDraft] = createStore<{ workflow?: Workflow }>({});
  const [running, setRunning] = createSignal<Workflow>();
  const [adding, setAdding] = createSignal("");
  const [removing, setRemoving] = createSignal("");
  const task = createTask();
  const edit = (change: (workflow: Workflow) => void) => setDraft(produce((state) => state.workflow && change(state.workflow)));
  const runTool = (workflow: Workflow) => ({ ...toolOf(workflow), run: ({ input }: Record<string, string>) => enqueue({ workflow: workflow.id, reason: "Started by hand", prepare: async () => input }) });

  function start(workflow: Workflow) {
    setRunning(undefined);
    setDraft({ workflow: structuredClone(unwrap(workflow)) });
  }

  const add = () => {
    const tool = usable().find((candidate) => candidate.name === adding());
    if (!tool?.form) return;
    const step = newStep(tool.form, !draft.workflow!.steps.length);
    edit((workflow) => workflow.steps.push(step));
    setAdding("");
  };

  const save = () =>
    task.run(async () => {
      const workflow = structuredClone(unwrap(draft.workflow!));
      toolOf(workflow);
      saveWorkflows([...workflows().filter(({ id }) => id !== workflow.id), workflow]);
      setDraft({ workflow: undefined });
    });

  const importFile = (file: File | undefined) =>
    task.run(async () => {
      if (!file) return;
      if (file.size > 1_000_000) throw new Error("This file is too large for a workflow.");
      start(readWorkflow(await file.text(), findForm));
    });

  const exportFile = (workflow: Workflow) =>
    task.run(() => invoke("save_file", new TextEncoder().encode(writeWorkflow(workflow, findForm)), { headers: { name: encodeURIComponent(`${workflow.name}.json`) } }));

  const remove = (workflow: Workflow) => {
    saveWorkflows(workflows().filter(({ id }) => id !== workflow.id));
    changeWatches(watches().filter((watch) => watch.workflow !== workflow.id));
    changeSchedules(schedules().filter((schedule) => schedule.workflow !== workflow.id));
  };

  return (
    <div class="tool">
      <p>A workflow runs several tools one after the other. Each step can use the result of the step before.</p>
      <Show
        when={draft.workflow}
        fallback={
          <>
            <ul>
              <For each={workflows()} fallback={<li>No workflows yet.</li>}>
                {(workflow) => (
                  <li class="code-row">
                    <span>{workflow.name}</span>
                    <span class="row">
                      <button class="primary" onClick={() => task.run(async () => (toolOf(workflow), setRunning(workflow)))}>Open</button>
                      <button onClick={() => start(workflow)}>Edit</button>
                      <button onClick={() => exportFile(workflow)}>Export</button>
                      <Show when={removing() === workflow.id} fallback={<button onClick={() => setRemoving(workflow.id)}>Delete</button>}>
                        <button onClick={() => remove(workflow)}>Really delete</button>
                      </Show>
                    </span>
                  </li>
                )}
              </For>
            </ul>
            <div class="row">
              <button onClick={() => start({ id: crypto.randomUUID(), name: "", steps: [] })}>New workflow</button>
              <label>
                Import a workflow
                <input type="file" accept=".json" onChange={(event) => (importFile(event.target.files?.[0]), (event.target.value = ""))} />
              </label>
            </div>
          </>
        }
      >
        {(workflow) => (
          <>
            <label class="field">
              Name
              <input type="text" class="workflow-name" maxLength={80} value={workflow().name} onInput={(event) => edit((next) => (next.name = event.target.value))} />
            </label>
            <For each={workflow().steps}>
              {(step, index) => (
                <fieldset>
                  <legend>
                    {index() + 1}. {findForm(step.tool)?.name ?? `Missing tool ${step.tool}`}
                  </legend>
                  <For each={findForm(step.tool)?.fields.filter(keeps)}>
                    {(field) => <StepValue field={field} source={takesInput(field) || field.id === inputField(findForm(step.tool)!)?.id} first={!index()} value={step.values[field.id] ?? field.initial} onInput={(value) => edit((next) => (next.steps[index()].values[field.id] = value))} />}
                  </For>
                  <div class="row">
                    <button disabled={!index()} onClick={() => edit((next) => (next.steps.splice(index() - 1, 0, ...next.steps.splice(index(), 1)), fixFirstStep(next)))}>Move up</button>
                    <button onClick={() => edit((next) => (next.steps.splice(index(), 1), fixFirstStep(next)))}>Remove step</button>
                  </div>
                </fieldset>
              )}
            </For>
            <label class="field">
              Add a step
              <input type="text" class="step-name" list="step-tools" placeholder="Type the name of a tool" value={adding()} onInput={(event) => setAdding(event.target.value)} />
              <datalist id="step-tools">
                <For each={usable()}>{(tool) => <option value={tool.name}>{tool.description}</option>}</For>
              </datalist>
            </label>
            <div class="row">
              <button disabled={!usable().some((tool) => tool.name === adding())} onClick={add}>Add step</button>
              <button class="primary" disabled={!workflow().steps.length || !workflow().name.trim()} onClick={save}>Save workflow</button>
              <button onClick={() => setDraft({ workflow: undefined })}>Cancel</button>
            </div>
            <p>Tools that need a password or a confirmation cannot be steps.</p>
          </>
        )}
      </Show>
      {task.alert()}
      <Show when={!draft.workflow && running()} keyed>
        {(workflow) => <FormToolView tool={runTool(workflow)} onCancel={stopAll} />}
      </Show>
      <Log />
    </div>
  );
}

function PickWorkflow(props: { value: string; onPick: (id: string) => void }) {
  return (
    <label class="field">
      Workflow
      <select class="pick-workflow" onChange={(event) => props.onPick(event.target.value)}>
        <option value="">Choose a workflow</option>
        <For each={workflows()}>{(workflow) => <option value={workflow.id} selected={workflow.id === props.value}>{workflow.name}</option>}</For>
      </select>
    </label>
  );
}

function Preview(props: { workflow: string; children: JSX.Element }) {
  const steps = () => {
    const workflow = workflows().find(({ id }) => id === props.workflow);
    return workflow?.steps.map((step, index) => `${index + 1}. ${findForm(step.tool)?.name ?? step.tool}`).join("  ");
  };
  return (
    <Show when={steps()}>
      <div class="preview" role="status">
        <strong>Preview</strong>
        <span>{steps()}</span>
        {props.children}
      </div>
    </Show>
  );
}

export function WatchedFolders() {
  const [workflow, setWorkflow] = createSignal("");
  const [folder, setFolder] = createSignal("");
  const [results, setResults] = createSignal("");
  const task = createTask();
  const [present] = createResource(folder, (path) => (path ? invoke<{ name: string }[]>("watched_files", { folder: path }).catch(() => []) : []));
  const choose = async (put: (path: string) => void) => {
    const path = await open({ directory: true });
    if (typeof path === "string") put(path);
  };
  const add = () =>
    task.run(async () => {
      await invoke("check_watch", { watched: folder(), results: results(), others: watches().map((watch) => [watch.folder, watch.results]) });
      changeWatches([...watches(), { id: crypto.randomUUID(), workflow: workflow(), folder: folder(), results: results(), on: true }]);
      setFolder("");
      setResults("");
    });

  return (
    <div class="tool">
      <p>New files in a watched folder are copied to a second folder, and a workflow works on the copy. The original stays unchanged. This only happens while UNIVERSAL is open.</p>
      <ul>
        <For each={watches()} fallback={<li>No folder is watched.</li>}>
          {(watch) => (
            <li class="code-row">
              <span class="path">
                {watch.folder} → {watch.results}, {workflowName(watch.workflow)}
              </span>
              <span class="row">
                <label>
                  <input type="checkbox" checked={watch.on} onChange={(event) => changeWatches(watches().map((other) => (other.id === watch.id ? { ...other, on: event.target.checked } : other)))} />
                  On
                </label>
                <button onClick={() => changeWatches(watches().filter((other) => other.id !== watch.id))}>Remove</button>
              </span>
            </li>
          )}
        </For>
      </ul>
      <fieldset>
        <legend>Watch a folder</legend>
        <PickWorkflow value={workflow()} onPick={setWorkflow} />
        <div class="row">
          <span class="path">Watched folder: {folder() || "none chosen"}</span>
          <button onClick={() => choose(setFolder)}>Choose watched folder</button>
        </div>
        <div class="row">
          <span class="path">Folder for results: {results() || "none chosen"}</span>
          <button onClick={() => choose(setResults)}>Choose results folder</button>
        </div>
        <Preview workflow={workflow()}>
          <span>{present()?.length ?? 0} files are in the watched folder now and will be ignored. Every file added later is processed.</span>
        </Preview>
        <div class="row">
          <button class="primary" disabled={task.busy() || !workflow() || !folder() || !results()} onClick={add}>
            Start watching
          </button>
        </div>
      </fieldset>
      {task.alert()}
      <Log />
    </div>
  );
}

const rhythms: Record<string, (time: string) => string> = {
  "Every day": (time) => `${clock(time)} * * *`,
  "Monday to Friday": (time) => `${clock(time)} * * 1-5`,
  "Every Monday": (time) => `${clock(time)} * * 1`,
  "First day of the month": (time) => `${clock(time)} 1 * *`,
  "Every hour": () => "0 * * * *",
};
const clock = (time: string) => {
  const [hour, minute] = time.split(":").map(Number);
  return `${minute || 0} ${hour || 0}`;
};

export function Schedules() {
  const [workflow, setWorkflow] = createSignal("");
  const [rhythm, setRhythm] = createSignal("Every day");
  const [time, setTime] = createSignal("18:00");
  const [custom, setCustom] = createSignal("");
  const [input, setInput] = createSignal("");
  const pattern = () => rhythms[rhythm()]?.(time()) ?? custom().trim();
  const [now, setNow] = createSignal(Date.now());
  const timer = setInterval(() => setNow(Date.now()), 1000);
  onCleanup(() => clearInterval(timer));
  const next = (wanted: string) => {
    now();
    try {
      const found = nextTime(wanted);
      return found ? `Next run: ${when(found)}` : "This never runs.";
    } catch {
      return "";
    }
  };
  const add = () => {
    changeSchedules([...schedules(), { id: crypto.randomUUID(), workflow: workflow(), pattern: pattern(), input: input(), on: true }]);
    setInput("");
  };
  const chooseFiles = async () => {
    const picked = await open({ multiple: true });
    if (picked) setInput([picked].flat().join("\n"));
  };

  return (
    <div class="tool">
      <p>Run a workflow at set times. This only happens while UNIVERSAL is open. Missed times are not caught up.</p>
      <ul>
        <For each={schedules()} fallback={<li>No scheduled jobs.</li>}>
          {(schedule) => (
            <li class="code-row">
              <span>
                {workflowName(schedule.workflow)}, {schedule.pattern}. {schedule.on ? next(schedule.pattern) : "Off"}
              </span>
              <span class="row">
                <label>
                  <input type="checkbox" checked={schedule.on} onChange={(event) => changeSchedules(schedules().map((other) => (other.id === schedule.id ? { ...other, on: event.target.checked } : other)))} />
                  On
                </label>
                <button onClick={() => changeSchedules(schedules().filter((other) => other.id !== schedule.id))}>Remove</button>
              </span>
            </li>
          )}
        </For>
      </ul>
      <fieldset>
        <legend>Add a schedule</legend>
        <PickWorkflow value={workflow()} onPick={setWorkflow} />
        <div class="row">
          <select class="rhythm" aria-label="How often" onChange={(event) => setRhythm(event.target.value)}>
            <For each={[...Object.keys(rhythms), "Cron expression"]}>{(name) => <option selected={name === rhythm()}>{name}</option>}</For>
          </select>
          <Show when={rhythms[rhythm()]} fallback={<input type="text" class="cron" aria-label="Cron expression" placeholder="0 18 * * *" value={custom()} onInput={(event) => setCustom(event.target.value)} />}>
            <Show when={rhythm() !== "Every hour"}>
              <input type="time" aria-label="Time" value={time()} onInput={(event) => setTime(event.target.value)} />
            </Show>
          </Show>
        </div>
        <label class="field">
          Files or text for the workflow, one file per line
          <textarea class="schedule-input" value={input()} onInput={(event) => setInput(event.target.value)} />
        </label>
        <div class="row">
          <button onClick={chooseFiles}>Choose files</button>
        </div>
        <Preview workflow={workflow()}>
          <span>{next(pattern()) || "This cron expression is not valid."}</span>
        </Preview>
        <div class="row">
          <button class="primary" disabled={!workflow() || !next(pattern()).startsWith("Next")} onClick={add}>
            Add schedule
          </button>
        </div>
      </fieldset>
      <Log />
    </div>
  );
}

export function ExplorerMenu() {
  const [on, { refetch }] = createResource(() => invoke<boolean>("explorer_menu"));
  const task = createTask();
  const change = (next: boolean) =>
    task.run(async () => {
      try {
        await invoke("set_explorer_menu", { on: next });
      } finally {
        await refetch();
      }
    });
  return (
    <div class="tool">
      <p>Adds "Open with UNIVERSAL" to the right-click menu of files. UNIVERSAL then lets you choose a tool for the file. On Windows 11 the entry is under "Show more options".</p>
      <div class="preview" role="status">
        <strong>Preview</strong>
        <span>One entry is written for your Windows account only. It is removed when you turn this off or uninstall UNIVERSAL.</span>
      </div>
      <label>
        <input type="checkbox" checked={on.latest ?? false} disabled={task.busy()} onChange={(event) => change(event.target.checked)} />
        Show UNIVERSAL in the right-click menu
      </label>
      {task.alert()}
    </div>
  );
}

function keysOf(event: KeyboardEvent) {
  const key = /^(Key[A-Z]|Digit\d|F\d{1,2}|Numpad\d|Arrow\w+|Space|Insert|Home|End|PageUp|PageDown)$/.test(event.code) ? event.code : "";
  if (!key || !(event.ctrlKey || event.altKey)) return "";
  return [event.ctrlKey && "Control", event.altKey && "Alt", event.shiftKey && "Shift", key].filter(Boolean).join("+");
}

export function GlobalShortcuts() {
  const keys = (tool: string) => shortcuts().find((shortcut) => shortcut.tool === tool)?.keys ?? "";
  const without = (tool: string) => shortcuts().filter((shortcut) => shortcut.tool !== tool);
  const press = (event: KeyboardEvent, tool: string) => {
    if (event.key === "Tab") return;
    event.preventDefault();
    const pressed = keysOf(event);
    if (pressed) void changeShortcuts([...without(tool).filter((shortcut) => shortcut.keys !== pressed), { keys: pressed, tool }]);
  };
  const extra = () => shortcuts().flatMap(({ tool }) => (favouriteTools().some(({ id }) => id === tool) ? [] : (activeTools().find(({ id }) => id === tool) ?? [])));
  return (
    <div class="tool">
      <p>Open a favourite tool from any program. Click a field and press Ctrl or Alt together with another key. Shortcuts work while UNIVERSAL is open.</p>
      <Show when={elsewhere()}>
        <p role="status">Another UNIVERSAL window is open and uses the shortcuts.</p>
      </Show>
      <ul>
        <For each={[...favouriteTools(), ...extra()]} fallback={<li>Add a tool to your favourites first.</li>}>
          {(tool) => (
            <li class="code-row">
              <span>{tool.name}</span>
              <span class="row">
                <input type="text" readOnly class="shortcut" aria-label={`Shortcut for ${tool.name}`} placeholder="Press keys" disabled={elsewhere()} value={keys(tool.id).replace(/Key|Digit/g, "").replace("Control", "Ctrl")} onKeyDown={(event) => press(event, tool.id)} />
                <button disabled={elsewhere() || !keys(tool.id)} onClick={() => changeShortcuts(without(tool.id))}>
                  Remove
                </button>
              </span>
            </li>
          )}
        </For>
      </ul>
      <Show when={shortcutProblems().length}>
        <p role="alert">These shortcuts do not work, another program may use them: {shortcutProblems().join(", ")}</p>
      </Show>
    </div>
  );
}

export function CommandLine() {
  return (
    <div class="tool">
      <p>Use the installed tools from a terminal or a script. The program universal-cli.exe is in the folder where UNIVERSAL is installed.</p>
      <pre class="preview">
        {`universal-cli list pdf
universal-cli help text-case
universal-cli run text-case --input "hello world" --style "Title Case"
universal-cli run photo-location --files a.jpg --files b.jpg`}
      </pre>
      <p>Your workflows are listed too. The exit code is 0 when a tool worked and 1 when it failed. Press Ctrl and C to stop a tool. Tools with their own screen, such as the image editor, are not available here.</p>
    </div>
  );
}
