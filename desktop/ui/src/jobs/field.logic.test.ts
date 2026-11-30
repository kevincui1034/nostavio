import { describe, expect, it } from "vitest";
import type { JobPoint } from "../host/gen";
import { fieldSummary, scoresReady } from "./field.logic";

const pt = (key: string, score: number, ageDays = 3): JobPoint => ({ key, score, ageDays, state: "new" });

describe("the field", () => {
  it("stays a ghost while every job still scores zero (the catalog is being ranked)", () => {
    expect(scoresReady(null)).toBe(false);
    expect(scoresReady([pt("a", 0), pt("b", 0)])).toBe(false);
    expect(scoresReady([pt("a", 0), pt("b", 42)])).toBe(true);
    // Nothing matched is an empty field, not a ghost.
    expect(scoresReady([])).toBe(true);
  });

  it("counts the jobs posted today, not the user's unseen ones", () => {
    expect(fieldSummary(3, [pt("a", 50, 0.5), pt("b", 50, 2), pt("c", 50, 0.1)])).toBe("3 JOBS · 2 POSTED TODAY");
    expect(fieldSummary(1, [pt("a", 50, 9)])).toBe("1 JOB · 0 POSTED TODAY");
  });
});
