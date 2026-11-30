import { describe, expect, it } from "vitest";
import { nextBearing, sortApps, tally } from "../deck/model";
import { assignBearings, blockerOf, deckStatus, logOf, progressOf, ranOutOfMaterial, stageNotes, stageTimes, toDeck, toRole } from "./adapter";
import demo from "./fixtures/demo.json";
import type { AppStatus, Application, DemoFixture, Need } from "./gen";

const fixture = demo as unknown as DemoFixture;
const base = (id: string): Application => structuredClone(fixture.apps.find((a) => a.id === id) as Application);
const now = Date.parse(fixture.now);

function with_(id: string, patch: Partial<Application>): Application {
  return { ...base(id), ...patch };
}

const need = (kind: Need["kind"], extra: Partial<Need> = {}): Need => ({
  id: `n-${kind}`,
  kind,
  prompt: "Prompt?",
  fieldLabel: null,
  options: [],
  created: fixture.now,
  versionId: null,
  required: false,
  ...extra,
});

describe("deckStatus: every host status", () => {
  const cases: [AppStatus, string, boolean][] = [
    ["queued", "queued", false],
    ["working", "flying", false],
    ["needsYou", "needs-you", false],
    ["readyToSubmit", "needs-you", false],
    ["submitting", "flying", false],
    ["submitted", "submitted", false],
    ["uncertain", "needs-you", true],
    ["stopped", "stopped", false],
  ];
  for (const [host, deck, check] of cases) {
    it(`${host} → ${deck}${check ? " (check)" : ""}`, () => {
      const app = with_("app-loomstack", { status: host, needs: [] });
      expect(deckStatus(app)).toEqual({ status: deck, check });
    });
  }

  it("submitting with a SubmitYourself need → needs-you", () => {
    const app = with_("app-loomstack", { status: "submitting", needs: [need("submitYourself")] });
    expect(deckStatus(app)).toEqual({ status: "needs-you", check: false });
  });

  it("the fixture covers every status", () => {
    const statuses = new Set(fixture.apps.map((a) => a.status));
    expect(statuses.size).toBe(8);
  });
});

describe("progress", () => {
  it("queued is 0, submitted is 1, nothing else reaches 1", () => {
    expect(progressOf(with_("app-halden", { status: "queued" }))).toBe(0);
    expect(progressOf(base("app-saltmarsh"))).toBe(1);
    for (const a of fixture.apps.filter((x) => x.status !== "submitted")) expect(progressOf(a)).toBeLessThan(1);
  });

  it("each stage sits in its quarter", () => {
    const at = (stage: Application["stage"], patch: Partial<Application> = {}) =>
      progressOf(with_("app-northcove", { status: "working", stage, ...patch }));
    expect(at("read")).toBeGreaterThanOrEqual(0);
    expect(at("read")).toBeLessThanOrEqual(0.25);
    expect(at("tailor")).toBeGreaterThanOrEqual(0.25);
    expect(at("tailor")).toBeLessThanOrEqual(0.5);
    expect(at("fill")).toBeGreaterThanOrEqual(0.5);
    expect(at("fill")).toBeLessThanOrEqual(0.75);
    expect(at("submit")).toBeGreaterThanOrEqual(0.75);
  });

  it("fill moves by the share of fields filled", () => {
    const fernway = base("app-fernway"); // 2 answers, 1 open question
    expect(progressOf(fernway)).toBeCloseTo(0.5 + (2 / 3) * 0.25, 5);
    const all = with_("app-fernway", { needs: [] });
    expect(progressOf(all)).toBeCloseTo(0.75, 5);
  });

  it("a later stage is never behind an earlier one", () => {
    const order: Application["stage"][] = ["read", "tailor", "fill", "submit"];
    const values = order.map((stage) => progressOf(with_("app-kestrel", { status: "working", stage, needs: [], answers: [] })));
    for (let i = 1; i < values.length; i++) expect(values[i]).toBeGreaterThan(values[i - 1]);
  });
});

describe("stage notes", () => {
  it("read: matched of total", () => {
    expect(stageNotes(base("app-fernway")).read).toBe("15 of 19 matched");
  });

  it("tailor: the step", () => {
    expect(stageNotes(base("app-fernway")).tailor).toBe("Reused");
    expect(stageNotes(base("app-saltmarsh")).tailor).toBe("Assembled");
    expect(stageNotes(with_("app-kestrel", { tailorStep: "gapFill" }), fixture.bank).tailor).toMatch(/gaps? filled$|^Gaps filled$/);
    expect(stageNotes(with_("app-kestrel", { tailorStep: "rewrite" })).tailor).toBe("Rewritten");
  });

  it("fill: fields of fields", () => {
    expect(stageNotes(base("app-fernway")).fill).toBe("2 of 3 fields");
  });

  it("submit: confirmation captured", () => {
    expect(stageNotes(base("app-saltmarsh")).submit).toBe("Confirmation captured");
    expect(stageNotes(base("app-kestrel")).submit).toBe("Ready to send");
  });

  it("finished stages carry their time", () => {
    const at = stageTimes(base("app-saltmarsh"));
    expect(at.read).toBeDefined();
    expect(at.submit).toBe(base("app-saltmarsh").proof?.submittedAt);
    expect(stageTimes(base("app-fernway")).fill).toBeUndefined();
  });
});

describe("toDeck", () => {
  it("maps the fields the deck reads", () => {
    const d = toDeck(base("app-saltmarsh"), { bank: fixture.bank, bearing: 42, now });
    expect(d.status).toBe("submitted");
    expect(d.host).toBe("careers.saltmarsh.example");
    expect(d.proof?.confirmationId).toBe("SME-20931");
    expect(d.proof?.fingerprint).toHaveLength(16);
    expect(d.proof?.answers).toBe(3);
    expect(d.resume.doc?.name).toBe("Juno Marsh");
    expect(d.bearing).toBe(42);
    expect(d.log.length).toBe(base("app-saltmarsh").log.length);
  });

  it("doing is the latest log line, only while working", () => {
    const working = toDeck(base("app-northcove"), { bearing: 0, now });
    expect(working.doing).toBe("Assembling from 9 bank bullets.");
    expect(toDeck(base("app-saltmarsh"), { bearing: 0, now }).doing).toBeUndefined();
  });

  it("the blocker is the newest open need; Check it has its own card", () => {
    const two = with_("app-fernway", {
      needs: [need("budget", { id: "old", created: "2026-11-20T08:00:00Z" }), need("consent", { id: "new", created: "2026-11-20T08:30:00Z" })],
    });
    expect(toDeck(two, { bearing: 0, now }).blocker?.needId).toBe("new");
    const check = toDeck(base("app-pinecrest"), { bearing: 0, now });
    expect(check.check).toBe(true);
    expect(check.blocker?.options).toEqual(["It went through", "It did not"]);
  });

  it("blockers by kind", () => {
    expect(blockerOf(need("question", { options: ["Yes", "No"] })).kind).toBe("choice");
    expect(blockerOf(need("question")).kind).toBe("text");
    expect(blockerOf(need("approveSubmit")).options).toEqual(["Approve and submit"]);
    expect(blockerOf(need("budget")).options).toEqual(["Continue", "Stop"]);
    expect(blockerOf(need("question", { fieldLabel: "Prompt?" })).fieldLabel).toBe("QUESTION");
  });

  it("log entries keep ids, times and jumps", () => {
    const log = logOf(base("app-saltmarsh"));
    expect(new Set(log.map((e) => e.id)).size).toBe(log.length);
    expect(log.some((e) => e.jump === "resume")).toBe(true);
    expect(log[log.length - 1].jump).toBe("proof");
  });
});

describe("bearings", () => {
  it("are stable per id and new ones take the widest gap", () => {
    const first = assignBearings(fixture.apps, {});
    expect(Object.keys(first)).toHaveLength(fixture.apps.length);
    expect(assignBearings(fixture.apps, first)).toBe(first);
    const extra = { ...base("app-halden"), id: "app-new", created: "2026-11-20T09:30:00Z" };
    const next = assignBearings([extra, ...fixture.apps], first);
    for (const id of Object.keys(first)) expect(next[id]).toBe(first[id]);
    expect(next["app-new"]).toBe(nextBearing(Object.values(first)));
  });

  it("nextBearing picks the midpoint of the widest gap", () => {
    expect(nextBearing([])).toBe(42);
    expect(nextBearing([10])).toBe(190);
    expect(nextBearing([0, 90])).toBe(225);
  });
});

describe("deck selectors", () => {
  it("tally and sort", () => {
    const apps = fixture.apps.map((a, i) => toDeck(a, { bearing: i * 40, now }));
    const t = tally(apps);
    expect(t.flying + t.queued + t.needsYou + t.submitted + t.stopped).toBe(apps.length);
    const sorted = sortApps(apps).map((a) => a.status);
    expect(sorted[0]).toBe("needs-you");
    expect(sorted[sorted.length - 1]).toBe("stopped");
  });

  it("roles carry the board tag and hard flags", () => {
    const r = toRole(fixture.roles.items[0], now);
    expect(r.board).toBe("GREENHOUSE");
    expect(r.id).toBe(fixture.roles.items[0].posting.key);
    expect(r.fit).toBeGreaterThanOrEqual(1);
  });
});

describe("round 3: the deck's outcome, wizard, stop code and origin", () => {
  it("maps the tracking row and the application's new fields", () => {
    const app = with_("app-tallowind", {});
    const row = fixture.tracking.find((t) => t.applicationId === "app-tallowind") ?? null;
    const d = toDeck(app, { bearing: 0, now, tracking: row });
    expect(d.wizard).toMatchObject({ step: 3, of: 7, kind: "experience" });
    // A Workday posting is not in the jobs catalog: the application came from a pasted link.
    expect(row?.source).toBe("link");
    expect(d.origin).toBe("link");
    expect(d.outcome).toBeNull();
    expect(d.stopCode).toBeNull();
    expect(d.blocker?.options).toEqual(["Take over tab"]);
    // One launched from the Jobs page reads as such.
    const fromJobs = fixture.tracking.find((t) => t.applicationId === "app-halden-data") ?? null;
    expect(toDeck(base("app-halden-data"), { bearing: 0, now, tracking: fromJobs }).origin).toBe("jobs");
  });

  it("carries an outcome, and a stop code", () => {
    const sent = toDeck(base("app-brackenridge"), { bearing: 0, now, tracking: fixture.tracking.find((t) => t.applicationId === "app-brackenridge") });
    expect(sent.outcome).toBe("offer");
    const stopped = toDeck(base("app-ombra"), { bearing: 0, now });
    expect(stopped.stopCode).toBe("postingClosed");
    // No tracking row yet: from a link, no outcome.
    expect(stopped.origin).toBe("link");
    expect(stopped.outcome).toBeNull();
  });
});

describe("round 4 correction: a version short of material", () => {
  const bank = () => structuredClone(fixture.bank);
  const fernway = () => base("app-fernway");

  it("reads the host's fill report on the version's checks", () => {
    const b = bank();
    const app = fernway();
    const v = b.versions.find((x) => x.id === app.versionId);
    expect(v).toBeDefined();
    expect(toDeck(app, { bank: b, bearing: 0, now }).resume.shortOfMaterial).toBe(false);
    Object.assign(v!.checks, { fill: { ranOutOfMaterial: true, bottomPct: 70, didNotFit: 0, unconfirmed: 2, unverified: 0, namesUnconfirmedSkill: 0, overCap: 0 } });
    expect(toDeck(app, { bank: b, bearing: 0, now }).resume.shortOfMaterial).toBe(true);
  });

  it("is off when the page filled, for a reused version (no report) and with no version", () => {
    const v = structuredClone(bank().versions[0]);
    expect(ranOutOfMaterial(v)).toBe(false);
    Object.assign(v.checks, { fill: null });
    expect(ranOutOfMaterial(v)).toBe(false);
    Object.assign(v.checks, { fill: { ranOutOfMaterial: false, bottomPct: 96, didNotFit: 2, unconfirmed: 0, unverified: 0, namesUnconfirmedSkill: 0, overCap: 0 } });
    expect(ranOutOfMaterial(v)).toBe(false);
    expect(ranOutOfMaterial(null)).toBe(false);
  });
});

it("counts a retried run from its start and an older application from creation", () => {
  const app = with_("app-northcove", { status: "working", created: new Date(now - 14 * 3600_000).toISOString() });
  const ctx = { now, bearing: 0 };
  expect(toDeck({ ...app, runStarted: new Date(now - 120_000).toISOString() }, ctx).elapsed).toBe(120);
  expect(toDeck({ ...app, runStarted: undefined }, ctx).elapsed).toBe(14 * 3600);
});
