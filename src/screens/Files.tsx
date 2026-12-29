import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { createSignal, For, Show } from "solid-js";
import { formatBytes } from "../tools/files.ts";
import { arrange } from "../treemap.ts";

const describe = (error: unknown) => (error instanceof Error ? error.message : String(error));

type Item = { name: string; bytes: number; files: number; folder: boolean };

export function FolderMap() {
  const [root, setRoot] = createSignal("");
  const [items, setItems] = createSignal<Item[]>([]);
  const [trail, setTrail] = createSignal<string[]>([]);
  const [busy, setBusy] = createSignal(false);
  const [problem, setProblem] = createSignal("");
  const total = () => items().reduce((sum, item) => sum + item.bytes, 0);
  const boxes = () => arrange(items().filter((item) => item.bytes > 0).slice(0, 80), 100, 60);

  async function show(folder: string, nextTrail: string[]) {
    setBusy(true);
    setProblem("");
    try {
      setItems(await invoke<Item[]>("folder_sizes", { folder }));
      setRoot(folder);
      setTrail(nextTrail);
    } catch (error) {
      setProblem(describe(error));
    } finally {
      setBusy(false);
    }
  }

  async function pick() {
    const folder = await open({ directory: true });
    if (folder) await show(folder, []);
  }

  const enter = (item: Item) => item.folder && show(`${root().replace(/[\\/]$/, "")}\\${item.name}`, [...trail(), root()]);

  return (
    <div class="tool wide">
      <p>See what fills a folder. Click a folder in the map to look inside.</p>
      <div class="row">
        <button class="primary" disabled={busy()} onClick={pick}>
          Choose folder
        </button>
        <button disabled={busy() || !trail().length} onClick={() => show(trail().at(-1)!, trail().slice(0, -1))}>
          Up
        </button>
        <Show when={busy()}>
          <button onClick={() => invoke("cancel_work")}>Cancel</button>
        </Show>
        <span role="status" class="path">
          {busy() ? "Measuring" : root() ? `${root()}: ${formatBytes(total())}` : ""}
        </span>
      </div>
      <Show when={problem()}>
        <p role="alert">{problem()}</p>
      </Show>
      <Show when={items().length}>
        <div class="treemap">
          <For each={boxes()}>
            {({ item, x, y, width, height }) => (
              <button
                classList={{ file: !item.folder }}
                disabled={!item.folder}
                title={`${item.name}, ${formatBytes(item.bytes)}`}
                style={{ left: `${x}%`, top: `${(y / 60) * 100}%`, width: `${width}%`, height: `${(height / 60) * 100}%` }}
                onClick={() => enter(item)}
              >
                {item.name}
              </button>
            )}
          </For>
        </div>
        <ul>
          <For each={items()}>
            {(item) => (
              <li>
                <span class="path">{item.name}</span>
                <span>
                  {formatBytes(item.bytes)}, {item.files} {item.files === 1 ? "file" : "files"}
                </span>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </div>
  );
}

type Entry = { name: string; bytes: number; folder: boolean };
type Extracted = { path: string; files: number; skipped: string[] };
const SHOWN = 1000;

export function ArchiveBrowser() {
  const [path, setPath] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [entries, setEntries] = createSignal<Entry[]>([]);
  const [chosen, setChosen] = createSignal<ReadonlySet<string>>(new Set<string>());
  const [query, setQuery] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [message, setMessage] = createSignal("");
  const [problem, setProblem] = createSignal("");
  const found = () => entries().filter((entry) => !entry.folder && entry.name.toLowerCase().includes(query().toLowerCase()));

  async function work(action: () => Promise<string>) {
    setBusy(true);
    setProblem("");
    setMessage("");
    try {
      setMessage(await action());
    } catch (error) {
      setProblem(describe(error));
    } finally {
      setBusy(false);
    }
  }

  async function read() {
    setEntries([]);
    setChosen(new Set<string>());
    const listed = await invoke<Entry[]>("list_archive", { path: path(), password: password() });
    setEntries(listed);
    const files = listed.filter((entry) => !entry.folder);
    return `${files.length} files, ${formatBytes(files.reduce((sum, entry) => sum + entry.bytes, 0))} unpacked`;
  }

  async function pick() {
    const picked = await open({ filters: [{ name: "Archives", extensions: ["zip", "7z", "rar", "tar", "gz", "tgz", "zst", "tzst"] }, { name: "All files", extensions: ["*"] }] });
    if (!picked) return;
    setPath(picked);
    setPassword("");
    await work(read);
  }

  async function extract(selected: string[] | null, elsewhere: boolean) {
    const parent = elsewhere ? await open({ directory: true }) : null;
    if (elsewhere && !parent) return;
    await work(async () => {
      const result = await invoke<Extracted>("extract_archive", { path: path(), password: password(), selected, parent });
      const left = result.skipped.length ? `. Left out because they are unsafe: ${result.skipped.join(", ")}` : "";
      return `${result.files} files saved in ${result.path}${left}`;
    });
  }

  function toggle(name: string) {
    const next = new Set(chosen());
    if (!next.delete(name)) next.add(name);
    setChosen(next);
  }

  return (
    <div class="tool">
      <p>Look into ZIP, 7Z, RAR, TAR, GZ and ZST archives. Files are always extracted into a new folder.</p>
      <div class="row">
        <button class="primary" disabled={busy()} onClick={pick}>
          Open archive
        </button>
        <span class="path">{path()}</span>
      </div>
      <Show when={path()}>
        <form
          class="row"
          onSubmit={(event) => {
            event.preventDefault();
            void work(read);
          }}
        >
          <input type="password" aria-label="Password" placeholder="Password, if needed" value={password()} onInput={(event) => setPassword(event.target.value)} />
          <button type="submit" disabled={busy()}>
            Use password
          </button>
        </form>
        <div class="row">
          <button disabled={busy()} onClick={() => extract(null, false)}>
            Extract all
          </button>
          <button disabled={busy()} onClick={() => extract(null, true)}>
            Extract all to
          </button>
          <button disabled={busy() || !chosen().size} onClick={() => extract([...chosen()], false)}>
            Extract {chosen().size} selected
          </button>
          <button disabled={busy()} onClick={() => work(async () => `${await invoke<number>("test_archive", { path: path(), password: password() })} files are intact`)}>
            Test
          </button>
          <Show when={busy()}>
            <button onClick={() => invoke("cancel_work")}>Cancel</button>
          </Show>
        </div>
      </Show>
      <p role="status">{busy() ? "Working" : message()}</p>
      <Show when={problem()}>
        <p role="alert">{problem()}</p>
      </Show>
      <Show when={entries().length}>
        <input type="search" aria-label="Search files" placeholder="Search files" onInput={(event) => setQuery(event.target.value)} />
        <Show when={found().length > SHOWN}>
          <p>
            Showing {SHOWN} of {found().length} files. Search to see others.
          </p>
        </Show>
        <ul>
          <For each={found().slice(0, SHOWN)}>
            {(entry) => (
              <li>
                <label>
                  <input type="checkbox" checked={chosen().has(entry.name)} onChange={() => toggle(entry.name)} />
                  <span class="path">{entry.name}</span>
                </label>
                <span>{entry.bytes ? formatBytes(entry.bytes) : ""}</span>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </div>
  );
}
