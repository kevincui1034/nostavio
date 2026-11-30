import { describe, expect, it } from "vitest";
import type { AiPosition, AiUse, AiUseKind } from "../host/gen";
import { POSITIONS, USES, followMeans, followWord, followWordFor, gateAt, gateOf, todayWord, tokensWord, totalLine, withPosition } from "./ai-use.logic";

const KINDS: AiUseKind[] = ["importFallback", "draftBullets", "gapFill", "coverPolish", "unknownFields", "writtenAnswers", "templateRebuild"];
const NO_AGENT = { agent: null, problem: null, byAgent: [] };

describe("the AI USE control", () => {
  it("lists the seven uses in AiUseKind order, each with what happens on Never", () => {
    expect(USES.map((u) => u.kind)).toEqual(KINDS);
    for (const u of USES) expect(u.never.split(/\s+/).length).toBeLessThanOrEqual(8);
    expect(POSITIONS.map((p) => p.label)).toEqual(["Follow", "Ask", "Automatic", "Never"]);
  });

  it("says what Follow means under each answer mode", () => {
    expect(followMeans("semiManual")).toBe("ask");
    expect(followMeans("automatic")).toBe("automatic");
    expect(followWord("semiManual")).toBe("FOLLOWS ANSWERS · ASK");
    expect(followWord("automatic")).toBe("FOLLOWS ANSWERS · AUTOMATIC");
  });

  it("gates as the host does, in every position under both answer modes", () => {
    const want: Record<AiPosition, [string, string]> = {
      follow: ["ask", "run"],
      ask: ["ask", "ask"],
      automatic: ["run", "run"],
      never: ["skip", "skip"],
    };
    for (const kind of KINDS) {
      for (const p of Object.keys(want) as AiPosition[]) {
        expect(gateOf(kind, p, "semiManual")).toBe(want[p][0]);
        expect(gateOf(kind, p, "automatic")).toBe(want[p][1]);
      }
    }
    // Gap filling also skips while MATCHING's gap filling is off.
    expect(gateOf("gapFill", "automatic", "automatic", "off")).toBe("skip");
    expect(gateOf("gapFill", "automatic", "automatic", "mustHavesOnly")).toBe("run");
    expect(gateOf("draftBullets", "automatic", "automatic", "off")).toBe("run");
  });

  it("at the call, Follow keeps round 4 for the uses that predate the switches (as the host)", () => {
    for (const answers of ["semiManual", "automatic"] as const) {
      expect(gateAt("templateRebuild", "follow", answers)).toBe("run");
      expect(gateAt("unknownFields", "follow", answers)).toBe("run");
      expect(gateAt("gapFill", "follow", answers, "mustHavesOnly")).toBe("run");
      expect(gateAt("gapFill", "follow", answers, "off")).toBe("skip");
      expect(gateAt("templateRebuild", "ask", answers)).toBe("ask");
      expect(gateAt("templateRebuild", "never", answers)).toBe("skip");
    }
    expect(gateAt("draftBullets", "follow", "semiManual")).toBe("ask");
    expect(gateAt("importFallback", "follow", "automatic")).toBe("run");
    expect(followWordFor("templateRebuild", "semiManual")).toBe("FOLLOW · RUNS AS BEFORE");
    expect(followWordFor("draftBullets", "semiManual")).toBe("FOLLOWS ANSWERS · ASK");
  });

  it("changes one use and leaves the others", () => {
    const all = Object.fromEntries(KINDS.map((k) => [k, "follow"])) as AiUse;
    const next = withPosition(all, "draftBullets", "never");
    expect(next.draftBullets).toBe("never");
    expect(KINDS.filter((k) => next[k] !== "follow")).toEqual(["draftBullets"]);
    expect(all.draftBullets).toBe("follow");
  });

  it("totals the day", () => {
    expect(totalLine([])).toBe("0 AI CALLS TODAY · RULES DID THE REST");
    expect(totalLine(KINDS.map((kind) => ({ kind, runs: 0, tokens: 0, ...NO_AGENT })))).toBe("0 AI CALLS TODAY · RULES DID THE REST");
    expect(
      totalLine([
        { kind: "gapFill", runs: 2, tokens: 3_820, ...NO_AGENT },
        { kind: "unknownFields", runs: 3, tokens: 5_610, ...NO_AGENT },
        { kind: "draftBullets", runs: 1, tokens: 2_140, ...NO_AGENT },
        { kind: "writtenAnswers", runs: 1, tokens: 1_980, ...NO_AGENT },
      ]),
    ).toBe("7 AI CALLS TODAY · 13.5K TOKENS");
    expect(totalLine([{ kind: "gapFill", runs: 1, tokens: 950, ...NO_AGENT }])).toBe("1 AI CALL TODAY · 950 TOKENS");
    expect(todayWord({ runs: 0, tokens: 0 })).toBe("NONE TODAY");
    expect(todayWord({ runs: 2, tokens: 3800, cached: 2100 })).toBe("TODAY · 2 RUNS · 3.8K TOKENS · 2.1K CACHED");
    expect(todayWord(undefined)).toBe("NONE TODAY");
    expect(todayWord({ runs: 1, tokens: 2_140 })).toBe("TODAY · 1 RUN · 2.1K TOKENS");
    expect(tokensWord(2_400_000)).toBe("2.4M");
    expect(tokensWord(264_000)).toBe("264K");
  });
});
