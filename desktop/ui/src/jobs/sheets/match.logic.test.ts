import { describe, expect, it } from "vitest";
import type { MatchBreakdown, MatchPart } from "../../host/gen";
import { barGeometry, partLines, points, scaleOf, zeroOf } from "./match.logic";

const part = (p: number, max: number, note = ""): MatchPart => ({ points: p, max, note });

/** A round-4 breakdown: seven lines with the default weights 40, 20, 10, 10, 10, 5, 5. */
const seven: MatchBreakdown = {
  title: part(40, 40, "Title match"),
  skills: part(12, 20, "6 of 10 required"),
  mode: part(10, 10, "Remote"),
  location: part(5, 10, "Would relocate"),
  level: part(5, 10, "Senior, one level from yours"),
  freshness: part(3, 5, "Posted 2d ago"),
  base: 5,
  total: 80,
  fit: 4,
  scoredAt: "2026-11-20T08:00:00Z",
};

/** An older host without the level part: six lines. */
const six = (() => {
  const { level: _level, ...rest } = seven;
  void _level;
  return rest as unknown as MatchBreakdown;
})();

describe("partLines", () => {
  it("draws seven lines when the level part is present", () => {
    const lines = partLines(seven);
    expect(lines.map((l) => l.label)).toEqual(["TITLE", "SKILLS", "MODE", "LOCATION", "LEVEL", "FRESHNESS", "BASE"]);
    expect(lines.find((l) => l.key === "base")!.part).toEqual({ points: 5, max: 5, note: "Every posting" });
    // Each line's max is its weight.
    expect(lines.map((l) => l.part.max)).toEqual([40, 20, 10, 10, 10, 5, 5]);
  });

  it("draws six lines without it", () => {
    expect(partLines(six).map((l) => l.key)).toEqual(["title", "skills", "mode", "location", "freshness", "base"]);
  });

  it("draws a part the window has no name for, before the base", () => {
    const more = { ...seven, yearsFit: part(2, 4, "Asks 3 years") } as unknown as MatchBreakdown;
    const lines = partLines(more);
    expect(lines.length).toBe(8);
    expect(lines[6]).toMatchObject({ key: "yearsFit", label: "YEARS FIT" });
    expect(lines[7].key).toBe("base");
  });
});

describe("geometry", () => {
  it("puts the largest weight at the full track, with no zero gap when nothing is negative", () => {
    const lines = partLines(seven);
    expect(scaleOf(lines)).toBe(40);
    expect(zeroOf(lines)).toBe(0);
    expect(barGeometry(seven.title, 40, 0)).toEqual({ left: 0, width: 1, max: 1 });
    const g = barGeometry(seven.skills, 40, 0);
    expect(g.left).toBe(0);
    expect(g.width).toBeCloseTo(0.3);
    expect(g.max).toBeCloseTo(0.5);
  });

  it("follows changed weights (title 70 is the full track)", () => {
    const heavy = { ...seven, title: part(35, 70) };
    expect(scaleOf(partLines(heavy))).toBe(70);
  });

  it("draws an older host's negative level penalty left of zero", () => {
    const old = { ...seven, title: part(37.5, 50), level: part(-12.5, 0, "Staff level") };
    const lines = partLines(old);
    const zero = zeroOf(lines);
    expect(zero).toBe(0.2);
    const g = barGeometry(old.level, scaleOf(lines), zero);
    expect(g.left).toBeCloseTo(0);
    expect(g.width).toBeCloseTo(0.2);
    expect(g.max).toBe(0);
  });

  it("writes points", () => {
    expect(points(12.5)).toBe("12.5");
    expect(points(-12.5)).toBe("−12.5");
    expect(points(40)).toBe("40");
    // The engine's cents, as sent: 17.67 + 3.5 + … sums to the total shown.
    expect(points(17.67)).toBe("17.67");
    expect(points(94.17)).toBe("94.17");
  });
});
