// Settings › AI USE (round 5, area E; `plans/nostavio-round5-build.md` §2.4,
// `plans/nostavio-import-simplify.md` §5): seven rows in `AiUseKind` order, each a four-position
// control (`Follow` the answer mode, `Ask`, `Automatic`, `Never`), what `Follow` means now
// (`FOLLOWS ANSWERS · ASK`, live with SUBMISSION's Answers), today's runs and tokens, and what
// the app does instead on `Never`. A header line totals the day (`0 AI CALLS TODAY · RULES DID
// THE REST`). A change saves at once (`ai_use.set`) with the section's mark; a refusal puts the
// old position back and says why. Preferences: they work from a paired device too.

import { useEffect, useRef, useState } from "react";
import { setAiUse } from "../host/actions-rules";
import type { AiPosition, AiUse, AiUseKind } from "../host/gen";
import { reloadAiUse, useSettings, useStore } from "../host/store";
import { asHostError } from "../host/transport";
import { FAILED_MS, SAVED_MS } from "../theme/marks";
import { SaveMark, Tag } from "../theme/parts";
import { Segmented } from "./controls";
import { Row } from "./frame";
import { POSITIONS, USES, followWordFor, gateAt, todayWord, totalLine, withPosition } from "./ai-use.logic";
import { automationAgentName, usageByAgent } from "./automation.logic";
import { reasonOf } from "./model";
import styles from "./ai-use.module.css";

type Mark = { state: "saved" } | { state: "failed"; reason: string } | null;

export function AiUseSection() {
  const settings = useSettings();
  const load = useStore((s) => s.aiUse);
  const [pending, setPending] = useState<AiUse | null>(null);
  const [mark, setMark] = useState<Mark>(null);
  const seq = useRef(0);
  const timer = useRef<number | undefined>(undefined);

  useEffect(() => {
    void reloadAiUse();
  }, []);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  const flash = (m: Mark) => {
    setMark(m);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setMark(null), m?.state === "failed" ? FAILED_MS : SAVED_MS);
  };

  const view = load.status === "ready" ? load.value : null;
  const set = settings.status === "ready" ? settings.value : null;
  // `Follow` reads the answer mode as it is now (SUBMISSION may have changed it on this page).
  const answers = set?.answers ?? view?.answers ?? "semiManual";

  const change = (kind: AiUseKind, position: AiPosition) => {
    if (!view) return;
    const next = withPosition(pending ?? view.aiUse, kind, position);
    const n = ++seq.current;
    setPending(next);
    setAiUse(next).then(
      () => {
        if (n !== seq.current) return;
        setPending(null);
        flash({ state: "saved" });
      },
      (e: unknown) => {
        if (n !== seq.current) return;
        setPending(null);
        flash({ state: "failed", reason: reasonOf(asHostError(e)) });
      },
    );
  };

  return (
    <section className={styles.section} aria-labelledby="settings-ai-use">
      <div className={styles.head}>
        <h2 id="settings-ai-use" className={styles.heading}>
          AI USE
        </h2>
        <span className={styles.markSlot} aria-live="polite">
          {mark && <SaveMark state={mark.state} />}
        </span>
      </div>
      {mark?.state === "failed" && (
        <p className={styles.reason} role="alert">
          {mark.reason}. Old value restored.
        </p>
      )}
      {load.status === "loading" && <p className={styles.quiet}>LOADING</p>}
      {load.status === "failed" && (
        <p className={styles.failed}>
          <span>COULD NOT LOAD · {load.error.toUpperCase()}</span>
          <button type="button" className={styles.small} onClick={() => void reloadAiUse()}>
            Try again
          </button>
        </p>
      )}
      {view && (
        <>
          <p className={styles.total}>
            <span className={styles.dot} aria-hidden="true" />
            {totalLine(view.today)}
          </p>
          {USES.map((u) => {
            const position = (pending ?? view.aiUse)[u.kind];
            const today = view.today.find((t) => t.kind === u.kind);
            const breakdown = usageByAgent(today);
            const gate = gateAt(u.kind, position, answers, set?.gapFill ?? null);
            const offInMatching = u.kind === "gapFill" && set?.gapFill === "off" && position !== "never";
            return (
              <Row
                key={u.kind}
                row={`use-${u.kind}`}
                name={<span className={styles.title}>{u.name}{today?.agent && <Tag tone="plain">{automationAgentName(today.agent).toUpperCase()}</Tag>}</span>}
                wrap
                note={
                  <div className={styles.meta}>
                    <p className={styles.facts}>
                      {position === "follow" && <Tag tone="cobalt">{followWordFor(u.kind, answers)}</Tag>}
                      {offInMatching && <Tag tone="citron">OFF IN MATCHING</Tag>}
                      <span className={styles.today}>{todayWord(today)}</span>
                    </p>
                    {breakdown && <p className={styles.today}>{breakdown}</p>}
                    {today?.problem && <p className={styles.problem}>{today.problem}</p>}
                    <p className={styles.instead} data-on={gate === "skip" || undefined}>
                      <span className={styles.insteadWord}>{gate === "skip" ? "INSTEAD" : "ON NEVER"}</span>
                      {u.never}
                    </p>
                  </div>
                }
              >
                <Segmented label={u.name} value={position} options={POSITIONS.map((p) => ({ value: p.value, label: p.label }))} onChange={(p) => change(u.kind, p)} />
              </Row>
            );
          })}
          <p className={styles.foot}>FOLLOW TRACKS ANSWERS IN SUBMISSION</p>
        </>
      )}
    </section>
  );
}
