// Dossier — one application (forked from the website's dossier.tsx). Owned by area 2 (Dossier);
// round 3 additions by G.
// Left: identity, live status, one citron card per open need (deck/needs), the flight track,
// its mono actions and the facts line (`STEP 3 OF 7` while a multi-step portal runs). Right: the
// pile (deck/pile) with six sheets: PROOF · RESUME · ANSWERS · LOG · TRACK · POSTING. Keyed by
// app id in the deck, so all local state (and the entrance) resets per application. Each need
// card calls its own action. A stop because the site already had an application reads
// `Already applied there.` and offers no Retry.

import { useCallback, useEffect, useId, useMemo, useRef, useState, type CSSProperties } from "react";
import { retryApp, stopApp, takeOver } from "../host/actions";
import { openLink } from "../host/links";
import { useInterruptedMark } from "../host/interrupted-marks";
import { clock, clockSeconds, day, duration } from "../host/time";
import { MARK_TAG } from "../settings/interrupted.logic";
import { useConfirmOnce } from "../theme/confirm";
import { Dart, Icon, STAGE_LABEL, StatusChip, Tag, cx } from "../theme/parts";
import type { DossierProps } from "./contracts";
import { SHEET_IDS, initialOrder } from "./front-sheet";
import { STAGES, type DeckApp as Application, type SheetId, type StageId } from "./model";
import { failLine } from "./needs/drafts";
import { NeedStack, STEP_WORD, compactTokens } from "./needs/needs";
import { Pile } from "./pile/pile";
import { AnswersSheet, matchesRow } from "./sheets/answers";
import { LogSheet } from "./sheets/log";
import { PostingSheet } from "./sheets/posting";
import { ProofSheet } from "./sheets/proof";
import { ResumeSheet } from "./sheets/resume";
import { TrackSheet } from "./sheets/track";
import { stepWords } from "./sheets/track.logic";
import styles from "./dossier.module.css";

/** Track rows bring a sheet forward. */
const STAGE_SHEET: Record<StageId, SheetId> = {
  read: "log",
  tailor: "resume",
  fill: "answers",
  submit: "proof",
};

/** Round 3 adds TRACK and POSTING. */
const SHEETS: SheetId[] = ["proof", "resume", "answers", "log", "track", "posting"];

function metaLine(app: Application): string {
  if (app.status === "flying") return duration(app.elapsed);
  // The chip already says Queued: the meta gives the place in line.
  if (app.status === "queued") return app.queuePosition ? `PLACE ${app.queuePosition}` : "";
  if (app.check) return "NOT CONFIRMED";
  if (app.status === "needs-you") return "HOLDING";
  if (app.status === "submitted") {
    const at = app.proof?.submittedAt ?? app.stageAt.submit ?? app.updatedAt;
    return `${day(at).toUpperCase()}, ${clock(at)}`;
  }
  return `AT ${STAGE_LABEL[app.stage].toUpperCase()}`;
}

/** A stop the window says its own way: the site already had an application. */
const ALREADY_APPLIED = "Already applied there.";

/** A multi-step portal is still being worked through (not sent, not stopped). */
function wizardRunning(app: Application): boolean {
  return app.wizard !== null && app.status !== "submitted" && app.status !== "stopped";
}

/** `STEP 3 OF 7 · RESUME REUSED · 15 OF 21 · 40K TOKENS` */
function factsLine(app: Application): string {
  const parts: string[] = [];
  const step = wizardRunning(app) ? stepWords(app.wizard, true) : null;
  if (step) parts.push(step);
  if (app.resume.step) parts.push(`RESUME ${STEP_WORD[app.resume.step]}`);
  if (app.resume.total > 0) parts.push(`${app.resume.covered} OF ${app.resume.total}`);
  if (app.tokens > 0) parts.push(`${compactTokens(app.tokens)} TOKENS`);
  return parts.join(" · ");
}

/* ------------------------------------------------------------------ */
/* Dossier                                                            */
/* ------------------------------------------------------------------ */

export function Dossier({ app, onClose, sheet = null, onSheet }: DossierProps) {
  const headingId = useId();
  const headingRef = useRef<HTMLHeadingElement>(null);

  const [first] = useState(() => initialOrder(app, sheet));
  const [front, setFront] = useState<SheetId>(first[0]);
  // Home round: a route that names another sheet (Back, Forward, a link) brings it forward.
  const [seenSheet, setSeenSheet] = useState(sheet);
  if (seenSheet !== sheet) {
    setSeenSheet(sheet);
    if (sheet && SHEET_IDS.includes(sheet) && sheet !== front) setFront(sheet);
  }
  // The sheet in front goes back to the route (a replace), so a link or Home can return to it.
  const reported = useRef(front);
  useEffect(() => {
    if (reported.current === front) return;
    reported.current = front;
    onSheet?.(front);
  }, [front, onSheet]);
  // When the open application becomes submitted, the pile turns to Proof by itself.
  const [seenStatus, setSeenStatus] = useState(app.status);
  if (seenStatus !== app.status) {
    setSeenStatus(app.status);
    if (app.status === "submitted") setFront("proof");
  }

  const select = useCallback((sheet: SheetId) => setFront(sheet), []);
  const focusHeading = useCallback(() => headingRef.current?.focus({ preventScroll: true }), []);

  useEffect(() => {
    focusHeading();
  }, [focusHeading]);

  const answers = app.answers.length + app.needs.filter((n) => n.kind === "question" && !matchesRow(app, n.fieldLabel, n.prompt)).length;
  const sheets = useMemo(
    () =>
      SHEETS.map((id) => {
        const props = { app, active: front === id, onJump: select };
        switch (id) {
          case "proof":
            return { id, label: "PROOF", node: <ProofSheet {...props} /> };
          case "resume":
            return { id, label: "RESUME", node: <ResumeSheet {...props} /> };
          case "answers":
            return { id, label: "ANSWERS", ...(answers > 0 ? { count: answers } : {}), node: <AnswersSheet {...props} /> };
          case "log":
            return { id, label: "LOG", ...(app.log.length > 0 ? { count: app.log.length } : {}), node: <LogSheet {...props} /> };
          case "track":
            return { id, label: "TRACK", node: <TrackSheet {...props} /> };
          case "posting":
            return { id, label: "POSTING", node: <PostingSheet {...props} /> };
        }
      }),
    [app, front, select, answers],
  );

  const facts = factsLine(app);
  const interrupted = useInterruptedMark(app.id);

  return (
    <article
      className={styles.root}
      data-status={app.status}
      data-needs={app.needs.length > 0 || app.check || undefined}
      aria-labelledby={headingId}
    >
      <div className={styles.top}>
        <button type="button" className={styles.back} onClick={onClose}>
          <Icon name="arrow" size={15} className={styles.backArrow} />
          <span>Chart</span>
        </button>
        <p className={styles.fig} aria-hidden="true">
          <span>FIG. 03</span>
          <span className={styles.figSub}>DOSSIER</span>
          <span className={styles.figRule} />
        </p>
      </div>

      <div className={styles.left}>
        <header className={styles.identity}>
          <p className={styles.eyebrow}>
            <span>{app.company}</span>
            {app.location && (
              <>
                <span aria-hidden="true" className={styles.eyebrowDot}>
                  ·
                </span>
                <span>{app.location}</span>
              </>
            )}
          </p>
          <h2 id={headingId} ref={headingRef} tabIndex={-1} className={cx(styles.role, !app.role && styles.roleEmpty)}>
            {app.role || "Reading posting…"}
          </h2>
          <p className={styles.status}>
            <StatusChip status={app.status} check={app.check} />
            <span className={styles.meta}>{metaLine(app)}</span>
          </p>
          {/* After an update closed its tab: the tag, and what happens next in one line. */}
          {interrupted && (
            <div className={styles.interrupted} data-interrupted={interrupted.phase}>
              <Tag>{MARK_TAG}</Tag>
              <p className={styles.interruptedLine}>{interrupted.line}</p>
            </div>
          )}
        </header>

        <div className={styles.needs}>
          <NeedStack app={app} onSheet={select} onSettled={focusHeading} />
        </div>

        <Track app={app} onJump={select} />

        <Actions app={app} tabGone={interrupted !== null && interrupted.phase !== "filling"} />
        {facts && <p className={styles.facts}>{facts}</p>}
      </div>

      <Pile
        className={styles.pile}
        sheets={sheets}
        front={front}
        onFront={(id) => select(id as SheetId)}
        initialOrder={first}
        label="Sheets"
      />
    </article>
  );
}

/* ------------------------------------------------------------------ */
/* Actions under the track                                            */
/* ------------------------------------------------------------------ */

const TAB_NEEDS = new Set(["captcha", "signIn", "submitYourself"]);

/** A browser tab exists from the form onward, or whenever a need asks for one. */
function tabCanExist(app: Application): boolean {
  if (app.status === "queued" || app.status === "submitted" || app.status === "stopped") return false;
  return app.stage === "fill" || app.stage === "submit" || app.needs.some((n) => TAB_NEEDS.has(n.kind));
}

/** `tabGone`: an update closed its tab and nothing opened it again yet (nothing to take over). */
function Actions({ app, tabGone = false }: { app: Application; tabGone?: boolean }) {
  // `Stop?` takes focus to its safe answer; going back returns it to Stop.
  const confirm = useConfirmOnce<"stop">();
  const asking = confirm.asking === "stop";
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const run = (call: () => Promise<unknown>) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    call().then(
      () => {
        setBusy(false);
        confirm.cancel();
      },
      (e) => {
        setBusy(false);
        confirm.cancel();
        setError(failLine(e));
      },
    );
  };

  const stoppable = app.status !== "submitted" && app.status !== "stopped";

  return (
    <div className={styles.actionsWrap}>
      <p className={styles.actions}>
        {tabCanExist(app) && !tabGone && !asking && (
          <button
            type="button"
            className={styles.posting}
            onClick={() => void takeOver(app.id, app.company).catch((e) => setError(failLine(e)))}
          >
            <span>Take over tab</span>
          </button>
        )}
        {stoppable &&
          (asking ? (
            <span className={styles.ask} aria-label="Stop this application?" {...confirm.group}>
              <span className={styles.askWord}>Stop?</span>
              <button type="button" className={styles.posting} aria-disabled={busy || undefined} onClick={() => run(() => stopApp(app.id))}>
                <span>Yes</span>
              </button>
              <button type="button" className={styles.posting} {...confirm.safe("stop")} onClick={confirm.cancel}>
                <span>No</span>
              </button>
            </span>
          ) : (
            <button type="button" className={styles.posting} {...confirm.trigger("stop")} onClick={() => confirm.ask("stop")}>
              <span>Stop</span>
            </button>
          ))}
        {app.status === "stopped" && app.stopCode !== "alreadyApplied" && (
          <button type="button" className={styles.posting} aria-disabled={busy || undefined} onClick={() => run(() => retryApp(app.id))}>
            <span>Retry</span>
          </button>
        )}
        {!asking && (
          <a
            className={styles.posting}
            href={app.url}
            onClick={(event) => {
              event.preventDefault();
              void openLink(app.url);
            }}
          >
            <span>Open posting</span>
            <Icon name="arrowUpRight" size={13} className={styles.postingArrow} />
          </a>
        )}
      </p>
      {error && (
        <p className={styles.actionError} role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Flight track                                                       */
/* ------------------------------------------------------------------ */

type NodeState = "done" | "active" | "needs" | "failed" | "todo";
type WireState = "done" | "flow" | "hold" | "todo";

function Track({ app, onJump }: { app: Application; onJump: (sheet: SheetId) => void }) {
  const at = STAGES.findIndex((s) => s.id === app.stage);
  const submitted = app.status === "submitted";
  const stopped = app.status === "stopped";
  const queued = app.status === "queued";

  const nodeState = (i: number): NodeState => {
    if (submitted || i < at) return "done";
    if (i > at || queued) return "todo";
    if (stopped) return "failed";
    return app.status === "needs-you" ? "needs" : "active";
  };
  const wireState = (i: number): WireState => {
    if (submitted || i < at) return "done";
    if (i > at || stopped || queued) return "todo";
    return app.status === "needs-you" ? "hold" : "flow";
  };

  const showDart = !submitted && !stopped && !queued;
  const last = STAGES.length - 1;
  const fraction = Math.max(0, Math.min(1, (app.progress - at * 0.25) / 0.25));

  return (
    <div className={styles.track} data-status={app.status}>
      <ol className={styles.rows}>
        {STAGES.map((stage, i) => {
          const state = nodeState(i);
          const live = state === "active" || state === "needs";
          const stopNote = app.stopCode === "alreadyApplied" ? ALREADY_APPLIED : app.stopReason;
          const note =
            state === "failed" ? stopNote : state === "active" ? (app.doing ?? app.stageNote[stage.id]) : app.stageNote[stage.id];
          const time = app.stageAt[stage.id];
          return (
            <li key={stage.id} className={styles.stage} data-state={state}>
              <button type="button" className={styles.row} aria-current={live ? "step" : undefined} onClick={() => onJump(STAGE_SHEET[stage.id])}>
                <StageNode state={state} />
                <span className={styles.rowText}>
                  <span className={styles.rowLabel}>{stage.label}</span>
                  {note && <span className={styles.rowNote}>{note}</span>}
                </span>
                <span className={styles.rowTime}>{time && state === "done" ? clockSeconds(time) : ""}</span>
              </button>
              {(i < last || (showDart && at === last)) && (
                <svg className={styles.wire} data-wire={wireState(i)} data-stub={i === last || undefined} aria-hidden="true" focusable="false">
                  <line x1="1" y1="0" x2="1" y2="100%" />
                </svg>
              )}
            </li>
          );
        })}
      </ol>
      {showDart && (
        <span
          className={styles.dart}
          data-hold={app.status === "needs-you" || undefined}
          style={{ "--at": at, "--f": fraction.toFixed(3) } as CSSProperties}
          aria-hidden="true"
        >
          <Dart size={16} className={styles.dartIcon} />
        </span>
      )}
    </div>
  );
}

function StageNode({ state }: { state: NodeState }) {
  return (
    <span className={styles.node} data-state={state} aria-hidden="true">
      {state === "done" && <Icon name="check" size={12} className={styles.nodeIcon} />}
      {state === "failed" && <Icon name="cross" size={11} className={styles.nodeIcon} />}
      {state === "needs" && (
        <svg className={styles.nodeIcon} width="12" height="12" viewBox="0 0 12 12" fill="none">
          <path d="M6 3v3.6M6 8.9v.05" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
        </svg>
      )}
      {state === "active" && <span className={styles.nodeCore} />}
    </span>
  );
}
