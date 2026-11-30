import { describe, expect, it } from "vitest";
import { OVERSCAN_PX, atBottom, offsetsOf, windowOf } from "./log-window";

describe("the log's window", () => {
  it("offsets add up the heights", () => {
    expect(offsetsOf(3, (i) => [10, 20, 30][i])).toEqual([0, 10, 30, 60]);
    expect(offsetsOf(0, () => 10)).toEqual([0]);
  });

  it("mounts only the items near the viewport", () => {
    const offsets = offsetsOf(400, () => 100);
    const r = windowOf(offsets, 20_000, 700, OVERSCAN_PX);
    expect(r.first).toBe(Math.floor((20_000 - OVERSCAN_PX) / 100));
    expect(r.last).toBe(Math.floor((20_000 + 700 + OVERSCAN_PX) / 100));
    expect(r.last - r.first + 1).toBeLessThan(60);
  });

  it("clamps at both ends and handles no items", () => {
    const offsets = offsetsOf(5, () => 50);
    expect(windowOf(offsets, 0, 1000)).toEqual({ first: 0, last: 4 });
    expect(windowOf(offsets, 99_999, 1000)).toEqual({ first: 4, last: 4 });
    expect(windowOf([0], 0, 500)).toEqual({ first: 0, last: -1 });
  });

  it("items of any height", () => {
    const h = [40, 400, 40, 40, 1200, 40];
    const offsets = offsetsOf(h.length, (i) => h[i]);
    expect(windowOf(offsets, 500, 100, 0)).toEqual({ first: 3, last: 4 });
  });

  it("pinned within the slack of the bottom", () => {
    expect(atBottom(900, 100, 1000)).toBe(true);
    expect(atBottom(870, 100, 1000)).toBe(true);
    expect(atBottom(800, 100, 1000)).toBe(false);
  });
});
