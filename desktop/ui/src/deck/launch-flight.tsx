/*
 * Forked from the website. Owned by area 1 (Deck live). Window changes: an origin may be a
 * point measured before the host answered (the first-run pad unmounts as the answer lands);
 * several launches stagger 90 ms with at most five darts in the air (`launchFlights`).
 *
 * LaunchFlight — after a successful launch, a paper dart takes off from where the launch was
 * pressed (the dock's arrow, a launch pad row's `+`, the pad's pill arrow) and flies an arc to the
 * new chart marker (fallback: its manifest row), with a dashed trail.
 *
 * Any part calls `launchFlight(id, origin)` from an event handler; the origin is measured at once,
 * so it may unmount right after (the launch pad does, on the first-run hand-over). <FlightHost/>,
 * rendered by the always-mounted <Manifest>, mounts one <LaunchFlight> per flight in progress and
 * drops it when it lands, so the fixed overlay exists in the DOM only mid-flight. Each flight
 * portals one inert layer into <body>; frames are driven through transforms and stroke-dashoffset
 * on refs. Nothing flies under prefers-reduced-motion.
 */

import { useEffect, useEffectEvent, useId, useRef, useSyncExternalStore } from "react";
import { createPortal } from "react-dom";
import { Dart } from "../theme/parts";
import styles from "./launch-flight.module.css";

const DURATION = 1100;
const DART = 34; // px, scales 1 → 0.6
const NOSE = -25; // the Dart icon's nose heading, in degrees (screen space)
const TAIL = 0.42; // visible trail length, as a share of the path

export type Point = { x: number; y: number };

export { prefersReducedMotion as reducedMotion } from "../theme/motion";
import { prefersReducedMotion as reducedMotion } from "../theme/motion";

/** A cubic-bezier easing function, like CSS `cubic-bezier(x1, y1, x2, y2)`. */
export function bezier(x1: number, y1: number, x2: number, y2: number) {
  const bx = (u: number) => 3 * x1 * u * (1 - u) ** 2 + 3 * x2 * u ** 2 * (1 - u) + u ** 3;
  const by = (u: number) => 3 * y1 * u * (1 - u) ** 2 + 3 * y2 * u ** 2 * (1 - u) + u ** 3;
  return (t: number) => {
    if (t <= 0) return 0;
    if (t >= 1) return 1;
    let lo = 0;
    let hi = 1;
    let u = t;
    for (let i = 0; i < 18; i++) {
      u = (lo + hi) / 2;
      if (bx(u) < t) lo = u;
      else hi = u;
    }
    return by(u);
  };
}

/** An easy take-off, a long glide in. */
const ease = bezier(0.45, 0, 0.2, 1);

function centre(rect: DOMRect): Point {
  return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
}

/** The on-screen centre of an element, or null if it is missing, unlaid-out or off-screen. */
function visibleCentre(el: Element | null): Point | null {
  if (!el) return null;
  const rect = el.getBoundingClientRect();
  if (rect.width === 0 && rect.height === 0 && rect.left === 0 && rect.top === 0) return null;
  const p = centre(rect);
  const inside = p.x >= 0 && p.y >= 0 && p.x <= window.innerWidth && p.y <= window.innerHeight;
  return inside ? p : null;
}

function findTarget(id: string): Element | null {
  const sel = CSS.escape(id);
  const marker = document.querySelector(`[data-marker="${sel}"]`);
  if (visibleCentre(marker)) return marker;
  const row = document.querySelector(`[data-row="${sel}"]`);
  return visibleCentre(row) ? row : null;
}

/* ------------------------------------------------------------------ */
/* Flights in progress — a tiny external store                         */
/* ------------------------------------------------------------------ */

type Flight = { key: number; launchId: string; from: Point; delay: number };

const NONE: Flight[] = [];
let flights: Flight[] = NONE;
let seq = 0;
const listeners = new Set<() => void>();

function emit() {
  listeners.forEach((listener) => listener());
}

function subscribe(onChange: () => void) {
  listeners.add(onChange);
  return () => {
    listeners.delete(onChange);
  };
}

function finish(key: number) {
  flights = flights.filter((f) => f.key !== key);
  emit();
}

/** At most this many darts in the air at once; launches beyond it simply appear. */
export const MAX_DARTS = 5;
/** Between the darts of one launch of several. */
export const STAGGER_MS = 90;

const isPoint = (v: unknown): v is Point =>
  typeof v === "object" && v !== null && !(v instanceof Element) && typeof (v as Point).x === "number";

/** Where a launch was pressed, measured now (so the control may unmount before the host answers). */
export function originOf(el: Element | null | undefined): Point | null {
  return visibleCentre(el ?? document.querySelector("[data-dock] button[type=submit]"));
}

/**
 * Sends a dart from `origin` (an element, a point measured earlier with `originOf`, or by
 * default the dock's arrow button) to the chart marker of `launchId`. Call from an event
 * handler, right after a successful launch. `delay` staggers a launch of several.
 */
export function launchFlight(launchId: string, origin?: Element | Point | null, delay = 0): void {
  if (reducedMotion()) return;
  if (flights.length >= MAX_DARTS) return;
  const from = isPoint(origin) ? origin : originOf(origin);
  if (!from) return;
  seq += 1;
  flights = [...flights, { key: seq, launchId, from, delay }];
  emit();
}

/** Several launches at once: darts 90 ms apart, at most five in the air; the rest just appear. */
export function launchFlights(launches: { id: string; origin?: Element | Point | null }[]): void {
  launches.forEach((l, i) => launchFlight(l.id, l.origin, i * STAGGER_MS));
}

/** Mounts the flights in progress. Rendered once, by <Manifest>. */
export function FlightHost() {
  const list = useSyncExternalStore(
    subscribe,
    () => flights,
    () => NONE,
  );
  return list.map((f) => (
    <LaunchFlight key={f.key} launchId={f.launchId} from={f.from} delay={f.delay} onDone={() => finish(f.key)} />
  ));
}

/* ------------------------------------------------------------------ */
/* One flight                                                         */
/* ------------------------------------------------------------------ */

type LaunchFlightProps = {
  launchId: string;
  /** Take-off point (viewport coordinates), measured when the launch was pressed. */
  from: Point;
  delay: number;
  /** Called once the dart has landed (or could not fly). The host then unmounts it. */
  onDone: () => void;
};

function LaunchFlight({ launchId, from, delay, onDone }: LaunchFlightProps) {
  const maskId = `flight-${useId().replace(/:/g, "")}`;
  const dartRef = useRef<HTMLDivElement>(null);
  const trailRef = useRef<SVGPathElement>(null);
  const revealRef = useRef<SVGPathElement>(null);
  const svgRef = useRef<SVGSVGElement>(null);
  const done = useEffectEvent(onDone);

  useEffect(() => {
    const dart = dartRef.current;
    const trail = trailRef.current;
    const mask = revealRef.current;
    const svg = svgRef.current;
    let frame = 0;
    let timer: number | undefined;
    let start = 0;
    let target: Element | null = null;
    let to: Point = from;

    const step = (now: number) => {
      if (!dart || !trail || !mask || !svg) return;
      if (!start) start = now;
      const t = Math.min(1, (now - start) / DURATION);

      // Read first (track the marker as the chart turns or the stage resizes), then write.
      to = visibleCentre(target) ?? to;
      const dx = to.x - from.x;
      const dy = to.y - from.y;
      const lift = Math.max(70, Math.hypot(dx, dy) * 0.32);
      const ctrl: Point = {
        x: from.x + dx * 0.32,
        y: Math.max(24, Math.min(from.y, to.y) - lift),
      };

      const p = ease(t);
      const q = 1 - p;
      const x = q * q * from.x + 2 * q * p * ctrl.x + p * p * to.x;
      const y = q * q * from.y + 2 * q * p * ctrl.y + p * p * to.y;
      const tx = 2 * q * (ctrl.x - from.x) + 2 * p * (to.x - ctrl.x);
      const ty = 2 * q * (ctrl.y - from.y) + 2 * p * (to.y - ctrl.y);
      const heading = (Math.atan2(ty, tx) * 180) / Math.PI;
      const scale = 1 - 0.4 * p;

      dart.style.transform = `translate3d(${x - DART / 2}px, ${y - DART / 2}px, 0) rotate(${heading - NOSE}deg) scale(${scale})`;
      dart.style.opacity = String(t < 0.06 ? t / 0.06 : t > 0.88 ? (1 - t) / 0.12 : 1);

      const d = `M${from.x} ${from.y}Q${ctrl.x} ${ctrl.y} ${to.x} ${to.y}`;
      trail.setAttribute("d", d);
      mask.setAttribute("d", d);
      // A comet window: the trail follows the dart and lets go of its tail.
      const tail = Math.max(0, p - TAIL);
      mask.style.strokeDasharray = `${p - tail} 2`;
      mask.style.strokeDashoffset = String(-tail);
      svg.style.opacity = String(t < 0.7 ? 1 : (1 - t) / 0.3);

      if (t < 1) frame = requestAnimationFrame(step);
      else done();
    };

    const takeOff = () => {
      // Wait two frames so the new marker has mounted and been placed on the chart.
      frame = requestAnimationFrame(() => {
        frame = requestAnimationFrame(() => {
          target = findTarget(launchId);
          const end = visibleCentre(target);
          if (!end) {
            done();
            return;
          }
          to = end;
          frame = requestAnimationFrame(step);
        });
      });
    };

    if (delay > 0) timer = window.setTimeout(takeOff, delay);
    else takeOff();

    return () => {
      window.clearTimeout(timer);
      cancelAnimationFrame(frame);
    };
  }, [launchId, from, delay]);

  return createPortal(
    <div className={styles.layer} aria-hidden="true">
      <svg ref={svgRef} className={styles.svg} width="100%" height="100%">
        <defs>
          <mask id={maskId} maskUnits="userSpaceOnUse">
            <path ref={revealRef} className={styles.reveal} pathLength={1} />
          </mask>
        </defs>
        <path ref={trailRef} className={styles.trail} mask={`url(#${maskId})`} />
      </svg>
      <div ref={dartRef} className={styles.dart}>
        <Dart size={DART} />
      </div>
    </div>,
    document.body,
  );
}
