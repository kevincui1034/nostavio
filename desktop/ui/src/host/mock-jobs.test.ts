import { describe, expect, it } from "vitest";
import demo from "./fixtures/demo.json";
import type { DemoFixture } from "./gen";
import { Catalog, FEED_PORTALS, coverageOf, describe as describeJob, feedReads, filterJobs, generateJobs, plainSections, sortJobs, unreadCompanies } from "./mock-jobs";
import { DEFAULT_FILTERS } from "../jobs/use-jobs";

const fixture = demo as unknown as DemoFixture;
/** The catalog the mock serves: the fixture as it is (it holds only boards the feed reads). */
const readable = fixture;
const gated = unreadCompanies(fixture);
const NOW = Date.parse(fixture.now);
const gen = (n: number, ruledOut = false) =>
  generateJobs(n, { now: NOW, seen: Date.parse(fixture.jobsSeen), ruledOut, skills: fixture.bank.view.skills, companies: fixture.companies, gated });

describe("the mock's jobs catalog", () => {
  it("serves the fixture's catalog with the default rules", () => {
    expect(fixture.jobs.length).toBe(45);
    const open = filterJobs(readable.jobs, "", DEFAULT_FILTERS, NOW);
    expect(open.length).toBeGreaterThan(30);
    expect(open.every((j) => !j.card.hardRule && !j.closed && !j.dupOf && j.card.state !== "hidden")).toBe(true);
    const ruled = filterJobs(readable.jobs, "", { ...DEFAULT_FILTERS, eligibility: "onlyRuledOut" }, NOW);
    expect(ruled.length).toBeGreaterThan(0);
  });

  it("filters on the Applied state (round 4, `jobs.search` `state: applied`)", () => {
    const applied = filterJobs(readable.jobs, "", { ...DEFAULT_FILTERS, states: ["applied"] }, NOW);
    expect(applied.length).toBeGreaterThan(0);
    expect(applied.every((j) => j.card.state === "applied")).toBe(true);
  });

  it("searches by words and sorts best first", () => {
    const hits = filterJobs(readable.jobs, "fernway platform", DEFAULT_FILTERS, NOW);
    expect(hits.length).toBeGreaterThan(0);
    expect(hits.every((j) => j.card.company === "Fernway")).toBe(true);
    const best = sortJobs(readable.jobs, "best");
    for (let i = 1; i < best.length; i++) expect(best[i - 1].card.fit).toBeGreaterThanOrEqual(best[i].card.fit);
  });

  it("holds only boards the feed reads: Greenhouse, Lever, Ashby", () => {
    expect([...FEED_PORTALS].sort()).toEqual(["ashby", "greenhouse", "lever"]);
    // No board in the fixture is one the feed does not read.
    expect(readable.boards.length).toBeGreaterThan(0);
    expect(readable.boards.every((b) => feedReads(b.portal))).toBe(true);
    expect(readable.jobs.length).toBeGreaterThan(30);
    expect(readable.jobs.every((j) => feedReads(j.card.portal) && j.card.key.startsWith(`${j.card.portal}:`))).toBe(true);
    expect(readable.jobs.every((j) => !j.dupOf || readable.jobs.some((d) => d.card.key === j.dupOf))).toBe(true);
    // The Workday, iCIMS and Avature companies (for the gated-site sessions) have no board here.
    expect(gated.sort()).toEqual(["brackenridge", "cindervale", "tallowind"]);
    expect(readable.jobs.some((j) => gated.includes(j.card.companyId))).toBe(false);
    // Their applications stay on the deck, as pasted links on their own systems; their sessions
    // and notes stay too.
    for (const id of ["app-tallowind", "app-brackenridge", "app-cindervale"]) {
      const portal = readable.apps.find((a) => a.id === id)?.posting.split(":")[0];
      expect(portal).toMatch(/^(workday|icims|avature)$/);
      expect(readable.tracking.find((t) => t.applicationId === id)?.source).toBe("link");
    }
    expect(readable.tracking.find((t) => t.applicationId === "app-halden-data")?.source).toBe("jobs");
    expect(readable.sessions.map((s) => s.company).sort()).toEqual(["Brackenridge", "Tallowind"]);
    expect(readable.portalNotes.length).toBeGreaterThan(0);
    // The BOARD filter offers three systems.
    const facets = new Catalog([...readable.jobs, ...gen(3000).jobs]).facets("", DEFAULT_FILTERS, NOW);
    expect(facets.portal.map((p) => p.value).sort()).toEqual(["ashby", "greenhouse", "lever"]);
  });

  it("generates jobs on readable boards only, at fictional addresses, none for gated companies", () => {
    const jobs = gen(3000).jobs;
    expect(jobs.every((j) => feedReads(j.card.portal))).toBe(true);
    expect(jobs.some((j) => gated.includes(j.card.companyId))).toBe(false);
    for (const j of [...readable.jobs, ...jobs]) {
      for (const link of [j.url, j.applyUrl]) expect(new URL(link).hostname, link).toMatch(/.example$/);
      expect(j.facts.applyHost).toMatch(/.example$/);
    }
  });

  it("cuts a description on its headings, with kinds", () => {
    const s = plainSections("Hello.\n\nWhat you'll need:\n- Rust\n- SQL\n\nNice to have:\n- Go");
    expect(s.map((x) => x.heading)).toEqual(["", "What you'll need", "Nice to have"]);
    expect(s.map((x) => x.kind)).toEqual(["about", "must", "nice"]);
    expect(s[1].bullets).toEqual(["Rust", "SQL"]);
  });

  it("generates the same fictional catalog for the same seed, with unique keys", () => {
    const a = gen(2000);
    const b = gen(2000);
    expect(a.jobs.map((j) => j.card.key)).toEqual(b.jobs.map((j) => j.card.key));
    expect(new Set(a.jobs.map((j) => j.card.key)).size).toBe(2000);
    const companies = new Set(a.jobs.map((j) => j.card.companyId));
    expect(companies.size).toBeGreaterThan(20);
    // Every job's score is the sum of its seven parts (round 4: the level is a weighted part of
    // its own), and each part's max is its default weight.
    for (const j of a.jobs.slice(0, 200)) {
      const b = j.breakdown;
      expect(b.title.points + b.skills.points + b.mode.points + b.location.points + b.level.points + b.freshness.points + b.base).toBeCloseTo(b.total, 5);
      expect([b.title.max, b.skills.max, b.mode.max, b.location.max, b.level.max, b.freshness.max, b.base]).toEqual([40, 20, 10, 10, 10, 5, 5]);
      expect(j.card.score).toBe(b.total);
    }
    // Ruled-out jobs carry their reason; some are closed; descriptions are written on demand.
    expect(a.jobs.some((j) => j.card.hardRule && j.card.hardNote)).toBe(true);
    expect(a.jobs.some((j) => j.closed)).toBe(true);
    expect(describeJob(a.jobs[0])).toContain(a.jobs[0].card.company);
  });

  it("`ruledout` rules out more jobs", () => {
    const count = (r: boolean) => gen(3000, r).jobs.filter((j) => j.card.hardRule).length;
    expect(count(true)).toBeGreaterThan(count(false));
  });

  it("counts each facet with its own filter ignored", () => {
    const cat = new Catalog([...readable.jobs, ...gen(3000).jobs]);
    const f = { ...DEFAULT_FILTERS, workModes: ["remote" as const] };
    const facets = cat.facets("", f, NOW);
    const hits = cat.search("", f, "best", NOW);
    // The work-mode counts ignore the work-mode filter: hybrid still has a count.
    expect(facets.workMode.find((x) => x.value === "hybrid")?.n ?? 0).toBeGreaterThan(0);
    // The other dimensions count exactly the matching jobs.
    const levels = facets.seniority.reduce((s, x) => s + x.n, 0);
    expect(levels).toBe(hits.filter((e) => e.job.card.facts.seniority).length);
    expect(facets.ruledOut).toBe(cat.search("", { ...f, eligibility: "onlyRuledOut" }, "best", NOW).length);
  });

  it("sorts by pay, newest and company, and ranks text hits in the role first", () => {
    const cat = new Catalog([...readable.jobs, ...gen(3000).jobs]);
    const pay = cat.search("", DEFAULT_FILTERS, "salary", NOW);
    for (let i = 1; i < 300; i++) expect(pay[i - 1].compHigh).toBeGreaterThanOrEqual(pay[i].compHigh);
    const newest = cat.search("", DEFAULT_FILTERS, "newest", NOW);
    for (let i = 1; i < 300; i++) expect(newest[i - 1].postedMs).toBeGreaterThanOrEqual(newest[i].postedMs);
    const byCompany = cat.search("", DEFAULT_FILTERS, "company", NOW);
    for (let i = 1; i < 300; i++) expect(byCompany[i - 1].companyLower <= byCompany[i].companyLower).toBe(true);
    const rel = cat.search("platform", DEFAULT_FILTERS, "relevance", NOW);
    expect(rel[0].roleLower).toContain("platform");
  });

  it("is quick at 20,000 jobs", () => {
    const cat = new Catalog([...readable.jobs, ...gen(20000).jobs]);
    const t = performance.now();
    cat.search("senior backend", DEFAULT_FILTERS, "relevance", NOW);
    cat.facets("senior backend", DEFAULT_FILTERS, NOW);
    expect(performance.now() - t).toBeLessThan(400);
  });

  it("says what would answer each question, never a value", () => {
    const rows = coverageOf([
      { id: "resume", label: "Resume/CV", required: true, type: "file" },
      { id: "why", label: "Why do you want to work here?", required: true, type: "longtext" },
      { id: "p", label: "I agree to the candidate privacy notice", required: true, type: "boolean" },
      { id: "x", label: "Pronouns", required: false, type: "text" },
    ]);
    expect(rows.map((r) => r.state)).toEqual(["covered", "needsYou", "consent", "optional"]);
    expect(rows[0].source).toBe("draft");
  });
});
