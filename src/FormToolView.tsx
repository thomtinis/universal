import { Check, Copy, FolderOpen, Save } from "lucide-solid";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { createResource, createSignal, For, Match, onCleanup, Show, Switch, untrack } from "solid-js";
import { createStore } from "solid-js/store";
import { open } from "@tauri-apps/plugin-dialog";
import { createRunner } from "./runTool";
import { takeHandedOver } from "./navigation";
import { Presets } from "./Presets";
import type { Field, Files, FormTool, Output } from "./tools/tool.ts";

export function FormToolView(props: { tool: FormTool; onCancel?: () => void }) {
  const [values, setValues] = createStore(
    Object.fromEntries(props.tool.fields.map((field) => [field.id, field.initial])),
  );
  const target = props.tool.fields.find((field) => field.kind === "path" || field.kind === "paths");
  const handed = target ? takeHandedOver() : [];
  if (target && handed.length) setValues(target.id, handed.join("\n"));
  const [files, setFiles] = createSignal<Files>({});
  const [saved, setSaved] = createSignal("");
  const [runs, setRuns] = createSignal(1);
  const runner = createRunner(props.tool);
  onCleanup(runner.dispose);
  const [progress, setProgress] = createSignal("");
  if (props.tool.cancels) {
    const stop = listen<string>("work-progress", ({ payload }) => setProgress(payload));
    onCleanup(() => void stop.then((unlisten) => unlisten()));
  }
  const needsChoice = ["file", "files", "path", "paths", "folder"];
  const waits = props.tool.manual || (props.tool.action && props.tool.fields.some((field) => needsChoice.includes(field.kind)));
  const [copied, setCopied] = createSignal(false);
  const request = () => (props.tool.action ? (runs() > 1 || !waits) && { runs: runs() } : { ...values, files: files() });
  const [result] = createResource(request, () => {
    setCopied(false);
    setSaved("");
    setProgress("");
    const snapshot = untrack(() => ({ ...values }));
    for (const field of props.tool.fields) if (field.once) setValues(field.id, "");
    return runner.run(snapshot, untrack(files));
  });
  const output = (): Output => (result.error ? undefined : result.latest) ?? { text: "" };

  function background() {
    try {
      return props.tool.background?.({ ...values });
    } catch {
      return undefined;
    }
  }

  async function copy() {
    await navigator.clipboard.writeText(output().text);
    setCopied(true);
  }

  async function save() {
    const { text, file } = output();
    const name = file?.name ?? props.tool.fileName ?? `${props.tool.id}.txt`;
    const path = await invoke<string | null>("save_file", file?.bytes ?? new TextEncoder().encode(text), {
      headers: { name: encodeURIComponent(name) },
    }).catch((error) => `Not saved. ${error}`);
    setSaved(path ?? "");
  }

  return (
    <form
      class="tool"
      onSubmit={(event) => {
        event.preventDefault();
        setRuns(runs() + 1);
      }}
    >
      <p>{props.tool.description}</p>
      <For each={props.tool.fields}>
        {(field) => (
          <FieldInput field={field} value={values[field.id]}
            onInput={(value) => setValues(field.id, value)}
            onFiles={(picked) => setFiles({ ...files(), [field.id]: picked })}
          />
        )}
      </For>
      <Show when={props.tool.action}>
        <div class="row">
          <button type="submit" class="primary" disabled={props.tool.needsPage && result.loading}>
            {props.tool.action}
          </button>
          <Show when={props.tool.cancels && result.loading}>
            <button type="button" onClick={() => (props.onCancel ? props.onCancel() : invoke("cancel_work"))}>
              Cancel
            </button>
          </Show>
          <Show when={result.loading}>
            <span>Working {progress()}</span>
          </Show>
        </div>
      </Show>
      <Show when={background()}>{(value) => <div class="swatch" style={{ background: value() }} />}</Show>
      <Show when={result.error}>
        <p role="alert">{result.error.message}</p>
      </Show>
      <Show when={!result.error && (output().text || output().image || output().file || output().notice)}>
        <Show when={output().image}>{(image) => <img class="code" src={image()} alt="Generated code" />}</Show>
        <textarea class="result" aria-label="Result" readOnly value={output().text} />
        <Show when={output().marks}>{(marks) => <Highlights {...marks()} />}</Show>
        <Show when={output().notice}>
          <p role="status">{output().notice}</p>
        </Show>
        <div class="row">
          <button type="button" disabled={!output().text} onClick={copy}>
            <Show when={copied()} fallback={<Copy size={16} aria-hidden="true" />}>
              <Check size={16} aria-hidden="true" />
            </Show>
            {copied() ? "Copied" : "Copy result"}
          </button>
          <button type="button" disabled={!output().text && !output().file} onClick={save}>
            <Save size={16} aria-hidden="true" />
            Save as file
          </button>
          <span class="path">{saved()}</span>
        </div>
      </Show>
      <Show when={props.tool.note}>
        <p>{props.tool.note}</p>
      </Show>
      <Presets tool={props.tool} values={values} onPick={(picked) => setValues(picked)} />
    </form>
  );
}

function PathList(props: { label: string; value: string; onInput: (value: string) => void }) {
  const list = () => props.value.split("\n");
  const change = (edit: (list: string[]) => void) => {
    const next = list();
    edit(next);
    props.onInput(next.join("\n"));
  };
  return (
    <ol class="paths" aria-label={props.label}>
      <For each={list()}>
        {(path, index) => (
          <li>
            <span class="path">{path}</span>
            <button type="button" aria-label="Move up" title="Move up" disabled={index() === 0} onClick={() => change((next) => next.splice(index() - 1, 0, ...next.splice(index(), 1)))}>
              ↑
            </button>
            <button type="button" aria-label="Remove" title="Remove" onClick={() => change((next) => next.splice(index(), 1))}>
              ×
            </button>
          </li>
        )}
      </For>
    </ol>
  );
}

function FieldInput(props: { field: Field; value: string; onInput: (value: string) => void; onFiles: (files: File[]) => void }) {
  async function pickPath() {
    const picked = await open({ directory: props.field.kind === "folder", multiple: props.field.kind === "paths" });
    if (picked) props.onInput([picked].flat().join("\n"));
  }

  return (
    <Switch
      fallback={
        <label class="field">
          {props.field.label}
          <input
            type={props.field.kind}
            step={props.field.kind === "number" ? "any" : undefined}
            value={props.value}
            spellcheck={false}
            autocomplete="off"
            onInput={(event) => props.onInput(event.target.value)}
          />
        </label>
      }
    >
      <Match when={props.field.kind === "lines"}>
        <label class="field">
          {props.field.label}
          <textarea value={props.value} spellcheck={false} onInput={(event) => props.onInput(event.target.value)} />
        </label>
      </Match>
      <Match when={props.field.kind === "file" || props.field.kind === "files"}>
        <label class="field">
          {props.field.label}
          <input
            type="file"
            multiple={props.field.kind === "files"}
            onChange={(event) => props.onFiles([...(event.target.files ?? [])])}
          />
        </label>
      </Match>
      <Match when={["path", "paths", "folder"].includes(props.field.kind)}>
        <div class="row">
          <Show
            when={props.field.kind === "paths" && props.value}
            fallback={
              <span class="path">
                {props.field.label}: {props.value || "none chosen"}
              </span>
            }
          >
            <PathList label={props.field.label} value={props.value} onInput={props.onInput} />
          </Show>
          <button type="button" onClick={pickPath}>
            <FolderOpen size={16} aria-hidden="true" />
            Choose {props.field.label.toLowerCase()}
          </button>
        </div>
      </Match>
      <Match when={props.field.kind === "choice"}>
        <label class="field">
          {props.field.label}
          <select onChange={(event) => props.onInput(event.target.value)}>
            <For each={props.field.options}>
              {(option) => <option selected={option === props.value}>{option}</option>}
            </For>
          </select>
        </label>
      </Match>
      <Match when={props.field.kind === "check"}>
        <label>
          <input
            type="checkbox"
            checked={props.value === "yes"}
            onChange={(event) => props.onInput(event.target.checked ? "yes" : "")}
          />
          {props.field.label}
        </label>
      </Match>
    </Switch>
  );
}

function Highlights(props: NonNullable<Output["marks"]>) {
  const parts = () => {
    let end = 0;
    const result: { text: string; marked: boolean }[] = [];
    for (const [from, to] of props.ranges) {
      result.push({ text: props.text.slice(end, from), marked: false }, { text: props.text.slice(from, to), marked: true });
      end = to;
    }
    return [...result, { text: props.text.slice(end), marked: false }];
  };
  return (
    <pre class="highlights" aria-label="Matches in the text">
      <For each={parts()}>{(part) => (part.marked ? <mark>{part.text}</mark> : part.text)}</For>
    </pre>
  );
}
