// The work strip above the composer (the chat's second layout pass): present only while
// something in this chat is running or waiting on the user. Folded, one line (`1 step · 1
// running`, `2 steps · 1 running · 1 waiting for you`) and a chevron; unfolded, a row per piece of
// open work: a glyph, its kind (`COMMAND`, `READ`, `EDIT`, `SEARCH`, `PERMISSION`), its one-line
// description, its status and how long it has been open, updated once a second. Rows: turns.ts.

import { useId, useMemo, useState } from "react";
import type { ChatState } from "../host/gen";
import { useChatItems } from "../host/store";
import { useNow } from "../host/time";
import { useFrameValue } from "./frame";
import { elapsedWord, openWork, stripLine, type WorkRow } from "./turns";
import styles from "./work-strip.module.css";

const STATUS_WORD: Record<WorkRow["status"], string> = { running: "RUNNING", waiting: "WAITING FOR YOU" };

export function WorkStrip({ chatId, state, cards }: { chatId: string; state: ChatState; cards: boolean }) {
  const items = useFrameValue(useChatItems(chatId));
  const rows = useMemo(() => (items ? openWork(items, state, cards) : []), [items, state, cards]);
  const [open, setOpen] = useState(false);
  const uid = useId();
  const now = useNow(1000, rows.length > 0);
  if (rows.length === 0) return null;
  const line = stripLine(rows);

  return (
    <section className={styles.strip} data-open={open || undefined} aria-label="Open work">
      <button type="button" className={styles.head} aria-expanded={open} aria-controls={`${uid}-rows`} onClick={() => setOpen((o) => !o)}>
        <Glyph status={rows.some((r) => r.status === "waiting") ? "waiting" : "running"} />
        <span className={styles.headLine} role="status">
          {line}
        </span>
        <svg className={styles.chev} width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <path d="M4 10.25 8 6.25l4 4" />
        </svg>
      </button>
      {open && (
        <div id={`${uid}-rows`} className={styles.body}>
          <p className={styles.cols} aria-hidden="true">
            <span>OPEN WORK</span>
            <span className={styles.colsEnd}>STATUS</span>
          </p>
          <ul className={styles.rows}>
            {rows.map((r) => (
              <li key={r.id} className={styles.row} data-status={r.status}>
                <Glyph status={r.status} />
                <span className={styles.kind}>{r.kind}</span>
                <span className={styles.line} title={r.line}>
                  {r.line}
                </span>
                <span className={styles.status}>{STATUS_WORD[r.status]}</span>
                <span className={styles.time}>{elapsedWord(now - Date.parse(r.since))}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}

function Glyph({ status }: { status: WorkRow["status"] }) {
  if (status === "waiting") {
    return (
      <svg className={styles.glyph} width="14" height="14" viewBox="0 0 20 20" fill="none" aria-hidden="true">
        <circle cx="10" cy="10" r="9" className={styles.waitDisc} />
        <path d="M10 5.6v5.2M10 14.1v.05" className={styles.waitBang} />
      </svg>
    );
  }
  return (
    <svg className={styles.spin} width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden="true">
      <circle cx="7" cy="7" r="5.25" stroke="currentColor" strokeOpacity="0.22" strokeWidth="1.5" />
      <path d="M7 1.75A5.25 5.25 0 0 1 12.25 7" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
    </svg>
  );
}
