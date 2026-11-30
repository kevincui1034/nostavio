// FORM: the application's questions, each with what would answer it: `COVERED` (and its
// source tag), `NEEDS YOU` (citron), `CONSENT`, `OPTIONAL`. A count line `7 OF 9 COVERED`.
// When the board does not expose its questions: `NOT KNOWN UNTIL OPENED`. Labels only, never
// values.

import type { CoverageState, JobDetail, RowSource } from "../../host/gen";
import { Tag } from "../../theme/parts";
import { SheetHead, SheetLine } from "./sheet-head";
import styles from "./form.module.css";

const STATE_WORD: Record<CoverageState, string> = { covered: "COVERED", needsYou: "NEEDS YOU", consent: "CONSENT", optional: "OPTIONAL" };
const SOURCE_WORD: Record<RowSource, string | null> = { identity: "PROFILE", profile: "PROFILE", draft: "RESUME", library: "LIBRARY", user: "YOU", none: null, answeredForYou: "FOR YOU" };

export function FormSheet({ detail }: { detail: JobDetail }) {
  const qs = detail.questions;
  const covered = qs.filter((q) => q.state === "covered").length;
  const needs = qs.filter((q) => q.state === "needsYou").length;
  return (
    <div className={styles.root}>
      <SheetHead label="FORM" count={detail.questionsKnown ? qs.length : undefined} end={detail.questionsKnown && needs > 0 ? <Tag tone="citron">{needs} NEEDS YOU</Tag> : undefined} />
      {!detail.questionsKnown ? (
        <div className={styles.unknown}>
          <p className={styles.unknownWord}>NOT KNOWN UNTIL OPENED</p>
          <p className={styles.unknownLine}>This board shows its form on the site.</p>
        </div>
      ) : qs.length === 0 ? (
        <p className={styles.unknownWord}>NO QUESTIONS</p>
      ) : (
        <>
          <SheetLine>
            {covered} OF {qs.length} COVERED
          </SheetLine>
          <ol className={styles.rows}>
            {qs.map((q, i) => {
              const source = q.source ? SOURCE_WORD[q.source] : null;
              return (
                <li key={`${q.label}-${i}`} className={styles.row} data-state={q.state}>
                  <span className={styles.label}>
                    {q.label}
                    {q.required && (
                      <span className={styles.required} aria-label="required">
                        *
                      </span>
                    )}
                  </span>
                  <span className={styles.tags}>
                    {q.state === "covered" && source && <Tag>{source}</Tag>}
                    <Tag tone={q.state === "needsYou" ? "citron" : q.state === "covered" ? "ink" : "plain"}>{STATE_WORD[q.state]}</Tag>
                  </span>
                </li>
              );
            })}
          </ol>
        </>
      )}
    </div>
  );
}
