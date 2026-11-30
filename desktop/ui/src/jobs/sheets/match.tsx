// MATCH: the score, part by part, as the host sends it (round 4: whatever parts arrive, with
// their weights; seven lines when the level part is present, base included). Each line has a
// bar on one shared scale (the largest weight fills the track; the faint bar behind is the
// weight), `points / weight` in mono and its note. A negative part (an older host's level
// penalty) draws left of a zero line. The total is an upright serif numeral beside the fit
// bars, and `SCORED 2D AGO`. (A ruled-out job's reason, in the host's words, is on the detail's
// left column beside this sheet: `RULED OUT · Asks 8+ years`.)

import type { CSSProperties } from "react";
import type { JobDetail } from "../../host/gen";
import { agoWords, useNow } from "../../host/time";
import { FitBars } from "../job-row";
import { barGeometry, partLines, points, scaleOf, zeroOf } from "./match.logic";
import { SheetHead } from "./sheet-head";
import styles from "./match.module.css";

export { points } from "./match.logic";

export function MatchSheet({ detail }: { detail: JobDetail }) {
  const b = detail.breakdown;
  const now = useNow(60_000);
  const lines = partLines(b);
  const scale = scaleOf(lines);
  const zero = zeroOf(lines);
  return (
    <div className={styles.root}>
      <SheetHead label="MATCH" end={`SCORED ${agoWords(b.scoredAt, now) || "NOW"}`} />
      <div className={styles.total}>
        <span className={styles.numeral}>{points(b.total)}</span>
        <span className={styles.totalSide}>
          <FitBars fit={b.fit} className={styles.fit} />
          <span className={styles.of}>OF 100 · FIT {b.fit} OF 4</span>
        </span>
      </div>
      <ol className={styles.rows}>
        {lines.map(({ key, label, part }) => {
          const g = barGeometry(part, scale, zero);
          return (
            <li key={key} className={styles.row} data-negative={part.points < 0 ? "" : undefined} data-base={key === "base" ? "" : undefined}>
              <span className={styles.label}>{label}</span>
              <span className={styles.track} style={{ "--zero": `${zero * 100}%` } as CSSProperties} data-zero={zero > 0 ? "" : undefined} aria-hidden="true">
                {g.max > 0 && <i className={styles.max} style={{ left: `${zero * 100}%`, width: `${g.max * 100}%` }} />}
                {g.width > 0 && <i className={styles.bar} style={{ left: `${g.left * 100}%`, width: `${g.width * 100}%` }} />}
              </span>
              <span className={styles.pts} aria-label={`${points(part.points)} of ${points(part.max)} points`}>
                {points(part.points)} / {points(part.max)}
              </span>
              {part.note && <span className={styles.note}>{part.note}</span>}
            </li>
          );
        })}
      </ol>
      {detail.card.reasons.length > 0 && (
        <p className={styles.reasons}>
          {detail.card.reasons.map((r) => (
            <span key={r} className={styles.reason}>
              {r}
            </span>
          ))}
        </p>
      )}
    </div>
  );
}
