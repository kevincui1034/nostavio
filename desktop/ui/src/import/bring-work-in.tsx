// "Bring your work in" as one component (round 5, area E): the drop area, the doors, the source
// rows, the projects checklist, then the review list. Used whole by `#/import` (import.tsx, in
// its Stage) and embedded by first run's YOUR WORK step (boarding).
//
// CONTRACT (fixed; boarding builds against it):
//   <BringWorkIn embedded onSkip onApplied />
//   - embedded: inside first run. No Stage, no serif title (the overlay carries the step's copy),
//     fills its container's width and scrolls inside its own box (give it a bounded height).
//   - onSkip: shown as `Skip for now` when given (first run).
//   - onApplied: called once after `Add to my bank` succeeded (first run moves on with `Next`).
// The screen's state (sources read, the review) lives in import/session.ts for the window's
// life, so leaving and coming back (or turning the boarding pass) keeps it.
//
// Three phases: gathering (drop, doors, rows, the checklist; `Review what we found`), the review
// (`Add to my bank`), and what was added (with a link to the Bank and `Bring more in`). The foot
// is sticky at the bottom of the scroller in every phase.

import { useEffect, useRef } from "react";
import type { AiGate } from "../host/gen";
import { useBank, useConn, useSettings } from "../host/store";
import { navigate } from "../shell/router";
import { gateOf } from "../settings/ai-use.logic";
import { cx, Icon, InkPill, LongCall } from "../theme/parts";
import { useNow, nowMs } from "../host/time";
import { CodeDoors, CodeQuestion } from "./code-doors";
import { DropArea } from "./drop-area";
import { ProjectsList } from "./projects-list";
import { withTicked } from "./projects";
import { totals } from "./review";
import { ReviewList } from "./review-list";
import { applyNow, backToSources, bringMore, startReview, useSession, type Applied } from "./session";
import { SourceList } from "./source-list";
import { readBatches, stillReading } from "./sources";
import styles from "./bring-work-in.module.css";

export type BringWorkInProps = {
  embedded?: boolean;
  onSkip?: () => void;
  onApplied?: () => void;
};

export function BringWorkIn({ embedded = false, onSkip, onApplied }: BringWorkInProps) {
  const s = useSession();
  const root = useRef<HTMLDivElement>(null);
  // A new phase starts at its top (the scroller is the sheet around this screen).
  useEffect(() => {
    const scroller = root.current?.parentElement;
    if (scroller) scroller.scrollTop = 0;
  }, [s.phase]);
  const { host } = useConn();
  const remote = host.kind === "remote";
  const settings = useSettings();
  const bank = useBank();
  const set = settings.status === "ready" ? settings.value : null;
  const aiGate: AiGate = set ? gateOf("importFallback", set.aiUse.importFallback, set.answers) : "ask";
  const draftGate: AiGate = set ? gateOf("draftBullets", set.aiUse.draftBullets, set.answers) : "skip";

  const coder = s.coder ?? s.suggested;
  const reading = stillReading(s.sources);
  const ready = withTicked(readBatches(s.sources), s.projects).length;
  const finding = s.sources.some((r) => r.source?.kind === "projects" && r.state === "reading");
  const githubBusy = s.sources.some((r) => r.source?.kind === "github" && r.state === "reading");

  return (
    <div ref={root} className={cx(styles.root, embedded && styles.embedded)} data-phase={s.phase}>
      <div className={styles.body}>
        {s.phase === "gather" && (
          <>
            <DropArea remote={remote} compact={embedded || s.sources.length > 0} note={s.note} />
            <SourceList rows={s.sources} aiGate={aiGate} />
            <CodeQuestion coder={s.coder} suggested={s.suggested} />
            {coder === true && <CodeDoors remote={remote} finding={finding} githubBusy={githubBusy} />}
            {coder === true && s.projects.items.length > 0 && <ProjectsList state={s.projects} />}
          </>
        )}
        {s.phase === "review" && s.review && (
          <>
            <div className={styles.reviewHead}>
              <button type="button" className={styles.back} onClick={backToSources}>
                <Icon name="arrow" size={12} className={styles.backArrow} />
                <span>SOURCES</span>
              </button>
              <span className={styles.reviewWord}>REVIEW · NOTHING IS USED UNTIL YOU CONFIRM</span>
            </div>
            {s.found && (
              <div className={styles.foundHead}>
                <p className={styles.foundLine}>{s.found}</p>
                {/* H7: where the GitHub name came from, quietly under the headline. */}
                {s.foundFrom && <p className={styles.foundFrom}>{s.foundFrom}</p>}
              </div>
            )}
            <ReviewList model={s.review} draftGate={draftGate} held={s.held} bank={bank.status === "ready" ? bank.value : null} />
          </>
        )}
        {s.phase === "applied" && s.applied && <AppliedPanel applied={s.applied} embedded={embedded} />}
      </div>

      <Foot
        phase={s.phase}
        embedded={embedded}
        onSkip={onSkip}
        onApplied={onApplied}
        sources={s.sources.length}
        reading={reading}
        ready={ready}
        hasReview={s.review !== null}
        reviewing={s.reviewing}
        reviewError={s.reviewError}
        applying={s.applying}
        applyError={s.applyError}
        draftGate={draftGate}
      />
    </div>
  );
}

function Foot(p: {
  phase: "gather" | "review" | "applied";
  embedded: boolean;
  onSkip?: () => void;
  onApplied?: () => void;
  sources: number;
  reading: number;
  ready: number;
  hasReview: boolean;
  reviewing: boolean;
  reviewError: string | null;
  applying: boolean;
  applyError: string | null;
  draftGate: AiGate;
}) {
  const s = useSession();
  const now = useNow(1000, p.reviewing || p.applying);
  const busyFor = Math.max(0, Math.round((Math.max(now, nowMs()) - s.since) / 1000));
  if (p.phase === "applied") return null;
  const skip = p.onSkip && (
    <button type="button" className={styles.skip} onClick={p.onSkip}>
      Skip for now
    </button>
  );
  if (p.phase === "review" && s.review) {
    const t = totals(s.review);
    const none = t.toAdd + t.changes === 0;
    return (
      <div className={styles.foot}>
        <p className={styles.count} aria-live="polite">
          <span className={styles.big}>{t.toAdd}</span> TO ADD · <span className={styles.big}>{t.changes}</span> CHANGE{t.changes === 1 ? "" : "S"}
        </p>
        {p.applyError && (
          <p className={styles.problem} role="alert">
            {p.applyError}
          </p>
        )}
        <span className={styles.actions}>
          {skip}
          {p.applying ? (
            <LongCall word="ADDING" seconds={busyFor} />
          ) : (
            <InkPill icon="check" disabled={none} onClick={() => void applyNow(p.draftGate === "run", p.onApplied)}>
              Add to my bank
            </InkPill>
          )}
        </span>
      </div>
    );
  }
  const waiting = p.reading > 0;
  return (
    <div className={styles.foot}>
      <p className={styles.count}>
        {p.sources === 0 ? "NOTHING READ YET" : `${p.sources} SOURCE${p.sources === 1 ? "" : "S"}${waiting ? ` · ${p.reading} READING` : ""}`}
      </p>
      {p.reviewError && (
        <p className={styles.problem} role="alert">
          {p.reviewError}
        </p>
      )}
      <span className={styles.actions}>
        {skip}
        {p.hasReview && !p.reviewing && (
          <button type="button" className={styles.skip} onClick={() => void startReview()} disabled={p.ready === 0 || waiting}>
            Back to the review
          </button>
        )}
        {p.reviewing ? (
          <LongCall word="SORTING" seconds={busyFor} />
        ) : (
          <InkPill disabled={p.ready === 0 || waiting} onClick={() => void startReview()}>
            Review what we found
          </InkPill>
        )}
      </span>
    </div>
  );
}

function AppliedPanel({ applied, embedded }: { applied: Applied; embedded: boolean }) {
  const now = useNow(1000, applied.drafting === "running");
  const draftFor = Math.max(0, Math.round((Math.max(now, nowMs()) - applied.draftAt) / 1000));
  return (
    <div className={styles.applied}>
      <span className={styles.stamp} aria-hidden="true">
        <Icon name="check" size={22} />
      </span>
      <p className={styles.appliedEyebrow}>ADDED TO YOUR FILE</p>
      <h2 className={styles.appliedTitle}>In your bank now.</h2>
      <p className={styles.appliedLine}>{applied.parts.length > 0 ? applied.parts.join(" · ") : "NOTHING NEW"}</p>
      {applied.drafting === "running" && <LongCall word={`DRAFTING BULLETS FOR ${applied.draftFor}`} seconds={draftFor} />}
      {applied.drafting === "done" && <p className={styles.appliedLine}>BULLETS DRAFTED FOR {applied.draftFor} · VERIFY THEM IN WORK</p>}
      {applied.drafting === "failed" && (
        <p className={styles.problem} role="alert">
          {applied.draftReason ?? "The drafts did not come back."}
        </p>
      )}
      <span className={styles.appliedActions}>
        {!embedded && (
          <InkPill onClick={() => navigate({ view: "bank", sheet: "work" })}>Open the file</InkPill>
        )}
        <button type="button" className={styles.skip} onClick={bringMore}>
          Bring more in
        </button>
      </span>
    </div>
  );
}
