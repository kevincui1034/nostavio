// The field (spec §6.2): every matched job a dot on one flat canvas, in the chart's line
// language. x = age, newest at left, 30 days at the right edge (older ones stack there);
// y = score, with faint bands for the four fit tiers. Saved = cobalt, on the deck = ink ring,
// the rest ink at 55%; outside the posted window the dots dim. Hover grows a dot and shows a
// small glass label (role, company); a click opens the job.
//
// Drawn once per data change and on resize, at the device pixel ratio, on a base canvas; the
// hovered dot is drawn on a second canvas above it, so a hover repaints one dot, never the field.
// No animation loop. Keyboard users reach the same jobs through the list: the canvas is
// aria-hidden and a text summary sits beside it.

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent } from "react";
import type { JobCard, JobPoint } from "../host/gen";
import { cx } from "../theme/parts";
import styles from "./field.module.css";

/** Scores where the fit tiers begin (2, 3, 4); below the first is fit 1. */
export const FIT_FLOORS = [35, 55, 75] as const;
export { POINTS_CAP, fieldSummary, scoresReady } from "./field.logic";
/** The x axis ends here; older jobs stack at the right edge. */
export const FIELD_DAYS = 30;

const PAD = { left: 46, right: 22, top: 14, bottom: 30 };
const STACK = 10; // px: the column at the right edge for jobs older than 30 days
const CELL = 12; // px: hit-test grid

export type Placed = { x: number; y: number; i: number };

function keyHash(key: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < key.length; i++) {
    h ^= key.charCodeAt(i);
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h;
}

/** Where a point lands in a plot `w` by `h` (CSS px), with a small stable jitter. */
export function place(p: JobPoint, w: number, h: number): { x: number; y: number } {
  const plotW = Math.max(10, w - PAD.left - PAD.right - STACK);
  const plotH = Math.max(10, h - PAD.top - PAD.bottom);
  const j = keyHash(p.key);
  const jx = ((j & 0xff) / 255 - 0.5) * 2.4;
  const jy = (((j >>> 8) & 0xff) / 255 - 0.5) * 2.4;
  const old = p.ageDays > FIELD_DAYS;
  const x = old ? PAD.left + plotW + STACK / 2 + jx * 1.6 : PAD.left + (Math.max(0, p.ageDays) / FIELD_DAYS) * plotW + jx;
  const y = PAD.top + (1 - Math.max(0, Math.min(100, p.score)) / 100) * plotH + jy;
  return { x, y };
}

type Colours = { ink: string; inkSoft: string; muted: string; cobalt: string; paper: string; line: string; lineStrong: string; mono: string };

function colours(el: Element): Colours {
  const s = getComputedStyle(el);
  const v = (name: string) => s.getPropertyValue(name).trim();
  return {
    ink: v("--ink"),
    inkSoft: v("--ink-soft"),
    muted: v("--ink-muted"),
    cobalt: v("--cobalt"),
    paper: v("--paper"),
    line: v("--line"),
    lineStrong: v("--line-strong"),
    mono: v("--font-mono") || "monospace",
  };
}

const onDeck = (s: JobPoint["state"]) => s === "added" || s === "applied";

function drawFrame(g: CanvasRenderingContext2D, w: number, h: number, c: Colours) {
  const plotW = w - PAD.left - PAD.right - STACK;
  const plotH = h - PAD.top - PAD.bottom;
  const yOf = (score: number) => PAD.top + (1 - score / 100) * plotH;
  // Fit bands: the 4th and 2nd tiers washed, the others clear; hairline floors.
  const floors = [0, ...FIT_FLOORS, 100];
  for (let t = 0; t < 4; t++) {
    const top = yOf(floors[t + 1]);
    const bottom = yOf(floors[t]);
    if (t % 2 === 1) {
      g.globalAlpha = 0.035;
      g.fillStyle = c.ink;
      g.fillRect(PAD.left, top, plotW + STACK, bottom - top);
    }
    // The tier's fit bars at the left edge.
    const mid = (top + bottom) / 2;
    for (let b = 0; b < 4; b++) {
      g.globalAlpha = b <= t ? 0.8 : 0.18;
      g.fillStyle = c.cobalt;
      g.fillRect(PAD.left - 26 + b * 5, mid - 4, 3, 8);
    }
  }
  g.globalAlpha = 1;
  g.strokeStyle = c.line;
  g.lineWidth = 1;
  g.setLineDash([2, 4]);
  for (const f of FIT_FLOORS) {
    const y = Math.round(yOf(f)) + 0.5;
    g.beginPath();
    g.moveTo(PAD.left, y);
    g.lineTo(PAD.left + plotW + STACK, y);
    g.stroke();
  }
  // Day ticks.
  for (const d of [7, 14, 21]) {
    const x = Math.round(PAD.left + (d / FIELD_DAYS) * plotW) + 0.5;
    g.beginPath();
    g.moveTo(x, PAD.top);
    g.lineTo(x, PAD.top + plotH);
    g.stroke();
  }
  g.setLineDash([]);
  // Axes: hairlines.
  g.strokeStyle = c.lineStrong;
  g.beginPath();
  g.moveTo(PAD.left + 0.5, PAD.top);
  g.lineTo(PAD.left + 0.5, PAD.top + plotH + 0.5);
  g.lineTo(PAD.left + plotW + STACK, PAD.top + plotH + 0.5);
  g.stroke();
  // The 30-day edge.
  g.beginPath();
  g.moveTo(PAD.left + plotW + 0.5, PAD.top + plotH - 4);
  g.lineTo(PAD.left + plotW + 0.5, PAD.top + plotH + 4);
  g.stroke();
  // Mono axis words.
  g.font = `400 9.5px ${c.mono}`;
  // Mono caps with the labels' tracking (ignored where the canvas has no letter spacing).
  (g as CanvasRenderingContext2D & { letterSpacing?: string }).letterSpacing = "1.4px";
  g.fillStyle = c.inkSoft;
  g.textBaseline = "top";
  const word = (text: string, x: number, y: number, align: CanvasTextAlign) => {
    g.textAlign = align;
    g.fillText(text, x, y);
  };
  word("NEWER", PAD.left, PAD.top + plotH + 9, "left");
  word("OLDER", PAD.left + plotW + STACK, PAD.top + plotH + 9, "right");
  g.fillStyle = c.muted;
  for (const d of [7, 14, 21]) word(`${d}D`, PAD.left + (d / FIELD_DAYS) * plotW, PAD.top + plotH + 9, "center");
  g.fillStyle = c.inkSoft;
  word("FIT", PAD.left - 26, PAD.top - 2, "left");
}

function drawDots(g: CanvasRenderingContext2D, pts: JobPoint[], at: { x: number; y: number }[], within: number | null, c: Colours) {
  const r = pts.length > 3000 ? 2.1 : pts.length > 800 ? 2.6 : 3.1;
  const inWindow = (p: JobPoint) => within === null || p.ageDays <= within;
  const pass = (filter: (p: JobPoint) => boolean, colour: string, alpha: number, ring: boolean) => {
    g.beginPath();
    let any = false;
    for (let i = 0; i < pts.length; i++) {
      const p = pts[i];
      if (!filter(p)) continue;
      any = true;
      const { x, y } = at[i];
      g.moveTo(x + (ring ? r + 0.9 : r), y);
      g.arc(x, y, ring ? r + 0.9 : r, 0, Math.PI * 2);
    }
    if (!any) return;
    g.globalAlpha = alpha;
    if (ring) {
      g.fillStyle = c.paper;
      g.fill();
      g.strokeStyle = colour;
      g.lineWidth = 1.3;
      g.stroke();
    } else {
      g.fillStyle = colour;
      g.fill();
    }
  };
  const plain = (p: JobPoint) => p.state !== "saved" && !onDeck(p.state);
  // Out of the posted window: faint, underneath.
  pass((p) => !inWindow(p), c.ink, 0.13, false);
  pass((p) => inWindow(p) && plain(p) && p.state !== "hidden", c.ink, 0.55, false);
  pass((p) => inWindow(p) && p.state === "hidden", c.muted, 0.35, false);
  pass((p) => inWindow(p) && onDeck(p.state), c.ink, 0.9, true);
  pass((p) => inWindow(p) && p.state === "saved", c.cobalt, 1, false);
  g.globalAlpha = 1;
}

export type FieldProps = {
  points: JobPoint[] | null;
  /** The posted window (days): older dots dim. */
  within: number | null;
  /** The card for a key (the hover label), if this page has it. */
  find: (key: string) => JobCard | null;
  /** Ask for a card this page does not have yet. */
  want: (key: string) => void;
  /** Re-render the label when looked-up cards arrive. */
  version: number;
  onOpen: (key: string) => void;
  className?: string;
};

export function Field({ points, within, find, want, version, onOpen, className }: FieldProps) {
  const boxRef = useRef<HTMLDivElement>(null);
  const baseRef = useRef<HTMLCanvasElement>(null);
  const topRef = useRef<HTMLCanvasElement>(null);
  const placed = useRef<{ at: { x: number; y: number }[]; grid: Map<number, number[]>; cols: number; c: Colours | null }>({ at: [], grid: new Map(), cols: 1, c: null });
  const [size, setSize] = useState<{ w: number; h: number } | null>(null);
  // The axis words are drawn in the mono face: draw again once the fonts have loaded.
  const [fonts, setFonts] = useState(0);
  useEffect(() => {
    let live = true;
    void document.fonts?.ready.then(() => live && setFonts((n) => n + 1));
    return () => {
      live = false;
    };
  }, []);
  const [hover, setHover] = useState<{ i: number; key: string; x: number; y: number } | null>(null);
  const frame = useRef(0);
  const lastMove = useRef<{ x: number; y: number } | null>(null);

  useEffect(() => {
    const box = boxRef.current;
    if (!box) return;
    const observer = new ResizeObserver(() => {
      const r = box.getBoundingClientRect();
      setSize((s) => (s && s.w === Math.round(r.width) && s.h === Math.round(r.height) ? s : { w: Math.round(r.width), h: Math.round(r.height) }));
    });
    observer.observe(box);
    return () => observer.disconnect();
  }, []);

  // The base: frame and every dot, once per data change or size.
  useLayoutEffect(() => {
    const base = baseRef.current;
    const top = topRef.current;
    const box = boxRef.current;
    if (!base || !top || !box || !size) return;
    const dpr = window.devicePixelRatio || 1;
    for (const cv of [base, top]) {
      cv.width = Math.round(size.w * dpr);
      cv.height = Math.round(size.h * dpr);
      cv.style.width = `${size.w}px`;
      cv.style.height = `${size.h}px`;
    }
    const g = base.getContext("2d");
    if (!g) return;
    const c = colours(box);
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, size.w, size.h);
    drawFrame(g, size.w, size.h, c);
    const pts = points ?? [];
    const at = pts.map((p) => place(p, size.w, size.h));
    drawDots(g, pts, at, within, c);
    // Hit-test grid.
    const cols = Math.ceil(size.w / CELL) + 1;
    const grid = new Map<number, number[]>();
    at.forEach(({ x, y }, i) => {
      const cell = Math.floor(y / CELL) * cols + Math.floor(x / CELL);
      const list = grid.get(cell);
      if (list) list.push(i);
      else grid.set(cell, [i]);
    });
    placed.current = { at, grid, cols, c };
    top.getContext("2d")?.clearRect(0, 0, top.width, top.height);
  }, [points, within, size, fonts]);

  // A data change drops the hover (its dot may be gone).
  const [seenPoints, setSeenPoints] = useState(points);
  if (seenPoints !== points) {
    setSeenPoints(points);
    if (hover) setHover(null);
  }

  // The hovered dot: one dot on the top canvas.
  useLayoutEffect(() => {
    const top = topRef.current;
    const g = top?.getContext("2d");
    const { at, c } = placed.current;
    if (!top || !g || !c) return;
    const dpr = window.devicePixelRatio || 1;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, top.width / dpr, top.height / dpr);
    if (!hover || !points?.[hover.i]) return;
    const p = points[hover.i];
    const { x, y } = at[hover.i];
    g.beginPath();
    g.arc(x, y, 9, 0, Math.PI * 2);
    g.globalAlpha = 0.14;
    g.fillStyle = p.state === "saved" ? c.cobalt : c.ink;
    g.fill();
    g.globalAlpha = 1;
    g.beginPath();
    g.arc(x, y, 5, 0, Math.PI * 2);
    g.fillStyle = onDeck(p.state) ? c.paper : p.state === "saved" ? c.cobalt : c.ink;
    g.fill();
    g.lineWidth = 1.5;
    g.strokeStyle = onDeck(p.state) ? c.ink : c.paper;
    g.stroke();
  }, [hover, points]);

  const nearest = useCallback(
    (x: number, y: number): number => {
      const { at, grid, cols } = placed.current;
      const cx0 = Math.floor(x / CELL);
      const cy0 = Math.floor(y / CELL);
      let best = -1;
      let bestD = 9 * 9;
      for (let dy = -1; dy <= 1; dy++) {
        for (let dx = -1; dx <= 1; dx++) {
          for (const i of grid.get((cy0 + dy) * cols + (cx0 + dx)) ?? []) {
            const d = (at[i].x - x) ** 2 + (at[i].y - y) ** 2;
            if (d < bestD) {
              bestD = d;
              best = i;
            }
          }
        }
      }
      return best;
    },
    [],
  );

  const onMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    const r = event.currentTarget.getBoundingClientRect();
    lastMove.current = { x: event.clientX - r.left, y: event.clientY - r.top };
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      const m = lastMove.current;
      if (!m || !points) return;
      const i = nearest(m.x, m.y);
      if (i < 0) {
        setHover(null);
        return;
      }
      const at = placed.current.at[i];
      setHover((h) => (h && h.i === i ? h : { i, key: points[i].key, x: at.x, y: at.y }));
    });
  };

  useEffect(() => () => cancelAnimationFrame(frame.current), []);

  const hoverKey = hover?.key ?? null;
  useEffect(() => {
    if (hoverKey) want(hoverKey);
  }, [hoverKey, want]);
  const card = hoverKey ? find(hoverKey) : null;
  void version;
  const flip = hover && size ? hover.x > size.w * 0.62 : false;

  return (
    <div
      ref={boxRef}
      className={cx(styles.field, className)}
      data-hover={hover ? "" : undefined}
      onPointerMove={onMove}
      onPointerLeave={() => setHover(null)}
      onClick={() => hover && onOpen(hover.key)}
    >
      <canvas ref={baseRef} className={styles.canvas} aria-hidden="true" />
      <canvas ref={topRef} className={styles.canvas} aria-hidden="true" />
      {hover && (
        <div
          className={styles.label}
          data-flip={flip ? "" : undefined}
          style={{ transform: `translate3d(${Math.round(hover.x)}px, ${Math.round(hover.y)}px, 0)` } as CSSProperties}
          aria-hidden="true"
        >
          <span className={styles.labelInner}>
            <span className={styles.labelRole}>{card?.role ?? "…"}</span>
            <span className={styles.labelCompany}>{card ? [card.company, card.location].filter(Boolean).join(" · ") : ""}</span>
          </span>
        </div>
      )}
    </div>
  );
}
