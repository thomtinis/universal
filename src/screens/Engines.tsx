import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { createResource, createSignal, For, onCleanup, Show } from "solid-js";
import { formatBytes } from "../tools/files.ts";

type Engine = { id: string; name: string; purpose: string; version: string; licence: string; source: string; program: string; bytes: number; path: string | null; downloaded: boolean };

export function Engines() {
  const [engines, { refetch }] = createResource(() => invoke<Engine[]>("list_engines"));
  const [busy, setBusy] = createSignal("");
  const [progress, setProgress] = createSignal(0);
  const [problem, setProblem] = createSignal("");
  const stop = listen<number>("engine-progress", ({ payload }) => setProgress(payload));
  onCleanup(() => void stop.then((unlisten) => unlisten()));

  async function work(command: string, id: string) {
    setBusy(id);
    setProgress(0);
    setProblem("");
    try {
      await invoke(command, { id });
      await refetch();
    } catch (error) {
      setProblem(String(error));
    } finally {
      setBusy("");
    }
  }

  return (
    <>
      <h2>Engines</h2>
      <p>Some tools need a larger program from another open project. It is downloaded only when you click, straight from that project, and checked before use. It then runs on this computer without the internet.</p>
      <Show when={problem()}>
        <p role="alert">{problem()}</p>
      </Show>
      <ul class="packages">
        <For each={engines()}>
          {(engine) => (
            <li>
              <div>
                <strong>{engine.name}</strong>
                <span>{engine.path ? "Ready" : "Not set up"}</span>
              </div>
              <p>
                {engine.purpose} Version {engine.version}, {formatBytes(engine.bytes)} to download, licence {engine.licence}, from {engine.source}
              </p>
              <Show when={engine.path}>
                <p class="path">{engine.path}</p>
              </Show>
              <div class="row">
                <Show when={!engine.path}>
                  <button disabled={!!busy()} onClick={() => work("install_engine", engine.id)}>
                    Download {engine.name}
                  </button>
                </Show>
                <button disabled={!!busy()} onClick={() => work("choose_engine", engine.id)}>
                  Use my own {engine.program}
                </button>
                <Show when={engine.path}>
                  <button disabled={!!busy()} onClick={() => work("remove_engine", engine.id)}>
                    {engine.downloaded ? "Delete" : "Stop using it"}
                  </button>
                </Show>
                <Show when={busy() === engine.id}>
                  <span role="status">Working{progress() ? `, ${progress()} MB of ${Math.round(engine.bytes / 1e6)} MB` : ""}</span>
                  <button onClick={() => invoke("cancel_work")}>Cancel</button>
                </Show>
              </div>
            </li>
          )}
        </For>
      </ul>
    </>
  );
}
