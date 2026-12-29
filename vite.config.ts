import { defineConfig } from "vite";
import solid from "vite-plugin-solid";

export default defineConfig({
  plugins: [solid()],
  worker: { format: "es" },
  build: { chunkSizeWarningLimit: 1500 },
  server: { strictPort: true, watch: { ignored: ["**/src-tauri/**", "**/target/**"] } },
});
