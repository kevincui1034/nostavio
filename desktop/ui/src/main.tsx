import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./theme/fonts.css";
import "./theme/tokens.css";
import "./theme/surfaces.css";
import { App } from "./app";
import { boot } from "./host/boot";
import { startStore } from "./host/store";
import { watchFound } from "./import/session";
import { startUpdates } from "./host/updates";
import type { Transport } from "./host/transport";
import { startAmbientClock } from "./theme/ambient";
import { ErrorBoundary } from "./shell/error-boundary";

// The takeover window opens on its own route (it travels in the boot script, not the URL).
if (boot.route && !window.location.hash) {
  window.history.replaceState(null, "", `${window.location.pathname}${window.location.search}${boot.route}`);
}

// The browser (and `nostavio --demo`) runs the mock; the window runs the Rust bridge.
const transport: Transport = boot.demo
  ? (await import("./host/mock")).mockTransport()
  : (await import("./host/tauri")).tauriTransport();

void startStore(transport);
// Web view: the main window takes the projects the host found on GitHub into the import review
// (never the takeover window).
if (!boot.route?.startsWith("#/takeover")) watchFound();
// This window's own updates (the main window only; the shell's updater, or the demo's mock).
void startUpdates();
// Looping ambient animations (`ambient…` keyframes) advance on one shared 30 Hz clock.
startAmbientClock();

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      {/* The last resort: anything the views' own boundaries (shell.tsx) did not catch. */}
      <ErrorBoundary scope="window">
        <App />
      </ErrorBoundary>
    </StrictMode>,
  );
}
