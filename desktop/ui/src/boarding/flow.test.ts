import { describe, expect, it } from "vitest";
import demo from "../host/fixtures/demo.json";
import type { BankSnapshot, DemoFixture, HostStatus, Preferences } from "../host/gen";
import { detectedAgents } from "../host/mock-chat";
import { doneCount, firstOpen, hasWork, needsBoarding, numberOf, satisfied, shownSteps, stubOf, toConfirm, workCounts, type FlowInput } from "./flow";
import { EMPTY_PREFERENCES, addTo, guessCountry, removeFrom, whereReady } from "./prefs";
import { signalsOf, suggestRoles } from "./roles";

const fixture = demo as unknown as DemoFixture;
const status = (patch: Partial<HostStatus> = {}): HostStatus => ({ ...structuredClone(fixture.status), ...patch });
const bank = (): BankSnapshot => structuredClone(fixture.bank);
const emptyBank = (): BankSnapshot => {
  const b = bank();
  b.view.identity = { ...b.view.identity, name: "", email: "", phone: "", experiences: [] };
  b.view.notes = [];
  b.view.skills = [];
  b.view.library = [];
  b.view.resumeImports = [];
  b.versions = [];
  return b;
};
const prefs = (patch: Partial<Preferences> = {}): Preferences => ({ ...EMPTY_PREFERENCES, ...patch });

const readyAgents = detectedAgents(["codex"]);
const signedOut = detectedAgents(["codex", "signedout"]);

/** A first run: no usable agent, no Chrome profile, no résumé, nothing chosen. */
const fresh = (): FlowInput => ({
  status: status({
    resumeImported: false,
    chrome: { ...fixture.status.chrome, profileReady: false },
  }),
  agents: signedOut,
  bank: emptyBank(),
  prefs: prefs(),
  workDone: false,
  toolsShown: false,
});

/** Tools ready, nothing else. */
const toolsOk = (): FlowInput => ({ ...fresh(), agents: readyAgents, status: status({ resumeImported: false }) });

describe("which step comes next (round 5: four steps)", () => {
  it("a fresh PC starts at TOOLS, with all four steps on the track", () => {
    expect(firstOpen(fresh())).toBe("tools");
    expect(shownSteps(fresh())).toEqual(["tools", "work", "want", "go"]);
    expect(doneCount(fresh())).toBe(0);
  });

  it("TOOLS needs a text-ready agent signed in or unchecked, and the Chrome profile", () => {
    const input = fresh();
    input.status = status();
    input.agents = [];
    expect(satisfied(input).tools).toBe(false);
    input.agents = signedOut;
    expect(satisfied(input).tools).toBe(false);
    input.agents = detectedAgents(["gemini"]);
    expect(satisfied(input).tools).toBe(false);
    input.agents = readyAgents.map((agent) => ({ ...agent, signedIn: "unknown" }));
    expect(satisfied(input).tools).toBe(true);
    input.agents = readyAgents;
    input.status = status({ chrome: { ...fixture.status.chrome, profileReady: false } });
    expect(satisfied(input).tools).toBe(false);
    input.status = status();
    expect(satisfied(input).tools).toBe(true);
  });

  it("TOOLS is not shown when both are ready: the flow starts at YOUR WORK, numbered 01", () => {
    const input = toolsOk();
    expect(shownSteps(input)).toEqual(["work", "want", "go"]);
    expect(firstOpen(input)).toBe("work");
    expect(numberOf("work", shownSteps(input))).toBe("01");
    expect(numberOf("go", shownSteps(input))).toBe("03");
    expect(numberOf("tools", shownSteps(input))).toBe("");
  });

  it("TOOLS shown once stays on the track, ticked, after the tools come ready (numbers never jump)", () => {
    const input = { ...toolsOk(), toolsShown: true };
    expect(shownSteps(input)).toEqual(["tools", "work", "want", "go"]);
    expect(satisfied(input).tools).toBe(true);
    expect(firstOpen(input)).toBe("work");
    expect(numberOf("work", shownSteps(input))).toBe("02");
  });

  it("nothing loaded yet starts at TOOLS (its state is unknown)", () => {
    expect(firstOpen({ status: null, agents: null, bank: null, prefs: null, workDone: false, toolsShown: false })).toBe("tools");
  });

  it("YOUR WORK: done when a résumé is in, or the bank holds any entry", () => {
    expect(satisfied(toolsOk()).work).toBe(false);
    expect(satisfied({ ...toolsOk(), status: status() }).work).toBe(true);
    const b = emptyBank();
    b.view.notes = structuredClone(fixture.bank.view.notes.slice(0, 1));
    expect(hasWork(status({ resumeImported: false }), b)).toBe(true);
    const e = emptyBank();
    e.view.identity.experiences = structuredClone(fixture.bank.view.identity.experiences.slice(0, 1));
    expect(hasWork(status({ resumeImported: false }), e)).toBe(true);
    expect(hasWork(status({ resumeImported: false }), emptyBank())).toBe(false);
  });

  it("YOUR WORK skipped (or a review applied) counts as done and the flow moves on", () => {
    const input = { ...toolsOk(), workDone: true };
    expect(satisfied(input).work).toBe(true);
    expect(firstOpen(input)).toBe("want");
  });

  it("a satisfied step is skipped: tools not ready but work done still resumes at TOOLS, then jumps past YOUR WORK", () => {
    const input = { ...fresh(), workDone: true };
    expect(firstOpen(input)).toBe("tools");
    input.status = status({ resumeImported: false });
    input.agents = readyAgents;
    expect(firstOpen(input)).toBe("want");
  });

  it("WHAT YOU WANT needs a role, a mode, and a place unless remote only", () => {
    const base: FlowInput = { ...toolsOk(), status: status() };
    expect(firstOpen({ ...base, prefs: prefs({ roles: ["x"] }) })).toBe("want");
    expect(firstOpen({ ...base, prefs: prefs({ roles: ["x"], workModes: ["hybrid"] }) })).toBe("want");
    expect(firstOpen({ ...base, prefs: prefs({ workModes: ["remote"] }) })).toBe("want");
    expect(firstOpen({ ...base, prefs: prefs({ roles: ["x"], workModes: ["remote"] }) })).toBe("go");
    expect(firstOpen({ ...base, prefs: prefs({ roles: ["x"], workModes: ["onsite"], locations: ["Tacoma, WA"] }) })).toBe("go");
  });

  it("everything done rests on GO (Find my roles stays reachable); GO is never done by itself", () => {
    const input: FlowInput = { status: status(), agents: readyAgents, bank: bank(), prefs: fixture.settings.preferences, workDone: false, toolsShown: false };
    const done = satisfied(input);
    expect(done).toEqual({ tools: true, work: true, want: true, go: false });
    expect(firstOpen(input)).toBe("go");
    expect(doneCount(input)).toBe(2);
    expect(doneCount({ ...input, toolsShown: true })).toBe(3);
  });

  it("workCounts counts what the bank holds", () => {
    expect(workCounts(emptyBank())).toEqual({ jobs: 0, projects: 0, bullets: 0, skills: 0 });
    const c = workCounts(bank());
    expect(c.jobs).toBeGreaterThan(0);
    expect(c.skills).toBe(fixture.bank.view.skills.length);
    expect(workCounts(null).jobs).toBe(0);
  });
});

describe("needsBoarding (the router's rule)", () => {
  it("the demo host is set up", () => expect(needsBoarding(status(), readyAgents)).toBe(false));
  it("no résumé", () => expect(needsBoarding(status({ resumeImported: false }), readyAgents)).toBe(true));
  it("the only text-ready agent is signed out", () =>
    expect(needsBoarding(status(), signedOut)).toBe(true));
  it("unknown agent sign-in is not a reason to redirect", () =>
    expect(needsBoarding(status(), readyAgents.map((agent) => ({ ...agent, signedIn: "unknown" })))).toBe(false));
  it("no Chrome profile", () =>
    expect(needsBoarding(status({ chrome: { ...fixture.status.chrome, profileReady: false } }), readyAgents)).toBe(true));
});

describe("the pass stub", () => {
  it("is blank on a fresh PC", () => {
    expect(stubOf(fresh())).toEqual({ passenger: "", packet: "", from: "", to: "", modes: [] });
  });

  it("fills in as steps complete", () => {
    const input: FlowInput = { status: status(), agents: readyAgents, bank: bank(), prefs: prefs(), workDone: false, toolsShown: false };
    // YOUR WORK done (a résumé in): the passenger and the packet.
    expect(stubOf(input)).toMatchObject({ passenger: "Juno Marsh", packet: "junomarsh_resume.pdf", from: "", to: "" });
    // A role and a mode chosen: the route and its modes.
    const want = { ...input, prefs: prefs({ roles: ["Platform Engineer"], workModes: ["remote", "hybrid"], locations: ["Tacoma, WA"] }) };
    expect(stubOf(want)).toMatchObject({ from: "Software Engineer, Platform", to: "Platform Engineer", modes: ["REMOTE", "HYBRID"] });
    // A role alone is not WHAT YOU WANT done: no route yet.
    expect(stubOf({ ...input, prefs: prefs({ roles: ["Platform Engineer"] }) }).to).toBe("");
    const any = { ...input, prefs: prefs({ roles: ["x"], workModes: ["remote", "hybrid", "onsite"], locations: ["Tacoma, WA"] }) };
    expect(stubOf(any).modes).toEqual(["ANY"]);
  });

  it("the packet without a résumé: the entries held, or LATER when skipped", () => {
    const b = emptyBank();
    b.view.notes = structuredClone(fixture.bank.view.notes.slice(0, 2));
    expect(stubOf({ ...toolsOk(), bank: b }).packet).toBe("2 ENTRIES");
    expect(stubOf({ ...toolsOk(), workDone: true }).packet).toBe("LATER");
  });
});

describe("toConfirm", () => {
  it("counts proposed skills and (verify) bullets", () => {
    expect(toConfirm(bank())).toEqual({ skills: 4, bullets: 4 }); // round 4: 1 (verify) + 3 proposed
    expect(toConfirm(emptyBank())).toEqual({ skills: 0, bullets: 0 });
    expect(toConfirm(null)).toEqual({ skills: 0, bullets: 0 });
  });

  it("counts a proposed bullet by `confirmed`, even when its text is checked (a repository's, from the host)", () => {
    const b = bank();
    const tw = b.view.notes.find((n) => n.id === "tidewatch")!;
    tw.bullets.push({ id: "tw-proposed", text: "Wrote the tide model's test suite.", verified: true, confirmed: false, origin: { kind: "repo", sourceId: "repo-tidewatch" } });
    expect(toConfirm(b).bullets).toBe(5);
  });
});

describe("preferences (forked from the website)", () => {
  it("adds once, case-insensitively, up to the cap", () => {
    expect(addTo(["Seattle"], "seattle", 3)).toEqual(["Seattle"]);
    expect(addTo(["a", "b", "c"], "d", 3)).toEqual(["a", "b", "c"]);
    expect(addTo([], "  Tacoma,   WA ", 3)).toEqual(["Tacoma, WA"]);
    expect(removeFrom(["A", "B"], "a")).toEqual(["B"]);
  });

  it("whereReady", () => {
    expect(whereReady({ workModes: [], locations: ["x"] })).toBe(false);
    expect(whereReady({ workModes: ["remote"], locations: [] })).toBe(true);
    expect(whereReady({ workModes: ["remote", "onsite"], locations: [] })).toBe(false);
  });

  it("guessCountry is only a suggestion source", () => {
    expect(guessCountry("Tacoma, WA")).toBe("United States");
    expect(guessCountry("Berlin")).toBe("Germany");
    expect(guessCountry("Atlantis")).toBeNull();
  });

  it("suggests roles from the résumé title", () => {
    // Round 4 (D9): from the résumé's titles and skills (roles.ts; more in roles.test.ts).
    const resume = signalsOf(bank());
    const same = suggestRoles(resume, "same");
    expect(same[0]).toBe("Software Engineer, Platform");
    expect(same).toContain("Platform Engineer");
    expect(suggestRoles(resume, "step-up")[0]).toBe("Senior Software Engineer");
    expect(suggestRoles({ titles: [], skills: [] }, "same")).toEqual([]);
    // Nothing on the résumé points anywhere: nothing unrelated is offered (it used to be every family).
    expect(suggestRoles({ titles: [], skills: [] }, "different")).toEqual([]);
    expect(suggestRoles(resume, "different").length).toBeGreaterThan(0);
  });
});
