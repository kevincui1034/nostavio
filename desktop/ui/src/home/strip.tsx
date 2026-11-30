// `THE LAST 14 DAYS`: a thin strip, a tick per application sent on its day, a citron mark on a
// day with a follow-up due. Shown only when it has a tick or a mark (strip.logic.ts). The
// numbers are in the accessible description, the drawing is decorative.

import { shortDay } from "../deck/sheets/track.logic";
import { Block } from "./sections";
import type { StripDay } from "./strip.logic";
import styles from "./strip.module.css";

const MAX_TICKS = 4;

export function Strip({ days }: { days: StripDay[] }) {
  const sent = days.reduce((n, d) => n + d.sent, 0);
  const marks = days.filter((d) => d.followUp).length;
  const said = [`${sent} ${sent === 1 ? "application" : "applications"} sent`, marks > 0 ? `${marks} ${marks === 1 ? "day" : "days"} with a follow-up` : null]
    .filter(Boolean)
    .join(", ");
  return (
    <Block id="home-strip" title="THE LAST 14 DAYS">
      <div className={styles.strip} role="img" aria-label={`The last 14 days: ${said}.`}>
        <ol className={styles.days} aria-hidden="true">
          {days.map((d, i) => (
            <li key={d.day} className={styles.day} data-today={i === days.length - 1 || undefined}>
              <span className={styles.ticks}>
                {Array.from({ length: Math.min(d.sent, MAX_TICKS) }, (_, k) => (
                  <i key={k} className={styles.tick} />
                ))}
              </span>
              <span className={styles.base} />
              {d.followUp && <span className={styles.follow} />}
            </li>
          ))}
        </ol>
        <p className={styles.ends} aria-hidden="true">
          <span>{shortDay(days[0]?.day ?? "")}</span>
          <span>TODAY</span>
        </p>
      </div>
    </Block>
  );
}
