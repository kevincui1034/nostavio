import { describe, expect, it } from "vitest";
import type { BoardCandidate } from "../host/gen";
import { resolveLink } from "../host/mock-portals";
import { canAdd, cleanDomain, failingWords, previewOf, summaryOf, sweptWords } from "./boards.logic";

const board = (portal: "greenhouse" | "lever", slug: string, alreadyAdded = false): BoardCandidate => ({
  board: { portal, board: slug, company: slug, domain: null },
  alreadyAdded,
  reason: "",
});

describe("the live preview", () => {
  it("is empty, then checking until the answer for the current text lands", () => {
    expect(previewOf("", null, null)).toEqual({ kind: "empty" });
    expect(previewOf("boards.greenhouse.io/acme", null, null)).toEqual({ kind: "checking" });
    expect(previewOf("boards.greenhouse.io/acmex", "boards.greenhouse.io/acme", board("greenhouse", "acme"))).toEqual({ kind: "checking" });
  });

  it("names a board we read", () => {
    const p = previewOf("boards.greenhouse.io/acme", "boards.greenhouse.io/acme", board("greenhouse", "acme"));
    expect(p).toEqual({ kind: "board", words: "GREENHOUSE · acme" });
    expect(canAdd(p)).toBe(true);
  });

  it("says when it is already added, or not a board, with the reason", () => {
    expect(previewOf("x", "x", board("greenhouse", "acme", true))).toEqual({ kind: "added", words: "ALREADY ADDED" });
    const not = previewOf("x", "x", { board: null, alreadyAdded: false, reason: "That is one job, not a board" });
    expect(not).toEqual({ kind: "not", words: "NOT A BOARD WE READ", reason: "That is one job, not a board" });
    expect(canAdd(not)).toBe(false);
    expect(previewOf("x", "x", null, "Not connected")).toMatchObject({ kind: "failed", reason: "Not connected" });
  });
});

describe("the mock resolver's shapes", () => {
  it("reads board links and refuses job links and other pages", () => {
    expect(resolveLink("https://boards.greenhouse.io/acme", []).board).toMatchObject({ portal: "greenhouse", board: "acme" });
    expect(resolveLink("jobs.lever.co/halyard", []).board).toMatchObject({ portal: "lever", board: "halyard" });
    expect(resolveLink("jobs.ashbyhq.com/loomstack", []).board).toMatchObject({ portal: "ashby", board: "loomstack" });
    expect(resolveLink("https://boards.greenhouse.io/acme/jobs/123", [])).toMatchObject({ board: null, reason: "That is one job, not a board" });
    expect(resolveLink("https://acme.example/careers", [])).toMatchObject({ board: null });
    expect(resolveLink("not a link", [])).toMatchObject({ board: null, reason: "Not a link" });
  });
});

describe("boards the feed does not read", () => {
  it("are refused by system, with the way to apply anyway", () => {
    const cases: [string, string][] = [
      ["https://tallowind.wd5.myworkdayjobs.example/en-US/careers", "Workday"],
      ["https://tallowind.wd5.myworkdayjobs.example/en-US/careers/job/Seattle-WA/Platform-Engineer_R-10422", "Workday"],
      ["https://careers-cindervale.icims.example/jobs/search", "iCIMS"],
      ["careers.smartrecruiters.example/harbourline", "SmartRecruiters"],
      ["https://apply.workable.example/quillstone/", "Workable"],
      ["https://brackenridge.avature.example/careers", "Avature"],
    ];
    for (const [link, system] of cases) {
      const c = resolveLink(link, []);
      expect(c.board, link).toBeNull();
      expect(c.reason, link).toContain(system);
      expect(c.reason, link).toMatch(/paste its job link on the deck/);
      expect(previewOf(link, link, c)).toMatchObject({ kind: "not", words: "NOT A BOARD WE READ", reason: c.reason });
    }
  });
});

describe("rows", () => {
  it("sums the boards and their open postings", () => {
    expect(summaryOf([{ openCount: 6000 }, { openCount: 512 }])).toBe("2 BOARDS · 6,512 OPEN");
    expect(summaryOf([{ openCount: 4 }])).toBe("1 BOARD · 4 OPEN");
  });

  it("says when it was swept and whether its sweeps fail", () => {
    const now = Date.parse("2026-11-20T09:00:00Z");
    expect(sweptWords("2026-11-20T07:00:00Z", now)).toBe("SWEPT 2H AGO");
    expect(sweptWords(null, now)).toBe("NEVER SWEPT");
    expect(failingWords({ failures: 0, lastError: null })).toBeNull();
    expect(failingWords({ failures: 1, lastError: "Timed out" })).toBe("FAILING · 1 SWEEP");
    expect(failingWords({ failures: 3, lastError: "Board not found (404)" })).toBe("FAILING · 3 SWEEPS");
  });

  it("keeps a domain as the host does", () => {
    expect(cleanDomain("https://www.Fernway.example/careers")).toBe("fernway.example");
    expect(cleanDomain("")).toBe("");
    expect(cleanDomain("not a domain")).toBeNull();
  });
});
