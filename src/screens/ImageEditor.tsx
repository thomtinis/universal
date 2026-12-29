import { open } from "@tauri-apps/plugin-dialog";
import { PageIcon } from "../Icon";
import { takeHandedOver } from "../navigation";
import { createEffect, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { aspects, places, render, unchanged, type Edit, type Mark, type Point } from "../images/edit.ts";
import { imageExtensions, openImage, saveCanvas, type Kind, type Loaded, type Quality } from "../images/load.ts";

type Numeric = { [K in keyof Edit]: Edit[K] extends number ? K : never }[keyof Edit];
type Mode = "none" | "crop" | Mark["kind"];

const sliders: readonly (readonly [string, readonly (readonly [Numeric, string, number, number])[]])[] = [
  ["Size and rotation", [["scale", "Size in %", 1, 400], ["angle", "Straighten", -45, 45]]],
  ["Colors", [["brightness", "Brightness", 0, 200], ["contrast", "Contrast", 0, 200], ["saturation", "Saturation", 0, 200], ["hue", "Hue", -180, 180], ["grayscale", "Grayscale", 0, 100], ["sepia", "Sepia", 0, 100]]],
  ["Focus", [["blur", "Blur", 0, 50], ["sharpen", "Sharpen", 0, 100]]],
  ["Frame", [["border", "Border", 0, 30], ["radius", "Rounded corners", 0, 100]]],
];
const modes: readonly (readonly [Mode, string])[] = [["none", "Move"], ["crop", "Crop"], ["text", "Text"], ["pen", "Pen"], ["arrow", "Arrow"], ["box", "Box"], ["step", "Numbered step"], ["blur", "Blur"], ["cover", "Black out"]];
const kinds: readonly (readonly [Kind, string])[] = [["png", "PNG"], ["jpeg", "JPG"], ["webp", "WEBP"], ["avif", "AVIF"], ["bmp", "BMP"], ["tiff", "TIFF"], ["ico", "ICO"]];
const fileName = (path: string) => path.split(/[\\/]/).pop()!;

export function ImageEditor() {
  const [paths, setPaths] = createSignal<string[]>([]);
  const [picture, setPicture] = createSignal<Loaded>();
  const [history, setHistory] = createSignal<readonly Edit[]>([unchanged]);
  const [position, setPosition] = createSignal(0);
  const [mode, setMode] = createSignal<Mode>("none");
  const [draft, setDraft] = createSignal<readonly Point[]>([]);
  const [zoom, setZoom] = createSignal(0);
  const [showOriginal, setShowOriginal] = createSignal(false);
  const [markColor, setMarkColor] = createSignal("#e53935");
  const [markSize, setMarkSize] = createSignal(6);
  const [markText, setMarkText] = createSignal("Text");
  const [kind, setKind] = createSignal<Kind>("png");
  const [quality, setQuality] = createSignal(85);
  const [folder, setFolder] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [message, setMessage] = createSignal("");
  const [problem, setProblem] = createSignal("");
  let canvas!: HTMLCanvasElement;
  let lastField = "";
  let stopRequested = false;
  let frame = 0;

  const edit = () => history()[position()];
  onCleanup(() => {
    stopRequested = true;
    cancelAnimationFrame(frame);
    picture()?.close();
  });

  function change(next: Partial<Edit>) {
    const field = Object.keys(next).join();
    const slides = field === lastField && typeof Object.values(next)[0] === "number" && position() > 0 && position() === history().length - 1;
    const kept = history().slice(0, position() + (slides ? 0 : 1));
    lastField = field;
    const updated = { ...edit(), ...next };
    setHistory([...kept, updated]);
    setPosition(kept.length);
  }

  onMount(() => {
    const paths = takeHandedOver();
    if (paths.length) void show(paths);
  });

  function step(by: number) {
    lastField = "";
    setPosition(Math.min(history().length - 1, Math.max(0, position() + by)));
  }

  function shown(): Edit {
    if (showOriginal()) return unchanged;
    if (mode() === "crop") return { ...edit(), crop: unchanged.crop, aspect: "Free", turns: 0, angle: 0, flipX: false, flipY: false, border: 0, radius: 0, scale: 100 };
    if (mode() === "none") return edit();
    const points = draft();
    return points.length ? { ...edit(), marks: [...edit().marks, newMark(points)] } : edit();
  }

  createEffect(() => {
    const current = picture();
    const settings = shown();
    const selection = mode() === "crop" ? draft() : [];
    cancelAnimationFrame(frame);
    if (!current) return;
    frame = requestAnimationFrame(() => {
      try {
        const result = render(current.image, current.width, current.height, settings);
        canvas.width = result.width;
        canvas.height = result.height;
        const context = canvas.getContext("2d")!;
        context.drawImage(result, 0, 0);
        if (selection.length > 1) {
          const { x, y, width, height } = box(selection);
          context.fillStyle = "rgb(0 0 0 / 50%)";
          const hole = new Path2D();
          hole.rect(0, 0, canvas.width, canvas.height);
          hole.rect(x * canvas.width, y * canvas.height, width * canvas.width, height * canvas.height);
          context.fill(hole, "evenodd");
        }
        setProblem("");
      } catch (error) {
        setProblem(error instanceof Error ? error.message : String(error));
      }
    });
  });

  function newMark(points: readonly Point[]): Mark {
    const steps = edit().marks.filter((mark) => mark.kind === "step").length;
    return { kind: mode() as Mark["kind"], points, text: mode() === "step" ? String(steps + 1) : markText(), color: markColor(), size: markSize() };
  }

  function box(points: readonly Point[]) {
    const [[x1, y1], [x2, y2]] = [points[0], points.at(-1)!];
    return { x: Math.min(x1, x2), y: Math.min(y1, y2), width: Math.abs(x1 - x2), height: Math.abs(y1 - y2) };
  }

  function pointOf(event: PointerEvent): Point {
    const area = canvas.getBoundingClientRect();
    const part = (value: number) => Math.min(1, Math.max(0, value));
    return [part((event.clientX - area.left) / area.width), part((event.clientY - area.top) / area.height)];
  }

  function press(event: PointerEvent) {
    if (mode() === "none" || showOriginal() || event.button !== 0) return;
    canvas.setPointerCapture(event.pointerId);
    setDraft([pointOf(event)]);
  }

  function drag(event: PointerEvent) {
    if (!draft().length) return;
    const point = pointOf(event);
    setDraft(mode() === "pen" ? [...draft(), point] : ["text", "step"].includes(mode()) ? [point] : [draft()[0], point]);
  }

  function release() {
    const points = draft();
    if (!points.length) return;
    setDraft([]);
    if (mode() === "crop") {
      const crop = box(points);
      if (crop.width > 0.005 && crop.height > 0.005) change({ crop, aspect: "Free" });
      setMode("none");
    } else if (mode() === "text" ? markText().trim() : mode() === "step" || points.length > 1) {
      change({ marks: [...edit().marks, newMark(points)] });
    }
  }

  async function pick() {
    const picked = await open({ multiple: true, filters: [{ name: "Images", extensions: imageExtensions }] });
    if (picked?.length) await show(picked);
  }

  async function show(picked: string[]) {
    setBusy(true);
    setProblem("");
    setMessage("");
    try {
      const loaded = await openImage(picked[0]);
      picture()?.close();
      setPicture(loaded);
      setPaths(picked);
      setHistory([unchanged]);
      setPosition(0);
      lastField = "";
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  }

  async function saveAll() {
    setBusy(true);
    setProblem("");
    stopRequested = false;
    const settings = edit();
    const chosen: Quality = ["jpeg", "webp", "avif"].includes(kind()) ? { percent: quality() } : { percent: 100 };
    const failed: string[] = [];
    let saved = 0;
    let last = "";
    for (const path of paths()) {
      if (stopRequested) break;
      setMessage(`Saving ${saved + failed.length + 1} of ${paths().length}`);
      try {
        const loaded = await openImage(path);
        try {
          const result = render(loaded.image, loaded.width, loaded.height, settings);
          last = (await saveCanvas(result, kind(), chosen, path, folder(), "-edited")).path;
          saved++;
        } finally {
          loaded.close();
        }
      } catch (error) {
        failed.push(`${fileName(path)}: ${error instanceof Error ? error.message : error}`);
      }
    }
    setMessage(`${saved} saved${last ? `, last as ${fileName(last)}` : ""}${stopRequested ? ", stopped" : ""}`);
    setProblem(failed.join("\n"));
    setBusy(false);
  }

  const canvasStyle = () => (zoom() ? { width: `${(canvas.width * zoom()) / 100}px`, "max-width": "none", "max-height": "none" } : {});

  return (
    <div class="tool wide">
      <p>Your originals are never changed. With several images, the same changes are applied to each one.</p>
      <div class="row">
        <button class="primary" disabled={busy()} onClick={pick}>
          <PageIcon name="Images" size={16} />
          Open images
        </button>
        <button disabled={position() === 0} onClick={() => step(-1)}>
          Undo
        </button>
        <button disabled={position() === history().length - 1} onClick={() => step(1)}>
          Redo
        </button>
        <button disabled={edit() === unchanged} onClick={() => change(unchanged)}>
          Reset
        </button>
        <label>
          <input type="checkbox" checked={showOriginal()} onChange={(event) => setShowOriginal(event.target.checked)} />
          Show original
        </label>
        <label>
          Zoom
          <select onChange={(event) => setZoom(Number(event.target.value))}>
            <option value="0">Fit</option>
            <For each={[25, 50, 100, 200, 400]}>{(value) => <option value={value}>{value}%</option>}</For>
          </select>
        </label>
      </div>
      <Show when={problem()}>
        <p role="alert">{problem()}</p>
      </Show>
      <Show when={picture()}>
        <div class="editor">
          <div class="stage">
            <canvas
              ref={canvas}
              aria-label="Preview"
              classList={{ drawing: mode() !== "none" }}
              style={canvasStyle()}
              onPointerDown={press}
              onPointerMove={drag}
              onPointerUp={release}
              onPointerCancel={() => setDraft([])}
            />
          </div>
          <div class="controls">
            <fieldset>
              <legend>Mouse</legend>
              <div class="row">
                <For each={modes}>
                  {([value, label]) => (
                    <button aria-pressed={mode() === value} onClick={() => setMode(value)}>
                      {label}
                    </button>
                  )}
                </For>
              </div>
              <Show when={!["none", "crop"].includes(mode())}>
                <Show when={mode() === "text"}>
                  <textarea aria-label="Text to add" value={markText()} onInput={(event) => setMarkText(event.target.value)} />
                </Show>
                <Show when={mode() === "blur"}>
                  <p>Blurred text can sometimes be guessed. Use Black out for private details.</p>
                </Show>
                <label>
                  Color
                  <input type="color" value={markColor()} onInput={(event) => setMarkColor(event.target.value)} />
                </label>
                <Slider label="Size" min={1} max={40} value={markSize()} onInput={setMarkSize} />
              </Show>
              <label>
                Shape
                <select value={edit().aspect} onChange={(event) => change({ aspect: event.target.value })}>
                  <For each={Object.keys(aspects)}>{(name) => <option>{name}</option>}</For>
                </select>
              </label>
              <div class="row">
                <button onClick={() => change({ turns: (edit().turns + 3) % 4 })}>Rotate left</button>
                <button onClick={() => change({ turns: (edit().turns + 1) % 4 })}>Rotate right</button>
                <button onClick={() => change({ flipX: !edit().flipX })}>Flip sideways</button>
                <button onClick={() => change({ flipY: !edit().flipY })}>Flip upside down</button>
              </div>
            </fieldset>
            <For each={sliders}>
              {([title, fields]) => (
                <fieldset>
                  <legend>{title}</legend>
                  <For each={fields}>
                    {([field, label, min, max]) => (
                      <Slider label={label} min={min} max={max} value={edit()[field]} onInput={(value) => change({ [field]: value })} />
                    )}
                  </For>
                  <Show when={title === "Frame"}>
                    <label>
                      Border color
                      <input type="color" value={edit().borderColor} onChange={(event) => change({ borderColor: event.target.value })} />
                    </label>
                  </Show>
                </fieldset>
              )}
            </For>
            <fieldset>
              <legend>Background</legend>
              <label>
                <input type="checkbox" checked={edit().replaceBackground} onChange={(event) => change({ replaceBackground: event.target.checked })} />
                Replace the color around the subject
              </label>
              <Show when={edit().replaceBackground}>
                <Slider label="Tolerance" min={1} max={60} value={edit().tolerance} onInput={(tolerance) => change({ tolerance })} />
                <label>
                  <input type="checkbox" checked={edit().clearBackground} onChange={(event) => change({ clearBackground: event.target.checked })} />
                  Make it transparent
                </label>
                <label>
                  New color
                  <input type="color" value={edit().background} onChange={(event) => change({ background: event.target.value })} />
                </label>
              </Show>
            </fieldset>
            <fieldset>
              <legend>Watermark</legend>
              <input type="text" aria-label="Watermark text" placeholder="Text" value={edit().watermark} onChange={(event) => change({ watermark: event.target.value })} />
              <label>
                Position
                <select value={edit().watermarkPlace} onChange={(event) => change({ watermarkPlace: event.target.value })}>
                  <For each={places}>{(name) => <option>{name}</option>}</For>
                </select>
              </label>
              <Slider label="Opacity" min={5} max={100} value={edit().watermarkOpacity} onInput={(watermarkOpacity) => change({ watermarkOpacity })} />
            </fieldset>
            <fieldset>
              <legend>Save</legend>
              <label>
                Format
                <select value={kind()} onChange={(event) => setKind(event.target.value as Kind)}>
                  <For each={kinds}>{([value, label]) => <option value={value}>{label}</option>}</For>
                </select>
              </label>
              <Show when={["jpeg", "webp", "avif"].includes(kind())}>
                <Slider label="Quality" min={1} max={100} value={quality()} onInput={setQuality} />
              </Show>
              <span class="path">Save to: {folder() ?? "same folder as each original"}</span>
              <div class="row">
                <button onClick={async () => setFolder(await open({ directory: true }))}>Change folder</button>
                <Show
                  when={busy()}
                  fallback={
                    <button class="primary" onClick={saveAll}>
                      Save {paths().length} {paths().length === 1 ? "image" : "images"}
                    </button>
                  }
                >
                  <button onClick={() => (stopRequested = true)}>Stop</button>
                </Show>
              </div>
            </fieldset>
          </div>
        </div>
      </Show>
      <p role="status">{message()}</p>
    </div>
  );
}

function Slider(props: { label: string; min: number; max: number; value: number; onInput: (value: number) => void }) {
  return (
    <label class="slider">
      {props.label}
      <input type="range" min={props.min} max={props.max} value={props.value} onInput={(event) => props.onInput(event.target.valueAsNumber)} />
      <output>{props.value}</output>
    </label>
  );
}
