import { invoke } from "@tauri-apps/api/core";
import { createSignal, For, onCleanup, Show } from "solid-js";
import { createSaved } from "../saved";

const [watching, setWatching] = createSignal(false);
export { watching };

const copy = (text: string) => navigator.clipboard.writeText(text);

export function ClipboardHistory() {
  const [entries, setEntries] = createSignal<string[]>([]);
  const [query, setQuery] = createSignal("");
  const refresh = async () => setEntries(await invoke<string[]>("clipboard_entries"));
  const timer = setInterval(() => watching() && void refresh(), 500);
  onCleanup(() => clearInterval(timer));
  void refresh();
  const found = () => entries().filter((entry) => entry.toLowerCase().includes(query().toLowerCase()));

  async function toggle(on: boolean) {
    await invoke("watch_clipboard", { on });
    setWatching(on);
  }

  return (
    <div class="tool">
      <p>
        Off by default. While it is on, copied text is kept in memory until you close the app. Text that password managers mark as private
        is skipped.
      </p>
      <label>
        <input type="checkbox" checked={watching()} onChange={(event) => toggle(event.target.checked)} />
        Remember copied text
      </label>
      <input type="search" aria-label="Search history" placeholder="Search history" onInput={(event) => setQuery(event.target.value)} />
      <div class="row">
        <button onClick={() => invoke("clear_clipboard_entries").then(refresh)}>Clear history</button>
      </div>
      <ul>
        <For each={found()} fallback={<li>No copied text yet.</li>}>
          {(entry) => (
            <li>
              <span class="path">{entry}</span>
              <button onClick={() => copy(entry)}>Copy</button>
            </li>
          )}
        </For>
      </ul>
    </div>
  );
}

type Snippet = { name: string; text: string };
const [snippets, saveSnippets] = createSaved<Snippet[]>("snippets", []);

export function Snippets() {
  const [name, setName] = createSignal("");
  const [text, setText] = createSignal("");

  function add(event: SubmitEvent) {
    event.preventDefault();
    saveSnippets([...snippets().filter((snippet) => snippet.name !== name()), { name: name(), text: text() }]);
    setName("");
    setText("");
  }

  return (
    <form class="tool" onSubmit={add}>
      <p>Keep text you use often and copy it with one click.</p>
      <label class="field">
        Name
        <input type="text" required value={name()} onInput={(event) => setName(event.target.value)} />
      </label>
      <label class="field">
        Text
        <textarea required value={text()} onInput={(event) => setText(event.target.value)} />
      </label>
      <div class="row">
        <button type="submit" class="primary">
          Save snippet
        </button>
      </div>
      <ul>
        <For each={snippets()}>
          {(snippet) => (
            <li>
              <span class="path" title={snippet.text}>
                {snippet.name}
              </span>
              <span class="row">
                <button type="button" onClick={() => copy(snippet.text)}>
                  Copy
                </button>
                <button type="button" onClick={() => (setName(snippet.name), setText(snippet.text))}>
                  Edit
                </button>
                <button type="button" onClick={() => saveSnippets(snippets().filter((other) => other !== snippet))}>
                  Delete
                </button>
              </span>
            </li>
          )}
        </For>
      </ul>
      <Show when={snippets().length === 0}>
        <p>No snippets yet.</p>
      </Show>
    </form>
  );
}
