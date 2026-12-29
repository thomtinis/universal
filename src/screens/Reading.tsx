import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { createResource, createSignal, For, Show } from "solid-js";
import { docxToHtml, epubToHtml, htmlToText } from "../documents/convert";
import { createSaved } from "../saved";
import { decodeText } from "../tools/textFiles";
import { createTask } from "./Screen";

const extensions = ["txt", "md", "html", "htm", "docx", "epub", "pdf"];

async function readText(path: string) {
  if (/\.pdf$/i.test(path)) return invoke<string>("pdf_text", { path, password: "", pages: "" });
  const bytes = new Uint8Array(await invoke<ArrayBuffer>("read_document", { path }));
  if (/\.docx$/i.test(path)) return htmlToText(docxToHtml(bytes));
  if (/\.epub$/i.test(path)) return htmlToText(epubToHtml(bytes));
  const text = decodeText(bytes);
  return /\.html?$/i.test(path) ? htmlToText(text) : text;
}

function createText() {
  const [text, setText] = createSignal("");
  const task = createTask();
  const choose = () =>
    task.run(async () => {
      const path = await open({ filters: [{ name: "Documents", extensions }] });
      if (typeof path === "string") setText(await readText(path));
    });
  const field = () => (
    <>
      <div class="row">
        <button disabled={task.busy()} onClick={choose}>
          Open a document
        </button>
      </div>
      <label class="field">
        Text
        <textarea value={text()} onInput={(event) => setText(event.target.value)} />
      </label>
    </>
  );
  return { text, task, field };
}

const looks = { "Dark on cream": ["#2b2b2b", "#fbf3e0"], "Black on white": ["#000000", "#ffffff"], "White on black": ["#ffffff", "#000000"], "Yellow on black": ["#ffeb3b", "#000000"], "Dark on blue": ["#10243e", "#dcecff"], "Dark on green": ["#17301c", "#dff2e1"] } as const;

export function ReadableText() {
  const source = createText();
  const [look, setLook] = createSaved("readable-text", { font: "Segoe UI", size: 22, line: 1.8, letters: 0.03, words: 0.1, width: 60, colors: "Dark on cream" });
  const [reading, setReading] = createSignal(false);
  const [fonts] = createResource(() => invoke<[string, number, boolean][]>("list_fonts"));
  const colors = () => looks[look().colors as keyof typeof looks] ?? looks["Dark on cream"];
  const sliders = [["size", "Size", 12, 60, 1], ["line", "Line spacing", 1, 3, 0.1], ["letters", "Letter spacing", 0, 0.3, 0.01], ["words", "Word spacing", 0, 1, 0.05], ["width", "Line length", 20, 120, 5]] as const;

  return (
    <div class="tool wide">
      <Show when={!reading()} fallback={<button class="narrow" onClick={() => setReading(false)}>Change the text or look</button>}>
        <source.field />
        <div class="row">
          <label>
            Font
            <select value={look().font} onChange={(event) => setLook({ ...look(), font: event.target.value })}>
              <option>{look().font}</option>
              <For each={fonts()?.filter(([name]) => name !== look().font)}>{([name]) => <option>{name}</option>}</For>
            </select>
          </label>
          <label>
            Colors
            <select value={look().colors} onChange={(event) => setLook({ ...look(), colors: event.target.value })}>
              <For each={Object.keys(looks)}>{(name) => <option>{name}</option>}</For>
            </select>
          </label>
        </div>
        <For each={sliders}>
          {([key, label, min, max, step]) => (
            <label class="slider">
              {label}
              <input type="range" min={min} max={max} step={step} value={look()[key]} onInput={(event) => setLook({ ...look(), [key]: event.target.valueAsNumber })} />
              <output>{look()[key]}</output>
            </label>
          )}
        </For>
        <div class="row">
          <button class="primary" disabled={!source.text().trim()} onClick={() => setReading(true)}>
            Read
          </button>
        </div>
        {source.task.alert()}
      </Show>
      <Show when={source.text().trim()}>
        <article
          class="readable"
          classList={{ sample: !reading() }}
          style={{ color: colors()[0], background: colors()[1], "font-family": `"${look().font.replace(/["\\]/g, "")}", sans-serif`, "font-size": `${look().size}px`, "line-height": look().line, "letter-spacing": `${look().letters}em`, "word-spacing": `${look().words}em` }}
        >
          <div style={{ "max-width": `${look().width}ch` }}>{source.text()}</div>
        </article>
      </Show>
    </div>
  );
}

export function MagnifierTool() {
  const [zoom, setZoom] = createSaved("magnifier-zoom", 2);
  const task = createTask();
  return (
    <div class="tool">
      <p>A window on top shows the area around the mouse pointer larger. Turn the mouse wheel over it to change the zoom, drag it to move it, and press Esc to close it.</p>
      <label class="slider">
        Zoom
        <input type="range" min="1.5" max="10" step="0.5" value={zoom()} onInput={(event) => setZoom(event.target.valueAsNumber)} />
        <output>{Math.round(zoom() * 100)}%</output>
      </label>
      <div class="row">
        <button class="primary" disabled={task.busy()} onClick={() => task.run(() => invoke("show_magnifier", { zoom: zoom() }))}>
          Show magnifier
        </button>
      </div>
      {task.alert()}
    </div>
  );
}

export function ReadingRulerTool() {
  const [look, setLook] = createSaved("reading-ruler", { height: 48, color: "#ffd54f", opacity: 35, line: false });
  const task = createTask();
  const show = () => task.run(() => invoke("show_reading_ruler", { height: Math.round(look().height * devicePixelRatio), settings: { color: look().color, opacity: look().opacity, line: look().line } }));
  return (
    <div class="tool">
      <p>A colored strip follows the mouse pointer on every program, so you keep your place while reading. You can click through it.</p>
      <label class="slider">
        Height
        <input type="range" min="16" max="200" value={look().height} onInput={(event) => setLook({ ...look(), height: event.target.valueAsNumber })} />
        <output>{look().height}</output>
      </label>
      <label class="slider">
        Strength in %
        <input type="range" min="10" max="80" value={look().opacity} onInput={(event) => setLook({ ...look(), opacity: event.target.valueAsNumber })} />
        <output>{look().opacity}</output>
      </label>
      <label>
        Color
        <input type="color" value={look().color} onInput={(event) => setLook({ ...look(), color: event.target.value })} />
      </label>
      <label>
        <input type="checkbox" checked={look().line} onChange={(event) => setLook({ ...look(), line: event.target.checked })} />
        Only a line below the text
      </label>
      <div class="row">
        <button class="primary" disabled={task.busy()} onClick={show}>
          Show reading ruler
        </button>
        <button onClick={() => task.run(() => invoke("hide_reading_ruler"))}>Hide</button>
      </div>
      {task.alert()}
    </div>
  );
}
