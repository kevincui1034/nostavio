// COMPANY: the company's other open roles as compact rows that open that job; the board and its
// last sweep in mono (`GREENHOUSE · FERNWAY · SWEPT 2H AGO`).

import type { JobCard, JobDetail } from "../../host/gen";
import { useBoards } from "../../host/store";
import { ago, agoWords, useNow } from "../../host/time";
import { FitBars, StateGlyph } from "../job-row";
import { PORTAL_WORD } from "../query";
import { SheetHead } from "./sheet-head";
import styles from "./company.module.css";

export function CompanySheet({ detail, onOpen }: { detail: JobDetail; onOpen: (key: string) => void }) {
  const boards = useBoards();
  const now = useNow(60_000);
  const c = detail.card;
  const board = boards.status === "ready" ? boards.value.find((b) => b.companyId === c.companyId) : undefined;
  const line = [PORTAL_WORD[board?.portal ?? c.portal], board ? board.board.toUpperCase() : null, board?.lastSweep ? `SWEPT ${agoWords(board.lastSweep, now)}` : null]
    .filter(Boolean)
    .join(" · ");
  const sibs = detail.siblings;
  return (
    <div className={styles.root}>
      <SheetHead label={c.company.toUpperCase()} count={sibs.length} end={line} />
      {board?.lastError && <p className={styles.failing}>{board.lastError}</p>}
      {sibs.length === 0 ? (
        <p className={styles.none}>NO OTHER OPEN ROLES</p>
      ) : (
        <ul className={styles.rows}>
          {sibs.map((s: JobCard) => (
            <li key={s.key}>
              <button type="button" className={styles.row} onClick={() => onOpen(s.key)}>
                <span className={styles.text}>
                  <span className={styles.role}>{s.role}</span>
                  <span className={styles.where}>{s.location || "NOT STATED"}</span>
                </span>
                <span className={styles.end}>
                  <StateGlyph card={s} />
                  {s.posted && <span className={styles.age}>{ago(s.posted, now).toUpperCase()}</span>}
                  <FitBars fit={s.fit} />
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
