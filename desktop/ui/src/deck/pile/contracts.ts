// The pile's contract (shared: deck/pile; additive edits only). Used by the dossier (PROOF ·
// RESUME · ANSWERS · LOG) and the Bank (PROFILE · EXPERIENCE · SKILLS · SOURCES · ANSWERS ·
// TEMPLATE).

import type { ReactNode } from "react";

export type PileSheet = {
  /** Stable id; also `data-sheet` on the slot. */
  id: string;
  /** Mono caps tab label, e.g. `ANSWERS`. */
  label: string;
  /** Shown after the label in cobalt (`ANSWERS 9`). */
  count?: number | string;
  /** The sheet's content. Back sheets are inert. */
  node: ReactNode;
};

export type PileProps = {
  /** In tab order (left to right); the order never changes. Any number of sheets. */
  sheets: PileSheet[];
  /** The sheet in front (controlled). */
  front: string;
  /** A tab, or a click on a peeking sheet, asks for this sheet in front. */
  onFront: (id: string) => void;
  /** Back-to-front order at mount (front first); default: `front`, then tab order. */
  initialOrder?: string[];
  /** The tablist's accessible name. */
  label?: string;
  className?: string;
};
