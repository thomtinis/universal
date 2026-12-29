import { createSignal } from "solid-js";
import { rememberTool } from "./savedTools";

const [toolId, setToolId] = createSignal<string>();
const [fileToOpen, openFile] = createSignal<string>();
const [handedOver, setHandedOver] = createSignal<string[]>([]);
export { fileToOpen, openFile, toolId };

export function openTool(id: string, paths: string[] = []) {
  rememberTool(id);
  setHandedOver(paths);
  setToolId(id);
}

export const closeTool = () => setToolId(undefined);

export function takeHandedOver() {
  const paths = handedOver();
  setHandedOver([]);
  return paths;
}
