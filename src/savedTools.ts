import { createSignal } from "solid-js";
import { activeTools } from "./store.ts";
import type { Tool } from "./tools/index.ts";

const RECENT_LIMIT = 6;

function readIds(key: string): string[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(key) ?? "[]");
    return Array.isArray(saved) ? saved.filter((id) => typeof id === "string") : [];
  } catch {
    return [];
  }
}

function savedList(key: string) {
  const [ids, setIds] = createSignal(readIds(key));
  const save = (next: string[]) => {
    localStorage.setItem(key, JSON.stringify(next));
    setIds(next);
  };
  const list = (): Tool[] => ids().flatMap((id) => activeTools().find((tool) => tool.id === id) ?? []);
  return { ids, save, list };
}

const favourites = savedList("favourites");
const recent = savedList("recent");

export const favouriteTools = favourites.list;
export const recentTools = recent.list;
export const isFavourite = (id: string) => favourites.ids().includes(id);

export function toggleFavourite(id: string) {
  favourites.save(isFavourite(id) ? favourites.ids().filter((other) => other !== id) : [...favourites.ids(), id]);
}

export function rememberTool(id: string) {
  recent.save([id, ...recent.ids().filter((other) => other !== id)].slice(0, RECENT_LIMIT));
}
