// `HISTORY · n` at the foot of the applications list (round 5, area E): past applications from
// imported trackers, under the list's search and chips (manifest-history.logic.ts). Read-only
// rows: company, the role, and the day with how it ended (`12 AUG · REJECTED`); the file each
// came from on hover. Nothing shows until a tracker has been brought in.

import type { AppFilter } from "./manifest-filter.logic";
import { historyShown, historyState } from "./manifest-history.logic";
import { useHistory } from "../host/store";
import { nowMs } from "../host/time";
import styles from "./manifest-history.module.css";

export function HistoryFoot({ filter }: { filter: AppFilter }) {
  const history = useHistory();
  if (history.status !== "ready" || history.value.length === 0) return null;
  const shown = historyShown(history.value, filter);
  if (shown.length === 0) return null;
  const year = new Date(nowMs()).getFullYear();
  return (
    <section className={styles.root} aria-label={`History, ${shown.length} past applications`}>
      <h3 className={styles.head}>
        <span>HISTORY</span>
        <span className={styles.dot} aria-hidden="true">
          ·
        </span>
        <span className={styles.count}>{shown.length}</span>
        <span className={styles.rule} aria-hidden="true" />
      </h3>
      <ul className={styles.rows}>
        {shown.map((h) => (
          <li key={h.id} className={styles.row} title={h.sourceFile ? `From ${h.sourceFile}` : undefined}>
            <span className={styles.ring} aria-hidden="true" />
            <span className={styles.text}>
              <span className={styles.company}>{h.company}</span>
              <span className={styles.role}>{h.role}</span>
            </span>
            <span className={styles.state}>{historyState(h, year)}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}
