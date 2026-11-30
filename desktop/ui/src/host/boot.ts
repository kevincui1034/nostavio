// How this page was started: inside the Tauri window (live or `--demo`), or in a plain browser
// (always the mock). The window's Rust side writes `window.__NOSTAVIO__` before any script runs;
// the browser demo reads `?demo` and the state flags from the query string
// (`http://localhost:1420/?demo&state=sandbox&needs=budget,consent#/deck`). The window also
// names the system it runs on (`platform`); the browser demo takes `?platform=macos` instead
// (host/platform.ts).

import { platformFrom, type Platform } from "./platform";

type Boot = {
  demo: boolean;
  label: string;
  route: string | null;
  flags: Record<string, string>;
  /** `windows`, `macos` or `linux` (the macOS port; absent from an older window). */
  platform?: string;
};

declare global {
  interface Window {
    __NOSTAVIO__?: Boot;
    __TAURI_INTERNALS__?: unknown;
  }
}

function read(): Omit<Boot, "platform"> & { tauri: boolean; platform: Platform } {
  const injected = typeof window !== "undefined" ? window.__NOSTAVIO__ : undefined;
  const tauri = typeof window !== "undefined" && window.__TAURI_INTERNALS__ !== undefined;
  const query = typeof window !== "undefined" ? new URLSearchParams(window.location.search) : new URLSearchParams();
  const flags: Record<string, string> = { ...(injected?.flags ?? {}) };
  query.forEach((value, key) => {
    if (key !== "demo") flags[key] = value;
  });
  return {
    tauri,
    // Without Tauri there is no host to reach: the browser always runs the mock.
    demo: !tauri || injected?.demo === true || query.has("demo"),
    label: injected?.label ?? "main",
    route: injected?.route ?? null,
    flags,
    // Inside the window its own word only; the flag is for the browser demo.
    platform: platformFrom(injected?.platform, tauri ? undefined : flags.platform),
  };
}

export const boot = read();

/** A demo state flag (`?state=sandbox`, `--state sandbox`); `undefined` when absent. */
export function flag(name: string): string | undefined {
  return boot.flags[name];
}

/** A comma-separated flag as a list (`needs=budget,consent`). */
export function flagList(name: string): string[] {
  return (boot.flags[name] ?? "")
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
}
