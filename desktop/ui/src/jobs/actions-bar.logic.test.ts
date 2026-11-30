import { describe, expect, it } from "vitest";
import type { AddResult, Application } from "../host/gen";
import { appliedDay, appliedLine, appliedMark, launchOutcome } from "./actions-bar.logic";

const before = { appliedBefore: { date: "2026-08-12", role: "Junior Engineer" } };
const fresh = { appliedBefore: null };

describe("applied before", () => {
  it("reads the day as written, without a time zone shift", () => {
    expect(appliedDay("2026-08-12", 2026)).toBe("12 AUG");
    expect(appliedDay("2026-01-01", 2026)).toBe("1 JAN");
    expect(appliedDay("2025-12-31", 2026)).toBe("31 DEC 2025");
    expect(appliedDay(null, 2026)).toBeNull();
    expect(appliedDay("12/08/2026", 2026)).toBeNull();
    expect(appliedDay("2026-13-01", 2026)).toBeNull();
  });

  it("writes the detail's line", () => {
    expect(appliedLine({ date: "2026-08-12", role: "Junior Engineer" }, 2026)).toEqual({ lead: "APPLIED 12 AUG AS", role: "Junior Engineer" });
    expect(appliedLine({ date: null, role: "Junior Engineer" }, 2026)).toEqual({ lead: "APPLIED BEFORE AS", role: "Junior Engineer" });
  });

  it("marks only a job applied to before", () => {
    expect(appliedMark(before)).toBe("APPLIED BEFORE AS Junior Engineer");
    expect(appliedMark(fresh)).toBeNull();
  });

  it("asks once when the host refuses a job applied to before, then launches", () => {
    const sentence = "Already applied on 2026-08-12 as Junior Engineer. Launch it again to apply anyway.";
    const refused: AddResult = { added: [], existing: [], rejected: [{ link: "gh:fernway:1", reason: sentence, appliedBefore: true }] };
    expect(launchOutcome(refused, false)).toEqual({ kind: "ask", reason: sentence });
    // The relaunch: a second refusal is shown as the host words it, never asked again.
    expect(launchOutcome(refused, true)).toEqual({ kind: "refused", reason: sentence });
    const other: AddResult = { added: [], existing: [], rejected: [{ link: "x", reason: "No such role", appliedBefore: false }] };
    expect(launchOutcome(other, false)).toEqual({ kind: "refused", reason: "No such role" });
    const app = { id: "app-1" } as Application;
    expect(launchOutcome({ added: [app], existing: [], rejected: [] }, true)).toEqual({ kind: "launched", app, added: true });
    expect(launchOutcome({ added: [], existing: [app], rejected: [] }, false)).toEqual({ kind: "launched", app, added: false });
    expect(launchOutcome({ added: [], existing: [], rejected: [] }, false)).toEqual({ kind: "none" });
    // The row's mark still comes from the card.
    expect(appliedMark(before)).toBe("APPLIED BEFORE AS Junior Engineer");
    expect(appliedMark(fresh)).toBeNull();
  });
});
