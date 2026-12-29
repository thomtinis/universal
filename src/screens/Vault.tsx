import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { createResource, createSignal, For, Match, onCleanup, Show, Switch } from "solid-js";
import { createTask } from "./Screen";

type Code = { name: string; code: string; period: number; left: number };

const LOCK_AFTER = 5 * 60_000;
let lastUse = Date.now();
let unlocked = false;
const setLastUse = (time: number) => (lastUse = time);

setInterval(() => {
  if (!unlocked || Date.now() - lastUse < LOCK_AFTER) return;
  unlocked = false;
  void invoke("lock_vault");
}, 1000);

export function Vault() {
  const [state, { refetch }] = createResource(() => invoke<"open" | "locked" | "missing">("vault_state"));
  const [codes, setCodes] = createSignal<Code[]>([]);
  const [password, setPassword] = createSignal("");
  const [again, setAgain] = createSignal("");
  const [address, setAddress] = createSignal("");
  const [name, setName] = createSignal("");
  const [secret, setSecret] = createSignal("");
  const [copied, setCopied] = createSignal("");
  const [removing, setRemoving] = createSignal("");
  const task = createTask();

  async function refresh() {
    if (state.latest !== "open") return;
    try {
      setCodes(await invoke<Code[]>("vault_codes"));
      unlocked = true;
    } catch {
      setCodes([]);
      await refetch();
    }
  }
  const timer = setInterval(() => void refresh(), 1000);
  onCleanup(() => clearInterval(timer));

  const change = (action: () => Promise<unknown>) =>
    task.run(async () => {
      setLastUse(Date.now());
      await action();
      await refetch();
      await refresh();
    });

  const lock = () =>
    task.run(async () => {
      await invoke("lock_vault");
      setCodes([]);
      await refetch();
    });

  const unlock = (event: Event) => {
    event.preventDefault();
    void change(async () => {
      if (state.latest === "missing" && password() !== again()) throw new Error("The two passwords are different.");
      const typed = password();
      setPassword("");
      setAgain("");
      await invoke("unlock_vault", { password: typed });
    });
  };

  const addAddress = () =>
    change(async () => {
      await invoke("add_account_address", { address: address() });
      setAddress("");
    });

  const addSecret = () =>
    change(async () => {
      await invoke("add_account", { account: { name: name().trim(), secret: secret(), digits: 6, period: 30, algorithm: "SHA1" } });
      setName("");
      setSecret("");
    });

  const readPicture = () =>
    change(async () => {
      const path = await open({ filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp"] }] });
      if (typeof path !== "string") return;
      const found = await invoke<[string, string][]>("read_codes", await invoke<ArrayBuffer>("open_image", { path }));
      const known = found.find(([, content]) => /^otpauth:\/\//i.test(content));
      if (!known) throw new Error("No account code was found in this picture.");
      await invoke("add_account_address", { address: known[1] });
    });

  async function copy(code: Code) {
    setLastUse(Date.now());
    await navigator.clipboard.writeText(code.code);
    setCopied(code.name);
  }

  return (
    <div class="tool">
      <p>Codes for signing in with two steps. The accounts are encrypted on this computer. A lost password cannot be recovered, so keep the backup codes of your accounts.</p>
      <Switch>
        <Match when={state.latest === "open"}>
          <ul>
            <For each={codes()} fallback={<li>No accounts yet. Add the first one below.</li>}>
              {(code) => (
                <li class="code-row">
                  <span class="path">{code.name}</span>
                  <span class="row">
                    <output class="one-time">{code.code.replace(/(?=(?:...)+$)(?!^)/g, " ")}</output>
                    <span>{code.left} s</span>
                    <button onClick={() => copy(code)}>{copied() === code.name ? "Copied" : "Copy"}</button>
                    <Show when={removing() === code.name} fallback={<button onClick={() => setRemoving(code.name)}>Remove</button>}>
                      <button onClick={() => change(() => invoke("remove_account", { name: code.name }))}>Really remove</button>
                    </Show>
                  </span>
                </li>
              )}
            </For>
          </ul>
          <fieldset disabled={task.busy()}>
            <legend>Add an account</legend>
            <div class="row">
              <button onClick={readPicture}>Read a QR code picture</button>
            </div>
            <label class="field">
              Or paste the address that starts with otpauth
              <input type="text" autocomplete="off" value={address()} onInput={(event) => setAddress(event.target.value)} />
            </label>
            <div class="row">
              <button disabled={!address()} onClick={addAddress}>
                Add address
              </button>
            </div>
            <label class="field">
              Or enter a name
              <input type="text" autocomplete="off" value={name()} onInput={(event) => setName(event.target.value)} />
            </label>
            <label class="field">
              and the secret key
              <input type="password" autocomplete="off" value={secret()} onInput={(event) => setSecret(event.target.value)} />
            </label>
            <div class="row">
              <button disabled={!name() || !secret()} onClick={addSecret}>
                Add key
              </button>
            </div>
          </fieldset>
          <div class="row">
            <button onClick={lock}>Lock now</button>
            <span>Locks by itself after 5 minutes without use.</span>
          </div>
        </Match>
        <Match when={state.latest}>
          <form class="tool" onSubmit={unlock}>
            <label class="field">
              {state.latest === "missing" ? "Choose a password for a new vault, at least 8 characters" : "Password of the vault"}
              <input type="password" autocomplete="off" value={password()} onInput={(event) => setPassword(event.target.value)} />
            </label>
            <Show when={state.latest === "missing"}>
              <label class="field">
                Repeat the password
                <input type="password" autocomplete="off" value={again()} onInput={(event) => setAgain(event.target.value)} />
              </label>
            </Show>
            <div class="row">
              <button type="submit" class="primary" disabled={task.busy() || !password()}>
                {state.latest === "missing" ? "Create vault" : "Unlock"}
              </button>
            </div>
          </form>
        </Match>
      </Switch>
      {task.alert()}
    </div>
  );
}
