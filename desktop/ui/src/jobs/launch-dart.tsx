// The Jobs page's launch flight (spec §6.2): after `Launch`, a paper dart takes off from the
// pill and flies an arc to the `DECK` item in the top bar, with a dashed trail that lets go of
// its tail; 1100 ms, scaling 1 → 0.6, then it is gone. The deck's own flight (deck/launch-flight)
// lands on chart markers that do not exist on this page, so this one aims at the nav instead and
// shares its easing. Frames are transforms on refs; nothing flies under reduced motion.

import { useEffect, useEffectEvent, useId, useRef, useSyncExternalStore } from "react";
import { createPortal } from "react-dom";
import { bezier } from "../deck/launch-flight";
import { Dart } from "../theme/parts";
import { prefersReducedMotion } from "../theme/motion";
import styles from "./launch-dart.module.css";

const DURATION = 1100;
const DART = 34;
const NOSE = -25; // the Dart icon's nose heading (degrees, screen space)
const TAIL = 0.42;
const ease = bezier(0.45, 0, 0.2, 1);

type Point = { x: number; y: number };
type Flight = { key: number; from: Point };

let flights: Flight[] = [];
let seq = 0;
const listeners = new Set<() => void>();
const emit = () => listeners.forEach((fn) => fn());
const subscribe = (fn: () => void) => {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
};
const NONE: Flight[] = [];

/** The top bar's DECK item. */
export function deckTarget(): Element | null {
  return document.querySelector('a[data-nav][href="#/deck"]');
}

/** Send a dart from this element's centre to the DECK item (call from the handler). */
export function flyToDeck(origin: Element | null): void {
  if (!origin || prefersReducedMotion() || flights.length >= 3) return;
  const r = origin.getBoundingClientRect();
  if (r.width === 0 && r.height === 0) return;
  flights = [...flights, { key: ++seq, from: { x: r.left + r.width / 2, y: r.top + r.height / 2 } }];
  emit();
}

/** Mounts the darts in the air (rendered once by the Jobs view). */
export function DartHost() {
  const list = useSyncExternalStore(
    subscribe,
    () => flights,
    () => NONE,
  );
  return list.map((f) => (
    <DeckDart
      key={f.key}
      from={f.from}
      onDone={() => {
        flights = flights.filter((x) => x.key !== f.key);
        emit();
      }}
    />
  ));
}

function DeckDart({ from, onDone }: { from: Point; onDone: () => void }) {
  const maskId = `deck-dart-${useId().replace(/:/g, "")}`;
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
    const target = deckTarget();
    if (!dart || !trail || !mask || !svg || !target) {
      done();
      return;
    }
    const r = target.getBoundingClientRect();
    const to = { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    const dx = to.x - from.x;
    const dy = to.y - from.y;
    const lift = Math.max(80, Math.hypot(dx, dy) * 0.3);
    const ctrl = { x: from.x + dx * 0.25, y: Math.max(20, Math.min(from.y, to.y) - lift * 0.15) };
    const d = `M${from.x} ${from.y}Q${ctrl.x} ${ctrl.y} ${to.x} ${to.y}`;
    trail.setAttribute("d", d);
    mask.setAttribute("d", d);
    let frame = 0;
    let start = 0;
    const step = (now: number) => {
      if (!start) start = now;
      const t = Math.min(1, (now - start) / DURATION);
      const p = ease(t);
      const q = 1 - p;
      const x = q * q * from.x + 2 * q * p * ctrl.x + p * p * to.x;
      const y = q * q * from.y + 2 * q * p * ctrl.y + p * p * to.y;
      const tx = 2 * q * (ctrl.x - from.x) + 2 * p * (to.x - ctrl.x);
      const ty = 2 * q * (ctrl.y - from.y) + 2 * p * (to.y - ctrl.y);
      const heading = (Math.atan2(ty, tx) * 180) / Math.PI;
      dart.style.transform = `translate3d(${x - DART / 2}px, ${y - DART / 2}px, 0) rotate(${heading - NOSE}deg) scale(${1 - 0.4 * p})`;
      dart.style.opacity = String(t < 0.06 ? t / 0.06 : t > 0.9 ? (1 - t) / 0.1 : 1);
      const tail = Math.max(0, p - TAIL);
      mask.style.strokeDasharray = `${p - tail} 2`;
      mask.style.strokeDashoffset = String(-tail);
      svg.style.opacity = String(t < 0.7 ? 1 : (1 - t) / 0.3);
      if (t < 1) frame = requestAnimationFrame(step);
      else done();
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [from]);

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
