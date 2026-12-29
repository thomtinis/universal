import { invoke } from "@tauri-apps/api/core";
import { createSignal } from "solid-js";
import { compareVersions, packTools, type Details, type Manifest } from "./packs.ts";
import { createSaved } from "./saved.ts";
import { formTools, tools, type Tool } from "./tools/index.ts";
import type { FormTool } from "./tools/tool.ts";

const DAY = 86_400_000;

export type Listing = Details & { url: string; bytes: number; sha256: string };
export type Release = { version: string; url: string; bytes: number; sha256: string; notes: string };
export type Installed = { id: string; enabled: boolean; versions: string[]; bytes: number; manifest: Manifest | null; problem: string | null };
export type StoreState = {
  configured: boolean;
  appVersion: string;
  problem: string | null;
  catalog: { expires: string; packages: Listing[]; app: Release[]; revoked: string[] } | null;
  installed: Installed[];
};

export const [hiddenTools, saveHiddenTools] = createSaved<string[]>("hidden-tools", []);
export const [checksUpdates, saveChecksUpdates] = createSaved("checks-updates", true);
const [lastCheck, saveLastCheck] = createSaved("last-update-check", 0);
const [state, setState] = createSignal<StoreState>({ configured: false, appVersion: "", problem: null, catalog: null, installed: [] });
const [added, setAdded] = createSignal<FormTool[]>([]);
const [problems, setProblems] = createSignal<Record<string, string>>({});
export { problems, state as storeState };

function addTools(installed: readonly Installed[]) {
  const failed: Record<string, string> = {};
  const found: FormTool[] = [];
  let waiting = installed.filter((pack) => pack.enabled && pack.manifest);
  while (waiting.length) {
    const ready = waiting.filter((pack) => !Object.keys(pack.manifest!.dependencies).some((id) => waiting.some((other) => other.id === id)));
    if (!ready.length) break;
    for (const pack of ready) {
      try {
        const mine = (id: string) => found.find((tool) => tool.id === id && pack.manifest!.dependencies[id.split("/")[0]]);
        found.push(...packTools(pack.manifest!, (id) => formTools.find((tool) => tool.id === id) ?? mine(id)));
      } catch (error) {
        failed[pack.id] = error instanceof Error ? error.message : String(error);
      }
    }
    waiting = waiting.filter((pack) => !ready.includes(pack));
  }
  for (const pack of waiting) failed[pack.id] = "Its packages need each other in a circle.";
  setProblems(failed);
  setAdded(found);
}

export async function loadStore() {
  const next = await invoke<StoreState>("store_state");
  addTools(next.installed);
  setState(next);
}

export async function refreshCatalog() {
  await invoke("refresh_catalog");
  saveLastCheck(Date.now());
}

export async function startStore() {
  await loadStore();
  if (state().configured && checksUpdates() && Date.now() - lastCheck() > DAY) {
    await refreshCatalog();
    await loadStore();
  }
}

export const everyTool = (): Tool[] => [...tools, ...added().map((form) => ({ ...form, form }))];
export const activeTools = () => everyTool().filter((tool) => !hiddenTools().includes(tool.id));

const newest = <T extends { version: string }>(found: readonly T[]) => found.toSorted((a, b) => compareVersions(b.version, a.version));

export function releases() {
  const { catalog } = state();
  return newest(catalog?.app.filter((release) => !catalog.revoked.includes(release.sha256)) ?? []);
}

export function listings() {
  const { catalog, appVersion } = state();
  const usable = catalog?.packages.filter((listing) => !catalog.revoked.includes(listing.sha256) && compareVersions(listing.minApp, appVersion) <= 0);
  return [...Map.groupBy(newest(usable ?? []), (listing) => listing.id).values()];
}

export const appUpdate = () => releases().find((release) => compareVersions(release.version, state().appVersion) > 0);
export const packageUpdates = () =>
  listings().filter(([latest]) => {
    const version = state().installed.find((pack) => pack.id === latest.id)?.manifest?.version;
    return version && compareVersions(latest.version, version) > 0;
  });
