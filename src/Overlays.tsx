import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { createResource, createSignal, onCleanup, onMount, Show, type Component } from "solid-js";
import { openImage } from "./images/load.ts";

type Point = { x: number; y: number };
type Settings = { path?: string; zoom?: number; color?: string; opacity?: number; line?: boolean };

const closeThis = () => void invoke("close_overlay");

function closeOnEscape() {
  const press = (event: KeyboardEvent) => event.key === "Escape" && closeThis();
  addEventListener("keydown", press);
  onCleanup(() => removeEventListener("keydown", press));
}

function CloseButton() {
  return (
    <button class="close" aria-label="Close" title="Close (Esc)" onClick={closeThis}>
      ×
    </button>
  );
}

function SelectArea() {
  const [from, setFrom] = createSignal<Point>();
  const [to, setTo] = createSignal<Point>({ x: 0, y: 0 });
  closeOnEscape();
  const box = () => {
    const start = from() ?? to();
    return { x: Math.min(start.x, to().x), y: Math.min(start.y, to().y), width: Math.abs(start.x - to().x), height: Math.abs(start.y - to().y) };
  };
  const pixels = () => {
    const { x, y, width, height } = box();
    const scale = devicePixelRatio;
    return { x: Math.round(x * scale), y: Math.round(y * scale), width: Math.round(width * scale), height: Math.round(height * scale) };
  };
  const at = (event: PointerEvent) => ({ x: event.clientX, y: event.clientY });

  return (
    <div
      class="select-area"
      classList={{ empty: !from() }}
      onPointerDown={(event) => {
        if (event.button !== 0) return closeThis();
        event.currentTarget.setPointerCapture(event.pointerId);
        setTo(at(event));
        setFrom(at(event));
      }}
      onPointerMove={(event) => setTo(at(event))}
      onPointerUp={() => {
        const area = pixels();
        if (from() && area.width > 3 && area.height > 3) void invoke("finish_selection", { area });
        else setFrom(undefined);
      }}
      onContextMenu={(event) => event.preventDefault()}
    >
      <Show when={from()} fallback={<p>Drag over the area you want. Press Esc to cancel.</p>}>
        <div class="hole" style={{ left: `${box().x}px`, top: `${box().y}px`, width: `${box().width}px`, height: `${box().height}px` }} />
        <output style={{ left: `${box().x}px`, top: `${Math.max(0, box().y - 28)}px` }}>
          {pixels().width} × {pixels().height}
        </output>
      </Show>
    </div>
  );
}

function RecordingBar() {
  const [seconds, setSeconds] = createSignal(0);
  const [saving, setSaving] = createSignal(false);
  const timer = setInterval(() => setSeconds(seconds() + 1), 1000);
  const stopListening = listen("recording-saving", () => setSaving(true));
  onCleanup(() => {
    clearInterval(timer);
    void stopListening.then((stop) => stop());
  });
  return (
    <div class="recording-bar" data-tauri-drag-region>
      <span class="dot" />
      <span role="status" data-tauri-drag-region>
        {saving() ? "Saving" : `Recording ${Math.floor(seconds() / 60)}:${String(seconds() % 60).padStart(2, "0")}`}
      </span>
      <button
        class="primary"
        disabled={saving()}
        onClick={() => {
          setSaving(true);
          void invoke("cancel_work");
        }}
      >
        Stop
      </button>
    </div>
  );
}

function PixelRuler() {
  let canvas!: HTMLCanvasElement;
  const [size, setSize] = createSignal("");
  closeOnEscape();

  function draw() {
    const width = Math.round(innerWidth * devicePixelRatio);
    const height = Math.round(innerHeight * devicePixelRatio);
    canvas.width = width;
    canvas.height = height;
    canvas.style.width = `${width / devicePixelRatio}px`;
    setSize(`${width} × ${height} pixels`);
    const context = canvas.getContext("2d")!;
    context.fillStyle = "#1a1c21";
    context.font = `${Math.round(11 * devicePixelRatio)}px "Segoe UI", sans-serif`;
    context.textBaseline = "top";
    const length = (at: number) => (at % 100 === 0 ? 22 : at % 50 === 0 ? 16 : at % 10 === 0 ? 10 : 5) * devicePixelRatio;
    for (let x = 0; x < width; x += 2) {
      context.fillRect(x, 0, 1, length(x));
      if (x % 100 === 0 && x) context.fillText(String(x), x + 3, 14 * devicePixelRatio);
    }
    for (let y = 0; y < height; y += 2) {
      context.fillRect(0, y, length(y), 1);
      if (y % 100 === 0 && y) context.fillText(String(y), 24 * devicePixelRatio, y - 6 * devicePixelRatio);
    }
  }

  onMount(() => {
    draw();
    addEventListener("resize", draw);
    onCleanup(() => removeEventListener("resize", draw));
  });
  return (
    <div class="pixel-ruler" data-tauri-drag-region>
      <canvas ref={canvas} data-tauri-drag-region />
      <output data-tauri-drag-region>{size()}</output>
      <CloseButton />
    </div>
  );
}

function Pin(props: { settings: Settings }) {
  let canvas!: HTMLCanvasElement;
  const [problem, setProblem] = createSignal("");
  closeOnEscape();
  onMount(async () => {
    try {
      const { image, width, height, close } = await openImage(props.settings.path!);
      canvas.width = width;
      canvas.height = height;
      canvas.getContext("2d")!.drawImage(image, 0, 0, width, height);
      close();
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    }
  });
  return (
    <div class="pin">
      <canvas ref={canvas} data-tauri-drag-region onDblClick={closeThis} />
      <Show when={problem()}>
        <p role="alert">{problem()}</p>
      </Show>
      <CloseButton />
    </div>
  );
}

function Magnifier(props: { settings: Settings }) {
  let canvas!: HTMLCanvasElement;
  const [zoom, setZoom] = createSignal(props.settings.zoom ?? 2);
  let open = true;
  closeOnEscape();
  onCleanup(() => (open = false));
  onMount(async () => {
    while (open) {
      const [width, height] = [innerWidth, innerHeight].map((side) => Math.max(1, Math.round((side * devicePixelRatio) / zoom())));
      try {
        const bytes = await invoke<ArrayBuffer>("magnify", { width, height });
        const header = new DataView(bytes);
        const picture = new ImageData(new Uint8ClampedArray(bytes, 8), header.getUint32(0, true), header.getUint32(4, true));
        if (canvas.width !== picture.width) canvas.width = picture.width;
        if (canvas.height !== picture.height) canvas.height = picture.height;
        canvas.getContext("2d")!.putImageData(picture, 0, 0);
      } catch {
        await new Promise((resolve) => setTimeout(resolve, 500));
      }
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
  });
  const change = (factor: number) => setZoom(Math.min(16, Math.max(1.5, zoom() * factor)));
  return (
    <div class="magnifier" onWheel={(event) => change(event.deltaY < 0 ? 1.25 : 0.8)}>
      <canvas ref={canvas} data-tauri-drag-region />
      <div class="magnifier-bar">
        <button aria-label="Zoom out" onClick={() => change(0.8)}>
          −
        </button>
        <output>{Math.round(zoom() * 100)}%</output>
        <button aria-label="Zoom in" onClick={() => change(1.25)}>
          +
        </button>
      </div>
      <CloseButton />
    </div>
  );
}

function ReadingRuler(props: { settings: Settings }) {
  return <div class="reading-ruler" classList={{ line: props.settings.line }} style={{ "--strip": props.settings.color ?? "#ffd54f", opacity: String((props.settings.opacity ?? 35) / 100) }} />;
}

const overlays: Record<string, Component<{ settings: Settings }>> = {
  select: SelectArea,
  recording: RecordingBar,
  "pixel-ruler": PixelRuler,
  magnifier: Magnifier,
  "reading-ruler": ReadingRuler,
};

export function Overlay(props: { label: string }) {
  const [settings] = createResource(async () => (await invoke<Settings | null>("overlay_settings")) ?? {});
  const View = overlays[props.label] ?? Pin;
  return <Show when={settings()}>{(ready) => <View settings={ready()} />}</Show>;
}
