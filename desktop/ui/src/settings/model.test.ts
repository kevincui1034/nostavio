import { describe, expect, it } from "vitest";
import { saveSettings } from "../host/actions";
import type { MethodName, ParamsOf, ResultOf, Settings } from "../host/gen";
import { getState, setState, startStore } from "../host/store";
import { HostError, type HostState, type Transport } from "../host/transport";
import {
  addItem,
  formatAmount,
  formatTokens,
  gauge,
  keepBrowserAgent,
  marksReducer,
  noAiShare,
  parseAmount,
  parseCount,
  reasonOf,
  removeItem,
  toggleMode,
  type Marks,
} from "./model";

describe("the browser agent from a paired PC (H2)", () => {
  const held = { browserAgent: "nostavioTools", smallModel: "haiku" };
  it("never sends a browser-agent change from there; the other settings save as before", () => {
    const next = { browserAgent: "claudeInChrome", smallModel: "sonnet" };
    expect(keepBrowserAgent(next, held, true)).toEqual({ browserAgent: "nostavioTools", smallModel: "sonnet" });
    const other = { ...held, smallModel: "sonnet" };
    expect(keepBrowserAgent(other, held, true)).toBe(other);
  });
  it("lets the host PC's own window change it", () => {
    const next = { browserAgent: "claudeInChrome", smallModel: "haiku" };
    expect(keepBrowserAgent(next, held, false)).toBe(next);
  });
});

describe("parseAmount", () => {
  it("reads plain, grouped and suffixed amounts", () => {
    expect(parseAmount("150000")).toEqual({ ok: true, value: 150000 });
    expect(parseAmount("150,000")).toEqual({ ok: true, value: 150000 });
    expect(parseAmount("150 000")).toEqual({ ok: true, value: 150000 });
    expect(parseAmount("150k")).toEqual({ ok: true, value: 150000 });
    expect(parseAmount(" 150K ")).toEqual({ ok: true, value: 150000 });
    expect(parseAmount("$150k")).toEqual({ ok: true, value: 150000 });
    expect(parseAmount("1.5m")).toEqual({ ok: true, value: 1500000 });
    expect(parseAmount("92.5k")).toEqual({ ok: true, value: 92500 });
  });

  it("treats empty as none and rejects the rest", () => {
    expect(parseAmount("")).toEqual({ ok: true, value: null });
    expect(parseAmount("   ")).toEqual({ ok: true, value: null });
    expect(parseAmount("abc")).toEqual({ ok: false });
    expect(parseAmount("-5")).toEqual({ ok: false });
    expect(parseAmount("150kk")).toEqual({ ok: false });
  });

  it("bounds counts", () => {
    expect(parseCount("12", 1, 200)).toEqual({ ok: true, value: 12 });
    expect(parseCount("0", 1, 200)).toEqual({ ok: false });
    expect(parseCount("", 1, 200)).toEqual({ ok: false });
    expect(parseCount("1k", 1, 200)).toEqual({ ok: false });
  });

  it("formats amounts and tokens", () => {
    expect(formatAmount(150000)).toBe("150,000");
    expect(formatAmount(null)).toBe("");
    expect(formatTokens(263500)).toBe("264K");
    expect(formatTokens(1_250_000)).toBe("1.3M");
    expect(formatTokens(950)).toBe("950");
  });
});

describe("lists and modes", () => {
  it("adds up to ten (round 4; was three), trimmed, without duplicates", () => {
    expect(addItem(["Platform Engineer"], "  Backend   Engineer ")).toEqual(["Platform Engineer", "Backend Engineer"]);
    expect(addItem(["Platform Engineer"], "platform engineer")).toEqual(["Platform Engineer"]);
    const ten = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
    expect(addItem(ten.slice(0, 3), "d")).toEqual(ten.slice(0, 4));
    expect(addItem(ten, "k")).toEqual(ten);
    expect(addItem(["a", "b", "c"], "d", 3)).toEqual(["a", "b", "c"]);
    expect(addItem(["a"], "   ")).toEqual(["a"]);
    expect(removeItem(["a", "b"], "a")).toEqual(["b"]);
  });

  it("keeps at least one work mode on, in order", () => {
    expect(toggleMode(["remote", "hybrid"], "hybrid")).toEqual(["remote"]);
    expect(toggleMode(["remote"], "remote")).toEqual(["remote"]);
    expect(toggleMode(["onsite"], "remote")).toEqual(["remote", "onsite"]);
  });
});

describe("usage", () => {
  it("fills one lap per budget", () => {
    expect(gauge(75_000, 150_000)).toEqual({ first: 0.5, second: 0, times: 0.5 });
    const over = gauge(263_500, 150_000);
    expect(over?.first).toBe(1);
    expect(over?.second).toBeCloseTo(0.7567, 3);
    expect(gauge(500_000, 150_000)?.second).toBe(1);
    expect(gauge(1000, null)).toBeNull();
    expect(gauge(1000, 0)).toBeNull();
  });

  it("gives the NO AI share", () => {
    expect(noAiShare({ applications: 9, noAiApplications: 6 })).toBe(67);
    expect(noAiShare({ applications: 0, noAiApplications: 0 })).toBeNull();
  });
});

describe("save marks", () => {
  it("shows SAVED, then settles", () => {
    let m: Marks = {};
    m = marksReducer(m, { type: "start", section: "matching", seq: 1 });
    expect(m.matching).toEqual({ state: "saving", seq: 1 });
    m = marksReducer(m, { type: "ok", section: "matching", seq: 1 });
    expect(m.matching).toEqual({ state: "saved", seq: 1 });
    m = marksReducer(m, { type: "settle", section: "matching", seq: 1 });
    expect(m.matching).toBeUndefined();
  });

  it("keeps the reason when a save fails", () => {
    let m: Marks = marksReducer({}, { type: "start", section: "usage", seq: 4 });
    m = marksReducer(m, { type: "fail", section: "usage", seq: 4, reason: "The settings file is locked" });
    expect(m.usage).toEqual({ state: "failed", seq: 4, reason: "The settings file is locked" });
  });

  it("lets the newest change in a section decide", () => {
    let m: Marks = marksReducer({}, { type: "start", section: "looking", seq: 1 });
    m = marksReducer(m, { type: "start", section: "looking", seq: 2 });
    m = marksReducer(m, { type: "ok", section: "looking", seq: 1 });
    expect(m.looking).toEqual({ state: "saving", seq: 2 });
    // An old timer does not clear a newer mark.
    m = marksReducer(m, { type: "ok", section: "looking", seq: 2 });
    m = marksReducer(m, { type: "settle", section: "looking", seq: 1 });
    expect(m.looking).toEqual({ state: "saved", seq: 2 });
  });

  it("keeps sections apart", () => {
    let m: Marks = marksReducer({}, { type: "start", section: "pacing", seq: 1 });
    m = marksReducer(m, { type: "start", section: "chrome", seq: 2 });
    m = marksReducer(m, { type: "ok", section: "pacing", seq: 1 });
    expect(m.pacing?.state).toBe("saved");
    expect(m.chrome?.state).toBe("saving");
  });

  it("says why in plain words", () => {
    expect(reasonOf({ code: "unavailable", message: "The settings file is locked" })).toBe("The settings file is locked");
    expect(reasonOf({ code: "forbidden", message: "remote devices may not" })).toBe("On that PC only");
    expect(reasonOf({ code: "bad_request", message: "pacing must be at least 1. More text." })).toBe("Pacing must be at least 1");
    expect(reasonOf({ code: "internal", message: "" })).toBe("Not saved");
  });
});

/* The store's save-and-restore: a refused save puts the old value back. */
describe("saveSettings restores on failure", () => {
  const base = {
    skillMatching: "mySkills",
    submission: "reviewEach",
    answers: "semiManual",
    gapFill: "mustHavesOnly",
    reuseSlack: 1,
    template: "jake",
    pacing: { perEmployerPerDay: 2, perDay: 12, minGapSecs: 600, perTenantPerDay: 2, gatedMinGapSecs: 900 },
    usageBudgetTokens: 150000,
    browserAgent: "nostavioTools",
    smallModel: "haiku",
    statusUploadUrl: null,
    preferences: {
      direction: "same",
      roles: ["Platform Engineer"],
      locations: ["Seattle, WA"],
      workModes: ["remote"],
      relocate: false,
      salaryMin: 150000,
      currency: "USD",
      authorizedIn: [],
      needsSponsorship: false,
      levels: [],
    },
    boards: [],
    tracking: { noReplyDays: 30 },
    catalog: { closedRetentionDays: 30 },
    matchRules: {
      weights: { title: 40, skills: 20, mode: 10, location: 10, level: 10, freshness: 5, base: 5 },
      experienceGapYears: 2,
      ruleOutLevels: true,
      ruleOutOtherCountries: true,
      extraKeywords: [],
      ignoredKeywords: [],
    },
    assembly: { fillPage: true, keepCurrentJobs: true, maxBulletsPerEntry: 4, fillSkillLines: true },
    // Round 5.
    aiUse: { importFallback: "follow", draftBullets: "follow", gapFill: "follow", coverPolish: "follow", unknownFields: "follow", writtenAnswers: "follow", templateRebuild: "follow" },
    chat: { defaultAgent: null, defaultModels: {}, textSize: "m" },
    automation: {
      defaultAgent: null,
      perUse: { importFallback: "default", draftBullets: "default", gapFill: "default", coverPolish: "default", unknownFields: "default", writtenAnswers: "default", templateRebuild: "default" },
      models: { claude: { small: "", large: "" }, codex: { small: "", large: "" }, opencode: { small: "", large: "" }, gemini: { small: "", large: "" } },
    },
  } satisfies Settings;

  function fakeTransport(fail: boolean): Transport {
    const state: HostState = { conn: { state: "connecting" }, host: { kind: "local" }, sandbox: false, demo: true, revokedBy: null };
    const never = () => new Promise<never>(() => {});
    return {
      kind: "mock",
      async call<M extends MethodName>(method: M, params: ParamsOf<M>): Promise<ResultOf<M>> {
        if (method === "settings.set") {
          if (fail) throw new HostError("unavailable", "The settings file is locked");
          return (params as ParamsOf<"settings.set">).settings as ResultOf<M>;
        }
        return never();
      },
      state: async () => state,
      hosts: async () => [],
      switchHost: async () => [],
      forgetHost: async () => [],
      pair: never,
      pairCancel: async () => {},
      pickFile: async () => null,
      pickFiles: async () => [],
      openPdf: async () => "",
      openPath: async () => {},
      openUrl: async () => {},
      saveFile: async () => null,
      termAttach: never,
      takeoverOpen: async () => {},
      takeoverFrames: async () => () => {},
      onEvent: () => () => {},
      onConn: () => () => {},
      onRefetch: () => () => {},
    };
  }

  it("keeps the new value when the host saves it", async () => {
    await startStore(fakeTransport(false));
    setState({ settings: { status: "ready", value: base } });
    const next: Settings = { ...base, skillMatching: "allPostingKeywords" };
    await saveSettings(next);
    const s = getState().settings;
    expect(s.status === "ready" && s.value.skillMatching).toBe("allPostingKeywords");
  });

  it("shows the new value at once and puts the old one back when refused", async () => {
    await startStore(fakeTransport(true));
    setState({ settings: { status: "ready", value: base } });
    const next: Settings = { ...base, skillMatching: "allPostingKeywords" };
    const pending = saveSettings(next);
    const during = getState().settings;
    expect(during.status === "ready" && during.value.skillMatching).toBe("allPostingKeywords");
    await expect(pending).rejects.toMatchObject({ code: "unavailable" });
    const after = getState().settings;
    expect(after.status === "ready" && after.value.skillMatching).toBe("mySkills");
  });
});
