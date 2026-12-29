import { getCurrentWindow } from "@tauri-apps/api/window";
import { createSignal } from "solid-js";

export const themes = ["system", "light", "dark"] as const;
export type Theme = (typeof themes)[number];

const storageKey = "theme";

function savedTheme(): Theme {
  const saved = localStorage.getItem(storageKey);
  return themes.find((theme) => theme === saved) ?? "system";
}

const [theme, setTheme] = createSignal(savedTheme());
export { theme };

export function applyTheme(next: Theme) {
  setTheme(next);
  document.documentElement.dataset.theme = next;
  void getCurrentWindow().setTheme(next === "system" ? null : next);
}

export function chooseTheme(next: Theme) {
  localStorage.setItem(storageKey, next);
  applyTheme(next);
}
