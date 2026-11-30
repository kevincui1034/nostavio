// The orbit (design spec section 9): a second, smaller disc in the approach chart's language.
// The pad at the centre reads `THIS PC`; each paired device is a dart parked on the orbit ring
// at its own bearing, nose along the ring, with an upright glass tag. Real CSS 3D, built like
// the chart (deck/chart.tsx), calmer:
//
//   .root (perspective)  ›  .camera (parallax)  ›  .tilt (scale --k, rotateX 62°)
//     ›  .disc (rotateZ spin)  ›  .spoke (rotateZ bearing)  ›  .marker (translateY −r)  ›  leaves
//
// Nothing between .root and the leaves carries overflow / opacity / filter / clip / mask. Every
// per-frame value is a CSS custom property written by one rAF loop that runs only while
// something moves (idle drift 0.6°/s, inertia, parallax) and stops while the window is hidden.

import { useEffect, useRef, useState, type CSSProperties } from "react";
import type { DeviceKind } from "../host/gen";
import { onAmbientTick, refreshAmbient } from "../theme/ambient";
import { Icon } from "../theme/parts";
import { kindLabel, type Freshness, type GhostPhase } from "./model";
import styles from "./orbit.module.css";

/* ------------------------------------------------------------------ */
/* Geometry (disc units: a 1000 × 1000 plate, centre 500,500)          */
/* ------------------------------------------------------------------ */

const TILT = 62; // deg, matches .tilt
const PERSPECTIVE = 1400; // px, matches .root
const ORIGIN_Y = 0.28; // perspective-origin y, matches .root

export const PAD = 112;
/** The orbit ring: devices park here. */
export const ORBIT = 330;
/** The dashed outer ring. */
export const OUTER = 430;
/** Revoked devices drift out past the dashed ring. */
export const ADRIFT = 474;
/** The ghost: waiting at the rim, approaching to just outside the ring, leaving past the rim. */
const GHOST_R: Record<Exclude<GhostPhase, "none">, number> = { waiting: 556, approaching: 384, arriving: ORBIT, leaving: 640 };
/** Where the ghost's dashed trail starts. */
const TRAIL_FROM = 640;
const TRAIL_SPAN = TRAIL_FROM - ORBIT;

const DEG_PER_PX = 0.35;
/** The idle drift rides the shared ambient clock (30 frames a second is smooth at 0.6°/s). */
const IDLE_DEG_PER_S = 0.6;
const IDLE_DELAY = 2500;
const FRICTION = 0.94;
const CLICK_SLOP = 5;
const START_SPIN = -18;

const D2R = Math.PI / 180;

/** Stable 0..7 per id (pulse and bob phases). */
function phase(id: string) {
  let h = 0;
  for (let i = 0; i < id.length; i++) h = (h * 31 + id.charCodeAt(i)) >>> 0;
  return h % 8;
}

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
    const [sx, sy] = project(k, ay, w, h, 492 * Math.sin(a * D2R), -492 * Math.cos(a * D2R));
    l = Math.min(l, sx);
    r = Math.max(r, sx);
    t = Math.min(t, sy);
    b = Math.max(b, sy);
  }
  return { l, r, t, b };
}

/** Largest --k that keeps the tilted disc and the tags at its back inside the stage. */
function fit(w: number, h: number) {
  // Smaller and calmer than the chart: wider margins and a lower ceiling on the scale.
  const side = Math.max(60, w * 0.07);
  const top = 112; // tags standing at the back of the ring
  const bottom = 64;
  let lo = 0.12;
  let hi = 0.86;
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
  return best;
}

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

const OUTER_TICKS = ticks(OUTER + 4, OUTER + 10, 10, 90, OUTER + 22);
const ORBIT_TICKS = ticks(ORBIT - 4, ORBIT + 4, 30, 90, ORBIT + 4);
const PAD_TICKS = ticks(PAD - 6, PAD - 2, 15, 90, PAD - 14, true);

/* Floor lettering is pre-stretched along y so it reads near its true shape once tilted. */
const STRETCH = 1.62;
const LETTERING = `matrix(1 0 0 ${STRETCH.toFixed(4)} 0 ${(500 * (1 - STRETCH)).toFixed(2)})`;
const unstretch = (y: number) => 500 + (y - 500) / STRETCH;
const PAD_LABEL_Y = unstretch(500 + 10);

/* ------------------------------------------------------------------ */
/* Orbit                                                              */
/* ------------------------------------------------------------------ */

export type OrbitDart = { id: string; name: string; kind: DeviceKind; bearing: number; freshness: Freshness; arrived: boolean };

export type OrbitProps = {
  darts: OrbitDart[];
  /** `THIS PC`, the remote PC's name, or `NO DEVICES`. */
  padLabel: string;
  paired: number;
  ghost: { phase: GhostPhase; bearing: number };
  /** Lifted: the rail row under the pointer or focus, or the selected one. */
  activeId: string | null;
  selectedId: string | null;
  onHover: (id: string | null) => void;
  onSelect: (id: string) => void;
};

type Live = Pick<OrbitProps, "activeId" | "onSelect">;

export function Orbit({ darts, padLabel, paired, ghost, activeId, selectedId, onHover, onSelect }: OrbitProps) {
  const rootRef = useRef<HTMLDivElement>(null);
  const syncRef = useRef<(() => void) | null>(null);
  const live = useRef<Live>({ activeId, onSelect });
  const [turned, setTurned] = useState(false);

  useEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    const reduce = window.matchMedia("(prefers-reduced-motion: reduce)");

    let ay = 0;
    let spin = START_SPIN;
    let written = NaN;
    let vel = 0;
    let lastInteract = -Infinity;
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
    /** Each tag's post (it turns against the disc to face the camera). */
    let posts: HTMLElement[] = [];
    /** Each marker's stem and tag (they fade towards the back of the ring), in `markers` order. */
    let fades: { els: HTMLElement[]; shown: string }[] = [];
    const disc = root.querySelector<HTMLElement>(`.${styles.disc}`);
    const camera = root.querySelector<HTMLElement>(`.${styles.camera}`);
    let hasTurned = false;
    const pointer = { id: -1, down: false, dragging: false, x0: 0, y0: 0, x: 0, t: 0, sign: 1, marker: null as string | null };

    const visible = () => document.visibilityState === "visible";
    const canIdle = () => !reduce.matches && live.current.activeId === null && !pointer.down;

    const write = () => {
      // Plain transform / rotate / opacity declarations on the elements that use them, never
      // custom properties: a changed custom property restyles every descendant of its element.
      if (spin !== written || dirty) {
        const value = `${spin.toFixed(2)}deg`;
        if (disc) disc.style.transform = `rotateZ(${value})`;
        const face = `z calc(-1 * var(--b) - ${value})`;
        for (const post of posts) post.style.rotate = face;
        written = spin;
        markers.forEach((el, i) => {
          const b = Number(el.dataset.b) || 0;
          const r = Number(el.dataset.r) || ORBIT;
          // 0 at the back of the ring, 1 at the front.
          const depth = 0.5 - 0.5 * Math.cos((b + spin) * D2R) * Math.min(1, r / ORBIT);
          const next = depth.toFixed(3);
          const fade = fades[i];
          if (fade && fade.shown !== next) {
            const opacity = `calc(var(--nv-veil) * (var(--nv-lit) + (1 - var(--nv-lit)) * ${(0.55 + 0.45 * Number(next)).toFixed(4)}))`;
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

      if (pointer.dragging) {
        moving = urgent = true;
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
        // Only the slow idle spin moves: it rides the shared ambient clock (30 frames a second,
        // with the bob and pulse; stopped while the window is not focused).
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

    const measure = () => {
      const w = root.clientWidth;
      const h = root.clientHeight;
      if (!w || !h) return;
      const next = fit(w, h);
      ay = next.ay;
      root.style.setProperty("--k", next.k.toFixed(4));
      root.style.setProperty("--ax", `${(w / 2).toFixed(1)}px`);
      root.style.setProperty("--ay", `${ay.toFixed(1)}px`);
      if (!("ready" in root.dataset)) {
        write();
        requestAnimationFrame(() => {
          root.dataset.ready = "";
        });
      }
    };
    const observer = new ResizeObserver(measure);
    observer.observe(root);
    measure();

    syncRef.current = () => {
      markers = Array.from(root.querySelectorAll<HTMLElement>("[data-marker]"));
      posts = markers.flatMap((m) => Array.from(m.querySelectorAll<HTMLElement>(`.${styles.post}`)));
      fades = markers.map((m) => ({ els: Array.from(m.querySelectorAll<HTMLElement>(`.${styles.stem}, .${styles.tag}`)), shown: "" }));
      dirty = true;
      refreshAmbient();
      if (live.current.activeId !== null) lastInteract = performance.now();
      schedule();
    };

    const onDown = (event: PointerEvent) => {
      if (event.button !== 0) return;
      const rect = root.getBoundingClientRect();
      const hit = (event.target as Element | null)?.closest<HTMLElement>("[data-pick]");
      Object.assign(pointer, {
        id: event.pointerId,
        down: true,
        dragging: false,
        x0: event.clientX,
        y0: event.clientY,
        x: event.clientX,
        t: event.timeStamp,
        sign: event.clientY - rect.top < ay ? 1 : -1,
        marker: hit?.dataset.pick ?? null,
      });
      vel = 0;
      lastInteract = performance.now();
    };

    const onMove = (event: PointerEvent) => {
      if (event.pointerType === "mouse" && !reduce.matches) {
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
        tx = ty = px = py = 0;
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
      syncRef.current = null;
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
    live.current = { activeId, onSelect };
    syncRef.current?.();
  });

  const ghostOn = ghost.phase !== "none";
  const ghostR = ghostOn ? GHOST_R[ghost.phase as Exclude<GhostPhase, "none">] : GHOST_R.waiting;

  return (
    <div ref={rootRef} className={styles.root} role="img" aria-label={`Orbit: ${paired} paired device${paired === 1 ? "" : "s"}`}>
      <div className={styles.glow} aria-hidden="true" />

      <div className={styles.camera} aria-hidden="true">
        <div className={styles.tilt}>
          <div className={styles.disc}>
            <svg className={styles.rings} viewBox="0 0 1000 1000" focusable="false">
              <g fill="none" stroke="var(--ink)">
                <circle cx="500" cy="500" r={OUTER} strokeOpacity="0.2" strokeDasharray="2 7" strokeWidth="1.3" />
                <path d={OUTER_TICKS} strokeOpacity="0.24" strokeWidth="1.2" strokeLinecap="round" />
                <circle cx="500" cy="500" r={ORBIT} strokeOpacity="0.26" strokeWidth="1.5" />
                <path d={ORBIT_TICKS} strokeOpacity="0.3" strokeWidth="1.2" strokeLinecap="round" />
                <circle cx="500" cy="500" r="218" strokeOpacity="0.09" strokeWidth="1.1" />
              </g>
              <circle cx="500" cy="500" r={PAD} fill="rgba(251, 250, 245, 0.74)" stroke="var(--ink)" strokeOpacity="0.22" strokeWidth="1.2" />
              <path d={PAD_TICKS} fill="none" stroke="var(--ink)" strokeOpacity="0.32" strokeWidth="1.2" strokeLinecap="round" />
              <text x="500" y="417" textAnchor="middle" fontFamily="var(--font-mono)" fontSize="13" fill="var(--ink)" fillOpacity="0.55">
                N
              </text>
            </svg>

            {darts.map((d) => (
              <Dart
                key={d.id}
                dart={d}
                active={d.id === activeId}
                selected={d.id === selectedId}
                onHover={onHover}
              />
            ))}

            {ghostOn && (
              <div className={styles.spoke} data-ghost={ghost.phase} style={{ "--b": `${ghost.bearing}deg` } as CSSProperties}>
                <div className={styles.trail} style={{ "--p": ((TRAIL_FROM - ghostR) / TRAIL_SPAN).toFixed(4) } as CSSProperties}>
                  <svg viewBox={`0 0 8 ${TRAIL_SPAN}`} preserveAspectRatio="none" focusable="false">
                    <line x1="4" y1="0" x2="4" y2={TRAIL_SPAN} />
                  </svg>
                </div>
                <div
                  className={styles.marker}
                  data-marker="ghost"
                  data-ghost={ghost.phase}
                  data-b={ghost.bearing}
                  data-r={ghostR}
                  style={{ "--r": `${ghostR}px`, "--i": 3 } as CSSProperties}
                >
                  <div className={styles.ground}>
                    <span className={styles.shadow} />
                  </div>
                  <div className={styles.lift}>
                    <Craft />
                  </div>
                </div>
              </div>
            )}
          </div>

          {/* Fixed plate: lies on the disc but does not turn (the pad's label, the comet). */}
          <div className={styles.plate}>
            <div className={styles.cometSpin}>
              <svg className={styles.rings} viewBox="0 0 1000 1000" focusable="false">
                <circle
                  cx="500"
                  cy="500"
                  r={ORBIT}
                  pathLength={100}
                  fill="none"
                  stroke="var(--cobalt)"
                  strokeWidth="2.4"
                  strokeLinecap="round"
                  strokeDasharray="4 96"
                  transform="rotate(-90 500 500)"
                />
              </svg>
            </div>
            <svg className={styles.rings} viewBox="0 0 1000 1000" focusable="false">
              <g transform={LETTERING} fontFamily="var(--font-mono)" fill="var(--ink)">
                <text
                  className={styles.padLabel}
                  x="500"
                  y={PAD_LABEL_Y.toFixed(2)}
                  textAnchor="middle"
                  fillOpacity={darts.length === 0 ? 0.5 : 0.66}
                  fontSize={padLabel.length > 10 ? 15 : 18}
                >
                  {padLabel}
                </text>
              </g>
            </svg>
          </div>
        </div>
      </div>

      <div className={styles.fig} aria-hidden="true">
        <p>FIG. 06</p>
        <p>ORBIT · {paired} PAIRED</p>
        <span className={styles.hair} />
      </div>

      <p className={styles.hint} data-gone={turned || darts.length === 0 ? "" : undefined} aria-hidden="true">
        <Icon name="rotate" size={13} />
        DRAG TO TURN
      </p>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* One device                                                         */
/* ------------------------------------------------------------------ */

function Dart({ dart, active, selected, onHover }: { dart: OrbitDart; active: boolean; selected: boolean; onHover: (id: string | null) => void }) {
  const revoked = dart.freshness === "revoked";
  const r = revoked ? ADRIFT : ORBIT;
  return (
    <div className={styles.spoke} style={{ "--b": `${dart.bearing}deg` } as CSSProperties}>
      <div
        className={styles.marker}
        data-marker={dart.id}
        data-fresh={dart.freshness}
        data-active={active ? "" : undefined}
        data-selected={selected ? "" : undefined}
        data-arrived={dart.arrived ? "" : undefined}
        data-b={dart.bearing}
        data-r={r}
        style={{ "--r": `${r}px`, "--i": phase(dart.id) } as CSSProperties}
      >
        <div className={styles.ground}>
          <span className={styles.shadow} />
          {dart.freshness === "fresh" && <span className={styles.pulse} />}
        </div>

        <div className={styles.lift}>
          <Craft />
          <div className={styles.post} onPointerEnter={() => onHover(dart.id)} onPointerLeave={() => onHover(null)}>
            <span className={styles.stem} />
            <span className={styles.hit} data-pick={dart.id} />
            <span className={styles.tag} data-pick={dart.id}>
              {revoked ? (
                <span className={styles.kind}>REVOKED</span>
              ) : (
                <>
                  <span className={styles.tagHead}>
                    <span className={styles.seen} data-fresh={dart.freshness} />
                    <span className={styles.name}>{dart.name}</span>
                  </span>
                  <span className={styles.kind}>{kindLabel(dart.kind)}</span>
                </>
              )}
            </span>
          </div>
        </div>
      </div>
    </div>
  );
}

/** The folded paper dart (the chart's), turned to fly along the ring. */
function Craft() {
  return (
    <div className={styles.heading}>
      <div className={styles.craft}>
        <span className={styles.wingL}>
          <span className={styles.fill} />
          <svg viewBox="0 0 26 68" preserveAspectRatio="none" focusable="false">
            <path d="M26 68L26 0L0 4Z" className={styles.edge} />
            <path d="M26 68L26 0" className={styles.fold} />
          </svg>
        </span>
        <span className={styles.wingR}>
          <span className={styles.fill} />
          <svg viewBox="0 0 26 68" preserveAspectRatio="none" focusable="false">
            <path d="M0 68L0 0L26 4Z" className={styles.edge} />
          </svg>
        </span>
        <span className={styles.keel}>
          <span className={styles.fill} />
        </span>
      </div>
    </div>
  );
}
