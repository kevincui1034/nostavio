// A company's icon (round 3, spec §6.2): the host's cached PNG when there is one
// (`host/icons.ts`), else a drawn letter tile: the name's initial in the sans, on a tone picked
// by a hash of the name from the window's own tokens, so a company always gets the same tile.
// Rows use 32px (radius 8), the job detail 56px (radius 12). The image sits on a paper tile
// with a hairline edge; the letter tile shows until it arrives and whenever there is none.

import type { CSSProperties } from "react";
import { useCompanyIcon } from "../host/icons";
import { cx } from "./parts";
import styles from "./company-icon.module.css";

export type CompanyIconProps = {
  /** `JobCard.companyId`. */
  id: string;
  /** The display name (the initial and the accessible label). */
  name: string;
  /** `JobCard.iconEtag`; null or absent: no cached icon (letter tile, no request). */
  etag?: string | null;
  /** Pixels, square (default 32). */
  size?: number;
  className?: string;
  /** No etag is known here (a board row): ask for the company's icon once anyway. */
  probe?: boolean;
};

/** How many tones the tile cycles through (`data-tone` 0..TONES-1 in the CSS module). */
export const TONES = 6;

/** A stable tone index for a name (FNV-1a over its lower-case letters). */
export function toneOf(name: string): number {
  let h = 0x811c9dc5;
  for (const ch of name.trim().toLowerCase()) {
    h ^= ch.codePointAt(0) ?? 0;
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h % TONES;
}

/** The tile's letter: the first letter or digit of the name, upper case (`?` when none). */
export function initialOf(name: string): string {
  const m = /[\p{L}\p{N}]/u.exec(name);
  return m ? m[0].toLocaleUpperCase() : "?";
}

/** Corner radius for a tile size: 8 at 32px and below, 12 from 48px, scaled between. */
export function radiusOf(size: number): number {
  if (size <= 32) return Math.max(4, Math.round(size / 4));
  if (size >= 48) return 12;
  return Math.round(8 + ((size - 32) / 16) * 4);
}

export function CompanyIcon({ id, name, etag = null, size = 32, className, probe = false }: CompanyIconProps) {
  const url = useCompanyIcon(id, etag, probe);
  const style = { "--size": `${size}px`, "--r": `${radiusOf(size)}px` } as CSSProperties;
  if (url) {
    return (
      <span className={cx(styles.icon, styles.frame, className)} style={style} aria-hidden="true">
        <img className={styles.image} src={url} alt="" width={size} height={size} decoding="async" draggable={false} />
      </span>
    );
  }
  return (
    <span className={cx(styles.icon, styles.tile, className)} style={style} data-tone={toneOf(name)} aria-hidden="true">
      {initialOf(name)}
    </span>
  );
}
