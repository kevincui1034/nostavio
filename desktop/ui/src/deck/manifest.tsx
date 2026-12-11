// Manifest — the left rail (forked from the website; onward-dashboard-design §8): tally filters,
// application rows, launch dock. Owned by area 1 (Deck live).
// The root's direct children stay [data-part="tally"], [data-part="list"], form[data-dock];
// under 860px the shell flattens the root and places them around the chart.
//
// Window changes: `QUEUED 2` and `CHECK` rows; the dock takes one link or several (a paste is
// split on whitespace, so lines never run together) and reads the host's answer back: new
// links take off, known ones flash their row, refused ones are counted (`2 LINKS NOT
// RECOGNISED`, each link and why on hover); the roles chip shows the roles on offer. Batch
// (submission Batch, two or more ready): a `SELECT` control above the list, check boxes on the
// ready rows, and the dock gives way to `2 OF 3 SELECTED` · `Cancel` · `Approve 2`, which asks
// for a batch name before it sends exactly the ticked applications.
//
// Round 3 (G): a sent row shows its outcome word (`INTERVIEW`, `OFFER`, `NO REPLY`) in place of
// its time once past `Waiting`; a follow-up due today (or overdue) puts a small citron dot by the
// row's word; a queued or working application on a multi-step portal shows `STEP 3/7`; a mono
// `EXPORT` under the tally saves every application as a CSV (`exportApps`).
//
// Round 4 (D15): a search field and filter chips with counts above the list (manifest-filter);
// the tally cells set the same status filter and keep counting everything. A filter that leaves
// nothing reads `NO APPLICATIONS MATCH` with `Clear`.

import { useEffect, useId, useMemo, useRef, useState, type CSSProperties, type ClipboardEvent, type FormEvent, type KeyboardEvent } from "react";
import { exportApps, saveExport } from "../host/actions";
import { fromBase64 } from "../host/bytes";
import { asHostError } from "../host/transport";
import type { RejectedLink } from "../host/gen";
import { useTrackingAll } from "../host/store";
import { clock, day, nowMs, useNow } from "../host/time";
import { useInterruptedMarks } from "../host/interrupted-marks";
import { MARK_TAG } from "../settings/interrupted.logic";
import { CHECK_LABEL, Icon, ProgressGlyph, STAGE_LABEL, STATUS_LABEL, Tag, cx } from "../theme/parts";
import { messageMs } from "../theme/marks";
import type { BatchProps, LaunchResult, ManifestProps } from "./contracts";
import { FlightHost, launchFlights, reducedMotion } from "./launch-flight";
import { batchIds, toggleTick } from "./manifest-batch";
import { AppSearch, NoMatch } from "./manifest-filter";
import { HistoryFoot } from "./manifest-history";
import { NO_FILTER, isFiltering, pickTally, tallyOf } from "./manifest-filter.logic";
import { DOCK_WORDS, flattenPaste, messageOf, splitLinks } from "./manifest-links";
import { type DeckApp as Application, type Status, type Tally } from "./model";
import { followUpState, isDue, localDay, rowOutcomeWord, sizeWords, stepWords } from "./sheets/track.logic";
import styles from "./manifest.module.css";

/** IN FLIGHT counts queued applications too (both are on their way). */
const CELLS: { status: Status; label: string; count: (t: Tally) => number }[] = [
  { status: "flying", label: "IN FLIGHT", count: (t) => t.flying + t.queued },
  { status: "needs-you", label: "NEEDS YOU", count: (t) => t.needsYou },
  { status: "submitted", label: "SENT", count: (t) => t.submitted },
];


type Message = { text: string; details?: RejectedLink[] };

/* ------------------------------------------------------------------ */
/* Tally numeral: the old value rolls out, the new one rolls in        */
/* ------------------------------------------------------------------ */

function Roll({ value }: { value: number }) {
  const [roll, setRoll] = useState({ value, prev: null as number | null, n: 0 });
  // Adjusting state from a changed prop during render (no effect, no extra paint).
  if (roll.value !== value) setRoll({ value, prev: roll.value, n: roll.n + 1 });

  const dir = roll.prev !== null && roll.value < roll.prev ? "down" : "up";
  return (
    <span className={styles.roll} data-dir={dir}>
      {roll.prev !== null && (
        <span key={`out-${roll.n}`} className={styles.rollOut} aria-hidden="true">
          {roll.prev}
        </span>
      )}
      <span key={`in-${roll.n}`} className={roll.n > 0 ? styles.rollIn : undefined}>
        {roll.value}
      </span>
    </span>
  );
}

/* ------------------------------------------------------------------ */
/* Rows                                                               */
/* ------------------------------------------------------------------ */

/** `09:41` today, `19 Nov` before (local). */
function sentAt(iso: string): string {
  return day(iso) === day(new Date(nowMs()).toISOString()) ? clock(iso) : day(iso).toUpperCase();
}

function RowWord({ app }: { app: Application }) {
  const step = stepWords(app.wizard);
  if (app.status === "queued") {
    if (step) return <span className={styles.state}>{step}</span>;
    return <span className={styles.state}>{app.queuePosition ? `QUEUED ${app.queuePosition}` : "QUEUED"}</span>;
  }
  if (app.check) return <span className={styles.you}>CHECK</span>;
  if (app.status === "flying") {
    return <span className={cx(styles.state, styles.stateFlying)}>{step ?? STAGE_LABEL[app.stage]}</span>;
  }
  if (app.status === "needs-you") return <span className={styles.you}>YOU</span>;
  if (app.status === "submitted") {
    const outcome = rowOutcomeWord(app.outcome);
    if (outcome) {
      return (
        <span className={cx(styles.state, styles.outcome)} data-outcome={app.outcome}>
          {outcome}
        </span>
      );
    }
    return <span className={styles.state}>{app.proof ? sentAt(app.proof.submittedAt) : STATUS_LABEL.submitted}</span>;
  }
  return <span className={styles.state}>{STATUS_LABEL.stopped}</span>;
}

/** The row's right-hand word, with a citron dot when its follow-up is due. */
function RowState({ app, due }: { app: Application; due: boolean }) {
  return (
    <span className={styles.stateWrap}>
      {due && (
        <span className={styles.followDot} title="Follow up due">
          <span className={styles.srOnly}>Follow up due</span>
        </span>
      )}
      <RowWord app={app} />
    </span>
  );
}

/** Every application whose follow-up falls today or before (ids). */
function useDueFollowUps(): Set<string> {
  const tracking = useTrackingAll();
  const now = useNow(60_000);
  const today = localDay(now);
  return useMemo(() => {
    const due = new Set<string>();
    if (tracking.status === "ready") {
      for (const t of tracking.value) if (isDue(followUpState(t.followUp, today))) due.add(t.applicationId);
    }
    return due;
  }, [tracking, today]);
}

/* ------------------------------------------------------------------ */
/* Export (under the tally)                                           */
/* ------------------------------------------------------------------ */

// `saved`: the file is where the user chose (the window's Save dialog) or in the browser's
// downloads; `unsaved`: the host made it but it could not be written (the reason follows);
// `failed`: the host could not make it. Cancelling the dialog goes back to idle, quietly.
type ExportState =
  | { state: "idle" }
  | { state: "busy" }
  | { state: "saved"; size: number; name: string; path: string }
  | { state: "unsaved"; reason: string }
  | { state: "failed" };

function ExportBar({ count }: { count: number }) {
  const [st, setSt] = useState<ExportState>({ state: "idle" });
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  const settle = (next: ExportState, ms: number) => {
    setSt(next);
    timer.current = window.setTimeout(() => setSt({ state: "idle" }), ms);
  };

  const run = () => {
    if (st.state === "busy") return;
    window.clearTimeout(timer.current);
    setSt({ state: "busy" });
    exportApps("csv").then(
      (file) =>
        saveExport(file).then(
          (path) => {
            if (path === null) setSt({ state: "idle" });
            else settle({ state: "saved", size: fromBase64(file.data).length, name: file.fileName, path }, 6000);
          },
          (e: unknown) => settle({ state: "unsaved", reason: asHostError(e).message.replace(/\.$/, "") }, 8000),
        ),
      () => settle({ state: "failed" }, 4000),
    );
  };

  return (
    <div data-part="export" className={styles.exportBar}>
      <span
        className={styles.exportNote}
        aria-live="polite"
        title={st.state === "saved" ? st.path : st.state === "unsaved" ? st.reason : undefined}
      >
        {st.state === "saved" ? (
          <>EXPORT SAVED · {sizeWords(st.size)}</>
        ) : st.state === "unsaved" ? (
          <span className={styles.exportFail}>
            COULD NOT SAVE · <span className={styles.exportReason}>{st.reason}</span>
          </span>
        ) : st.state === "failed" ? (
          <span className={styles.exportFail}>COULD NOT EXPORT</span>
        ) : (
          <>
            {count} {count === 1 ? "APPLICATION" : "APPLICATIONS"}
          </>
        )}
      </span>
      <button
        type="button"
        className={styles.exportButton}
        aria-busy={st.state === "busy" || undefined}
        aria-label={st.state === "saved" ? `Export again (${st.name})` : "Export every application as CSV"}
        onClick={run}
      >
        {st.state === "busy" ? (
          <>
            <svg className={styles.exportSpin} width="11" height="11" viewBox="0 0 12 12" fill="none" aria-hidden="true" focusable="false">
              <circle cx="6" cy="6" r="4.75" stroke="currentColor" strokeOpacity="0.22" strokeWidth="1.5" />
              <path d="M6 1.25a4.75 4.75 0 0 1 4.75 4.75" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
            </svg>
            EXPORTING
          </>
        ) : (
          <>
            <svg width="11" height="11" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
              <path d="M8 2.5v8M4.5 7.25 8 10.75l3.5-3.5M3 13.5h10" />
            </svg>
            EXPORT
          </>
        )}
      </button>
    </div>
  );
}

function rowLabel(app: Application, interrupted = false) {
  const words = [app.company, app.role || "Reading…", app.check ? CHECK_LABEL : STATUS_LABEL[app.status], STAGE_LABEL[app.stage]];
  if (interrupted) words.push("interrupted by the update");
  return words.join(", ");
}

function onListKey(event: KeyboardEvent<HTMLUListElement>) {
  const { key } = event;
  if (key !== "ArrowDown" && key !== "ArrowUp" && key !== "Home" && key !== "End") return;
  const rows = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>("[data-row]"));
  const at = rows.indexOf(document.activeElement as HTMLButtonElement);
  if (at < 0) return;
  event.preventDefault();
  const next =
    key === "ArrowDown"
      ? Math.min(at + 1, rows.length - 1)
      : key === "ArrowUp"
        ? Math.max(at - 1, 0)
        : key === "Home"
          ? 0
          : rows.length - 1;
  rows[next].focus();
}

/** The check box a ready row shows in select mode. */
function Tick({ on }: { on: boolean }) {
  return (
    <span className={styles.tick} data-on={on ? "" : undefined} aria-hidden="true">
      <Icon name="check" size={12} />
    </span>
  );
}

/**
 * Rows that appear after the list first filled grow in; rows present then, or moved since,
 * just sit there (reordering is instant).
 */
function useFresh(ids: string[], armed: boolean) {
  const [track, setTrack] = useState<{ known: Set<string>; fresh: Set<string> } | null>(null);
  if (track === null) {
    if (armed) setTrack({ known: new Set(ids), fresh: new Set() });
  } else {
    const added = ids.filter((id) => !track.known.has(id));
    if (added.length > 0) setTrack({ known: new Set([...track.known, ...added]), fresh: new Set([...track.fresh, ...added]) });
  }
  const settle = (id: string) =>
    setTrack((t) => {
      if (!t || !t.fresh.has(id)) return t;
      const fresh = new Set(t.fresh);
      fresh.delete(id);
      return { known: t.known, fresh };
    });
  return { fresh: track?.fresh ?? null, settle };
}

/* ------------------------------------------------------------------ */
/* Batch bar (in place of the dock while selecting)                    */
/* ------------------------------------------------------------------ */

function BatchBar({
  batch,
  picked,
  onCancel,
  onDone,
}: {
  batch: BatchProps;
  picked: string[];
  onCancel: () => void;
  onDone: () => void;
}) {
  const [naming, setNaming] = useState(false);
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const nameRef = useRef<HTMLInputElement>(null);
  const n = picked.length;

  useEffect(() => {
    if (naming) nameRef.current?.focus();
  }, [naming]);

  const approve = async (event?: FormEvent) => {
    event?.preventDefault();
    if (n === 0 || busy) return;
    if (!naming) {
      setNaming(true);
      return;
    }
    if (!name.trim()) {
      nameRef.current?.focus();
      setError("NAME THE BATCH");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await batch.onApprove(name.trim(), picked);
      onDone();
    } catch {
      // The selection stays as it was; one mono line says so.
      setError("COULD NOT APPROVE");
      setBusy(false);
    }
  };

  const label = `Approve ${n}`;
  return (
    <form className={cx(styles.dock, styles.batchDock)} data-batch-bar="" onSubmit={(event) => void approve(event)} noValidate>
      <div className={styles.batchHead}>
        <span className={styles.batchCount} aria-live="polite">
          {n} OF {batch.ready.length} SELECTED
        </span>
        <button type="button" className={styles.cancel} onClick={onCancel}>
          Cancel
        </button>
      </div>
      {naming ? (
        <div className={cx(styles.pill, styles.namePill)}>
          <input
            ref={nameRef}
            className={styles.input}
            type="text"
            value={name}
            onChange={(event) => {
              setName(event.target.value);
              if (error) setError(null);
            }}
            placeholder="Batch name"
            aria-label="Batch name"
            autoComplete="off"
            spellCheck={false}
            maxLength={60}
          />
          <button type="submit" className={styles.send} disabled={busy}>
            <span>{label}</span>
            <span className={styles.goArrow} aria-hidden="true">
              <Icon name="arrow" size={14} />
            </span>
          </button>
        </div>
      ) : (
        <button type="submit" className={styles.approve} disabled={n === 0}>
          <span>{label}</span>
          <span className={styles.approveArrow} aria-hidden="true">
            <Icon name="arrow" size={15} />
          </span>
        </button>
      )}
      <p className={styles.message} role="status" data-on={error ? "" : undefined}>
        {error}
      </p>
    </form>
  );
}

/* ------------------------------------------------------------------ */
/* Manifest                                                           */
/* ------------------------------------------------------------------ */

export function Manifest({
  apps,
  counts,
  view,
  onView,
  chips,
  outcomes,
  searchRef,
  selectedId,
  hoverId,
  onHover,
  onSelect,
  onLaunch,
  firstRun = false,
  onOpenPad,
  rolesCount = 0,
  onLaunchLinks,
  batch,
}: ManifestProps) {
  const uid = useId();
  // Tally underline remembers its last cell so it can fade out in place.
  const filter = tallyOf(view);
  const active = CELLS.findIndex((cell) => cell.status === filter);
  const [under, setUnder] = useState(Math.max(active, 0));
  if (active >= 0 && active !== under) setUnder(active);

  const [value, setValue] = useState("");
  const [message, setMessage] = useState<Message | null>(null);
  const [busy, setBusy] = useState(false);

  // Batch selection. Leaves select mode by itself when batch is no longer on offer.
  const [selecting, setSelecting] = useState(false);
  const [ticked, setTicked] = useState<string[]>([]);
  const selectMode = selecting && batch !== undefined;
  const ready = batch?.ready ?? [];
  const picked = batchIds(ticked, ready);

  const inputRef = useRef<HTMLInputElement>(null);
  const pillRef = useRef<HTMLDivElement>(null);
  const timerRef = useRef<number | undefined>(undefined);

  const { fresh, settle } = useFresh(
    apps.map((a) => a.id),
    apps.length > 0 || firstRun,
  );

  useEffect(() => () => window.clearTimeout(timerRef.current), []);

  const hideIn = (ms: number) => {
    window.clearTimeout(timerRef.current);
    timerRef.current = window.setTimeout(() => setMessage(null), ms);
  };

  const say = (next: Message | null) => {
    window.clearTimeout(timerRef.current);
    setMessage(next);
    if (next) stayFor(next);
  };

  /** Start (again) the time `m` stays; refused links stay until replaced or the field is edited. */
  const stayFor = (m: Message) => {
    const ms = messageMs(m);
    if (ms !== null) hideIn(ms);
  };

  const shake = () => {
    if (reducedMotion()) return;
    pillRef.current?.animate(
      [
        { transform: "translateX(0)" },
        { transform: "translateX(-7px)" },
        { transform: "translateX(6px)" },
        { transform: "translateX(-4px)" },
        { transform: "translateX(2px)" },
        { transform: "translateX(0)" },
      ],
      { duration: 440, easing: "cubic-bezier(0.22, 1, 0.36, 1)" },
    );
  };

  const flash = (ids: string[]) => {
    const still = reducedMotion();
    ids.slice(0, 6).forEach((id, i) => {
      const row = document.querySelector<HTMLElement>(`[data-row="${CSS.escape(id)}"]`);
      if (!row) return;
      if (i === 0) row.scrollIntoView({ block: "nearest", behavior: still ? "auto" : "smooth" });
      row.animate([{ opacity: 0 }, { opacity: 1 }, { opacity: 0.15 }, { opacity: 1 }, { opacity: 0 }], {
        duration: still ? 600 : 1300,
        delay: i * 90,
        easing: "ease-in-out",
        pseudoElement: "::after",
      });
    });
  };

  const launch = (links: string[]): Promise<LaunchResult> => (onLaunchLinks ? onLaunchLinks(links) : onLaunch(links[0]));

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const input = inputRef.current;
    input?.focus();
    const links = splitLinks(value);
    if (links.length === 0 || busy) return;
    const origin = event.currentTarget.querySelector("button[type=submit]");
    setBusy(true);
    const result = await launch(links);
    setBusy(false);
    const text = messageOf(result);
    say(text ? { text, ...(result.rejected?.length ? { details: result.rejected } : {}) } : null);

    if (result.ok) {
      // What the host refused stays in the field, to be fixed; the rest took off.
      setValue((result.rejected ?? []).map((r) => r.link).join(" "));
      launchFlights(result.ids.map((id) => ({ id, origin })));
    }
    if (!result.ok && result.reason === "invalid") shake();
    if (result.existing?.length) flash(result.existing);
  };

  /** A plain input drops new lines: put the pasted links in one space apart instead. */
  const onPaste = (event: ClipboardEvent<HTMLInputElement>) => {
    const text = event.clipboardData.getData("text");
    if (!/\s/.test(text.trim())) return;
    event.preventDefault();
    const el = event.currentTarget;
    const start = el.selectionStart ?? value.length;
    const end = el.selectionEnd ?? value.length;
    const before = value.slice(0, start);
    const after = value.slice(end);
    const inserted = flattenPaste(text);
    const joined = [before.trimEnd(), inserted, after.trimStart()].filter(Boolean).join(" ");
    setValue(joined);
    const caret = (before.trimEnd() ? before.trimEnd().length + 1 : 0) + inserted.length;
    requestAnimationFrame(() => el.setSelectionRange(caret, caret));
  };

  const stopSelecting = () => {
    setSelecting(false);
    setTicked([]);
  };

  const detailsId = `${uid}-refused`;
  const due = useDueFollowUps();
  // After an update closed their tabs: `INTERRUPTED BY THE UPDATE` under the role.
  const marks = useInterruptedMarks();

  return (
    <div className={styles.root}>
      <div data-part="tally" className={styles.tally} role="group" aria-label="Filter">
        {CELLS.map((cell) => {
          const count = cell.count(counts);
          const pressed = filter === cell.status;
          return (
            <button
              key={cell.status}
              type="button"
              className={styles.cell}
              aria-pressed={pressed}
              onClick={() => onView(pickTally(view, cell.status))}
            >
              <span className={styles.num} data-disc={cell.status === "needs-you" && count > 0 ? "" : undefined}>
                <Roll value={count} />
              </span>
              <span className={styles.label}>{cell.label}</span>
            </button>
          );
        })}
        <span
          className={styles.underline}
          style={{ "--i": under } as CSSProperties}
          data-on={active >= 0 ? "" : undefined}
          aria-hidden="true"
        />
      </div>

      {!firstRun && <ExportBar count={counts.flying + counts.queued + counts.needsYou + counts.submitted + counts.stopped} />}

      {!firstRun && <AppSearch filter={view} counts={chips} outcomes={outcomes} onChange={onView} inputRef={searchRef} />}

      {batch && (
        <div data-part="select" className={styles.selectBar}>
          <span className={styles.selectNote}>{ready.length} READY TO SEND</span>
          <button
            type="button"
            className={styles.selectButton}
            aria-pressed={selectMode}
            onClick={() => (selectMode ? stopSelecting() : setSelecting(true))}
          >
            {selectMode ? "DONE" : "SELECT"}
          </button>
        </div>
      )}

      <div data-part="list" data-ambient-cull="" className={styles.list} data-selecting={selectMode ? "" : undefined}>
        {apps.length === 0 && firstRun ? (
          <p className={styles.ghost}>
            <span className={styles.ghostGlyph} aria-hidden="true" />
            NO FLIGHTS YET
          </p>
        ) : apps.length === 0 && isFiltering(view) ? (
          <NoMatch onClear={() => onView(NO_FILTER)} />
        ) : apps.length === 0 ? (
          <p className={styles.none}>NONE</p>
        ) : (
          <ul className={styles.rows} onKeyDown={onListKey}>
            {apps.map((app) => {
              const isReady = selectMode && ready.includes(app.id);
              const on = isReady && picked.includes(app.id);
              return (
                <li
                  key={app.id}
                  className={styles.item}
                  data-fresh={fresh?.has(app.id) ? "" : undefined}
                  onAnimationEnd={(event) => {
                    if (event.target === event.currentTarget) settle(app.id);
                  }}
                >
                  <button
                    type="button"
                    data-row={app.id}
                    data-status={app.status}
                    data-ready={isReady ? "" : undefined}
                    className={styles.row}
                    role={isReady ? "checkbox" : undefined}
                    aria-checked={isReady ? on : undefined}
                    aria-label={isReady ? `${app.company}, ${app.role}: include in batch` : rowLabel(app, marks.has(app.id))}
                    aria-current={!isReady && selectedId === app.id ? "true" : undefined}
                    data-hover={hoverId === app.id ? "" : undefined}
                    onClick={() => (isReady ? setTicked((t) => toggleTick(t, app.id)) : onSelect(app.id))}
                    onPointerEnter={() => onHover(app.id)}
                    onPointerLeave={() => onHover(null)}
                    onFocus={() => onHover(app.id)}
                    onBlur={() => onHover(null)}
                  >
                    <span className={styles.inner}>
                      {isReady ? <Tick on={on} /> : <ProgressGlyph status={app.status} progress={app.progress} check={app.check} />}
                      <span className={styles.text}>
                        <span className={styles.company}>{app.company}</span>
                        <span className={styles.role}>{app.role || "Reading…"}</span>
                        {marks.has(app.id) && <Tag className={styles.interrupted}>{MARK_TAG}</Tag>}
                      </span>
                      <RowState app={app} due={due.has(app.id)} />
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        )}
        {/* Round 5 (area E): past applications from imported trackers, under the same search. */}
        {!firstRun && <HistoryFoot filter={view} />}
      </div>

      {selectMode && batch ? (
        <BatchBar batch={batch} picked={picked} onCancel={stopSelecting} onDone={stopSelecting} />
      ) : (
        <form
          data-dock=""
          className={styles.dock}
          data-first-run={firstRun ? "" : undefined}
          onSubmit={(event) => void submit(event)}
          noValidate
        >
          <div className={styles.dockRow} data-dock-row="">
            {/* The roles chip opens the launch pad as an overlay (curated-jobs spec §5). */}
            {onOpenPad && (
              <button
                type="button"
                data-roles-chip=""
                className={styles.roles}
                aria-label={rolesCount > 0 ? `${rolesCount} matched ${rolesCount === 1 ? "role" : "roles"}: add a flight` : "Add a flight"}
                aria-haspopup="dialog"
                onClick={onOpenPad}
              >
                {rolesCount > 0 ? (
                  <>
                    <span className={styles.rolesCount}>{rolesCount}</span>
                    <span>{rolesCount === 1 ? "ROLE" : "ROLES"}</span>
                  </>
                ) : (
                  <Icon name="plus" size={15} />
                )}
              </button>
            )}
            <div ref={pillRef} className={styles.pill} data-dock-pill="">
              <span className={styles.plus} aria-hidden="true">
                <Icon name="plus" size={15} />
              </span>
              <input
                ref={inputRef}
                className={styles.input}
                type="text"
                inputMode="url"
                enterKeyHint="go"
                value={value}
                onChange={(event) => {
                  setValue(event.target.value);
                  // The refused links are being fixed: their message has done its work.
                  if (message?.details?.length) say(null);
                }}
                onPaste={onPaste}
                placeholder="Paste a job link"
                aria-label="Job link, or several"
                aria-invalid={message?.text === DOCK_WORDS.invalid ? true : undefined}
                autoComplete="off"
                autoCapitalize="off"
                autoCorrect="off"
                spellCheck={false}
              />
              <button type="submit" className={styles.go} aria-label="Launch" aria-busy={busy || undefined}>
                <span className={styles.goArrow}>
                  <Icon name="arrow" size={15} />
                </span>
              </button>
            </div>
          </div>
          <p
            className={styles.message}
            role="status"
            data-on={message ? "" : undefined}
            data-details={message?.details?.length ? "" : undefined}
            onPointerEnter={() => window.clearTimeout(timerRef.current)}
            onPointerLeave={() => message && stayFor(message)}
          >
            {message?.details?.length ? (
              <span className={styles.why} tabIndex={0} aria-describedby={detailsId} onBlur={() => message && stayFor(message)} onFocus={() => window.clearTimeout(timerRef.current)}>
                {message.text}
                <span className={styles.whyMark} aria-hidden="true">
                  ?
                </span>
              </span>
            ) : (
              message?.text
            )}
          </p>
          {message?.details?.length ? (
            <ul id={detailsId} role="tooltip" className={styles.refused}>
              {message.details.map((r) => (
                <li key={r.link}>
                  <span className={styles.refusedLink}>{r.link}</span>
                  <span className={styles.refusedWhy}>{r.reason}</span>
                </li>
              ))}
            </ul>
          ) : null}
        </form>
      )}

      <FlightHost />
    </div>
  );
}
