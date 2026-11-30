// The Settings sheet's frame: a section under its mono heading (with the save mark, the reason a
// save failed, and an optional quiet line at its foot), and a row of `name … control`. Each row
// carries its id from the page index (`data-row`, `pages.ts`): search and links bring it into
// view by that id. A string name gives the id by itself (`Minimum salary` → `minimum-salary`);
// a row whose name is not a string, or whose index id differs, passes `row`.

import type { ReactNode } from "react";
import { SaveMark, cx } from "../theme/parts";
import type { Mark, SectionId } from "./model";
import styles from "./settings.module.css";

/** `Minimum salary` → `minimum-salary`. */
export function rowIdOf(name: ReactNode): string {
  return typeof name === "string"
    ? name
        .normalize("NFD")
        .replace(/[̀-ͯ]/g, "")
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, "-")
        .replace(/^-|-$/g, "")
    : "";
}

export function Section({ id, title, mark, foot, children }: { id: SectionId; title: string; mark: Mark | undefined; foot?: ReactNode; children: ReactNode }) {
  const headId = `settings-${id}`;
  return (
    <section className={styles.section} aria-labelledby={headId}>
      <div className={styles.head}>
        <h2 id={headId} className={styles.heading}>
          {title}
        </h2>
        <span className={styles.markSlot} aria-live="polite">
          {(mark?.state === "saved" || mark?.state === "failed") && <SaveMark state={mark.state} />}
        </span>
      </div>
      {mark?.state === "failed" && (
        <p className={styles.reason} role="alert">
          {mark.reason}. Old value restored.
        </p>
      )}
      {children}
      {foot && <p className={styles.foot}>{foot}</p>}
    </section>
  );
}

/** A row whose control is a list that wraps (roles, places, levels): the name above, the chips under it. */
export function WideRow({ name, row, hint, note, children }: { name: string; row?: string; hint?: string; note?: ReactNode; children: ReactNode }) {
  return (
    <div className={styles.wide} data-row={row ?? rowIdOf(name)}>
      <div className={styles.wideHead}>
        <span>{name}</span>
        {hint && <span className={styles.hint}>{hint}</span>}
      </div>
      <div className={styles.wideChips}>{children}</div>
      {note}
    </div>
  );
}

export function Row({ name, row, hint, note, wrap = false, children }: { name: ReactNode; row?: string; hint?: string; note?: ReactNode; wrap?: boolean; children: ReactNode }) {
  return (
    <div className={styles.row} data-row={row ?? rowIdOf(name)}>
      <div className={styles.line}>
        <span className={cx(styles.name, wrap && styles.nameWrap)}>
          {name}
          {hint && <span className={styles.hint}>{hint}</span>}
        </span>
        <span className={styles.control}>{children}</span>
      </div>
      {note && <div className={styles.note}>{note}</div>}
    </div>
  );
}
