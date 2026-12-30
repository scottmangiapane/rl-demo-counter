import { resolve } from "node:path";
import { defineConfig } from "vite";

export default defineConfig({
  root: "src",
  clearScreen: false,
  server: { port: 5183, strictPort: true },
  build: {
    outDir: "../dist",
    emptyOutDir: true,
    target: "chrome110",
    rollupOptions: {
      input: {
        index: resolve(import.meta.dirname, "src/index.html"),
        overlay: resolve(import.meta.dirname, "src/overlay.html"),
      },
    },
  },
});
