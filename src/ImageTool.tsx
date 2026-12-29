import { Channel, invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { PageIcon } from "./Icon";
import { createSignal, For, Match, onCleanup, Show, Switch } from "solid-js";
import { createStore } from "solid-js/store";
import { convertOnPage, imageExtensions, needsPage, type Kind, type Quality } from "./images/load.ts";

type Status =
  | { status: "waiting" }
  | { status: "working" }
  | { status: "done"; output: string; inputBytes: number; outputBytes: number }
  | { status: "failed"; message: string }
  | { status: "cancelled" };
type Item = { path: string; state: Status };
type JobUpdate = Status & { job: number };

const fileName = (path: string) => path.split(/[\\/]/).pop();
const finished = (item: Item) => !["waiting", "working"].includes(item.state.status);

function formatSize(bytes: number) {
  return bytes < 1_000_000 ? `${(bytes / 1000).toFixed(1)} KB` : `${(bytes / 1_000_000).toFixed(1)} MB`;
}

export function ImageTool() {
  const [items, setItems] = createStore<Item[]>([]);
  const [running, setRunning] = createSignal(false);
  const [cancelling, setCancelling] = createSignal(false);
  const [dropping, setDropping] = createSignal(false);
  const [problem, setProblem] = createSignal("");
  const [outputDir, setOutputDir] = createSignal<string | null>(null);
  const [outputKind, setOutputKind] = createSignal<Kind>("webp");
  const [quality, setQuality] = createSignal(85);
  const [mode, setMode] = createSignal("percent");
  const [targetKilobytes, setTargetKilobytes] = createSignal(500);
  const lossy = () => ["jpeg", "webp", "avif"].includes(outputKind());
  const lossless = () => ["png", "webp"].includes(outputKind());
  let stopped = false;

  function chosenQuality(): Quality {
    if (mode() === "lossless" && lossless()) return "lossless";
    if (mode() === "maxBytes" && lossy()) return { maxBytes: targetKilobytes() * 1000 };
    return { percent: quality() };
  }

  const [resizing, setResizing] = createSignal(false);
  const [width, setWidth] = createSignal(1920);
  const [height, setHeight] = createSignal(1080);

  const count = (status: Status["status"]) => items.filter((item) => item.state.status === status).length;
  const finishedCount = () => items.filter(finished).length;

  function addFiles(paths: string[]) {
    if (running()) return;
    const kept = items.some(finished) ? [] : items.map((item) => item.path);
    setItems([...new Set([...kept, ...paths])].map((path) => ({ path, state: { status: "waiting" } })));
  }

  const stopListening = getCurrentWebview().onDragDropEvent(({ payload }) => {
    setDropping(payload.type === "enter" || payload.type === "over");
    if (payload.type === "drop") addFiles(payload.paths);
  });
  onCleanup(() => stopListening.then((stop) => stop()));

  async function pickFiles() {
    const paths = await open({
      multiple: true,
      filters: [{ name: "Images", extensions: imageExtensions }],
    });
    if (paths) addFiles(paths);
  }

  async function pickOutputDir() {
    const path = await open({ directory: true });
    if (path) setOutputDir(path);
  }

  async function start(event: SubmitEvent) {
    event.preventDefault();
    setProblem("");
    setCancelling(false);
    setRunning(true);
    stopped = false;
    setItems({}, "state", { status: "waiting" });
    const jobs = items.map((item, index) => ({ path: item.path, index }));
    const native = jobs.filter(({ path }) => !needsPage(path));
    const updates = new Channel<JobUpdate>(({ job, ...state }) => setItems(native[job].index, { state }));
    const bounds = resizing() ? { width: width(), height: height() } : null;
    try {
      await invoke("convert_images", {
        inputs: native.map(({ path }) => path),
        outputDir: outputDir(),
        settings: {
          outputKind: outputKind(),
          quality: chosenQuality(),
          bounds,
        },
        updates,
      });
      for (const { path, index } of jobs.filter((job) => needsPage(job.path))) await convertHere(path, index, bounds);
    } catch (error) {
      setProblem(String(error));
    } finally {
      setRunning(false);
    }
  }

  async function convertHere(path: string, index: number, bounds: { width: number; height: number } | null) {
    if (stopped) return setItems(index, "state", { status: "cancelled" });
    setItems(index, "state", { status: "working" });
    try {
      const saved = await convertOnPage(path, outputKind(), chosenQuality(), outputDir(), bounds);
      setItems(index, "state", { status: "done", output: saved.path, inputBytes: saved.sourceBytes, outputBytes: saved.bytes });
    } catch (error) {
      setItems(index, "state", { status: "failed", message: error instanceof Error ? error.message : String(error) });
    }
  }

  function cancel() {
    stopped = true;
    setCancelling(true);
    void invoke("cancel_batch");
  }

  return (
    <form class="tool" onSubmit={start}>
      <p>Your originals are never changed.</p>

      <div class="drop-area" classList={{ dropping: dropping() }}>
        <span>Drop images here</span>
        <button type="button" disabled={running()} onClick={pickFiles}>
          <PageIcon name="Images" size={16} />
          Choose images
        </button>
      </div>

      <fieldset disabled={running()}>
        <legend>Output</legend>
        <label>
          Format
          <select value={outputKind()} onChange={(event) => setOutputKind(event.target.value as Kind)}>
            <option value="webp">WEBP</option>
            <option value="jpeg">JPG</option>
            <option value="png">PNG</option>
            <option value="avif">AVIF</option>
            <option value="bmp">BMP</option>
            <option value="tiff">TIFF</option>
            <option value="ico">ICO</option>
          </select>
        </label>
        <Show when={lossy() || lossless()}>
          <label>
            Compression
            <select value={mode()} onChange={(event) => setMode(event.target.value)}>
              <option value="percent">{lossy() ? "Choose quality" : "Fast, full quality"}</option>
              <Show when={lossy()}>
                <option value="maxBytes">Stay below a file size</option>
              </Show>
              <Show when={lossless()}>
                <option value="lossless">Smallest file without loss</option>
              </Show>
            </select>
          </label>
        </Show>
        <Show when={typeof chosenQuality() === "object" && "maxBytes" in (chosenQuality() as object)}>
          <SizeInput label="Largest size in KB" value={targetKilobytes()} onInput={setTargetKilobytes} />
        </Show>
        <Show when={lossy() && typeof chosenQuality() === "object" && "percent" in (chosenQuality() as object)}>
          <label>
            Quality
            <input
              type="range"
              min="1"
              max="100"
              value={quality()}
              onInput={(event) => setQuality(event.target.valueAsNumber)}
            />
            <output>{quality()}</output>
          </label>
        </Show>
        <Show when={outputKind() === "ico"}>
          <p>The icon holds sizes from 16 to 256 pixels.</p>
        </Show>
        <Show when={["jpeg", "bmp"].includes(outputKind())}>
          <p>Transparent areas become white.</p>
        </Show>
        <label>
          <input type="checkbox" checked={resizing()} onChange={(event) => setResizing(event.target.checked)} />
          Shrink larger images to fit
        </label>
        <Show when={resizing()}>
          <div class="row">
            <SizeInput label="Width" value={width()} onInput={setWidth} />
            <SizeInput label="Height" value={height()} onInput={setHeight} />
            pixels
          </div>
        </Show>
        <div class="row">
          <span class="path">Save to: {outputDir() ?? "same folder as each original"}</span>
          <button type="button" onClick={pickOutputDir}>
            Change folder
          </button>
          <Show when={outputDir()}>
            <button type="button" onClick={() => setOutputDir(null)}>
              Use original folders
            </button>
          </Show>
        </div>
      </fieldset>

      <div class="row">
        <button type="submit" class="primary" disabled={running() || items.length === 0}>
          Convert {items.length} {items.length === 1 ? "image" : "images"}
        </button>
        <Show
          when={running()}
          fallback={
            <button type="button" disabled={items.length === 0} onClick={() => setItems([])}>
              Clear list
            </button>
          }
        >
          <button type="button" disabled={cancelling()} onClick={cancel}>
            {cancelling() ? "Cancelling" : "Cancel"}
          </button>
          <progress aria-label="Images finished" max={items.length} value={finishedCount()} />
        </Show>
        <span role="status">
          <Show when={running() || finishedCount() > 0}>
            {count("done")} saved, {count("failed")} failed, {count("cancelled")} cancelled
          </Show>
        </span>
      </div>
      <Show when={problem()}>
        <p role="alert">{problem()}</p>
      </Show>

      <ul>
        <For each={items}>
          {(item) => (
            <li>
              <span class="path" title={item.path}>
                {fileName(item.path)}
              </span>
              <StatusText state={item.state} />
            </li>
          )}
        </For>
      </ul>
    </form>
  );
}

function SizeInput(props: { label: string; value: number; onInput: (value: number) => void }) {
  return (
    <label>
      {props.label}
      <input
        type="number"
        required
        min="1"
        max="65535"
        value={props.value}
        onInput={(event) => props.onInput(event.target.valueAsNumber)}
      />
    </label>
  );
}

function StatusText(props: { state: Status }) {
  const as = <S extends Status["status"]>(status: S) =>
    props.state.status === status && (props.state as Extract<Status, { status: S }>);

  return (
    <Switch>
      <Match when={as("waiting")}>
        <span>Waiting</span>
      </Match>
      <Match when={as("working")}>
        <span>Working</span>
      </Match>
      <Match when={as("cancelled")}>
        <span>Cancelled</span>
      </Match>
      <Match when={as("failed")}>{(state) => <span class="failed">{state().message}</span>}</Match>
      <Match when={as("done")}>
        {(state) => (
          <span class="path" title={state().output}>
            {fileName(state().output)}, {formatSize(state().inputBytes)} to {formatSize(state().outputBytes)}
          </span>
        )}
      </Match>
    </Switch>
  );
}
