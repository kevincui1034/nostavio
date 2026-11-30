import { describe, expect, it } from "vitest";
import type { Tracking } from "../../host/gen";
import {
  daysBetween,
  followUpState,
  followUpWords,
  isDue,
  isEarlier,
  isoOfDay,
  dayOfIso,
  noReplyDays,
  noReplyDue,
  notesCounter,
  outcomeTrack,
  rowOutcomeWord,
  sizeWords,
  stepWords,
} from "./track.logic";

type Row = Pick<Tracking, "outcome" | "outcomeAt" | "history">;
const SENT = "2026-11-18T23:00:00Z";
const row = (outcome: Row["outcome"], history: [NonNullable<Row["outcome"]>, string][]): Row => ({
  outcome,
  outcomeAt: history.length ? history[history.length - 1][1] : null,
  history: history.map(([o, at]) => ({ outcome: o, at })),
});

describe("outcomeTrack", () => {
  it("is idle before the application is sent", () => {
    const v = outcomeTrack(null, false, null);
    expect(v.current).toBeNull();
    expect(v.nodes.waiting.state).toBe("todo");
    expect(v.nodes.rejected.state).toBe("idle");
    expect(v.wires).toEqual(["todo", "todo"]);
  });

  it("stands on Sent once sent, dated from the proof when the history is empty", () => {
    const v = outcomeTrack(null, true, SENT);
    expect(v.current).toBe("waiting");
    expect(v.nodes.waiting).toEqual({ state: "current", at: SENT });
    expect(v.nodes.interviewing.state).toBe("todo");
  });

  it("marks passed nodes and the current ring along the main line", () => {
    const v = outcomeTrack(row("interviewing", [["waiting", SENT], ["interviewing", "2026-11-20T03:00:00Z"]]), true, SENT);
    expect(v.nodes.waiting.state).toBe("passed");
    expect(v.nodes.interviewing).toEqual({ state: "current", at: "2026-11-20T03:00:00Z" });
    expect(v.nodes.offer.state).toBe("todo");
    expect(v.wires).toEqual(["done", "todo"]);
    expect(v.ended).toBe(false);
  });

  it("greys the line beyond an end state, from the node it branched from", () => {
    const v = outcomeTrack(row("rejected", [["waiting", SENT], ["interviewing", "2026-11-19T10:00:00Z"], ["rejected", "2026-11-20T10:00:00Z"]]), true, SENT);
    expect(v.ended).toBe(true);
    expect(v.from).toBe(1);
    expect(v.nodes.interviewing.state).toBe("passed");
    expect(v.nodes.offer.state).toBe("beyond");
    expect(v.nodes.rejected.state).toBe("current");
    expect(v.nodes.noReply.state).toBe("idle");
    expect(v.wires).toEqual(["done", "beyond"]);
  });

  it("follows the user back along the line", () => {
    const v = outcomeTrack(
      row("interviewing", [["waiting", SENT], ["interviewing", "2026-11-19T10:00:00Z"], ["offer", "2026-11-19T12:00:00Z"], ["interviewing", "2026-11-19T13:00:00Z"]]),
      true,
      SENT,
    );
    expect(v.nodes.offer.state).toBe("todo");
    expect(v.nodes.offer.at).toBeNull();
    expect(v.nodes.interviewing.at).toBe("2026-11-19T13:00:00Z");
  });

  it("an end straight from Sent greys the whole line after it", () => {
    const v = outcomeTrack(row("noReply", [["waiting", SENT], ["noReply", "2026-11-20T10:00:00Z"]]), true, SENT);
    expect(v.from).toBe(0);
    expect(v.nodes.waiting.state).toBe("passed");
    expect(v.nodes.interviewing.state).toBe("beyond");
    expect(v.wires).toEqual(["beyond", "beyond"]);
  });
});

describe("isEarlier", () => {
  it("asks only when going back along the track", () => {
    expect(isEarlier("offer", "interviewing")).toBe(true);
    expect(isEarlier("rejected", "offer")).toBe(true);
    expect(isEarlier("interviewing", "offer")).toBe(false);
    expect(isEarlier("rejected", "withdrawn")).toBe(false);
    expect(isEarlier(null, "waiting")).toBe(false);
  });
});

describe("follow-up", () => {
  it("knows later, today and overdue", () => {
    expect(followUpState(null, "2026-11-20")).toEqual({ state: "none" });
    expect(followUpState("2026-11-24", "2026-11-20")).toEqual({ state: "later", days: 4 });
    expect(followUpState("2026-11-20", "2026-11-20")).toEqual({ state: "today" });
    expect(followUpState("2026-11-17", "2026-11-20")).toEqual({ state: "overdue", days: 3 });
    expect(followUpState("not a day", "2026-11-20")).toEqual({ state: "none" });
  });

  it("is due today or before, in words", () => {
    expect(isDue(followUpState("2026-11-20", "2026-11-20"))).toBe(true);
    expect(isDue(followUpState("2026-11-21", "2026-11-20"))).toBe(false);
    expect(followUpWords({ state: "later", days: 1 })).toBe("TOMORROW");
    expect(followUpWords({ state: "overdue", days: 3 })).toBe("OVERDUE 3D");
    expect(followUpWords({ state: "today" })).toBe("DUE TODAY");
  });

  it("counts days across a month and a year", () => {
    expect(daysBetween("2026-11-30", "2026-12-01")).toBe(1);
    expect(daysBetween("2026-12-31", "2027-01-01")).toBe(1);
  });

  it("round-trips a local day through an instant", () => {
    const iso = isoOfDay("2026-11-24");
    expect(iso).not.toBeNull();
    expect(dayOfIso(iso)).toBe("2026-11-24");
    expect(isoOfDay("24/11/2026")).toBeNull();
  });
});

describe("the no-reply suggestion", () => {
  const now = Date.parse("2026-11-20T09:00:00Z");
  it("is due only when waiting and the time has come", () => {
    expect(noReplyDue({ outcome: "waiting", noReplyAfter: "2026-11-17T09:00:00Z" }, now)).toBe(true);
    expect(noReplyDue({ outcome: "waiting", noReplyAfter: "2026-11-27T09:00:00Z" }, now)).toBe(false);
    expect(noReplyDue({ outcome: "interviewing", noReplyAfter: "2026-11-17T09:00:00Z" }, now)).toBe(false);
    expect(noReplyDue({ outcome: "waiting", noReplyAfter: null }, now)).toBe(false);
  });

  it("names its days from the setting, else from the sent day", () => {
    expect(noReplyDays(30, null, null)).toBe(30);
    expect(noReplyDays(0, "2026-10-18T09:00:00Z", "2026-11-03T09:00:00Z")).toBe(16);
    expect(noReplyDays(null, null, null)).toBe(30);
  });
});

describe("small words", () => {
  it("shows the outcome on a sent row only past Waiting", () => {
    expect(rowOutcomeWord(null)).toBeNull();
    expect(rowOutcomeWord("waiting")).toBeNull();
    expect(rowOutcomeWord("noReply")).toBe("NO REPLY");
    expect(rowOutcomeWord("interviewing")).toBe("INTERVIEW");
  });

  it("writes the wizard step short and long", () => {
    expect(stepWords({ step: 3, of: 7 })).toBe("STEP 3/7");
    expect(stepWords({ step: 3, of: 7 }, true)).toBe("STEP 3 OF 7");
    expect(stepWords({ step: 2, of: null })).toBe("STEP 2");
    expect(stepWords(null)).toBeNull();
    // No total (no progress bar): the dossier names the step by its title.
    expect(stepWords({ step: 2, of: null, label: "Questions" }, true)).toBe("QUESTIONS");
    expect(stepWords({ step: 2, of: null, label: "Questions" })).toBe("STEP 2");
    expect(stepWords({ step: 2, of: null, label: "" }, true)).toBe("STEP 2");
    expect(stepWords({ step: 1, of: 7, label: "My Information" }, true)).toBe("STEP 1 OF 7");
  });

  it("counts notes only near the limit", () => {
    expect(notesCounter(120)).toBeNull();
    expect(notesCounter(3812)).toBe("3,812 / 4,000");
  });

  it("sizes an export", () => {
    expect(sizeWords(840)).toBe("840 B");
    expect(sizeWords(2140)).toBe("2.1 KB");
    expect(sizeWords(48_200)).toBe("48 KB");
    expect(sizeWords(1_400_000)).toBe("1.4 MB");
  });
});
