import { describe, expect, it } from "vitest";
import { OVERSCAN, ROW_H, blocksOf, moveActive, pageRows, revealTop, windowRange } from "./window-math";

describe("the windowed list's arithmetic", () => {
  it("mounts the rows in view plus six each side, clamped", () => {
    expect(windowRange(0, 640, 20000)).toEqual({ first: 0, last: 10 + OVERSCAN - 1 });
    const deep = windowRange(5000 * ROW_H, 640, 20000);
    expect(deep.first).toBe(5000 - OVERSCAN);
    expect(deep.last).toBe(5009 + OVERSCAN);
    expect(windowRange(0, 640, 3)).toEqual({ first: 0, last: 2 });
    expect(windowRange(0, 640, 0)).toEqual({ first: 0, last: -1 });
  });

  it("never mounts more than about 30 rows, wherever the list is", () => {
    for (const top of [0, 1234, 64 * 5000, 64 * 19990]) {
      const r = windowRange(top, 900 - 64 - 200, 20000);
      expect(r.last - r.first + 1).toBeLessThanOrEqual(30);
    }
  });

  it("moves the active row by key, within the list", () => {
    expect(moveActive(-1, "ArrowDown", 100, 640)).toBe(0);
    expect(moveActive(-1, "End", 100, 640)).toBe(99);
    expect(moveActive(0, "ArrowUp", 100, 640)).toBe(0);
    expect(moveActive(5, "ArrowDown", 100, 640)).toBe(6);
    expect(moveActive(5, "PageDown", 100, 640)).toBe(5 + pageRows(640));
    expect(moveActive(95, "PageDown", 100, 640)).toBe(99);
    expect(moveActive(50, "Home", 100, 640)).toBe(0);
    expect(moveActive(3, "ArrowDown", 0, 640)).toBe(-1);
  });

  it("scrolls only as far as needed to show a row", () => {
    expect(revealTop(3, 0, 640)).toBeNull();
    expect(revealTop(20, 0, 640)).toBe(21 * ROW_H - 640);
    expect(revealTop(2, 10 * ROW_H, 640)).toBe(2 * ROW_H);
  });

  it("names the blocks a range touches", () => {
    expect(blocksOf({ first: 0, last: 49 }, 50)).toEqual([0]);
    expect(blocksOf({ first: 45, last: 60 }, 50)).toEqual([0, 1]);
    expect(blocksOf({ first: 0, last: -1 }, 50)).toEqual([]);
  });
});
