import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { createEffect, createMemo, createSignal, For, on, onCleanup, Show } from "solid-js";
import { Engines } from "./Engines.tsx";
import type { Details } from "../packs.ts";
import { activeTools, appUpdate, hiddenTools, listings, loadStore, problems, refreshCatalog, releases, saveHiddenTools, storeState, type Installed, type Listing } from "../store.ts";
import { formatBytes } from "../tools/files.ts";
import { categories, tools } from "../tools/index.ts";

type Plan = { listing: Listing; needed: Listing[] };

export function Store() {
  const [busy, setBusy] = createSignal("");
  const [message, setMessage] = createSignal("");
  const [problem, setProblem] = createSignal("");
  const [plan, setPlan] = createSignal<Plan>();
  const [ready, setReady] = createSignal("");
  const stop = listen<number>("download-progress", ({ payload }) => setBusy(`Downloading, ${payload}%`));
  onCleanup(() => void stop.then((unlisten) => unlisten()));

  async function work(label: string, action: () => Promise<string | void>) {
    setBusy(label);
    setMessage("");
    setProblem("");
    setPlan(undefined);
    try {
      const done = await action();
      await loadStore();
      setMessage(done ?? "");
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy("");
    }
  }

  const change = (command: string, values: Record<string, unknown>, done: string) => work("Working", async () => {
      await invoke(command, values);
      return done;
    });

  const review = (listing: Listing) =>
    work("Checking", async () => {
      const needed = await invoke<Listing[]>("plan_install", { id: listing.id, version: listing.version });
      setPlan({ listing, needed });
    });

  const install = ({ listing }: Plan) =>
    work("Downloading", async () => {
      await invoke("install_package", { id: listing.id, version: listing.version });
      return `${listing.name} ${listing.version} is installed`;
    });

  async function installFile() {
    const path = await open({ filters: [{ name: "UNIVERSAL packages", extensions: ["unvp"] }] });
    if (path) await work("Installing", () => invoke<string>("install_package_file", { path }));
  }

  const packageIds = () => [...new Set([...listings().map(([latest]) => latest.id), ...storeState().installed.map((pack) => pack.id)])];

  return (
    <div class="tool wide">
      <Show
        when={storeState().configured}
        fallback={<p role="status">This build has no package source yet. Extra packages and updates will appear here once the project is published. All tools below are already included.</p>}
      >
        <p>Packages combine included tools in new ways. They are signed by the publisher and cannot contain programs. A signature shows who made a package, not that it is free of mistakes.</p>
        <div class="row">
          <button class="primary" disabled={!!busy()} onClick={() => work("Checking", refreshCatalog)}>
            Check for packages and updates
          </button>
          <button disabled={!!busy()} onClick={installFile}>
            Open a package file
          </button>
          <Show when={busy()}>
            <button onClick={() => invoke("cancel_work")}>Cancel</button>
          </Show>
        </div>
        <p role="status">{busy() || message()}</p>
        <Show when={problem() || storeState().problem}>
          {(text) => <p role="alert">{text()}</p>}
        </Show>
        <Show when={new Date().toISOString().slice(0, 10) > (storeState().catalog?.expires ?? "9999")}>
          <p role="alert">The package list is out of date. Check again, because warnings about unsafe versions may be missing.</p>
        </Show>

        <Show when={plan()}>
          {(chosen) => (
            <section role="dialog" aria-label="Confirm installation">
              <h2>
                Install {chosen().listing.name} {chosen().listing.version}?
              </h2>
              <p>This downloads:</p>
              <ul>
                <For each={chosen().needed}>
                  {(item) => (
                    <li>
                      {item.name} {item.version}, {formatBytes(item.bytes)}, {item.permissions.length ? `may use: ${item.permissions.join(", ")}` : "no special permissions"}
                    </li>
                  )}
                </For>
              </ul>
              <div class="row">
                <button class="primary" onClick={() => install(chosen())}>
                  Download and install
                </button>
                <button onClick={() => setPlan(undefined)}>Do not install</button>
              </div>
            </section>
          )}
        </Show>

        <h2>UNIVERSAL</h2>
        <p>
          Version {storeState().appVersion} is installed.{" "}
          {appUpdate() ? `Version ${appUpdate()!.version} is available.` : storeState().catalog ? "This is the newest known version." : "Updates were not checked yet."}
        </p>
        <For each={releases()}>
          {(release) => (
            <details open={release.version === appUpdate()?.version}>
              <summary>
                Version {release.version}, {formatBytes(release.bytes)}
              </summary>
              <p class="notes">{release.notes}</p>
              <Show
                when={ready() === release.version}
                fallback={
                  <button
                    disabled={!!busy()}
                    onClick={() =>
                      work("Downloading", async () => {
                        await invoke("download_app", { version: release.version });
                        setReady(release.version);
                        return "The download was checked and is ready";
                      })
                    }
                  >
                    Download version {release.version}
                  </button>
                }
              >
                <button class="primary" onClick={() => work("Starting the installer", () => invoke("install_app", { version: release.version }))}>
                  Close UNIVERSAL and install
                </button>
              </Show>
            </details>
          )}
        </For>

        <h2>Packages</h2>
        <Show when={!listings().length && !storeState().installed.length}>
          <p>No packages are known yet.</p>
        </Show>
        <ul class="packages">
          <For each={packageIds()}>
            {(id) => (
              <Package
                id={id}
                versions={listings().find(([latest]) => latest.id === id) ?? []}
                installed={storeState().installed.find((pack) => pack.id === id)}
                busy={!!busy()}
                onReview={review}
                onChange={change}
              />
            )}
          </For>
        </ul>
      </Show>

      <Engines />

      <h2>Included tools</h2>
      <p>Untick a tool to hide it. {activeTools().length} tools are shown.</p>
      <For each={categories}>
        {(category) => (
          <details>
            <summary>{category}</summary>
            <For each={tools.filter((tool) => tool.category === category)}>
              {(tool) => (
                <label>
                  <input
                    type="checkbox"
                    checked={!hiddenTools().includes(tool.id)}
                    onChange={(event) => saveHiddenTools(event.target.checked ? hiddenTools().filter((id) => id !== tool.id) : [...hiddenTools(), tool.id])}
                  />
                  {tool.name}
                </label>
              )}
            </For>
          </details>
        )}
      </For>
    </div>
  );
}

function Package(props: {
  id: string;
  versions: Listing[];
  installed?: Installed;
  busy: boolean;
  onReview: (listing: Listing) => void;
  onChange: (command: string, values: Record<string, unknown>, done: string) => void;
}) {
  const details = () => props.versions[0] ?? props.installed?.manifest ?? undefined;
  const size = () => props.versions[0]?.bytes ?? props.installed?.bytes ?? 0;
  const current = createMemo(() => props.installed?.manifest?.version);
  const [picked, setPicked] = createSignal("");
  createEffect(on(current, () => setPicked("")));
  const versions = () => [...new Set([...props.versions.map((listing) => listing.version), ...(props.installed?.versions ?? [])])];
  const version = () => picked() || versions()[0];
  const listing = () => props.versions.find((candidate) => candidate.version === version());
  const problem = () => props.installed?.problem ?? problems()[props.id];
  const status = () =>
    !props.installed ? "Not installed" : problem() ? "Not usable" : !props.installed.enabled ? "Turned off" : current() === versions()[0] ? "Up to date" : `Version ${current()} is installed, update available`;

  const facts = (details: Details): [string, string][] => [
    ["Category", details.category],
    ["Size", `${formatBytes(size())}, the same after installing`],
    ["Permissions", details.permissions.join(", ") || "none"],
    ["Needs", Object.entries(details.dependencies).map(([name, range]) => `${name} ${range}`).join(", ") || "nothing else"],
    ["Licence", details.licence],
    ["Source", details.source],
    ["Signature", props.installed?.manifest ? "checked" : "checked when it is downloaded"],
    ["Release notes", listing()?.notes || props.installed?.manifest?.notes || "none"],
  ];

  return (
    <li>
      <div>
        <strong>
          <span aria-hidden="true">{details()?.icon}</span> {details()?.name ?? props.id} {details()?.version}
        </strong>
        <span>{status()}</span>
      </div>
      <p>{details()?.description}</p>
      <Show when={problem()}>
        <p role="alert">{problem()}</p>
      </Show>
      <Show when={details()}>
        {(details) => (
          <details>
            <summary>Details</summary>
            <dl>
              <For each={facts(details())}>
                {([label, value]) => (
                  <>
                    <dt>{label}</dt>
                    <dd>{value}</dd>
                  </>
                )}
              </For>
            </dl>
          </details>
        )}
      </Show>
      <div class="row">
        <Show when={versions().length > 1}>
          <select aria-label="Version" onChange={(event) => setPicked(event.target.value)}>
            <For each={versions()}>{(option) => <option selected={option === version()}>{option}</option>}</For>
          </select>
        </Show>
        <Show when={version() && version() !== current()}>
          <Show
            when={props.installed?.versions.includes(version())}
            fallback={
              <button disabled={props.busy || !listing()} onClick={() => props.onReview(listing()!)}>
                {current() ? `Change to ${version()}` : "Install"}
              </button>
            }
          >
            <button disabled={props.busy} onClick={() => props.onChange("use_package_version", { id: props.id, version: version() }, `Changed to version ${version()}`)}>
              Go to {version()}
            </button>
          </Show>
        </Show>
        <Show when={listing()}>
          <button disabled={props.busy} onClick={() => props.onChange("save_package", { id: props.id, version: version() }, "Saved in your Downloads folder")}>
            Save for offline use
          </button>
        </Show>
        <Show when={props.installed}>
          {(pack) => (
            <>
              <button disabled={props.busy} onClick={() => props.onChange("enable_package", { id: props.id, enabled: !pack().enabled }, "Changed")}>
                {pack().enabled ? "Turn off" : "Turn on"}
              </button>
              <button disabled={props.busy} onClick={() => props.onChange("remove_package", { id: props.id }, "Removed")}>
                Remove
              </button>
            </>
          )}
        </Show>
      </div>
    </li>
  );
}
