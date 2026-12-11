// One row per source read: its door, its name, its own progress and result line
// (`READ · 3 JOBS · 14 BULLETS · 22 SKILLS`), and what can be done with it. A file we cannot read
// says `NOT A FILE WE CAN READ` with the reason; a résumé the rules read poorly says `COULD NOT
// BE READ BY RULES`, lists what they could not place and offers `Read with AI`: the only
// AI door on this screen, following its `AI USE` position (asks first, runs, or is absent).

import { useEffect, useState } from "react";
import { useAutomationAgent } from "../host/actions-rules";
import type { AiGate, ColumnGuess, ColumnMap } from "../host/gen";
import { nowMs, useNow } from "../host/time";
import { useConfirmOnce } from "../theme/confirm";
import { cx, Icon, LongCall, Tag } from "../theme/parts";
import { KIND_WORD } from "./kinds";
import { readRowWithAi, readWithColumns, removeRow, retryRow, stopProjects } from "./session";
import { resultLine, type SourceRow } from "./sources";
import styles from "./source-list.module.css";

/** Rows whose poor read already ran the agent on its own (Automatic): never twice. */
const autoRead = new Set<string>();

export function SourceList({ rows, aiGate }: { rows: readonly SourceRow[]; aiGate: AiGate }) {
  const agent = useAutomationAgent("importFallback");
  const busy = rows.some((r) => r.state === "reading" || r.state === "ai");
  const now = useNow(1000, busy);

  // Automatic: a poor read goes to the agent without asking (once per row).
  useEffect(() => {
    if (aiGate !== "run") return;
    for (const r of rows) {
      if (r.state === "poor" && r.error === null && !autoRead.has(r.id)) {
        autoRead.add(r.id);
        void readRowWithAi(r.id, false, agent);
      }
    }
  }, [rows, aiGate, agent]);

  if (rows.length === 0) return null;
  return (
    <ul className={styles.list} aria-label="Sources">
      {rows.map((r) => (
        <SourceItem key={r.id} row={r} seconds={Math.max(0, Math.round((Math.max(now, nowMs()) - r.started) / 1000))} aiGate={aiGate} agent={agent} />
      ))}
    </ul>
  );
}

function kindWord(row: SourceRow): string {
  return KIND_WORD[row.source?.kind ?? "unreadable"];
}

function StateGlyph({ row }: { row: SourceRow }) {
  if (row.state === "reading" || row.state === "ai") return null;
  const name = row.state === "read" ? "check" : row.state === "poor" ? null : "cross";
  return (
    <span className={styles.glyph} data-state={row.state} aria-hidden="true">
      {name ? <Icon name={name} size={11} /> : "!"}
    </span>
  );
}

function SourceItem({ row, seconds, aiGate, agent }: { row: SourceRow; seconds: number; aiGate: AiGate; agent: string }) {
  const confirm = useConfirmOnce<"ai">();
  const line = resultLine(row, seconds);
  const reading = row.state === "reading" || row.state === "ai";
  const batch = row.batch;
  // The scan of this PC can be stopped; it then ends with what it found so far.
  const stoppable = row.state === "reading" && row.source?.kind === "projects";
  const [stopping, setStopping] = useState(false);
  if (stopping && !stoppable) setStopping(false);
  const stop = () => {
    setStopping(true);
    void stopProjects();
  };
  return (
    <li className={styles.row} data-state={row.state}>
      <Tag tone={row.state === "poor" ? "citron" : "plain"} className={styles.kind}>
        {kindWord(row)}
      </Tag>
      <div className={styles.main}>
        <p className={styles.name} title={row.name}>
          {row.name}
        </p>
        <p className={styles.line}>
          {reading ? (
            <>
              <LongCall
                word={row.state === "ai" ? `${(row.aiReader ?? agent).toUpperCase()} IS READING` : stopping ? "STOPPING" : row.source?.kind === "projects" ? "LOOKING" : "READING"}
                seconds={seconds}
              />
              {stoppable && !stopping && (
                <button type="button" className={styles.stop} onClick={stop}>
                  Stop
                </button>
              )}
            </>
          ) : (
            <>
              <StateGlyph row={row} />
              <span>{line}</span>
            </>
          )}
        </p>
        {(row.state === "failed" || row.state === "unreadable") && row.error && <p className={styles.why}>{row.error}</p>}
        {row.state === "poor" && batch && (
          <div className={styles.poor}>
            <p className={styles.poorHead}>
              <span>SCORE {batch.reader.score} OF 100</span>
              {batch.reader.unplaced.length > 0 && <span>{batch.reader.unplaced.length} LINES NOT PLACED</span>}
            </p>
            {batch.reader.unplaced.length > 0 && (
              <ul className={styles.unplaced}>
                {batch.reader.unplaced.slice(0, 4).map((u, i) => (
                  <li key={i}>{u}</li>
                ))}
              </ul>
            )}
            {row.error && <p className={styles.why}>{row.error}</p>}
            {aiGate !== "skip" &&
              (confirm.asking === "ai" ? (
                <span className={styles.ask} {...confirm.group}>
                  <span className={styles.askWord}>SEND THIS RESUME TO {agent.toUpperCase()}?</span>
                  <button
                    type="button"
                    className={styles.aiButton}
                    onClick={() => {
                      confirm.cancel();
                      void readRowWithAi(row.id, true, agent);
                    }}
                  >
                    Send
                  </button>
                  <button type="button" className={styles.quiet} {...confirm.safe("ai")} onClick={confirm.cancel}>
                    Not now
                  </button>
                </span>
              ) : (
                <span className={styles.aiRow}>
                  <button
                    type="button"
                    className={styles.aiButton}
                    {...confirm.trigger("ai")}
                    onClick={() => (aiGate === "ask" ? confirm.ask("ai") : void readRowWithAi(row.id, false, agent))}
                  >
                    Read it with {agent}
                  </button>
                  <span className={styles.aiNote}>{aiGate === "ask" ? "ONE RUN · ASKS FIRST" : "ONE RUN"}</span>
                </span>
              ))}
            {aiGate === "skip" && <p className={styles.aiNote}>AI USE IS NEVER · AS READ</p>}
          </div>
        )}
        {row.state === "read" && batch?.columns && row.source?.kind === "applications" && <Columns rowId={row.id} guess={batch.columns} />}
      </div>
      <div className={styles.actions}>
        {row.state === "failed" && row.source !== null && (
          <button type="button" className={styles.quiet} onClick={() => retryRow(row.id)}>
            Try again
          </button>
        )}
        <button type="button" className={styles.remove} aria-label={`Remove ${row.name}`} title="Remove" disabled={reading} onClick={() => removeRow(row.id)}>
          <Icon name="cross" size={13} />
        </button>
      </div>
    </li>
  );
}

/* ------------------------------------------------------------------ */
/* A tracker's columns (`import-simplify` §2.5)                         */
/* ------------------------------------------------------------------ */

const FIELDS: { key: keyof Omit<ColumnMap, "dayFirst">; label: string }[] = [
  { key: "company", label: "COMPANY" },
  { key: "role", label: "ROLE" },
  { key: "date", label: "DATE" },
  { key: "status", label: "STATUS" },
  { key: "link", label: "LINK" },
  { key: "notes", label: "NOTES" },
];

/** Below this the reader's column guess is marked `CHECK`. */
const SURE = 70;

function Columns({ rowId, guess }: { rowId: string; guess: ColumnGuess }) {
  const [open, setOpen] = useState(false);
  const [map, setMap] = useState<ColumnMap>(guess.map);
  const unsure = FIELDS.filter((f) => (guess.confidence?.[f.key] ?? 100) < SURE && guess.map[f.key] !== null).length;
  const changed = FIELDS.some((f) => map[f.key] !== guess.map[f.key]);
  return (
    <div className={styles.columns}>
      <button type="button" className={styles.columnsToggle} aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        <span>COLUMNS · {guess.headers.length} FOUND</span>
        {unsure > 0 && <span className={styles.check}>CHECK {unsure}</span>}
        <Icon name="chevron" size={12} className={cx(styles.chev, open && styles.chevOpen)} />
      </button>
      {open && (
        <div className={styles.columnsBody}>
          {FIELDS.map((f) => {
            const sure = (guess.confidence?.[f.key] ?? 100) >= SURE || guess.map[f.key] === null;
            return (
              <label key={f.key} className={styles.column}>
                <span className={styles.columnName}>
                  {f.label}
                  {!sure && <span className={styles.check}>CHECK</span>}
                </span>
                <select className={styles.select} value={map[f.key] ?? ""} onChange={(e) => setMap({ ...map, [f.key]: e.target.value || null })}>
                  <option value="">— none</option>
                  {guess.headers.map((h) => (
                    <option key={h} value={h}>
                      {h}
                    </option>
                  ))}
                </select>
              </label>
            );
          })}
          <button type="button" className={styles.quiet} disabled={!changed} onClick={() => readWithColumns(rowId, map)}>
            Read again
          </button>
        </div>
      )}
    </div>
  );
}
