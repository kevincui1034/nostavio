// Redraw at most once per animation frame (round 5, area G). `chat.item` can arrive many times
// a frame (up to 30 a second from the host, more in a burst after a reconnect); the log shows the
// newest value once per frame, never each one. Also a small probe that records how long each
// frame's chat work takes (read by the measurement script through `window.__chatPerf`).

import { useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { putChatItems } from "../host/store";

/**
 * `value`, but changed at most once per animation frame (the newest wins). The change renders
 * inside the frame's callback (`flushSync`), so it is painted in that same frame.
 */
export function useFrameValue<T>(value: T): T {
  const [shown, setShown] = useState(value);
  const latest = useRef(value);
  const frame = useRef(0);
  useEffect(() => {
    latest.current = value;
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      perfStart();
      flushSync(() => setShown(latest.current));
    });
  }, [value]);
  useEffect(
    () => () => {
      cancelAnimationFrame(frame.current);
      frame.current = 0;
    },
    [],
  );
  return shown;
}

/* ------------------------------------------------------------------ */
/* Probe (measurement only; costs one array push per frame)           */
/* ------------------------------------------------------------------ */

type Probe = { on: boolean; frames: number[]; mark: number };

const probe: Probe = { on: false, frames: [], mark: 0 };

/** The dev server, or the browser demo opened with `?demo&perf` (to measure the production build). */
const measuring = typeof window !== "undefined" && (import.meta.env?.DEV || (/[?&]demo\b/.test(window.location.search) && /[?&]perf\b/.test(window.location.search)));

if (measuring) {
  // For the measurement script only: the probe, and a way to feed items as the host would.
  const w = window as unknown as { __chatPerf?: Probe; __chatFeed?: typeof putChatItems };
  w.__chatPerf = probe;
  w.__chatFeed = putChatItems;
}

/** Call when a frame's chat render starts. */
export function perfStart(): void {
  if (probe.on) probe.mark = performance.now();
}

/** Call after the frame's commit; `layout` forces its layout (only while measuring). */
export function perfEnd(layout?: () => unknown): void {
  if (probe.on && probe.mark) {
    layout?.();
    probe.frames.push(performance.now() - probe.mark);
    probe.mark = 0;
  }
}
