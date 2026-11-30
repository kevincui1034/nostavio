// The overlay (forked from the website's boarding/overlay.tsx): screen space above the still
// scene — the step's copy (eyebrow, the page's one <h1>, a chip, `LOOK AROUND FIRST →`) turning
// over like the landing's stage copy, and the step track. Round 5: four steps (TOOLS only when
// needed, so the numbers follow the steps shown: `01 YOUR WORK` when the tools are ready) and
// CLEARED. A step already done shows ticked and can be reopened from the track. The window's top
// bar replaces the website's header; there is no account to make.

import { useState, type AnimationEvent, type CSSProperties } from "react";
import { navigate } from "../shell/router";
import { Dart } from "../theme/parts";
import { numberOf, type Step, type StepId } from "./flow";
import styles from "./overlay.module.css";

type Vars = CSSProperties & Record<`--${string}`, string | number>;

const COPY: Record<Step, { name: string; line: string; chip?: string }> = {
  tools: { name: "TOOLS", line: "Are your tools aboard?", chip: "YOUR OWN PLAN" },
  work: { name: "YOUR WORK", line: "Bring your work in.", chip: "NOTHING USED UNTIL YOU CONFIRM" },
  want: { name: "WHAT YOU WANT", line: "What do you want next?", chip: "USED TO FILTER, NEVER SHARED" },
  go: { name: "GO", line: "Ready for take-off?", chip: "CHANGE IT ANY TIME" },
  cleared: { name: "CLEARED", line: "Welcome aboard." },
};

/** The track's labels: one short word each, clear of the pass. */
const LABEL: Record<Step, string> = { tools: "Tools", work: "Work", want: "Want", go: "Go", cleared: "Cleared" };
const line = (i: number): Vars => ({ "--i": i });
/** Lines this long get a slightly smaller size so the block stays clear of the sheet. */
const LONG_LINE = 19;

export type OverlayProps = { step: Step; ready: boolean; done: Record<StepId, boolean>; shown: readonly StepId[]; onOpen: (step: StepId) => void };

/* ------------------------------------------------------------------ */
/* Copy                                                               */
/* ------------------------------------------------------------------ */

function Block({ step, n, leaving, onLeft }: { step: Step; n: string; leaving: boolean; onLeft?: () => void }) {
  const copy = COPY[step];
  const long = copy.line.length >= LONG_LINE ? "" : undefined;
  const onAnimationEnd = (event: AnimationEvent<HTMLDivElement>) => {
    if (leaving && event.target === event.currentTarget) onLeft?.();
  };

  return (
    <div className={leaving ? styles.leaving : styles.block} aria-hidden={leaving || undefined} inert={leaving} onAnimationEnd={onAnimationEnd}>
      <p className={styles.eyebrow} style={line(0)}>
        {n && <span className={styles.num}>{n}</span>} {copy.name}
      </p>
      {leaving ? (
        <p className={styles.line} style={line(1)} data-long={long}>
          {copy.line}
        </p>
      ) : (
        <h1 className={styles.line} style={line(1)} data-long={long}>
          {copy.line}
        </h1>
      )}
      {copy.chip && (
        <p className={styles.chipRow} style={line(2)}>
          <span className={styles.chip}>{copy.chip}</span>
        </p>
      )}
      {step !== "cleared" && (
        <p className={styles.demoRow} style={line(3)}>
          <a
            href="#/deck"
            className={styles.demo}
            onClick={(event) => {
              event.preventDefault();
              navigate({ view: "deck", appId: null });
            }}
          >
            Look around first <span aria-hidden="true">→</span>
          </a>
        </p>
      )}
    </div>
  );
}

function Copy({ step, ready, shown }: { step: Step; ready: boolean; shown: readonly StepId[] }) {
  const n = (s: Step) => (s === "cleared" ? "" : numberOf(s, shown));
  // Which block is leaving, adjusted from the changed props during render (no effect). Changes
  // before `ready` never turn anything over: the first block simply turns in.
  const [flip, setFlip] = useState({ step, ready, prev: null as Step | null });
  if (flip.step !== step || flip.ready !== ready) {
    setFlip({ step, ready, prev: ready && flip.ready ? flip.step : null });
  }
  if (!ready) return null;
  const { prev } = flip;
  return (
    <div className={styles.column}>
      {prev && prev !== step && (
        <Block key={prev} step={prev} n={n(prev)} leaving onLeft={() => setFlip((f) => (f.prev === prev ? { ...f, prev: null } : f))} />
      )}
      <Block key={step} step={step} n={n(step)} leaving={false} />
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Track                                                              */
/* ------------------------------------------------------------------ */

function Track({ step, done, shown, onOpen }: { step: Step; done: Record<StepId, boolean>; shown: readonly StepId[]; onOpen: (step: StepId) => void }) {
  const NODES: { key: Step; label: string }[] = [...shown, "cleared" as const].map((key) => ({ key, label: LABEL[key] }));
  const found = NODES.findIndex((n) => n.key === step);
  const at = Math.max(0, found);
  const ride = at / (NODES.length - 1);
  const cleared = step === "cleared";

  return (
    <div className={styles.track} style={{ "--ride": ride } as Vars}>
      <span className={styles.wire} aria-hidden="true" />
      <span className={styles.wireDone} aria-hidden="true" />
      <ol className={styles.nodes} aria-label="Boarding progress">
        {NODES.map((node, i) => {
          const id = node.key === "cleared" ? null : (node.key as StepId);
          const ticked = cleared || (id !== null && done[id]);
          const state = i === at ? "current" : ticked ? "done" : "todo";
          const style = { "--at": i / (NODES.length - 1) } as Vars;
          return (
            <li key={node.key} className={styles.node} data-state={state} aria-current={state === "current" ? "step" : undefined} style={style}>
              {state === "done" && id && !cleared ? (
                <button type="button" className={styles.nodeButton} aria-label={`${node.label}, done. Open`} onClick={() => onOpen(id)}>
                  <span className={styles.nodeLabel}>{node.label}</span>
                  <span className={styles.dot} aria-hidden="true">
                    <Tick />
                  </span>
                </button>
              ) : (
                <>
                  <span className={styles.nodeLabel}>
                    {node.label}
                    {state === "done" && <span className="sr-only">, done</span>}
                  </span>
                  <span className={styles.dot} aria-hidden="true">
                    {state === "current" && <span className={styles.core} />}
                    {state === "done" && <Tick />}
                  </span>
                </>
              )}
            </li>
          );
        })}
      </ol>
      <span className={styles.dart} aria-hidden="true">
        <Dart size={16} className={styles.dartIcon} />
      </span>
    </div>
  );
}

function Tick() {
  return (
    <svg className={styles.tick} width="7" height="7" viewBox="0 0 8 8" fill="none" aria-hidden="true" focusable="false">
      <path d="M1.6 4.2 3.3 5.8 6.4 2.4" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

/* ------------------------------------------------------------------ */
/* Overlay                                                            */
/* ------------------------------------------------------------------ */

export function Overlay({ step, ready, done, shown, onOpen }: OverlayProps) {
  const count = shown.filter((s) => done[s]).length;
  return (
    <main className={styles.main} data-step={step}>
      <Copy step={step} ready={ready} shown={shown} />
      {ready && <Track step={step} done={done} shown={shown} onOpen={onOpen} />}
      <p className="sr-only" role="status">
        {ready ? `${count} of ${shown.length} steps done` : ""}
      </p>
    </main>
  );
}
