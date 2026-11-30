// The conversation's window (round 5, area G): items of any height, only those near the
// viewport mounted. Heights are measured once mounted (estimated before); the items above and
// below the window are two spacers. Pure; tested in log-window.test.ts.

/** Pixels mounted beyond each edge of the viewport. */
export const OVERSCAN_PX = 900;
/** Within this many pixels of the bottom the log counts as pinned to it. */
export const PIN_SLACK = 40;

/** `offsets[i]` is where item i starts; `offsets[n]` the whole height. */
export function offsetsOf(n: number, heightOf: (i: number) => number): number[] {
  const out = new Array<number>(n + 1);
  out[0] = 0;
  for (let i = 0; i < n; i++) out[i + 1] = out[i] + Math.max(0, heightOf(i));
  return out;
}

/** The first i with offsets[i + 1] > y (the item at height y), clamped. */
function itemAt(offsets: readonly number[], y: number): number {
  const n = offsets.length - 1;
  let lo = 0;
  let hi = n - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (offsets[mid + 1] > y) hi = mid;
    else lo = mid + 1;
  }
  return lo;
}

export type Range = { first: number; last: number };

/** The items to mount for a scroll position (an empty range for no items). */
export function windowOf(offsets: readonly number[], scrollTop: number, viewport: number, overscan = OVERSCAN_PX): Range {
  const n = offsets.length - 1;
  if (n <= 0) return { first: 0, last: -1 };
  const top = Math.max(0, scrollTop - overscan);
  const bottom = Math.max(top, scrollTop + Math.max(0, viewport) + overscan);
  return { first: itemAt(offsets, top), last: Math.max(itemAt(offsets, top), itemAt(offsets, bottom)) };
}

/** Whether the view sits at the bottom (within `PIN_SLACK`). */
export function atBottom(scrollTop: number, clientHeight: number, scrollHeight: number, slack = PIN_SLACK): boolean {
  return scrollTop + clientHeight >= scrollHeight - slack;
}
