// The window controls' state (round 4, D16), pure: which glyph and name the middle control
// shows, and keeping the maximised state in step with the window. Tested in
// window-controls.test.ts with a fake window.

import type { FrameWindow } from "../host/window-frame";

export type ControlId = "minimise" | "maximise" | "restore" | "close";

/** The three controls, left to right; the middle one follows the window's state. */
export function controlsFor(maximised: boolean): { id: ControlId; label: string }[] {
  return [
    { id: "minimise", label: "Minimise" },
    maximised ? { id: "restore", label: "Restore" } : { id: "maximise", label: "Maximise" },
    { id: "close", label: "Close" },
  ];
}

/**
 * Asks the window whether it is maximised now, after every resize and every focus change, and
 * hands each answer to `set`. An answer that arrives after a newer question was asked is
 * dropped, so a slow reply never puts back an old state. Returns the stop function.
 */
export function followMaximised(win: Pick<FrameWindow, "isMaximized" | "onChange">, set: (maximised: boolean) => void): () => void {
  let asked = 0;
  let stopped = false;
  const ask = () => {
    const n = ++asked;
    win.isMaximized().then(
      (m) => {
        if (!stopped && n === asked) set(m);
      },
      () => {},
    );
  };
  ask();
  const off = win.onChange(ask);
  return () => {
    stopped = true;
    off();
  };
}
