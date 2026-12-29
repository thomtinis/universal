import { formTools } from "./index.ts";
import type { Files, Values } from "./tool.ts";

type Request = { id: string; values: Values; files: Files };

addEventListener("message", async ({ data }: MessageEvent<Request>) => {
  try {
    const tool = formTools.find((candidate) => candidate.id === data.id)!;
    postMessage({ output: await tool.run(data.values, data.files) });
  } catch (error) {
    postMessage({ error: error instanceof Error ? error.message : String(error) });
  }
});
