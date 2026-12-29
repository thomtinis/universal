import type { Files, FormTool, Output, Values } from "./tools/tool.ts";

const DEFAULT_SECONDS = 10;

type Reply = { output?: string | Output; error?: string };

export function createRunner(tool: FormTool) {
  let worker: Worker | undefined;
  let stopCurrent: (() => void) | undefined;

  function reset() {
    worker?.terminate();
    worker = undefined;
  }

  function runInWorker(values: Values, files: Files) {
    stopCurrent?.();
    worker ??= new Worker(new URL("./tools/worker.ts", import.meta.url), { type: "module" });
    const active = worker;
    return new Promise<string | Output>((resolve, reject) => {
      const seconds = tool.seconds ?? DEFAULT_SECONDS;
      const finish = (settle: () => void, stop = false) => {
        clearTimeout(timer);
        stopCurrent = undefined;
        if (stop) reset();
        settle();
      };
      const timer = setTimeout(() => finish(() => reject(new Error(`Stopped after ${seconds} seconds.`)), true), seconds * 1000);
      stopCurrent = () => finish(() => reject(new Error("Replaced by a newer run.")), true);
      active.onerror = (event) => finish(() => reject(new Error(event.message || "The tool failed.")), true);
      active.onmessage = ({ data }: MessageEvent<Reply>) =>
        finish(() => (data.error === undefined ? resolve(data.output!) : reject(new Error(data.error))));
      active.postMessage({ id: tool.id, values, files });
    });
  }

  return {
    run: async (values: Values, files: Files): Promise<Output> => {
      const output = await (tool.needsPage ? tool.run(values, files) : runInWorker(values, files));
      return typeof output === "string" ? { text: output } : output;
    },
    dispose: () => {
      stopCurrent?.();
      reset();
    },
  };
}
