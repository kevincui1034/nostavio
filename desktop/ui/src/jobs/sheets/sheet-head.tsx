// The head every Jobs detail sheet opens with: a mono label, an upright serif count, and a
// mono line or tag at right (the dossier sheets' head).

import type { ReactNode } from "react";
import styles from "./sheet-head.module.css";

export function SheetHead({ label, count, end }: { label: string; count?: ReactNode; end?: ReactNode }) {
  return (
    <header className={styles.head}>
      <h3 className={styles.label}>
        {label}
        {count !== undefined && count !== null && <span className={styles.count}>{count}</span>}
      </h3>
      {end && <span className={styles.end}>{end}</span>}
    </header>
  );
}

/** A mono caps line under a head (`9 OF 12 REQUIRED`). */
export function SheetLine({ children }: { children: ReactNode }) {
  return <p className={styles.line}>{children}</p>;
}

/** A mono group heading inside a sheet (`REQUIRED`). */
export function SheetGroup({ children }: { children: ReactNode }) {
  return <h4 className={styles.group}>{children}</h4>;
}
