// Pieces shared by the sheets (Proof, Résumé, Answers, Log). Render-pure. Owned by area 2.

import type { ReactNode } from "react";
import { cx } from "../../theme/parts";
import styles from "./sheet-parts.module.css";

/** Mono caps label with an optional upright serif count and a right-hand slot. */
export function SheetHead({
  label,
  count,
  children,
  className,
}: {
  label: string;
  /** Upright serif after the label: a number, or a node such as `15/21`. */
  count?: ReactNode;
  children?: ReactNode;
  className?: string;
}) {
  return (
    <header className={cx(styles.head, className)}>
      <h3 className={styles.label}>
        <span>{label}</span>
        {count !== undefined && count !== null && <span className={styles.count}>{count}</span>}
      </h3>
      {children}
    </header>
  );
}

// The sheets' chips are theme/parts `Tag`; motion helpers are theme/motion.ts.
export { EASE_OUT, prefersReducedMotion } from "../../theme/motion";
