import { createSignal } from "solid-js";

export function createSaved<T>(key: string, initial: T) {
  function read(): T {
    try {
      const saved = localStorage.getItem(key);
      return saved === null ? initial : (JSON.parse(saved) as T);
    } catch {
      return initial;
    }
  }
  const [value, setValue] = createSignal<T>(read());
  const save = (next: T) => {
    localStorage.setItem(key, JSON.stringify(next));
    setValue(() => next);
  };
  return [value, save] as const;
}
