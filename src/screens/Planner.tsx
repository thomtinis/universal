import { createSignal, For, Show } from "solid-js";
import { createSaved } from "../saved";
import { MarkdownView } from "./Markdown";

type Task = { id: string; text: string; list: string; done: boolean };
const [tasks, saveTasks] = createSaved<Task[]>("tasks", []);

export function TodoLists() {
  const [text, setText] = createSignal("");
  const [list, setList] = createSignal(tasks().at(-1)?.list ?? "General");
  const lists = () => [...new Set(tasks().map((task) => task.list))];

  function add(event: SubmitEvent) {
    event.preventDefault();
    if (!text().trim()) return;
    saveTasks([...tasks(), { id: crypto.randomUUID(), text: text().trim(), list: list().trim() || "General", done: false }]);
    setText("");
  }

  return (
    <form class="tool" onSubmit={add}>
      <p>Your lists are stored on this computer only.</p>
      <div class="row">
        <input type="text" aria-label="New entry" placeholder="New entry" value={text()} onInput={(event) => setText(event.target.value)} />
        <input type="text" aria-label="List" placeholder="List" value={list()} onInput={(event) => setList(event.target.value)} />
        <button type="submit" class="primary">
          Add
        </button>
      </div>
      <For each={lists()}>
        {(name) => (
          <section>
            <h2>{name}</h2>
            <ul>
              <For each={tasks().filter((task) => task.list === name)}>
                {(task) => (
                  <li>
                    <label>
                      <input
                        type="checkbox"
                        checked={task.done}
                        onChange={() => saveTasks(tasks().map((other) => (other.id === task.id ? { ...task, done: !task.done } : other)))}
                      />
                      <span classList={{ done: task.done }}>{task.text}</span>
                    </label>
                    <button type="button" onClick={() => saveTasks(tasks().filter((other) => other.id !== task.id))}>
                      Delete
                    </button>
                  </li>
                )}
              </For>
            </ul>
          </section>
        )}
      </For>
    </form>
  );
}

type Note = { id: string; text: string; changed: number };
const [notes, saveNotes] = createSaved<Note[]>("notes", []);
const noteTitle = (note: Note) => note.text.split("\n")[0].replace(/^#+\s*/, "").trim() || "Empty note";

export function Notes() {
  const [openId, setOpenId] = createSignal<string>();
  const [query, setQuery] = createSignal("");
  const [problem, setProblem] = createSignal("");
  const open = () => notes().find((note) => note.id === openId());
  const found = () =>
    notes()
      .filter((note) => note.text.toLowerCase().includes(query().toLowerCase()))
      .sort((a, b) => b.changed - a.changed);

  function store(next: Note[]) {
    try {
      saveNotes(next);
      setProblem("");
    } catch {
      setProblem("There is no space left for notes. Your last change was not saved.");
    }
  }

  function create() {
    const note = { id: crypto.randomUUID(), text: "# New note\n", changed: Date.now() };
    store([...notes(), note]);
    setOpenId(note.id);
  }

  return (
    <div class="tool">
      <p>Notes are saved while you type and stay on this computer.</p>
      <Show when={problem()}>
        <p role="alert">{problem()}</p>
      </Show>
      <Show
        when={openId()}
        keyed
        fallback={
          <>
            <div class="row">
              <input type="search" aria-label="Search notes" placeholder="Search notes" onInput={(event) => setQuery(event.target.value)} />
              <button class="primary" onClick={create}>
                New note
              </button>
            </div>
            <ul>
              <For each={found()} fallback={<li>No notes found.</li>}>
                {(note) => (
                  <li>
                    <span class="path">{noteTitle(note)}</span>
                    <span class="row">
                      <button onClick={() => setOpenId(note.id)}>Open</button>
                      <button onClick={() => store(notes().filter((other) => other.id !== note.id))}>Delete</button>
                    </span>
                  </li>
                )}
              </For>
            </ul>
          </>
        }
      >
        {(id) => (
          <>
            <div class="row">
              <button onClick={() => setOpenId(undefined)}>All notes</button>
            </div>
            <textarea
              aria-label="Note"
              value={open()?.text}
              onInput={(event) =>
                store(notes().map((note) => (note.id === id ? { ...note, text: event.target.value, changed: Date.now() } : note)))
              }
            />
            <MarkdownView source={open()?.text ?? ""} />
          </>
        )}
      </Show>
    </div>
  );
}

type Habit = { name: string; days: string[] };
const [habits, saveHabits] = createSaved<Habit[]>("habits", []);

export function streak(days: readonly string[], today: Temporal.PlainDate) {
  const done = new Set(days);
  let day = done.has(today.toString()) ? today : today.subtract({ days: 1 });
  let length = 0;
  for (; done.has(day.toString()); day = day.subtract({ days: 1 })) length++;
  return length;
}

export function Habits() {
  const [name, setName] = createSignal("");
  const today = Temporal.Now.plainDateISO();
  const week = Array.from({ length: 7 }, (_, index) => today.subtract({ days: 6 - index }));

  function add(event: SubmitEvent) {
    event.preventDefault();
    const next = name().trim();
    if (next && !habits().some((habit) => habit.name === next)) saveHabits([...habits(), { name: next, days: [] }]);
    setName("");
  }

  function toggle(habit: Habit, day: string) {
    const days = habit.days.includes(day) ? habit.days.filter((other) => other !== day) : [...habit.days, day];
    saveHabits(habits().map((other) => (other.name === habit.name ? { ...habit, days } : other)));
  }

  return (
    <form class="tool" onSubmit={add}>
      <p>Tick the days on which you kept a habit.</p>
      <div class="row">
        <input type="text" aria-label="New habit" placeholder="New habit" value={name()} onInput={(event) => setName(event.target.value)} />
        <button type="submit" class="primary">
          Add
        </button>
      </div>
      <For each={habits()}>
        {(habit) => (
          <fieldset>
            <legend>{habit.name}</legend>
            <div class="row">
              <For each={week}>
                {(day) => (
                  <label>
                    <input type="checkbox" checked={habit.days.includes(day.toString())} onChange={() => toggle(habit, day.toString())} />
                    {day.toLocaleString("en", { weekday: "short", day: "numeric" })}
                  </label>
                )}
              </For>
            </div>
            <div class="row">
              <span>
                {streak(habit.days, today)} days in a row, {habit.days.length} in total
              </span>
              <button type="button" onClick={() => saveHabits(habits().filter((other) => other.name !== habit.name))}>
                Delete
              </button>
            </div>
          </fieldset>
        )}
      </For>
    </form>
  );
}
