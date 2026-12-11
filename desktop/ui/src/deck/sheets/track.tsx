// TrackSheet (round 3, spec §6.3): what happened after applying. The outcome track in the
// dossier track's language (`Sent` → `Interview` → `Offer` on the main line; `Rejected`,
// `No reply`, `Withdrawn` as end states below), each node a button that records that outcome
// (`setTracking`) and shows its date once reached; going back along the track asks once. The
// current outcome's date can be corrected. A follow-up day (citron when due), notes that save on
// pause and on blur and never lose their text, the source tag, and the no-reply suggestion
// (`Mark` / `Not yet`). Before submission only notes and the follow-up work.
//
// Honesty: an outcome is only ever set by the user's press; `No reply` is only suggested.

import { useCallback, useEffect, useId, useRef, useState, type CSSProperties, type ChangeEvent } from "react";
import { setTracking } from "../../host/actions";
import type { Outcome, Tracking, TrackingPatch } from "../../host/gen";
import { useSettings, useTracking } from "../../host/store";
import { day, useNow } from "../../host/time";
import { asHostError } from "../../host/transport";
import { useConfirmOnce } from "../../theme/confirm";
import { FAILED_MS, SAVED_MS } from "../../theme/marks";
import { Icon, SaveMark, Tag, cx } from "../../theme/parts";
import type { SheetProps } from "../contracts";
import type { DeckApp } from "../model";
import { SheetHead } from "./sheet-parts";
import {
  ENDS,
  MAIN,
  NOTES_MAX,
  OUTCOME_LABEL,
  SOURCE_WORD,
  dayOfIso,
  followUpState,
  followUpWords,
  isDue,
  isEarlier,
  isoOfDay,
  localDay,
  noReplyDays,
  noReplyDue,
  notesCounter,
  outcomeTrack,
  shortDay,
  type NodeState,
} from "./track.logic";
import { clearUnsent, keepUnsent, unsentFor } from "./unsent-notes";
import styles from "./track.module.css";

/** Notes save this long after the last key. */
const PAUSE_MS = 900;

type Mark = { state: "saving" | "saved" | "failed"; reason?: string } | null;

/** A save mark that clears itself (`SAVED` briefly, a failure for longer). */
function useMark() {
  const [mark, setMark] = useState<Mark>(null);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const set = useCallback((next: Mark) => {
    window.clearTimeout(timer.current);
    setMark(next);
    if (next && next.state !== "saving") {
      timer.current = window.setTimeout(() => setMark(null), next.state === "saved" ? SAVED_MS : FAILED_MS);
    }
  }, []);
  return [mark, set] as const;
}

/** The notes field's line for text an earlier visit could not save (`. Kept here.` follows). */
const NOT_SAVED_BEFORE = "These notes were not saved last time";

const reasonOf = (e: unknown) => asHostError(e).message.replace(/\.$/, "");

export function TrackSheet({ app }: SheetProps) {
  const t = useTracking(app.id);
  const source = t?.source ?? app.origin;
  const sent = app.hostStatus === "submitted";
  return (
    <div className={styles.root}>
      <SheetHead label="TRACK">
        <Tag>{SOURCE_WORD[source]}</Tag>
      </SheetHead>
      <Outcomes app={app} row={t ?? null} sent={sent} />
      <FollowUpRow appId={app.id} day={t?.followUp ?? null} />
      <Notes appId={app.id} notes={t?.notes ?? ""} />
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* The outcome track                                                  */
/* ------------------------------------------------------------------ */

function Outcomes({ app, row, sent }: { app: DeckApp; row: Tracking | null; sent: boolean }) {
  const settings = useSettings();
  const now = useNow(60_000);
  const sentAt = app.proof?.submittedAt ?? null;
  const view = outcomeTrack(row, sent, sentAt);
  const confirm = useConfirmOnce<Outcome>();
  const [busy, setBusy] = useState<Outcome | "dismiss" | null>(null);
  const [error, setError] = useState<string | null>(null);

  const run = (key: Outcome | "dismiss", patch: TrackingPatch) => {
    if (busy) return;
    setBusy(key);
    setError(null);
    setTracking(app.id, patch).then(
      () => {
        setBusy(null);
        confirm.cancel();
      },
      (e) => {
        setBusy(null);
        confirm.cancel();
        setError(reasonOf(e));
      },
    );
  };

  const pick = (o: Outcome) => {
    if (!sent || busy || o === view.current) return;
    if (isEarlier(view.current, o)) confirm.ask(o);
    else run(o, { kind: "outcome", outcome: o, at: null });
  };

  const due = sent && noReplyDue(row, now);
  const days = noReplyDays(settings.status === "ready" ? settings.value.tracking.noReplyDays : null, sentAt, row?.noReplyAfter ?? null);
  const asking = confirm.asking;

  const node = (o: Outcome) => (
    <OutcomeNode
      key={o}
      outcome={o}
      state={view.nodes[o].state}
      at={view.nodes[o].at}
      sent={sent}
      busy={busy === o}
      confirmProps={confirm.trigger(o)}
      onPick={() => pick(o)}
      onDate={(at) => run(o, { kind: "outcome", outcome: o, at })}
      editable={view.current === o && o !== "waiting"}
      maxDay={localDay(now)}
    />
  );

  return (
    <section className={styles.outcome} aria-label="Outcome" data-sent={sent || undefined} data-ended={view.ended || undefined}>
      <h4 className={styles.label}>OUTCOME</h4>
      {!sent && <p className={styles.notSent}>NOT SENT YET</p>}
      <ol className={styles.main} style={{ "--from": view.from } as CSSProperties}>
        {MAIN.map((o, i) => (
          <li key={o} className={styles.step}>
            {node(o)}
            {i < MAIN.length - 1 && (
              <svg className={styles.wire} data-wire={view.wires[i]} aria-hidden="true" focusable="false">
                <line x1="0" y1="1" x2="100%" y2="1" />
              </svg>
            )}
          </li>
        ))}
      </ol>
      <div className={styles.endsWrap}>
        <span className={styles.endsLabel} aria-hidden="true">
          OR
        </span>
        <ol className={styles.ends} aria-label="Ends">
          {ENDS.map((o) => (
            <li key={o} className={styles.endStep} data-state={view.nodes[o].state}>
              <span className={styles.tick} aria-hidden="true" />
              {node(o)}
            </li>
          ))}
        </ol>
      </div>

      {asking && (
        <p className={styles.ask} aria-label={`Back to ${OUTCOME_LABEL[asking]}?`} {...confirm.group}>
          <span className={styles.askWord}>Back to {OUTCOME_LABEL[asking]}?</span>
          <button type="button" className={styles.link} aria-disabled={busy !== null || undefined} onClick={() => run(asking, { kind: "outcome", outcome: asking, at: null })}>
            Yes
          </button>
          <button type="button" className={styles.link} {...confirm.safe(asking)} onClick={confirm.cancel}>
            No
          </button>
        </p>
      )}

      {due && (
        <div className={styles.suggest} role="group" aria-label="No reply suggestion">
          <span className={styles.suggestDot} aria-hidden="true" />
          <span className={styles.suggestText}>No reply in {days} days</span>
          <button
            type="button"
            className={styles.inkSmall}
            aria-disabled={busy !== null || undefined}
            onClick={() => run("noReply", { kind: "outcome", outcome: "noReply", at: null })}
          >
            Mark
          </button>
          <button type="button" className={styles.link} aria-disabled={busy !== null || undefined} onClick={() => run("dismiss", { kind: "dismissNoReply" })}>
            Not yet
          </button>
        </div>
      )}

      {error && (
        <p className={styles.error} role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

function OutcomeNode({
  outcome,
  state,
  at,
  sent,
  busy,
  editable,
  maxDay,
  confirmProps,
  onPick,
  onDate,
}: {
  outcome: Outcome;
  state: NodeState;
  at: string | null;
  sent: boolean;
  busy: boolean;
  editable: boolean;
  /** Today: an outcome cannot be dated in the future. */
  maxDay: string;
  confirmProps: Record<string, string>;
  onPick: () => void;
  onDate: (at: string) => void;
}) {
  const current = state === "current";
  const reached = current || state === "passed";
  return (
    <span className={styles.node} data-state={state} data-busy={busy || undefined}>
      <button
        type="button"
        className={styles.nodeButton}
        aria-pressed={current}
        aria-disabled={!sent || current || undefined}
        aria-label={sent ? `${OUTCOME_LABEL[outcome]}${current ? ", current" : ""}` : `${OUTCOME_LABEL[outcome]}, not sent yet`}
        {...confirmProps}
        onClick={onPick}
      >
        <span className={styles.disc} aria-hidden="true">
          {state === "passed" && <Icon name="check" size={12} className={styles.discIcon} />}
          {current && <span className={styles.core} />}
        </span>
        <span className={styles.nodeLabel}>{OUTCOME_LABEL[outcome]}</span>
      </button>
      {editable && at ? (
        <DateButton
          day={dayOfIso(at)}
          max={maxDay}
          label={`${OUTCOME_LABEL[outcome]} on ${day(at)}. Correct the date`}
          className={styles.dateFix}
          onPick={(d) => {
            const next = isoOfDay(d);
            if (next && d !== dayOfIso(at)) onDate(next);
          }}
        />
      ) : (
        <span className={styles.date}>{reached && at ? day(at).toUpperCase() : " "}</span>
      )}
    </span>
  );
}

/**
 * A day shown in mono (`24 NOV`) that opens the system's date picker; the picker's own field is
 * kept out of sight so every date on the sheet reads the same way.
 */
function DateButton({
  day: value,
  min,
  max,
  empty = "",
  label,
  className,
  onPick,
}: {
  day: string;
  min?: string;
  max?: string;
  empty?: string;
  label: string;
  className?: string;
  onPick: (day: string) => void;
}) {
  const ref = useRef<HTMLInputElement>(null);
  const open = () => {
    const el = ref.current;
    if (!el) return;
    try {
      el.showPicker();
    } catch {
      el.focus();
    }
  };
  return (
    <span className={styles.dateWrap}>
      <button type="button" className={cx(styles.dateButton, className)} aria-label={label} onClick={open}>
        <span>{value ? shortDay(value) : empty}</span>
        <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
          <rect x="2.25" y="3.25" width="11.5" height="10.5" rx="2" />
          <path d="M2.25 6.75h11.5M5.5 1.75v3M10.5 1.75v3" />
        </svg>
      </button>
      <input
        ref={ref}
        className={styles.dateHidden}
        type="date"
        tabIndex={-1}
        aria-hidden="true"
        value={value}
        min={min}
        max={max}
        onChange={(e: ChangeEvent<HTMLInputElement>) => {
          if (e.target.value) onPick(e.target.value);
        }}
      />
    </span>
  );
}

/* ------------------------------------------------------------------ */
/* Follow-up                                                          */
/* ------------------------------------------------------------------ */

function FollowUpRow({ appId, day: value }: { appId: string; day: string | null }) {
  const now = useNow(60_000);
  const today = localDay(now);
  const f = followUpState(value, today);
  const [mark, setMark] = useMark();
  const id = useId();

  const save = (next: string | null) => {
    setMark({ state: "saving" });
    setTracking(appId, { kind: "followUp", day: next }).then(
      () => setMark({ state: "saved" }),
      (e) => setMark({ state: "failed", reason: reasonOf(e) }),
    );
  };

  return (
    <section className={styles.block} aria-labelledby={id}>
      <div className={styles.blockHead}>
        <h4 id={id} className={styles.label}>
          FOLLOW UP
        </h4>
        {mark && mark.state !== "saving" && <SaveMark state={mark.state} />}
      </div>
      <div className={styles.followRow} data-due={isDue(f) || undefined}>
        <DateButton
          day={value ?? ""}
          min={today}
          empty="PICK A DAY"
          label={value ? `Follow up on ${shortDay(value)}. Change the day` : "Pick a follow-up day"}
          className={styles.dayButton}
          onPick={(v) => {
            if (v !== value) save(v);
          }}
        />
        {value && (
          <button type="button" className={styles.link} onClick={() => save(null)}>
            Clear
          </button>
        )}
        {f.state !== "none" && (
          <span className={cx(styles.dueWord, isDue(f) && styles.dueOn)}>
            {isDue(f) && <span className={styles.dueDot} aria-hidden="true" />}
            {followUpWords(f)}
          </span>
        )}
      </div>
      {mark?.state === "failed" && (
        <p className={styles.error} role="alert">
          {mark.reason}
        </p>
      )}
    </section>
  );
}

/* ------------------------------------------------------------------ */
/* Notes                                                              */
/* ------------------------------------------------------------------ */

/**
 * Saves on a pause and on blur. The typed text is the truth until the host has it: a failed
 * save keeps it (and says so), and a newer value from the host only replaces it when nothing is
 * waiting to be saved. Text whose save never went through (the sheet was left, or the window
 * closed, while it was failing) is kept by unsent-notes.ts: it comes back here as the unsaved
 * draft and is sent again.
 */
function Notes({ appId, notes }: { appId: string; notes: string }) {
  // What an earlier visit typed and the host never got (null: nothing).
  const [restored] = useState(() => unsentFor(appId, notes));
  const [draft, setDraft] = useState(restored ?? notes);
  const [dirty, setDirty] = useState(restored !== null);
  const [seen, setSeen] = useState(notes);
  const [mark, setMark] = useMark();
  const [failed, setFailed] = useState<string | null>(restored !== null ? NOT_SAVED_BEFORE : null);
  const timer = useRef<number | undefined>(undefined);
  const pending = useRef<string | null>(restored);
  const seq = useRef(0);
  const id = useId();

  // The host's value moved on (another device, a reload): take it unless the user is mid-edit.
  if (seen !== notes) {
    setSeen(notes);
    if (!dirty) setDraft(notes);
  }

  const save = useCallback(
    (text: string) => {
      window.clearTimeout(timer.current);
      pending.current = null;
      const n = ++seq.current;
      setMark({ state: "saving" });
      setTracking(appId, { kind: "notes", text }).then(
        () => {
          clearUnsent(appId, text);
          if (n !== seq.current) return;
          // Keys typed since this save keep the field the user's until they are saved too.
          if (pending.current === null) setDirty(false);
          setFailed(null);
          setMark({ state: "saved" });
        },
        (e) => {
          // Kept past this sheet too, until a save goes through.
          keepUnsent(appId, text);
          if (n !== seq.current) return;
          // The text stays in the field; the next pause, blur or leaving tries again.
          if (pending.current === null) pending.current = text;
          // `NOT SAVED` stays until a save goes through: the text is not the host's yet.
          setMark(null);
          setFailed(reasonOf(e));
        },
      );
    },
    [appId, setMark],
  );

  // Text brought back from an earlier visit is sent again at once (once).
  const resent = useRef(false);
  useEffect(() => {
    if (restored === null || resent.current) return;
    resent.current = true;
    save(restored);
  }, [restored, save]);

  // Leaving the sheet or the application: what was typed is still sent. Nobody is here to see
  // that save fail, so the text is kept first and forgotten only when the host has it.
  useEffect(
    () => () => {
      window.clearTimeout(timer.current);
      const text = pending.current;
      if (text === null) return;
      keepUnsent(appId, text);
      void setTracking(appId, { kind: "notes", text }).then(
        () => clearUnsent(appId, text),
        () => {},
      );
    },
    [appId],
  );

  const onChange = (text: string) => {
    const next = text.slice(0, NOTES_MAX);
    setDraft(next);
    setDirty(true);
    pending.current = next;
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => save(next), PAUSE_MS);
  };

  const counter = notesCounter(draft.length);
  return (
    <section className={cx(styles.block, styles.notes)} aria-labelledby={id}>
      <div className={styles.blockHead}>
        <h4 id={id} className={styles.label}>
          NOTES
        </h4>
        <span className={styles.markSlot} aria-live="polite">
          {failed !== null ? <SaveMark state="failed" /> : mark?.state === "saved" && <SaveMark state="saved" />}
        </span>
      </div>
      {failed !== null && (
        <p className={styles.error} role="alert">
          {failed}. Kept here.
        </p>
      )}
      <textarea
        className={styles.textarea}
        aria-labelledby={id}
        value={draft}
        maxLength={NOTES_MAX}
        placeholder="Who you spoke to, what comes next"
        spellCheck
        rows={5}
        onChange={(e) => onChange(e.target.value)}
        onBlur={() => {
          if (pending.current !== null) save(pending.current);
        }}
      />
      <div className={styles.notesFoot}>{counter && <span className={styles.counter}>{counter}</span>}</div>
    </section>
  );
}
