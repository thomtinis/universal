import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { Copy, Pencil, Pin } from "lucide-solid";
import { createResource, createSignal, For, onCleanup, Show, type JSX } from "solid-js";
import { imageExtensions, openImage, type Loaded } from "../images/load.ts";
import { openTool } from "../navigation";

type Choices = [{ width: number; height: number }[], { id: number; title: string }[]];

const FOLDER_KEY = "screenshot-folder";
const message = (error: unknown) => (error instanceof Error ? error.message : String(error));

export function createTask() {
  const [busy, setBusy] = createSignal(false);
  const [problem, setProblem] = createSignal("");
  async function run(action: () => Promise<unknown>) {
    setBusy(true);
    setProblem("");
    try {
      await action();
    } catch (error) {
      setProblem(message(error));
    } finally {
      setBusy(false);
    }
  }
  const alert = () => (
    <Show when={problem()}>
      <p role="alert">{problem()}</p>
    </Show>
  );
  return { busy, run, alert };
}

function createCapture() {
  const [choices, { refetch }] = createResource(() => invoke<Choices>("screen_choices"));
  const [place, setPlace] = createSignal("region");
  const [hide, setHide] = createSignal(true);
  const [folder, setFolder] = createSignal(localStorage.getItem(FOLDER_KEY));

  function target() {
    const [kind, value] = place().split(":");
    if (kind === "monitor") return { kind, index: Number(value) };
    if (kind === "window") return { kind, id: Number(value) };
    return { kind };
  }

  async function changeFolder() {
    const picked = await open({ directory: true });
    if (typeof picked !== "string") return;
    localStorage.setItem(FOLDER_KEY, picked);
    setFolder(picked);
  }

  const PlaceField = (props: { windows?: boolean }) => (
    <label class="field">
      What to capture
      <select value={place()} onFocus={() => void refetch()} onChange={(event) => setPlace(event.target.value)}>
        <option value="region">A part of the screen</option>
        <option value="everything">Everything on all screens</option>
        <For each={choices.latest?.[0]}>
          {(monitor, index) => (
            <option value={`monitor:${index()}`}>
              Screen {index() + 1}, {monitor.width} × {monitor.height}
            </option>
          )}
        </For>
        <Show when={props.windows}>
          <optgroup label="One window">
            <For each={choices.latest?.[1]}>{(window) => <option value={`window:${window.id}`}>{window.title}</option>}</For>
          </optgroup>
        </Show>
      </select>
    </label>
  );

  const SaveFields = () => (
    <>
      <label>
        <input type="checkbox" checked={hide()} onChange={(event) => setHide(event.target.checked)} />
        Hide UNIVERSAL during the capture
      </label>
      <div class="row">
        <span class="path">Save to: {folder() ?? "UNIVERSAL in your pictures folder"}</span>
        <button type="button" onClick={changeFolder}>
          Change folder
        </button>
      </div>
    </>
  );
  return { target, hide, folder, PlaceField, SaveFields };
}

export function Picture(props: { path: string }) {
  let shown: Loaded | undefined;
  const [copied, setCopied] = createSignal(false);
  const task = createTask();
  onCleanup(() => shown?.close());
  const [loaded] = createResource(
    () => props.path,
    async (path) => {
      shown?.close();
      setCopied(false);
      return (shown = await openImage(path));
    },
  );

  const copy = () =>
    task.run(async () => {
      const { image, width, height } = loaded()!;
      const canvas = new OffscreenCanvas(width, height);
      canvas.getContext("2d")!.drawImage(image, 0, 0);
      await navigator.clipboard.write([new ClipboardItem({ "image/png": canvas.convertToBlob({ type: "image/png" }) })]);
      setCopied(true);
    });
  const pin = () => task.run(() => invoke("show_pin", { path: props.path, width: loaded()!.width, height: loaded()!.height }));

  return (
    <Show when={!loaded.error} fallback={<p role="alert">{message(loaded.error)}</p>}>
      <Show when={loaded()}>
        {(picture) => (
          <>
            <img class="shot" src={(picture().image as HTMLImageElement).src} alt="Screenshot" />
            <div class="row">
              <button type="button" onClick={() => openTool("image-editor", [props.path])}>
                <Pencil size={16} aria-hidden="true" />
                Edit and annotate
              </button>
              <button type="button" onClick={copy}>
                <Copy size={16} aria-hidden="true" />
                {copied() ? "Copied" : "Copy"}
              </button>
              <button type="button" onClick={pin}>
                <Pin size={16} aria-hidden="true" />
                Pin on top
              </button>
            </div>
            {task.alert()}
          </>
        )}
      </Show>
    </Show>
  );
}

export function Screenshot() {
  const capture = createCapture();
  const [delay, setDelay] = createSignal("0");
  const [path, setPath] = createSignal("");
  const task = createTask();
  const take = () =>
    task.run(async () => {
      const saved = await invoke<string | null>("take_screenshot", { target: capture.target(), delay: Number(delay()), hide: capture.hide(), folder: capture.folder() });
      if (saved) setPath(saved);
    });

  return (
    <div class="tool">
      <p>Nothing is captured until you press the button.</p>
      <capture.PlaceField windows />
      <label class="field">
        Wait before the capture
        <select value={delay()} onChange={(event) => setDelay(event.target.value)}>
          <option value="0">No delay</option>
          <For each={[2, 3, 5, 10, 30]}>{(seconds) => <option value={seconds}>{seconds} seconds</option>}</For>
        </select>
      </label>
      <capture.SaveFields />
      <div class="row">
        <button class="primary" disabled={task.busy()} onClick={take}>
          Take screenshot
        </button>
      </div>
      {task.alert()}
      <Show when={path()}>
        <p role="status">Saved as {path()}</p>
        <Picture path={path()} />
      </Show>
    </div>
  );
}

export function ScreenRecorder() {
  const capture = createCapture();
  const [kind, setKind] = createSignal("gif");
  const [rate, setRate] = createSignal(10);
  const [seconds, setSeconds] = createSignal(30);
  const [path, setPath] = createSignal("");
  const task = createTask();
  const record = () =>
    task.run(async () => {
      setPath("");
      const recording = { target: capture.target(), video: kind() === "mp4", rate: rate(), seconds: seconds(), hide: capture.hide(), folder: capture.folder() };
      setPath((await invoke<string | null>("record_screen", { recording })) ?? "");
    });

  return (
    <div class="tool">
      <p>A small bar with a stop button stays on top while the recording runs. It does not appear in the recording. Sound is not recorded.</p>
      <capture.PlaceField />
      <label class="field">
        Save as
        <select
          value={kind()}
          onChange={(event) => {
            setKind(event.target.value);
            setRate(event.target.value === "mp4" ? 30 : 10);
            setSeconds(event.target.value === "mp4" ? 600 : 30);
          }}
        >
          <option value="gif">GIF, for short clips of a small area</option>
          <option value="mp4">MP4 video, needs FFmpeg</option>
        </select>
      </label>
      <label class="field">
        Pictures a second
        <input type="number" min="1" max={kind() === "mp4" ? 60 : 25} value={rate()} onChange={(event) => setRate(event.target.valueAsNumber)} />
      </label>
      <label class="field">
        Stop after this many seconds at the latest
        <input type="number" min="1" max={kind() === "mp4" ? 14400 : 300} value={seconds()} onChange={(event) => setSeconds(event.target.valueAsNumber)} />
      </label>
      <capture.SaveFields />
      <div class="row">
        <button class="primary" disabled={task.busy()} onClick={record}>
          Start recording
        </button>
        <Show when={task.busy()}>
          <button onClick={() => invoke("cancel_work")}>Stop</button>
        </Show>
      </div>
      {task.alert()}
      <Show when={path()}>
        <p role="status">Saved as {path()}</p>
        <Show when={path().endsWith(".gif")}>
          <Picture path={path()} />
        </Show>
      </Show>
    </div>
  );
}

function Launcher(props: { text: string; action: string; onStart: () => Promise<unknown>; children?: JSX.Element }) {
  const task = createTask();
  return (
    <div class="tool">
      <p>{props.text}</p>
      <div class="row">
        <button class="primary" disabled={task.busy()} onClick={() => task.run(props.onStart)}>
          {props.action}
        </button>
        {props.children}
      </div>
      {task.alert()}
    </div>
  );
}

export const PixelRulerTool = () => (
  <Launcher text="A see-through ruler appears on top of other windows. Drag it to move it, and drag its edges to change its size. It counts real screen pixels." action="Show ruler" onStart={() => invoke("show_ruler")} />
);

export const PinImage = () => (
  <Launcher
    text="The image stays on top of other windows until you close it. Drag it to move it, and drag its edges to change its size. Press Esc or double-click to close it."
    action="Choose image"
    onStart={async () => {
      const path = await open({ filters: [{ name: "Images", extensions: imageExtensions }] });
      if (typeof path !== "string") return;
      const { width, height, close } = await openImage(path);
      close();
      await invoke("show_pin", { path, width, height });
    }}
  />
);
