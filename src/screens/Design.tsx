import { invoke } from "@tauri-apps/api/core";
import { createResource, createSignal, For, onCleanup, Show } from "solid-js";
import { encodeCanvas, decodeImage, type Kind, type Quality } from "../images/load.ts";
import { describe, parseColor } from "../tools/colors.ts";

type EyeDropper = { open: () => Promise<{ sRGBHex: string }> };

export function ColorPicker() {
  const [picked, setPicked] = createSignal<string[]>([]);
  const [problem, setProblem] = createSignal("");

  async function pick() {
    setProblem("");
    try {
      const Dropper = (window as unknown as { EyeDropper: new () => EyeDropper }).EyeDropper;
      const { sRGBHex } = await new Dropper().open();
      setPicked([sRGBHex, ...picked().filter((other) => other !== sRGBHex)].slice(0, 20));
    } catch (error) {
      if ((error as Error).name !== "AbortError") setProblem("The color could not be picked.");
    }
  }

  return (
    <div class="tool">
      <p>Click the button, then click anywhere on the screen. Press Escape to cancel.</p>
      <div class="row">
        <button class="primary" onClick={pick}>
          Pick a color
        </button>
      </div>
      <Show when={problem()}>
        <p role="alert">{problem()}</p>
      </Show>
      <ul>
        <For each={picked()}>
          {(color) => (
            <li>
              <span class="chip" style={{ background: color }} />
              <pre>{describe(parseColor(color))}</pre>
              <button onClick={() => navigator.clipboard.writeText(color)}>Copy {color}</button>
            </li>
          )}
        </For>
      </ul>
    </div>
  );
}

export function FontBrowser() {
  const [fonts] = createResource(() => invoke<[string, number, boolean][]>("list_fonts"));
  const [sample, setSample] = createSignal("The quick brown fox jumps over the lazy dog 0123456789");
  const [query, setQuery] = createSignal("");
  const [monospaced, setMonospaced] = createSignal(false);
  const found = () => (fonts() ?? []).filter(([name, , mono]) => name.toLowerCase().includes(query().toLowerCase()) && (!monospaced() || mono));

  return (
    <div class="tool">
      <label class="field">
        Preview text
        <input type="text" value={sample()} onInput={(event) => setSample(event.target.value)} />
      </label>
      <div class="row">
        <input type="search" aria-label="Search fonts" placeholder="Search fonts" onInput={(event) => setQuery(event.target.value)} />
        <label>
          <input type="checkbox" onChange={(event) => setMonospaced(event.target.checked)} />
          Only monospaced
        </label>
        <span role="status">{fonts.loading ? "Reading fonts" : `${found().length} font families`}</span>
      </div>
      <Show when={fonts.error}>
        <p role="alert">{String(fonts.error)}</p>
      </Show>
      <ul>
        <For each={found()}>
          {([name, styles]) => (
            <li class="font">
              <span>
                {name}, {styles} {styles === 1 ? "style" : "styles"}
              </span>
              <span style={{ "font-family": `"${name.replace(/["\\]/g, "\\$&")}"` }}>{sample()}</span>
            </li>
          )}
        </For>
      </ul>
    </div>
  );
}

export function Characters() {
  const [query, setQuery] = createSignal("arrow");
  const [font, setFont] = createSignal("Segoe UI");
  const [chosen, setChosen] = createSignal<[number, string]>();
  const [fonts] = createResource(() => invoke<[string, number, boolean][]>("list_fonts"));
  const [found] = createResource(query, (text) => invoke<[number, string][]>("find_characters", { query: text }));
  const code = (value: number) => `U+${value.toString(16).toUpperCase().padStart(4, "0")}`;

  return (
    <div class="tool" style={{ "--preview": `"${font()}"` }}>
      <p>Search by English name, by one character or by a code such as U+20AC.</p>
      <div class="row">
        <input type="search" aria-label="Search characters" value={query()} onInput={(event) => setQuery(event.target.value)} />
        <label>
          Font
          <select onChange={(event) => setFont(event.target.value)}>
            <For each={fonts() ?? []}>{([name]) => <option selected={name === font()}>{name}</option>}</For>
          </select>
        </label>
        <span role="status">{(found.latest ?? []).length === 500 ? "First 500 matches" : `${(found.latest ?? []).length} matches`}</span>
      </div>
      <Show when={chosen()} keyed>
        {([value, name]) => (
          <div class="row chosen">
            <span class="glyph">{String.fromCodePoint(value)}</span>
            <span>
              {name}, {code(value)}, HTML &amp;#{value};
            </span>
            <button onClick={() => navigator.clipboard.writeText(String.fromCodePoint(value))}>Copy character</button>
          </div>
        )}
      </Show>
      <div class="glyphs">
        <For each={found.latest ?? []}>
          {(entry) => (
            <button title={`${entry[1]}, ${code(entry[0])}`} aria-label={entry[1]} onClick={() => setChosen(entry)}>
              {String.fromCodePoint(entry[0])}
            </button>
          )}
        </For>
      </div>
      <p>Windows may use another font for characters that the chosen font does not contain.</p>
    </div>
  );
}

type Result = { kind: Kind; label: string; bytes: number; url: string };
const candidates: readonly (readonly [Kind, string, boolean])[] = [["jpeg", "JPG", true], ["webp", "WEBP", true], ["avif", "AVIF", true], ["png", "PNG", false], ["webp", "WEBP without loss", false]];

export function CompressionComparison() {
  const [source, setSource] = createSignal<File>();
  const [quality, setQuality] = createSignal(75);
  const [split, setSplit] = createSignal(50);
  const [chosen, setChosen] = createSignal(0);
  const [results, setResults] = createSignal<Result[]>([]);
  const [original, setOriginal] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [problem, setProblem] = createSignal("");
  const size = (bytes: number) => `${(bytes / 1000).toFixed(1)} KB`;

  function release() {
    results().forEach(({ url }) => URL.revokeObjectURL(url));
    if (original()) URL.revokeObjectURL(original());
    setResults([]);
    setOriginal("");
  }
  onCleanup(release);

  async function compare(event: SubmitEvent) {
    event.preventDefault();
    const picked = source();
    if (!picked) return setProblem("Choose an image first.");
    setBusy(true);
    setProblem("");
    release();
    setChosen(0);
    try {
      const loaded = await decodeImage(picked);
      const canvas = new OffscreenCanvas(loaded.width, loaded.height);
      canvas.getContext("2d")!.drawImage(loaded.image, 0, 0, loaded.width, loaded.height);
      loaded.close();
      setOriginal(URL.createObjectURL(picked));
      for (const [kind, label, lossy] of candidates) {
        const setting: Quality = lossy ? { percent: quality() } : "lossless";
        const bytes = await encodeCanvas(canvas, kind, setting);
        setResults([...results(), { kind, label, bytes: bytes.length, url: URL.createObjectURL(new Blob([bytes])) }]);
      }
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form class="tool" onSubmit={compare}>
      <p>Compare the file size and look of one picture in several formats.</p>
      <label class="field">
        Image
        <input type="file" accept="image/*" onChange={(event) => setSource(event.target.files?.[0])} />
      </label>
      <label class="slider">
        Quality
        <input type="range" min="1" max="100" value={quality()} onInput={(event) => setQuality(event.target.valueAsNumber)} />
        <output>{quality()}</output>
      </label>
      <div class="row">
        <button type="submit" class="primary" disabled={busy()}>
          {busy() ? "Comparing" : "Compare"}
        </button>
      </div>
      <Show when={problem()}>
        <p role="alert">{problem()}</p>
      </Show>
      <Show when={results().length}>
        <p>Original: {size(source()!.size)}</p>
        <For each={results()}>
          {(result, index) => (
            <label>
              <input type="radio" name="result" checked={chosen() === index()} onChange={() => setChosen(index())} />
              {result.label}: {size(result.bytes)}, {((result.bytes / source()!.size) * 100).toFixed(0)}% of the original
            </label>
          )}
        </For>
        <div class="compare">
          <img src={original()} alt="Original" />
          <img src={results()[chosen()]?.url} alt={results()[chosen()]?.label} style={{ "clip-path": `inset(0 0 0 ${split()}%)` }} />
        </div>
        <label class="slider">
          Original on the left, result on the right
          <input type="range" min="0" max="100" value={split()} onInput={(event) => setSplit(event.target.valueAsNumber)} />
        </label>
      </Show>
    </form>
  );
}
