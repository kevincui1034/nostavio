// The approach chart (forked from the website; onward-dashboard-design §6). Owned by area 1.
// Window changes: queued planes wait just outside the rim (r = 485), hollow, still; `Check it`
// planes hold like needs-you with a `?`; sent planes park in rings around the pad; past 16
// planes only needs-you (and the hovered or selected) plane keeps a text tag and the planes
// shrink (chart-layout.ts). Markers are memoised on plain values, so the once-a-second clock
// re-renders nothing that did not change.
//
// The approach chart: a compass disc lying in space, seen at an angle, with folded
// paper darts flying inward as each application progresses. Real CSS 3D:
//
//   .root (perspective)  ›  .camera (parallax, backdrop pull-back)  ›  .tilt (scale --k, rotateX 62°)
//     ›  .disc (rotateZ spin)  ›  .spoke (rotateZ bearing)  ›  .marker (translateY −r)  ›  leaves
//
// Nothing between .root and the leaves carries overflow / opacity / filter / clip / mask, which would
// flatten the 3D, and no composited leaf carries a clip-path or mask itself (each would become a
// masked render surface, redrawn every frame): shapes are cut inside the leaf. Fades and dims live
// on the leaves (or the root). Every per-frame value is a plain transform / rotate / opacity
// declaration written from one rAF loop that only runs while something moves; the slow idle spin
// and every looping ambient animation (bob, pings, trails, comet) share the 30 Hz ambient clock
// (theme/ambient.ts), which also stops them while the window is not focused.

import { memo, useEffect, useId, useMemo, useRef, useState, type CSSProperties } from "react";
import { onAmbientTick, refreshAmbient } from "../theme/ambient";
import { CHECK_LABEL, Icon, ProgressGlyph, STATUS_LABEL } from "../theme/parts";
import { PAD, RIM, SPAN, densityOf, keepsAmbient, keepsTagAmbient, layoutChart, namedNeeds, showsText, type Slot } from "./chart-layout";
import type { ChartProps } from "./contracts";
import { STAGES, matchesFilter, type DeckApp as Application, type Status } from "./model";
import type { Outcome } from "../host/gen";
import styles from "./chart.module.css";

/* ------------------------------------------------------------------ */
/* Geometry                                                           */
/* ------------------------------------------------------------------ */

const TILT = 62; // deg, matches .tilt
const PERSPECTIVE = 1400; // px, matches .root
const ORIGIN_Y = 0.28; // perspective-origin y, matches .root

const DEG_PER_PX = 0.35;
/** The idle spin rides the shared ambient clock (30 frames a second; 1.5°/s moves the rim about a quarter pixel each). */
const IDLE_DEG_PER_S = 1.5;
const IDLE_DELAY = 2500;
const FRICTION = 0.94;
const BACKDROP_MS = 900;
const CLICK_SLOP = 5;
const START_SPIN = -24;

const D2R = Math.PI / 180;

/**
 * A stem's and a tag's opacity at a depth (0 at the back rim, 1 at the front): fainter towards the
 * back, full when active (`--nv-lit`), veiled when dimmed (`--nv-veil`). Those two transition in
 * CSS (chart.module.css); the depth step never does.
 */
function depthOpacity(depth: number) {
  return `calc(var(--nv-veil) * (var(--nv-lit) + (1 - var(--nv-lit)) * ${(0.55 + 0.45 * depth).toFixed(3)}))`;
}

/** Stable 0..7 per id, so bob phases don't shuffle when a launch reorders the list. */
function phase(id: string) {
  let h = 0;
  for (let i = 0; i < id.length; i++) h = (h * 31 + id.charCodeAt(i)) >>> 0;
  return h % 8;
}

/** Screen position of a disc-local point for a given fit. */
function project(k: number, ay: number, w: number, h: number, x: number, y: number) {
  const c = Math.cos(TILT * D2R);
  const s = Math.sin(TILT * D2R);
  const X = k * x;
  const Y = k * y * c;
  const Z = k * y * s;
  const f = PERSPECTIVE / (PERSPECTIVE - Z);
  const ox = w / 2;
  const oy = h * ORIGIN_Y;
  return [ox + (w / 2 + X - ox) * f, oy + (ay + Y - oy) * f] as const;
}

function extent(k: number, ay: number, w: number, h: number) {
  let l = Infinity;
  let r = -Infinity;
  let t = Infinity;
  let b = -Infinity;
  for (let a = 0; a < 360; a += 6) {
    // 490: the rim ticks, and the queued planes waiting at 485.
    const [sx, sy] = project(k, ay, w, h, 490 * Math.sin(a * D2R), -490 * Math.cos(a * D2R));
    l = Math.min(l, sx);
    r = Math.max(r, sx);
    t = Math.min(t, sy);
    b = Math.max(b, sy);
  }
  return { l, r, t, b };
}

/**
 * Largest --k that keeps the tilted disc (plus the tags standing at its back) inside the stage,
 * and the anchor y that places it in the room left over. `below` is the share of spare height
 * left under the disc (0.5 centres it; phones keep less dead space underneath).
 */
function fit(w: number, h: number, compact: boolean) {
  const side = compact ? 16 : 52; // room for a queued plane's tag at either side
  const top = compact ? 46 : 92; // tags standing at the back rim
  const bottom = compact ? 10 : 44;
  const below = compact ? 0.18 : 0.5;
  let lo = 0.12;
  let hi = 1.05;
  let best = { k: lo, ay: h * 0.56 };
  for (let i = 0; i < 22; i++) {
    const k = (lo + hi) / 2;
    let ay = h * 0.56;
    for (let j = 0; j < 4; j++) {
      const e = extent(k, ay, w, h);
      ay += (top + (h - bottom)) / 2 - (e.t + e.b) / 2;
    }
    const e = extent(k, ay, w, h);
    if (e.t >= top - 0.5 && e.b <= h - bottom + 0.5 && e.l >= side && e.r <= w - side) {
      best = { k, ay };
      lo = k;
    } else {
      hi = k;
    }
  }
  let { ay } = best;
  for (let j = 0; j < 5; j++) {
    const e = extent(best.k, ay, w, h);
    const spare = Math.max(0, h - bottom - top - (e.b - e.t));
    ay += h - bottom - spare * below - e.b;
  }
  return { k: best.k, ay };
}

/* Static SVG paths (module-level, deterministic) */

function ticks(r1: number, r2: number, every: number, major: number, r2Major: number, skipNorth = false) {
  let d = "";
  for (let a = 0; a < 360; a += every) {
    const outer = a % major === 0 && !(skipNorth && a === 0) ? r2Major : r2;
    const sx = Math.sin(a * D2R);
    const cy = -Math.cos(a * D2R);
    d += `M${(500 + r1 * sx).toFixed(2)} ${(500 + r1 * cy).toFixed(2)}L${(500 + outer * sx).toFixed(2)} ${(500 + outer * cy).toFixed(2)}`;
  }
  return d;
}

const RIM_TICKS = ticks(462, 468, 10, 90, 478);
// North keeps a short tick; the `N` itself takes the long tick's place.
const PAD_TICKS = ticks(PAD - 6, PAD - 2, 15, 90, PAD - 14, true);

/*
 * Floor lettering is drawn pre-stretched along y about the centre, so once the disc is tilted
 * the glyphs come out near their true proportions instead of squashed. (Less than 1/cos 62°:
 * the high perspective origin looks down on the front of the disc more steeply than the tilt.)
 * Arcs are authored as ellipses (ry = r / STRETCH) that the stretch turns back into circles.
 */
const STRETCH = 1.62;
const LETTERING = `matrix(1 0 0 ${STRETCH.toFixed(4)} 0 ${(500 * (1 - STRETCH)).toFixed(2)})`;
/** Pre-stretch y for a point that should land at disc y. */
const unstretch = (y: number) => 500 + (y - 500) / STRETCH;

/** An arc at radius r across the front of the disc (left → right), so text on it reads upright. */
function frontArc(r: number, half = 40) {
  const s = Math.sin(half * D2R);
  const c = Math.cos(half * D2R);
  const ry = r / STRETCH;
  return `M${(500 - r * s).toFixed(2)} ${(500 + ry * c).toFixed(2)}A${r} ${ry.toFixed(2)} 0 0 0 ${(500 + r * s).toFixed(2)} ${(500 + ry * c).toFixed(2)}`;
}

const BANDS = STAGES.map((stage, i) => {
  const outer = RIM - i * (SPAN / 4);
  const mid = outer - SPAN / 8;
  return {
    id: stage.id,
    text: `${String(i + 1).padStart(2, "0")} ${stage.label.toUpperCase()}`,
    // baseline sits half a cap-height outward of the band's middle
    d: frontArc(mid + 8),
  };
});

/** `SENT` is painted on the far half of the pad, clear of the parked planes' tags. */
const SENT_Y = unstretch(500 - 34);

/* ------------------------------------------------------------------ */
/* Chart                                                              */
/* ------------------------------------------------------------------ */

type Live = Pick<ChartProps, "apps" | "mode" | "selectedId" | "hoverId" | "onSelect"> & { slots: Map<string, Slot> };
type Api = { sync: () => void };

export function Chart({ apps, filter, selectedId, hoverId, onHover, onSelect, mode, emptyLabel = "NOTHING IN FLIGHT" }: ChartProps) {
  const rootRef = useRef<HTMLDivElement>(null);
  const rippleRef = useRef<HTMLDivElement>(null);
  const apiRef = useRef<Api | null>(null);
  const slots = useMemo(() => layoutChart(apps), [apps]);
  const named = useMemo(() => namedNeeds(apps), [apps]);
  const live = useRef<Live>({ apps, mode, selectedId, hoverId, onSelect, slots });
  const [turned, setTurned] = useState(false);
  const uid = useId();

  /* The imperative engine: fit, drag, inertia, idle spin, parallax, backdrop tween. */
  useEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    // The top bar's compass needle turns with the chart. `--spin` goes only to the small
    // `[data-spin-sink]` around it, never the shell root: a custom property set on the root
    // restyles every element in the window, every frame.
    let sinks: HTMLElement[] = [];
    const spinSinks = () => {
      if (sinks.length === 0 || !sinks[0].isConnected) sinks = Array.from(document.querySelectorAll<HTMLElement>("[data-spin-sink]"));
      return sinks;
    };
    const reduce = window.matchMedia("(prefers-reduced-motion: reduce)");

    let k = 0.6;
    let ay = 0;
    let spin = START_SPIN;
    let written = NaN;
    let vel = 0;
    let lastInteract = -Infinity;
    let tween: { from: number; to: number; t0: number } | null = null;
    let px = 0;
    let py = 0;
    let tx = 0;
    let ty = 0;
    let shownPx = "";
    let shownPy = "";
    let raf = 0;
    let wake = 0;
    let last = 0;
    let dirty = true;
    let markers: HTMLElement[] = [];
    /** Each marker's tag post (it turns against the disc to face the camera), in `markers` order. */
    let posts: (HTMLElement | null)[] = [];
    /** Each marker's stem and tag (they fade towards the back of the disc), and the depth shown. */
    let fades: { els: HTMLElement[]; shown: string }[] = [];
    const disc = root.querySelector<HTMLElement>(`.${styles.disc}`);
    const camera = root.querySelector<HTMLElement>(`.${styles.camera}`);
    let mode: ChartProps["mode"] = "live";
    let selected: string | null = null;
    let statuses: Map<string, Application["status"]> | null = null;
    let hasTurned = false;

    const pointer = {
      id: -1,
      down: false,
      dragging: false,
      x0: 0,
      y0: 0,
      x: 0,
      t: 0,
      sign: 1,
      marker: null as string | null,
    };

    const visible = () => document.visibilityState === "visible";
    const canIdle = () =>
      !reduce.matches && mode === "live" && live.current.hoverId === null && !pointer.down && !tween;

    const write = () => {
      // Per-frame values are written as plain transform / rotate / opacity declarations on the
      // elements that use them, never as custom properties: Blink restyles every descendant of
      // an element whose custom property changed (registered and non-inheriting or not), so a
      // spin written as `--nv-spin` on 120 tag posts restyled 1,500 elements a frame.
      if (spin !== written || dirty) {
        const value = `${spin.toFixed(2)}deg`;
        if (disc) disc.style.transform = `rotateZ(${value})`;
        // The post's own bearing (`--nv-b`, which glides when a sent plane is nudged) stays in CSS.
        const face = `z calc(-1 * var(--nv-b) - ${value})`;
        for (const post of posts) if (post) post.style.rotate = face;
        for (const sink of spinSinks()) sink.style.setProperty("--spin", value);
        written = spin;
        markers.forEach((el, i) => {
          const b = Number(el.dataset.b) || 0;
          const r = Number(el.dataset.r) || RIM;
          // 0 at the back rim, 1 at the front rim.
          const depth = 0.5 - 0.5 * Math.cos((b + spin) * D2R) * (Math.min(r, RIM) / RIM);
          // Steps of 0.02: fades read the same, and a hundred markers restyle far less often.
          const next = (Math.round(depth * 50) / 50).toFixed(2);
          const fade = fades[i];
          if (fade && fade.shown !== next) {
            const opacity = depthOpacity(Number(next));
            for (const f of fade.els) f.style.opacity = opacity;
            fade.shown = next;
          }
        });
      }
      const nextPx = px.toFixed(4);
      const nextPy = py.toFixed(4);
      if (nextPx !== shownPx || nextPy !== shownPy) {
        if (camera) camera.style.transform = `rotateX(${(py * -3).toFixed(3)}deg) rotateY(${(px * 4).toFixed(3)}deg)`;
        shownPx = nextPx;
        shownPy = nextPy;
      }
      dirty = false;
    };

    const schedule = () => {
      if (!raf && visible()) raf = requestAnimationFrame(frame);
    };

    const armWake = (ms: number) => {
      window.clearTimeout(wake);
      wake = window.setTimeout(schedule, ms + 20);
    };

    const frame = (now: number) => {
      raf = 0;
      const dt = last ? Math.min(50, now - last) : 16.667;
      last = now;
      const f = dt / 16.667;
      let moving = false;
      /** Something besides the idle spin moves: frames at the display's rate. */
      let urgent = false;

      if (tween) {
        const t = Math.min(1, (now - tween.t0) / BACKDROP_MS);
        spin = tween.from + (tween.to - tween.from) * (1 - Math.pow(1 - t, 4));
        if (t < 1) moving = urgent = true;
        else tween = null;
      } else if (pointer.dragging) {
        moving = urgent = true; // spin is driven by pointer moves; keep painting while held
      } else if (Math.abs(vel) > 0.01 && !reduce.matches) {
        spin += vel * f;
        vel *= Math.pow(FRICTION, f);
        lastInteract = now;
        moving = urgent = true;
      } else {
        vel = 0;
        if (canIdle()) {
          const wait = lastInteract + IDLE_DELAY - now;
          if (wait <= 0) {
            spin += (IDLE_DEG_PER_S * dt) / 1000;
            moving = true;
          } else {
            armWake(wait);
          }
        }
      }

      const ease = 1 - Math.pow(1 - 0.08, f);
      px += (tx - px) * ease;
      py += (ty - py) * ease;
      if (Math.abs(tx - px) > 0.001 || Math.abs(ty - py) > 0.001) {
        moving = true;
        urgent = true;
      } else {
        px = tx;
        py = ty;
      }

      write();
      if (moving && visible()) {
        // Only the slow idle spin moves: it rides the shared ambient clock, in the same 30 frames a
        // second as the bob and pings (a 240 Hz display would otherwise redraw the whole chart 240
        // times a second for a fraction of a pixel). The clock also stops it while the window is
        // not focused.
        if (urgent) {
          idle(false);
          raf = requestAnimationFrame(frame);
        } else idle(true);
      } else {
        idle(false);
        last = 0;
      }
    };

    let offIdle: (() => void) | null = null;
    const idle = (on: boolean) => {
      if (on && !offIdle) {
        offIdle = onAmbientTick((now) => {
          if (!raf) frame(now);
        });
      } else if (!on && offIdle) {
        offIdle();
        offIdle = null;
      }
    };

    /* Fit */
    const measure = () => {
      const w = root.clientWidth;
      const h = root.clientHeight;
      if (!w || !h) return;
      const compact = w < 640;
      const next = fit(w, h, compact);
      k = next.k;
      ay = next.ay;
      root.style.setProperty("--k", k.toFixed(4));
      root.style.setProperty("--ax", `${(w / 2).toFixed(1)}px`);
      root.style.setProperty("--ay", `${ay.toFixed(1)}px`);
      if (compact) root.dataset.compact = "";
      else delete root.dataset.compact;
      if (!("ready" in root.dataset)) {
        write();
        // Let the first fitted frame paint before fading in.
        requestAnimationFrame(() => {
          root.dataset.ready = "";
        });
      }
    };
    const observer = new ResizeObserver(measure);
    observer.observe(root);
    measure();

    /* Props → engine */
    const sync = () => {
      const now = live.current;
      markers = Array.from(root.querySelectorAll<HTMLElement>("[data-marker]"));
      posts = markers.map((m) => m.querySelector<HTMLElement>(`.${styles.post}`));
      fades = markers.map((m) => ({ els: Array.from(m.querySelectorAll<HTMLElement>(`.${styles.stem}, .${styles.tag}`)), shown: "" }));
      dirty = true;
      // Planes that started or stopped moving (a status, the filter, hover, backdrop).
      refreshAmbient();

      // Landing moment: one cobalt ring ripples from the pad.
      const nextStatuses = new Map(now.apps.map((a) => [a.id, a.status]));
      if (statuses && !reduce.matches) {
        for (const [id, status] of nextStatuses) {
          const was = statuses.get(id);
          if (status === "submitted" && was && was !== "submitted") {
            rippleRef.current?.animate(
              [
                { transform: "translateZ(1.5px) scale(1)", opacity: 0.85 },
                { transform: "translateZ(1.5px) scale(2.9)", opacity: 0 },
              ],
              { duration: 1500, delay: 950, easing: "cubic-bezier(0.22, 1, 0.36, 1)", fill: "backwards" },
            );
          }
        }
      }
      statuses = nextStatuses;

      // Backdrop: ease the selected plane to front-centre, the shortest way.
      const target = now.mode === "backdrop" ? now.selectedId : null;
      if (now.mode !== mode || target !== selected) {
        mode = now.mode;
        selected = target;
        if (mode === "backdrop") {
          tx = 0;
          ty = 0;
          vel = 0;
          const slot = selected ? now.slots.get(selected) : undefined;
          if (slot) {
            const delta = ((((180 - slot.bearing - spin) % 360) + 540) % 360) - 180;
            if (reduce.matches) {
              spin += delta;
              tween = null;
            } else {
              tween = { from: spin, to: spin + delta, t0: performance.now() };
            }
          }
        } else {
          tween = null;
          lastInteract = performance.now();
        }
      }
      schedule();
    };
    apiRef.current = { sync };

    /* Pointer */
    const onDown = (event: PointerEvent) => {
      if (event.button !== 0 || mode === "backdrop") return;
      const rect = root.getBoundingClientRect();
      const hit = (event.target as Element | null)?.closest<HTMLElement>("[data-marker]");
      Object.assign(pointer, {
        id: event.pointerId,
        down: true,
        dragging: false,
        x0: event.clientX,
        y0: event.clientY,
        x: event.clientX,
        t: event.timeStamp,
        // Grabbing the front half and pulling right turns the disc anticlockwise; the back, clockwise.
        sign: event.clientY - rect.top < ay ? 1 : -1,
        marker: hit?.dataset.marker ?? null,
      });
      vel = 0;
      tween = null;
      lastInteract = performance.now();
    };

    const onMove = (event: PointerEvent) => {
      if (event.pointerType === "mouse" && !reduce.matches && mode === "live") {
        const rect = root.getBoundingClientRect();
        tx = ((event.clientX - rect.left) / rect.width) * 2 - 1;
        ty = ((event.clientY - rect.top) / rect.height) * 2 - 1;
        schedule();
      }
      if (!pointer.down || event.pointerId !== pointer.id) return;
      if (!pointer.dragging) {
        if (Math.hypot(event.clientX - pointer.x0, event.clientY - pointer.y0) < CLICK_SLOP) return;
        pointer.dragging = true;
        root.dataset.dragging = "";
        try {
          root.setPointerCapture(event.pointerId);
        } catch {
          /* pointer already gone */
        }
        if (!hasTurned) {
          hasTurned = true;
          setTurned(true);
        }
      }
      const dx = event.clientX - pointer.x;
      const dt = Math.max(1, event.timeStamp - pointer.t);
      const step = dx * DEG_PER_PX * pointer.sign;
      spin += step;
      vel = vel * 0.6 + ((step / dt) * 16.667) * 0.4;
      pointer.x = event.clientX;
      pointer.t = event.timeStamp;
      lastInteract = performance.now();
      schedule();
    };

    const release = (event: PointerEvent, cancelled: boolean) => {
      if (!pointer.down || event.pointerId !== pointer.id) return;
      if (!pointer.dragging && !cancelled && pointer.marker) live.current.onSelect(pointer.marker);
      if (pointer.dragging) {
        if (event.timeStamp - pointer.t > 90) vel = 0;
        try {
          root.releasePointerCapture(event.pointerId);
        } catch {
          /* not captured */
        }
      }
      delete root.dataset.dragging;
      pointer.down = false;
      pointer.dragging = false;
      pointer.marker = null;
      lastInteract = performance.now();
      schedule();
    };
    const onUp = (event: PointerEvent) => release(event, false);
    const onCancel = (event: PointerEvent) => release(event, true);
    const onLeave = (event: PointerEvent) => {
      if (event.pointerType !== "mouse") return;
      tx = 0;
      ty = 0;
      schedule();
    };

    const onVisibility = () => {
      if (visible()) schedule();
      else if (raf) {
        cancelAnimationFrame(raf);
        raf = 0;
        last = 0;
      }
    };
    const onReduce = () => {
      if (reduce.matches) {
        tx = 0;
        ty = 0;
        px = 0;
        py = 0;
        dirty = true;
      }
      schedule();
    };

    root.addEventListener("pointerdown", onDown);
    root.addEventListener("pointermove", onMove);
    root.addEventListener("pointerup", onUp);
    root.addEventListener("pointercancel", onCancel);
    root.addEventListener("pointerleave", onLeave);
    document.addEventListener("visibilitychange", onVisibility);
    reduce.addEventListener("change", onReduce);

    return () => {
      apiRef.current = null;
      observer.disconnect();
      root.removeEventListener("pointerdown", onDown);
      root.removeEventListener("pointermove", onMove);
      root.removeEventListener("pointerup", onUp);
      root.removeEventListener("pointercancel", onCancel);
      root.removeEventListener("pointerleave", onLeave);
      document.removeEventListener("visibilitychange", onVisibility);
      reduce.removeEventListener("change", onReduce);
      window.clearTimeout(wake);
      if (raf) cancelAnimationFrame(raf);
      idle(false);
    };
  }, []);

  /* Latest props → engine, after every commit. */
  useEffect(() => {
    live.current = { apps, mode, selectedId, hoverId, onSelect, slots };
    apiRef.current?.sync();
  });

  const count = apps.length;
  const arcId = (id: string) => `${uid}-arc-${id}`;
  const tags = { count, hoverId, selectedId, named };

  return (
    <div
      ref={rootRef}
      className={styles.root}
      data-mode={mode}
      data-ambient={mode === "backdrop" ? "off" : undefined}
      data-density={densityOf(count)}
      role="img"
      aria-label={`Approach chart: ${count} application${count === 1 ? "" : "s"}`}
    >
      <div className={styles.glow} aria-hidden="true" />

      <div className={styles.camera} aria-hidden="true">
        <div className={styles.tilt}>
          {/* Spinning disc: rings, ticks, pad, N, and the markers */}
          <div className={styles.disc}>
            <svg className={styles.rings} viewBox="0 0 1000 1000" focusable="false">
              <g fill="none" stroke="var(--ink)">
                <circle cx="500" cy="500" r={RIM} strokeOpacity="0.22" strokeWidth="1.4" />
                <circle cx="500" cy="500" r="370" strokeOpacity="0.16" strokeDasharray="2 6" strokeWidth="1.2" />
                <circle cx="500" cy="500" r="280" strokeOpacity="0.14" strokeWidth="1.2" />
                <circle cx="500" cy="500" r="190" strokeOpacity="0.14" strokeWidth="1.2" />
                <path d={RIM_TICKS} strokeOpacity="0.26" strokeWidth="1.2" strokeLinecap="round" />
              </g>
              <circle
                cx="500"
                cy="500"
                r={PAD}
                fill="rgba(251, 250, 245, 0.7)"
                stroke="var(--ink)"
                strokeOpacity="0.22"
                strokeWidth="1.2"
              />
              <path d={PAD_TICKS} fill="none" stroke="var(--ink)" strokeOpacity="0.32" strokeWidth="1.2" strokeLinecap="round" />
              <text
                x="500"
                y="417"
                textAnchor="middle"
                fontFamily="var(--font-mono)"
                fontSize="13"
                fill="var(--ink)"
                fillOpacity="0.55"
              >
                N
              </text>
            </svg>

            {apps.map((app) => {
              const slot = slots.get(app.id) ?? { r: RIM, bearing: app.bearing };
              const dim = !matchesFilter(app, filter);
              const text = showsText(app, tags);
              return (
                <Marker
                  key={app.id}
                  id={app.id}
                  status={app.status}
                  check={app.check}
                  outcome={app.outcome}
                  progress={app.progress}
                  company={app.company}
                  role={app.role}
                  bearing={slot.bearing}
                  r={slot.r}
                  dim={dim}
                  active={app.id === hoverId || app.id === selectedId}
                  selected={app.id === selectedId}
                  text={text}
                  still={!keepsAmbient(app, { ...tags, dim })}
                  quietTag={!keepsTagAmbient(app, { ...tags, dim, text })}
                  onHover={onHover}
                />
              );
            })}
          </div>

          {/* Fixed plate: lies on the disc but does not spin (band labels, pad label, comet, ripple) */}
          <div className={styles.plate}>
            <div className={styles.cometSpin}>
              <svg className={styles.rings} viewBox="0 0 1000 1000" focusable="false">
                <circle
                  cx="500"
                  cy="500"
                  r={RIM}
                  pathLength={100}
                  fill="none"
                  stroke="var(--cobalt)"
                  strokeWidth="2.6"
                  strokeLinecap="round"
                  strokeDasharray="5 95"
                  transform="rotate(-90 500 500)"
                />
              </svg>
            </div>
            <svg className={styles.rings} viewBox="0 0 1000 1000" focusable="false">
              <defs>
                {BANDS.map((band) => (
                  <path key={band.id} id={arcId(band.id)} d={band.d} />
                ))}
              </defs>
              <g transform={LETTERING} fontFamily="var(--font-mono)" fill="var(--ink)">
                <g className={styles.lettering} fontSize="11.5" letterSpacing="2.6" fillOpacity="0.44">
                  {BANDS.map((band) => (
                    <text key={band.id}>
                      <textPath href={`#${arcId(band.id)}`} startOffset="50%" textAnchor="middle">
                        {band.text}
                      </textPath>
                    </text>
                  ))}
                </g>
                {count > 0 && (
                  <text className={styles.sent} x="500" y={SENT_Y.toFixed(2)} textAnchor="middle" fillOpacity="0.6">
                    SENT
                  </text>
                )}
              </g>
            </svg>
            <div ref={rippleRef} className={styles.ripple} />
            {/* Empty state: stands upright on the pad so it reads at any size. Never in the
                backdrop: behind another page it would show through as stray words. */}
            {count === 0 && mode !== "backdrop" && <p className={styles.empty}>{emptyLabel}</p>}
          </div>
        </div>
      </div>

      <div className={styles.fig} aria-hidden="true">
        <p>FIG. 02</p>
        <p>APPROACH · {count} ON CHART</p>
        <span className={styles.hair} />
      </div>

      <p className={styles.hint} data-gone={turned || count === 0 ? "" : undefined} aria-hidden="true">
        <Icon name="rotate" size={13} />
        DRAG TO TURN
      </p>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Marker                                                             */
/* ------------------------------------------------------------------ */

type MarkerProps = {
  id: string;
  status: Status;
  check: boolean;
  /** Round 3 (G): a sent plane's keel takes the outcome (interview cobalt, offer citron, an end grey). */
  outcome: Outcome | null;
  progress: number;
  company: string;
  role: string;
  /** Where it is drawn (a sent plane may sit a little off its own bearing). */
  bearing: number;
  r: number;
  dim: boolean;
  active: boolean;
  selected: boolean;
  /** Company name on the tag (else the glyph alone). */
  text: boolean;
  /** Its ambient motion holds still (dimmed by the filter, or a busy chart: `keepsAmbient`). */
  still: boolean;
  /** Its tag glyph's halo holds still (a glyph-only tag on a busy chart: `keepsTagAmbient`). */
  quietTag: boolean;
  onHover: (id: string | null) => void;
};

const Marker = memo(function Marker({ id, status, check, outcome, progress, company, role, bearing, r, dim, active, selected, text, still, quietTag, onHover }: MarkerProps) {
  const p = Math.max(0, (RIM - r) / SPAN);
  return (
    <div
      className={styles.spoke}
      data-status={status}
      data-dim={dim ? "" : undefined}
      data-ambient={still ? "off" : undefined}
      style={{ "--nv-b": `${bearing}deg`, "--p": p.toFixed(4) } as CSSProperties}
    >
      <div className={styles.track}>
        <svg viewBox={`0 0 8 ${SPAN}`} preserveAspectRatio="none" focusable="false">
          <line x1="4" y1="0" x2="4" y2={SPAN} />
        </svg>
      </div>

      <div
        className={styles.marker}
        data-marker={id}
        data-status={status}
        data-check={check ? "" : undefined}
        data-outcome={status === "submitted" && outcome && outcome !== "waiting" ? outcome : undefined}
        data-dim={dim ? "" : undefined}
        data-active={active ? "" : undefined}
        data-selected={selected ? "" : undefined}
        data-glyph={text ? undefined : ""}
        data-b={bearing}
        data-r={r.toFixed(1)}
        style={{ "--r": `${r.toFixed(1)}px`, "--i": phase(id) } as CSSProperties}
      >
        <div className={styles.ground}>
          <span className={styles.shadow} />
          {status === "needs-you" && (
            <>
              <span className={styles.ping} />
              <span className={styles.ping} />
            </>
          )}
        </div>

        <div className={styles.lift}>
          <div className={styles.craft}>
            <span className={styles.wingL}>
              <svg viewBox="0 0 26 68" preserveAspectRatio="none" focusable="false">
                <path d="M26 68L26 0L0 4Z" className={styles.edge} />
                <path d="M26 68L26 0" className={styles.fold} />
              </svg>
            </span>
            <span className={styles.wingR}>
              <svg viewBox="0 0 26 68" preserveAspectRatio="none" focusable="false">
                <path d="M0 68L0 0L26 4Z" className={styles.edge} />
              </svg>
            </span>
            <span className={styles.keel} />
          </div>

          <div
            className={styles.post}
            data-ambient={quietTag && !still ? "off" : undefined}
            onPointerEnter={() => onHover(id)}
            onPointerLeave={() => onHover(null)}
          >
            <span className={styles.stem} />
            <span className={styles.hit} />
            <span className={styles.tag}>
              <span className={styles.tagHead}>
                <ProgressGlyph status={status} progress={progress} check={check} size={14} />
                <span className={styles.company}>{company}</span>
              </span>
              <span className={styles.more}>
                <span className={styles.moreInner}>
                  <span className={styles.role}>{role || "Reading…"}</span>
                  <span className={styles.word} data-status={status}>
                    {check ? CHECK_LABEL : STATUS_LABEL[status]}
                  </span>
                </span>
              </span>
            </span>
          </div>
        </div>
      </div>
    </div>
  );
});
