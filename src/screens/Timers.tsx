import { createSignal, For, Show } from "solid-js";

const [now, setNow] = createSignal(Date.now());
setInterval(() => setNow(Date.now()), 100);

export function formatTime(milliseconds: number, tenths = false) {
  const total = Math.max(0, tenths ? Math.floor(milliseconds / 100) / 10 : Math.ceil(milliseconds / 1000));
  const seconds = Math.floor(total);
  const parts = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60];
  const shown = parts.map((part) => String(part).padStart(2, "0")).join(":");
  return tenths ? `${shown}.${Math.round((total - seconds) * 10)}` : shown;
}

function beep() {
  const context = new AudioContext();
  for (const start of [0, 0.3, 0.6]) {
    const tone = context.createOscillator();
    const volume = context.createGain();
    volume.gain.value = 0.2;
    tone.connect(volume).connect(context.destination);
    tone.start(context.currentTime + start);
    tone.stop(context.currentTime + start + 0.15);
  }
  setTimeout(() => void context.close(), 1500);
}

function createCountdown(onEnd: () => void) {
  const [endsAt, setEndsAt] = createSignal<number>();
  const [remaining, setRemaining] = createSignal(0);
  setInterval(() => {
    const end = endsAt();
    if (end === undefined) return;
    setRemaining(Math.max(0, end - Date.now()));
    if (Date.now() >= end) {
      setEndsAt(undefined);
      beep();
      onEnd();
    }
  }, 100);
  return {
    remaining,
    running: () => endsAt() !== undefined,
    start: (milliseconds: number) => {
      setRemaining(milliseconds);
      setEndsAt(Date.now() + milliseconds);
    },
    pause: () => setEndsAt(undefined),
    reset: () => {
      setEndsAt(undefined);
      setRemaining(0);
    },
  };
}

const [finished, setFinished] = createSignal(false);
const countdown = createCountdown(() => setFinished(true));

export function Countdown() {
  const [minutes, setMinutes] = createSignal(5);
  const [seconds, setSeconds] = createSignal(0);

  function start(event: SubmitEvent) {
    event.preventDefault();
    setFinished(false);
    const length = countdown.remaining() || (minutes() * 60 + seconds()) * 1000;
    if (length > 0) countdown.start(length);
  }

  return (
    <form class="tool" onSubmit={start}>
      <p>Counts down while the app is open and plays a sound at the end.</p>
      <div class="row">
        <NumberInput label="Minutes" max={5999} value={minutes()} onInput={setMinutes} />
        <NumberInput label="Seconds" max={59} value={seconds()} onInput={setSeconds} />
      </div>
      <output class="clock">{formatTime(countdown.remaining())}</output>
      <p role="status">{finished() ? "Time is up." : ""}</p>
      <div class="row">
        <Show
          when={countdown.running()}
          fallback={
            <button type="submit" class="primary">
              {countdown.remaining() ? "Continue" : "Start"}
            </button>
          }
        >
          <button type="button" onClick={countdown.pause}>
            Pause
          </button>
        </Show>
        <button type="button" onClick={countdown.reset}>
          Reset
        </button>
      </div>
    </form>
  );
}

const [phase, setPhase] = createSignal<"Focus" | "Break">("Focus");
const [rounds, setRounds] = createSignal(0);
const [focusMinutes, setFocusMinutes] = createSignal(25);
const [breakMinutes, setBreakMinutes] = createSignal(5);
const phaseLength = () => (phase() === "Focus" ? focusMinutes() : breakMinutes()) * 60_000;
const pomodoro = createCountdown(() => {
  if (phase() === "Focus") setRounds(rounds() + 1);
  setPhase(phase() === "Focus" ? "Break" : "Focus");
  pomodoro.start(phaseLength());
});

export function Pomodoro() {
  function reset() {
    pomodoro.reset();
    setPhase("Focus");
    setRounds(0);
  }

  return (
    <form
      class="tool"
      onSubmit={(event) => {
        event.preventDefault();
        pomodoro.start(pomodoro.remaining() || phaseLength());
      }}
    >
      <p>Switches between focus time and breaks while the app is open.</p>
      <div class="row">
        <NumberInput label="Focus minutes" max={180} min={1} value={focusMinutes()} onInput={setFocusMinutes} />
        <NumberInput label="Break minutes" max={60} min={1} value={breakMinutes()} onInput={setBreakMinutes} />
      </div>
      <output class="clock">{formatTime(pomodoro.remaining())}</output>
      <p role="status">
        {phase()}, {rounds()} focus rounds finished
      </p>
      <div class="row">
        <Show
          when={pomodoro.running()}
          fallback={
            <button type="submit" class="primary">
              {pomodoro.remaining() ? "Continue" : "Start"}
            </button>
          }
        >
          <button type="button" onClick={pomodoro.pause}>
            Pause
          </button>
        </Show>
        <button type="button" onClick={reset}>
          Reset
        </button>
      </div>
    </form>
  );
}

const [startedAt, setStartedAt] = createSignal<number>();
const [collected, setCollected] = createSignal(0);
const [laps, setLaps] = createSignal<number[]>([]);
const elapsed = () => collected() + (startedAt() === undefined ? 0 : Math.max(0, now() - startedAt()!));

export function Stopwatch() {
  function toggle() {
    if (startedAt() === undefined) return setStartedAt(Date.now());
    setCollected(collected() + Date.now() - startedAt()!);
    setStartedAt(undefined);
  }

  function reset() {
    setStartedAt(undefined);
    setCollected(0);
    setLaps([]);
  }

  return (
    <div class="tool">
      <output class="clock">{formatTime(elapsed(), true)}</output>
      <div class="row">
        <button class="primary" onClick={toggle}>
          {startedAt() === undefined ? "Start" : "Stop"}
        </button>
        <button disabled={startedAt() === undefined} onClick={() => setLaps([...laps(), elapsed()])}>
          Lap
        </button>
        <button onClick={reset}>Reset</button>
      </div>
      <ul>
        <For each={laps()}>
          {(lap, index) => (
            <li>
              <span>Lap {index() + 1}</span>
              <span>
                {formatTime(lap - (laps()[index() - 1] ?? 0), true)}, total {formatTime(lap, true)}
              </span>
            </li>
          )}
        </For>
      </ul>
    </div>
  );
}

function NumberInput(props: { label: string; min?: number; max: number; value: number; onInput: (value: number) => void }) {
  return (
    <label>
      {props.label}
      <input
        type="number"
        required
        min={props.min ?? 0}
        max={props.max}
        value={props.value}
        onInput={(event) => props.onInput(event.target.valueAsNumber || 0)}
      />
    </label>
  );
}
