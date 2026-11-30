// ROLE: the posting's description in its sections. Headings as mono eyebrows, paragraphs and
// bullets in readable text; long content scrolls inside the sheet.

import type { JobDetail } from "../../host/gen";
import { SheetHead } from "./sheet-head";
import styles from "./role.module.css";

export function RoleSheet({ detail }: { detail: JobDetail }) {
  const sections = detail.sections;
  return (
    <div className={styles.root}>
      <SheetHead label="ROLE" end={detail.facts.department ? detail.facts.department.toUpperCase() : undefined} />
      {sections.length === 0 ? (
        <p className={styles.none}>NO DESCRIPTION</p>
      ) : (
        sections.map((s, i) => (
          <section key={i} className={styles.section} data-kind={s.kind}>
            {s.heading && <h4 className={styles.heading}>{s.heading}</h4>}
            {s.paragraphs.map((p, j) => (
              <p key={j} className={styles.para}>
                {p}
              </p>
            ))}
            {s.bullets.length > 0 && (
              <ul className={styles.bullets}>
                {s.bullets.map((b, j) => (
                  <li key={j}>{b}</li>
                ))}
              </ul>
            )}
          </section>
        ))
      )}
    </div>
  );
}
