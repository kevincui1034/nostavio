// The frame every view but the deck sits in (shared): the stage over the chart backdrop, the
// mono `FIG. 0x` annotation at top right, and a layout:
//   two-column  identity at left, a pile at right (Bank, Devices)
//   sheet       one paper sheet, 720px wide, centred
//   rail-sheet  one paper sheet with a rail at left and its own scrolls, centred (Settings)
//   panel       a stage-filling instrument panel (Terminals)
//   center      one centred column (Boarding)

import type { ReactNode } from "react";
import { Fig, cx } from "../theme/parts";
import styles from "./stage.module.css";

export type StageLayout = "two-column" | "sheet" | "rail-sheet" | "panel" | "center";

export function Stage({
  fig,
  figLabel,
  layout,
  children,
  className,
}: {
  fig: string;
  figLabel: string;
  layout: StageLayout;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section className={cx(styles.stage, className)} data-layout={layout}>
      <Fig n={fig} label={figLabel} className={styles.fig} />
      <div className={styles.content}>{children}</div>
    </section>
  );
}
