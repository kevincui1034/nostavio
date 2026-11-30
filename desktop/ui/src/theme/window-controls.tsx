// The three window controls at the far right of a frameless window's bar (round 4, D16):
// minimise, maximise or restore (its glyph follows the window), close. 46px wide, the full
// height of the bar, hairline glyphs; hover is a faint ink wash, and only close fills (a muted
// red). Real buttons with names and no tooltips, last in the bar's tab order. Drawn only where
// the page draws the frame (`frameKind()` is `drawn`: the Tauri window on Windows and Linux, or
// the browser demo with `?platform=windows`, where they are inert); on macOS the system's
// traffic lights stand in for them. In a browser nothing here calls Tauri.

import { useEffect, useState } from "react";
import { frameKind, frameWindow, hasFrame, type FrameWindow } from "../host/window-frame";
import { controlsFor, followMaximised, type ControlId } from "./window-controls.logic";
import styles from "./window-controls.module.css";

/** 10 × 10 glyphs on the pixel grid, 1px strokes with round caps (the app's line, thinned). */
function Glyph({ id }: { id: ControlId }) {
  return (
    <svg className={styles.glyph} width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true" focusable="false">
      {id === "minimise" && <path d="M0.5 5h9" />}
      {id === "maximise" && <rect x="0.5" y="0.5" width="9" height="9" rx="1.5" />}
      {id === "restore" && (
        <>
          <rect x="0.5" y="2.5" width="7" height="7" rx="1.25" />
          <path d="M2.5 0.5h5.75a1.25 1.25 0 0 1 1.25 1.25V7.5" />
        </>
      )}
      {id === "close" && <path d="M0.75 0.75l8.5 8.5M9.25 0.75l-8.5 8.5" />}
    </svg>
  );
}

function Controls({ onClose }: { onClose?: () => void }) {
  const [win, setWin] = useState<FrameWindow | null>(null);
  const [maximised, setMaximised] = useState(false);

  useEffect(() => {
    let off: (() => void) | null = null;
    let gone = false;
    void frameWindow()?.then((w) => {
      if (gone) return;
      setWin(w);
      off = followMaximised(w, setMaximised);
    });
    return () => {
      gone = true;
      off?.();
    };
  }, []);

  const press = (id: ControlId) => {
    if (!win) return;
    if (id === "minimise") void win.minimize().catch(() => {});
    else if (id === "close") {
      if (onClose) onClose();
      else void win.close().catch(() => {});
    } else {
      // The glyph turns at once; the resize event confirms it (or puts it back).
      setMaximised(id === "maximise");
      void win.toggleMaximize().catch(() => {});
    }
  };

  return (
    <div className={styles.controls} data-tauri-drag-region="false">
      {controlsFor(maximised).map((c) => (
        <button
          key={c.id === "restore" ? "maximise" : c.id}
          type="button"
          className={styles.control}
          data-control={c.id}
          aria-label={c.label}
          onClick={() => press(c.id)}
          // A double click on a control is two presses, never a drag-region double click.
          onDoubleClick={(e) => e.stopPropagation()}
        >
          <Glyph id={c.id} />
        </button>
      ))}
    </div>
  );
}

/**
 * `onClose` replaces the plain close (the takeover hands back first). Nothing is drawn outside
 * the Tauri window (except the browser demo's `?platform=`) nor on macOS.
 */
export function WindowControls({ onClose }: { onClose?: () => void }) {
  return frameKind() === "drawn" ? <Controls onClose={onClose} /> : null;
}

/** `data-frame` for a window's bar: `drawn` or `native` (macOS), absent in a plain browser. */
export function frameAttr(): { "data-frame"?: "drawn" | "native" } {
  const kind = frameKind();
  return kind === "none" ? {} : { "data-frame": kind };
}

/** `data-tauri-drag-region="deep"` for a bar inside the Tauri window, nothing in a browser. */
export function dragRegion(): { "data-tauri-drag-region"?: string } {
  return hasFrame() ? { "data-tauri-drag-region": "deep" } : {};
}
