// USAGE figures: a ring gauge of today's tokens against the budget (a plain numeral without
// one), the `NO AI` share as an upright serif numeral, and the median per application in mono.

import type { CSSProperties } from "react";
import { formatTokens, gauge, noAiShare } from "./model";
import type { UsageSummary } from "../host/gen";
import styles from "./usage.module.css";

const R1 = 46;
const R2 = 38;
const C1 = 2 * Math.PI * R1;
const C2 = 2 * Math.PI * R2;

export function UsageFigures({ today, budget, usage }: { today: number | null; budget: number | null; usage: UsageSummary | null }) {
  const g = today === null ? null : gauge(today, budget);
  const share = usage ? noAiShare(usage) : null;
  return (
    <div className={styles.figures}>
      <figure className={styles.figure}>
        {g ? (
          <span className={styles.gauge} data-over={g.times > 1 || undefined}>
            <svg width="112" height="112" viewBox="0 0 112 112" fill="none" aria-hidden="true">
              <circle cx="56" cy="56" r={R1} className={styles.track} />
              <circle
                cx="56"
                cy="56"
                r={R1}
                className={styles.first}
                strokeDasharray={C1.toFixed(2)}
                style={{ "--off": (C1 * (1 - g.first)).toFixed(2) } as CSSProperties}
                transform="rotate(-90 56 56)"
              />
              {g.second > 0 && (
                <circle
                  cx="56"
                  cy="56"
                  r={R2}
                  className={styles.second}
                  strokeDasharray={C2.toFixed(2)}
                  style={{ "--off": (C2 * (1 - g.second)).toFixed(2) } as CSSProperties}
                  transform="rotate(-90 56 56)"
                />
              )}
            </svg>
            <span className={styles.centre}>
              <span className={styles.num}>{formatTokens(today ?? 0)}</span>
              <span className={styles.of}>OF {formatTokens(budget ?? 0)}</span>
            </span>
          </span>
        ) : (
          <span className={styles.plain}>
            <span className={styles.big}>{today === null ? "—" : formatTokens(today)}</span>
          </span>
        )}
        <figcaption className={styles.caption}>
          TODAY
          {g && g.times > 1 && <span className={styles.over}> · {g.times.toFixed(1)}× BUDGET</span>}
          {!g && today !== null && <span> · NO BUDGET</span>}
        </figcaption>
      </figure>

      <figure className={styles.figure}>
        <span className={styles.plain}>
          <span className={styles.big}>
            {share === null ? "—" : share}
            {share !== null && <span className={styles.pct}>%</span>}
          </span>
        </span>
        <figcaption className={styles.caption}>
          NO AI{usage && usage.applications > 0 ? ` · ${usage.noAiApplications} OF ${usage.applications}` : ""}
        </figcaption>
      </figure>

      <figure className={styles.figure}>
        <span className={styles.plain}>
          <span className={styles.mono}>{usage ? `${formatTokens(usage.medianTokensPerApplication)} TOKENS` : "—"}</span>
        </span>
        <figcaption className={styles.caption}>MEDIAN PER APP</figcaption>
      </figure>
    </div>
  );
}
