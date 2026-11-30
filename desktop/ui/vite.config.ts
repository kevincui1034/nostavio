import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";
import { xtermFreezeSafe } from "./xterm-freeze";

// Vite for the Tauri window (and the browser demo at http://localhost:1420/?demo).
export default defineConfig({
  // xtermFreezeSafe: xterm's one write to Object.prototype.toString, made safe under Tauri's
  // freezePrototype (see xterm-freeze.ts).
  plugins: [react(), xtermFreezeSafe()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: "localhost",
    watch: { ignored: ["**/src-tauri/**", "**/target/**"] },
  },
  // Served as-is in dev, so the plugin's transform reaches it (pre-bundled deps skip plugins).
  optimizeDeps: { exclude: ["@xterm/xterm"] },
  build: {
    target: "es2022",
    outDir: "dist",
    emptyOutDir: true,
    sourcemap: false,
    // The fonts are a few hundred kB; keep them as files, not inlined.
    assetsInlineLimit: 0,
  },
  css: {
    modules: { localsConvention: "camelCaseOnly" },
  },
  test: {
    environment: "node",
    include: ["src/**/*.test.ts"],
  },
});
