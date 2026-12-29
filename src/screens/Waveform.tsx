import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { createEffect, createSignal, Show } from "solid-js";
import { theme } from "../theme";
import { processAudio } from "../tools/audio.ts";

type Wave = { seconds: number; rate: number; channels: number; bits: number; peak: number; lufs: number | null; peaks: number[] };

const WIDTH = 1000;
const HEIGHT = 200;
const clock = (seconds: number) => `${Math.floor(seconds / 60)}:${(seconds % 60).toFixed(2).padStart(5, "0")}`;

export function Waveform() {
  const [path, setPath] = createSignal("");
  const [wave, setWave] = createSignal<Wave>();
  const [selection, setSelection] = createSignal<[number, number]>([0, 0]);
  const [busy, setBusy] = createSignal(false);
  const [message, setMessage] = createSignal("");
  const [problem, setProblem] = createSignal("");
  let canvas: HTMLCanvasElement | undefined;
  let anchor = 0;
  const range = () => selection().toSorted((a, b) => a - b);

  async function work(action: () => Promise<string>) {
    setBusy(true);
    setProblem("");
    setMessage("");
    try {
      setMessage(await action());
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  }

  async function pick() {
    const picked = await open({});
    if (!picked) return;
    setWave(undefined);
    setPath(picked);
    await work(async () => {
      const found = await invoke<Wave>("audio_waveform", { path: picked });
      setWave(found);
      setSelection([0, found.seconds]);
      return "";
    });
  }

  const save = () =>
    work(async () => {
      const [start, end] = range();
      const { text } = await processAudio([path()], [{ kind: "trim", start, end }], { suffix: "-selection" });
      return `Saved as ${text}`;
    });

  function timeAt(event: PointerEvent) {
    const box = canvas!.getBoundingClientRect();
    return Math.min(Math.max((event.clientX - box.left) / box.width, 0), 1) * wave()!.seconds;
  }

  function drag(event: PointerEvent) {
    if (canvas!.hasPointerCapture(event.pointerId)) setSelection([anchor, timeAt(event)]);
  }

  createEffect(() => {
    const found = wave();
    const context = canvas?.getContext("2d");
    if (!found || !context) return;
    theme();
    const [start, end] = range();
    context.clearRect(0, 0, WIDTH, HEIGHT);
    context.fillStyle = getComputedStyle(canvas!).color;
    const step = WIDTH / found.peaks.length;
    found.peaks.forEach((peak, index) => {
      const time = (index / found.peaks.length) * found.seconds;
      context.globalAlpha = time >= start && time <= end ? 1 : 0.3;
      const height = Math.max(Math.min(peak, 1) * HEIGHT, 1);
      context.fillRect(index * step, (HEIGHT - height) / 2, Math.max(step, 0.5), height);
    });
  });

  return (
    <div class="tool wide">
      <p>See a recording as a picture. Drag over it to select a part and save it as a new file.</p>
      <div class="row">
        <button class="primary" disabled={busy()} onClick={pick}>
          Choose audio file
        </button>
        <Show when={busy()}>
          <button onClick={() => invoke("cancel_work")}>Cancel</button>
        </Show>
        <span class="path">{path()}</span>
      </div>
      <p role="status">{busy() ? "Working" : message()}</p>
      <Show when={problem()}>
        <p role="alert">{problem()}</p>
      </Show>
      <Show when={wave()}>
        {(found) => (
          <>
            <canvas
              class="waveform"
              ref={canvas}
              width={WIDTH}
              height={HEIGHT}
              role="img"
              aria-label="Waveform"
              onPointerDown={(event) => {
                canvas!.setPointerCapture(event.pointerId);
                anchor = timeAt(event);
                setSelection([anchor, anchor]);
              }}
              onPointerMove={drag}
            />
            <div class="row">
              <label>
                Start in seconds
                <input type="number" min="0" step="0.01" max={found().seconds} value={range()[0].toFixed(2)} onChange={(event) => setSelection([Number(event.target.value), range()[1]])} />
              </label>
              <label>
                End in seconds
                <input type="number" min="0" step="0.01" max={found().seconds} value={range()[1].toFixed(2)} onChange={(event) => setSelection([range()[0], Number(event.target.value)])} />
              </label>
              <button disabled={busy() || range()[0] === range()[1]} onClick={save}>
                Save selection as a new file
              </button>
            </div>
            <p>
              Length {clock(found().seconds)}, {found().rate} Hz, {found().channels} {found().channels === 1 ? "channel" : "channels"}, loudest point {found().peak.toFixed(1)} dB, loudness{" "}
              {found().lufs?.toFixed(1) ?? "not measurable"} {found().lufs === null ? "" : "LUFS"}
            </p>
          </>
        )}
      </Show>
    </div>
  );
}
