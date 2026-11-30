// The boarding pass (forked from the website's boarding/pass.tsx): one paper sheet filling the
// scene's 420 × 560 slot — the active step's face on top (turning over between steps), the
// perforation, and the stub (PASSENGER · PACKET · ROUTE, filling in as steps complete, and a
// barcode that prints a part of itself per step shown). On `cleared` the cobalt postmark stamps.
// Round 5: four faces (TOOLS, YOUR WORK, WHAT YOU WANT, GO). On YOUR WORK the pass steps aside
// (faded, inert) for the wide work sheet beside it (boarding.tsx); its face there is a summary.

import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { cx } from "../theme/parts";
import { doneCount, stubOf, type Step } from "./flow";
import { GoFace } from "./steps/go";
import { Eyebrow, Message, parts, prefersReducedMotion } from "./steps/step-parts";
import { ToolsFace } from "./steps/tools";
import { WantFace } from "./steps/want";
import { WorkFace } from "./steps/work";
import type { Boarding } from "./use-boarding";
import styles from "./pass.module.css";

/** The turn-over, outgoing and incoming together (pass.module.css paces the same 420 ms). */
const TURN_MS = 420;

const FOCUSABLE =
  'button:not([disabled]):not([tabindex="-1"]), input:not([disabled]):not([tabindex="-1"]), a[href], [tabindex="0"]';

export function Pass({ b }: { b: Boarding }) {
  const { step, ready } = b;
  const rootRef = useRef<HTMLElement>(null);
  const faceRef = useRef<HTMLDivElement>(null);

  // The face drawn last render, so the outgoing face can stay mounted while it tips away.
  const [seen, setSeen] = useState({ step, ready });
  const [leaving, setLeaving] = useState<Step | null>(null);
  if (seen.step !== step || seen.ready !== ready) {
    setSeen({ step, ready });
    if (seen.step !== step) setLeaving(seen.ready && ready ? seen.step : null);
  }

  // Once the new face has turned in: drop the old one and, if focus was in the pass, hand it to
  // the new face's first control.
  useEffect(() => {
    if (!leaving) return;
    const timer = window.setTimeout(
      () => {
        setLeaving(null);
        const root = rootRef.current;
        const face = faceRef.current;
        const target = face?.querySelector<HTMLElement>("[data-first]") ?? face?.querySelector<HTMLElement>(FOCUSABLE);
        const active = document.activeElement;
        if (!root || !target) return;
        if (active && active !== document.body && !root.contains(active)) return;
        target.focus({ preventScroll: true });
      },
      prefersReducedMotion() ? 0 : TURN_MS,
    );
    return () => window.clearTimeout(timer);
  }, [leaving]);

  const stub = stubOf(b.input);
  const total = b.shown.length;
  const done = step === "cleared" ? total : doneCount(b.input);

  return (
    <article ref={rootRef} className={styles.root} aria-label="Boarding pass" data-step={step} inert={!ready || step === "cleared" || step === "work"}>
      <div className={styles.top}>
        {leaving && (
          <div key={leaving} className={cx(styles.face, styles.leave)} inert aria-hidden="true">
            <FaceContent step={leaving} b={b} />
          </div>
        )}
        <div key={step} ref={faceRef} className={cx(styles.face, leaving && styles.enter)}>
          {ready ? <FaceContent step={step} b={b} /> : null}
        </div>
      </div>

      <div className={styles.perf} aria-hidden="true">
        <span className={styles.notch} data-side="left" />
        <span className={styles.perfLine} />
        <span className={styles.notch} data-side="right" />
      </div>

      <div className={styles.stub}>
        <dl className={styles.rows}>
          <div className={styles.row}>
            <dt>PASSENGER</dt>
            <dd>
              <Value text={stub.passenger} />
            </dd>
          </div>
          <div className={styles.row}>
            <dt>PACKET</dt>
            <dd>
              <Value text={stub.packet} />
            </dd>
          </div>
          <div className={cx(styles.row, styles.routeRow)}>
            <dt>
              ROUTE
              {stub.modes.length > 0 && (
                <span key={stub.modes.join()} className={styles.modes}>
                  <span className="sr-only">, </span>
                  {stub.modes.map((m) => (
                    <span key={m}>{m}</span>
                  ))}
                </span>
              )}
            </dt>
            <dd>
              <Route from={stub.from} to={stub.to} />
            </dd>
          </div>
        </dl>
        <Barcode done={done} total={total} />
      </div>

      {step === "cleared" && <Stamp />}
    </article>
  );
}

function FaceContent({ step, b }: { step: Step; b: Boarding }) {
  if (b.error && !b.status) {
    return (
      <div className={cx(parts.face, styles.cleared)}>
        <Eyebrow>HOST</Eyebrow>
        <Message>{b.error}</Message>
      </div>
    );
  }
  switch (step) {
    case "tools":
      return <ToolsFace b={b} />;
    case "work":
      return <WorkFace b={b} />;
    case "want":
      return <WantFace b={b} />;
    case "go":
      return <GoFace b={b} />;
    case "cleared": {
      const name = b.bank?.view.identity.name.trim() ?? "";
      return (
        <div className={cx(parts.face, styles.cleared)}>
          <Eyebrow>CLEARED</Eyebrow>
          <p className={styles.name} style={{ "--name-size": nameSize(name) } as CSSProperties}>
            {name || "Welcome aboard"}
          </p>
        </div>
      );
    }
  }
}

/** Large serif, stepping down for long names (at most three lines, clear of the postmark). */
function nameSize(name: string): string {
  const n = name.trim().length;
  return n <= 16 ? "52px" : n <= 28 ? "46px" : "40px";
}

/** A stub value; a new value ticks in with a small turn-over (keyed, so it remounts). */
function Value({ text }: { text: string }) {
  if (!text) return <span className={styles.empty}>—</span>;
  return (
    <span key={text} className={styles.value}>
      {text}
    </span>
  );
}

/** The route on two lines: the current title (muted) with the arrow, then the first role. */
function Route({ from, to }: { from: string; to: string }) {
  if (!from && !to) return <span className={styles.empty}>—</span>;
  return (
    <span key={`${from}→${to}`} className={cx(styles.value, styles.route)}>
      {from && (
        <span className={styles.from}>
          <span className={styles.fromText}>{from}</span>
          {to && (
            <span className={styles.arrow} aria-hidden="true">
              →
            </span>
          )}
          {to && <span className="sr-only"> to </span>}
        </span>
      )}
      {to && <span className={styles.to}>{to}</span>}
    </span>
  );
}

/* ------------------------------------------------------------------ */
/* Barcode — prints a part of its bars per completed step             */
/* ------------------------------------------------------------------ */

const BARS = (() => {
  const bars: { y: number; h: number }[] = [];
  let y = 0;
  const put = (h: number, gap: number) => {
    bars.push({ y, h });
    y += h + gap;
  };
  put(1, 1);
  put(1, 2);
  for (const ch of "4f1c9a07e2b85d36") {
    const d = Number.parseInt(ch, 16);
    put(1 + (d & 3), 1 + ((d >> 3) & 1));
    put(0.8 + ((d >> 2) & 3) * 0.7, 1.6 + ((d >> 1) & 1) * 0.8);
  }
  put(1, 1);
  put(1, 0);
  return { bars, length: y };
})();
function Barcode({ done, total }: { done: number; total: number }) {
  const part = Math.ceil(BARS.bars.length / Math.max(1, total));
  const printed = done >= total ? BARS.bars.length : Math.min(BARS.bars.length, done * part);
  return (
    <svg className={styles.code} viewBox={`0 0 10 ${BARS.length}`} preserveAspectRatio="none" shapeRendering="crispEdges" aria-hidden="true" focusable="false">
      <g className={styles.codeGhost}>
        {BARS.bars.map((bar, i) => (
          <rect key={i} x="0" y={bar.y} width="10" height={bar.h} />
        ))}
      </g>
      <g className={styles.codeInk}>
        {BARS.bars.map((bar, i) => (
          <rect key={i} x="0" y={bar.y} width="10" height={bar.h} data-on={i < printed || undefined} style={{ "--d": `${(i % part) * 24}ms` } as CSSProperties} />
        ))}
      </g>
    </svg>
  );
}

/* ------------------------------------------------------------------ */
/* Postmark — CLEARED                                                 */
/* ------------------------------------------------------------------ */

const RING_TEXT = "CLEARED · NOSTAVIO · CLEARED · NOSTAVIO · ";

function Stamp() {
  const stampRef = useRef<HTMLDivElement>(null);
  const ringRef = useRef<HTMLSpanElement>(null);

  // Lands on mount: scale 2.2 → 0.94 → 1 in 520 ms, the hit at 70 % (before the scene folds the
  // sheet at 500 ms), then one faint ring. Nothing under reduced motion.
  useLayoutEffect(() => {
    const stamp = stampRef.current;
    const ring = ringRef.current;
    if (!stamp || !ring || prefersReducedMotion()) return;
    const hit = stamp.animate(
      [
        { transform: "rotate(-13deg) scale(2.2)", opacity: 0 },
        { transform: "rotate(0deg) scale(0.94)", opacity: 1, offset: 0.7 },
        { transform: "rotate(0deg) scale(1)", opacity: 1 },
      ],
      { duration: 520, easing: "cubic-bezier(.2,1.4,.4,1)", fill: "backwards" },
    );
    const wave = ring.animate(
      [
        { transform: "scale(0.86)", opacity: 0.34 },
        { transform: "scale(1.65)", opacity: 0 },
      ],
      { duration: 760, delay: 330, easing: "cubic-bezier(0.22, 1, 0.36, 1)", fill: "backwards" },
    );
    return () => {
      hit.cancel();
      wave.cancel();
    };
  }, []);

  return (
    <div className={styles.marks} aria-hidden="true">
      <div className={styles.mark}>
        <span ref={ringRef} className={styles.ring} />
        <div ref={stampRef} className={styles.stamp}>
          <Postmark />
        </div>
      </div>
    </div>
  );
}

function Postmark() {
  const uid = useId().replace(/[^a-zA-Z0-9_-]/g, "");
  const pathId = `cl-path-${uid}`;
  const inkId = `cl-ink-${uid}`;
  const r = 46.5;
  return (
    <svg viewBox="0 0 132 132" className={styles.postmark} focusable="false">
      <defs>
        <path id={pathId} d={`M ${66 - r} 66 a ${r} ${r} 0 1 1 ${2 * r} 0 a ${r} ${r} 0 1 1 ${-2 * r} 0`} />
        <filter id={inkId} x="-5%" y="-5%" width="110%" height="110%">
          <feTurbulence type="fractalNoise" baseFrequency="0.95" numOctaves="2" seed="7" result="grain" />
          <feColorMatrix in="grain" type="matrix" values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 -1 1.42" result="speck" />
          <feComposite in="SourceGraphic" in2="speck" operator="in" result="inked" />
          <feTurbulence type="fractalNoise" baseFrequency="0.06" numOctaves="1" seed="3" result="warp" />
          <feDisplacementMap in="inked" in2="warp" scale="1.6" />
        </filter>
      </defs>
      <g filter={`url(#${inkId})`} transform="rotate(-11 66 66)">
        <g fill="none" stroke="currentColor">
          <circle cx="66" cy="66" r="62" strokeWidth="2.8" />
          <circle cx="66" cy="66" r="58.2" strokeWidth="1" />
          <circle cx="66" cy="66" r="40" strokeWidth="1.6" />
          <path d="M50 84h32" strokeWidth="1" />
        </g>
        <text className={styles.pmRing} fill="currentColor">
          <textPath href={`#${pathId}`} textLength={2 * Math.PI * r - 2} lengthAdjust="spacing">
            {RING_TEXT}
          </textPath>
        </text>
        <text x="66" y="77" textAnchor="middle" className={styles.pmOk} fill="currentColor">
          OK
        </text>
      </g>
    </svg>
  );
}
