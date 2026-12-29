import { createSignal, For, Show } from "solid-js";
import { createSaved } from "./saved";
import type { Field, FormTool, Values } from "./tools/tool.ts";
import { keeps } from "./workflows.ts";

type Preset = { name: string; values: Values };

const [presets, savePresets] = createSaved<Record<string, Preset[]>>("presets", {});
const isSetting = (field: Field) => keeps(field) && !["path", "paths", "lines"].includes(field.kind);

export function Presets(props: { tool: FormTool; values: Values; onPick: (values: Values) => void }) {
  const [name, setName] = createSignal("");
  const [chosen, setChosen] = createSignal("");
  const settings = () => props.tool.fields.filter(isSetting);
  const mine = () => presets()[props.tool.id] ?? [];
  const change = (next: Preset[]) => savePresets({ ...presets(), [props.tool.id]: next });

  function pick(wanted: string) {
    setChosen(wanted);
    const preset = mine().find((candidate) => candidate.name === wanted);
    if (preset) props.onPick(Object.fromEntries(settings().flatMap(({ id }) => (typeof preset.values[id] === "string" ? [[id, preset.values[id]]] : []))));
  }

  function save() {
    const preset = { name: name().trim(), values: Object.fromEntries(settings().map(({ id }) => [id, props.values[id]])) };
    change([...mine().filter((other) => other.name !== preset.name), preset]);
    setChosen(preset.name);
    setName("");
  }

  return (
    <Show when={settings().length}>
      <details class="presets" open={mine().length > 0}>
        <summary>Presets</summary>
        <div class="row">
          <Show when={mine().length}>
            <select aria-label="Preset" onChange={(event) => pick(event.target.value)}>
              <option value="">Choose a preset</option>
              <For each={mine()}>{(preset) => <option selected={preset.name === chosen()}>{preset.name}</option>}</For>
            </select>
            <button type="button" disabled={!chosen()} onClick={() => (change(mine().filter((preset) => preset.name !== chosen())), setChosen(""))}>
              Delete preset
            </button>
          </Show>
          <input type="text" aria-label="Name of the new preset" placeholder="Name" maxLength={60} value={name()} onInput={(event) => setName(event.target.value)} />
          <button type="button" disabled={!name().trim()} onClick={save}>
            Save settings
          </button>
        </div>
      </details>
    </Show>
  );
}
