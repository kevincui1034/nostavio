// The window's own frame (round 4, D16): the main and takeover windows are frameless, so the
// page draws minimise, maximise or restore and close, and follows the maximised state. These are
// the only window calls the page makes, each granted by `nv-shell/capabilities/frame.json`.
// Inside the Tauri window only (live or `--demo`); a plain browser has no frame to draw, and
// nothing here imports or calls Tauri there.

import { boot } from "./boot";
import { asPlatform, frameKindFor, type FrameKind } from "./platform";

export type FrameWindow = {
  minimize(): Promise<void>;
  toggleMaximize(): Promise<void>;
  close(): Promise<void>;
  isMaximized(): Promise<boolean>;
  /** `fn` after every resize and every focus change (the maximised state may have moved). */
  onChange(fn: () => void): () => void;
};

/** Does the page run inside the Tauri window (its frame calls and drag regions work)? */
export function hasFrame(): boolean {
  return boot.tauri;
}

/**
 * How this window's frame is laid out (host/platform.ts): the drawn controls (Windows, Linux),
 * the native traffic lights (macOS), or none (a plain browser). The browser demo's `?platform=`
 * lays the bars out as the window would, with inert controls.
 */
export function frameKind(): FrameKind {
  return frameKindFor(boot.tauri, boot.platform, asPlatform(boot.flags.platform) !== null);
}

let current: Promise<FrameWindow> | null = null;

/** The current window's frame calls; `null` in a plain browser (nothing is imported there). */
export function frameWindow(): Promise<FrameWindow> | null {
  if (!hasFrame()) return null;
  current ??= import("@tauri-apps/api/window").then(({ getCurrentWindow }) => {
    const win = getCurrentWindow();
    return {
      minimize: () => win.minimize(),
      toggleMaximize: () => win.toggleMaximize(),
      close: () => win.close(),
      isMaximized: () => win.isMaximized(),
      onChange(fn) {
        const offs: (() => void)[] = [];
        let gone = false;
        const keep = (p: Promise<() => void>) =>
          void p.then(
            (off) => (gone ? off() : offs.push(off)),
            () => {},
          );
        keep(win.onResized(() => fn()));
        keep(win.onFocusChanged(() => fn()));
        return () => {
          gone = true;
          offs.splice(0).forEach((off) => off());
        };
      },
    };
  });
  return current;
}
