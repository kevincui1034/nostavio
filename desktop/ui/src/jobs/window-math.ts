// Fixed-row windowing for the Jobs list (spec §6.2): which rows to mount for a scroll position,
// how far a key moves, and where to scroll to show a row. Pure; tested in window-math.test.ts.

/** Every row is this tall (px). */
export const ROW_H = 64;
/** Rows mounted beyond each edge of the viewport. */
export const OVERSCAN = 6;

export type Range = { first: number; last: number };

/** The rows to mount: those in view plus `overscan` on each side, clamped to the list. */
export function windowRange(scrollTop: number, viewport: number, total: number, rowH = ROW_H, overscan = OVERSCAN): Range {
  if (total <= 0) return { first: 0, last: -1 };
  const top = Math.max(0, scrollTop);
  const firstVisible = Math.floor(top / rowH);
  const lastVisible = Math.ceil((top + Math.max(0, viewport)) / rowH) - 1;
  return {
    first: Math.max(0, Math.min(total - 1, firstVisible - overscan)),
    last: Math.max(0, Math.min(total - 1, lastVisible + overscan)),
  };
}

/** Rows that fit in the viewport (Page Up / Page Down move by this many, at least one). */
export function pageRows(viewport: number, rowH = ROW_H): number {
  return Math.max(1, Math.floor(viewport / rowH) - 1);
}

export type NavKey = "ArrowDown" | "ArrowUp" | "PageDown" | "PageUp" | "Home" | "End";

/** The active row after a navigation key (-1: none yet; the first key lands on row 0). */
export function moveActive(active: number, key: NavKey, total: number, viewport: number, rowH = ROW_H): number {
  if (total <= 0) return -1;
  if (active < 0) return key === "End" ? total - 1 : 0;
  const page = pageRows(viewport, rowH);
  const next =
    key === "ArrowDown"
      ? active + 1
      : key === "ArrowUp"
        ? active - 1
        : key === "PageDown"
          ? active + page
          : key === "PageUp"
            ? active - page
            : key === "Home"
              ? 0
              : total - 1;
  return Math.max(0, Math.min(total - 1, next));
}

/** The scrollTop that brings row `i` fully into view, or null when it already is. */
export function revealTop(i: number, scrollTop: number, viewport: number, rowH = ROW_H): number | null {
  const top = i * rowH;
  const bottom = top + rowH;
  if (top < scrollTop) return top;
  if (bottom > scrollTop + viewport) return Math.max(0, bottom - viewport);
  return null;
}

/** The blocks (of `size` rows) a range touches. */
export function blocksOf(range: Range, size: number): number[] {
  if (range.last < range.first) return [];
  const out: number[] = [];
  for (let b = Math.floor(range.first / size); b <= Math.floor(range.last / size); b++) out.push(b);
  return out;
}
