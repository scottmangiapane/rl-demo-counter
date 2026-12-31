import { defineConfig } from "vite";

export default defineConfig({
  root: "src",
  clearScreen: false,
  server: { port: 5183, strictPort: true, fs: { allow: [".."] } },
  build: {
    outDir: "../dist",
    emptyOutDir: true,
    target: "chrome111",
    rollupOptions: { input: ["src/settings.html", "src/overlay.html"] },
  },
});
