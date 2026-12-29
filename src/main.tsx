import { getCurrentWindow } from "@tauri-apps/api/window";
import { invoke } from "@tauri-apps/api/core";
import { render } from "solid-js/web";
import { App } from "./App";
import { runCommand } from "./commandLine";
import { openFile } from "./navigation";
import { Overlay } from "./Overlays";
import "./main.css";
import { applyTheme, theme } from "./theme";

const root = document.getElementById("root")!;
const { label } = getCurrentWindow();
const launch = label === "main" ? await invoke<{ command: string[] | null; open: string | null }>("launch_request") : undefined;
if (launch?.command) {
  await runCommand(launch.command);
} else if (launch) {
  if (launch.open) openFile(launch.open);
  applyTheme(theme());
  render(() => <App />, root);
} else {
  document.title = label;
  document.documentElement.classList.add("overlay");
  document.documentElement.dataset.theme = theme();
  render(() => <Overlay label={label} />, root);
}
