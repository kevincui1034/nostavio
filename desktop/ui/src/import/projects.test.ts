import { describe, expect, it } from "vitest";
import { datesLine, keyOf, NO_PROJECTS, projectsReducer, stackChips, tickedCount, visibleProjects, windowSlice, withTicked, yoursLine } from "./projects";
import { batchOf, card, entry } from "./test-fixtures";

const project = (name: string, share: number | null, stack: string[] = []) =>
  entry({ kind: "project", name, summary: `${name} line`, facts: card({ yourShare: share, commits: share === null ? null : 100, stack }) });

const pc = batchOf(
  { kind: "projects" },
  {
    entries: [project("Saltwater Sync", 92, ["Tokio", "SQLite"]), project("Recipe Box", null, ["pandas"]), project("Fork of Thing", 12, ["React"])],
    skills: [
      { name: "Rust", category: "Languages", seenIn: ["Saltwater Sync"] },
      { name: "pandas", category: null, seenIn: ["Recipe Box"] },
      { name: "Docker", category: null, seenIn: [] },
    ],
  },
);

describe("found projects", () => {
  it("ticks what is clearly yours at first, keeps ticks when found again", () => {
    let s = projectsReducer(NO_PROJECTS, { type: "found", batch: pc });
    expect(s.items.map((p) => [p.entry.name, p.ticked])).toEqual([
      ["Saltwater Sync", true],
      ["Recipe Box", false],
      ["Fork of Thing", false],
    ]);
    s = projectsReducer(s, { type: "tick", key: "pc:recipebox" });
    s = projectsReducer(s, { type: "found", batch: pc });
    expect(s.items.find((p) => p.key === "pc:recipebox")?.ticked).toBe(true);
    expect(s.items).toHaveLength(3);
  });

  it("keeps the two doors apart and drops one", () => {
    let s = projectsReducer(NO_PROJECTS, { type: "found", batch: pc });
    s = projectsReducer(s, { type: "found", batch: batchOf({ kind: "github", user: "juno" }, { entries: [project("Buoy Feed", null)] }) });
    expect(s.items.map((p) => p.key)).toContain("github:buoyfeed");
    s = projectsReducer(s, { type: "drop", from: "pc" });
    expect(s.items.map((p) => p.key)).toEqual(["github:buoyfeed"]);
  });

  it("filters on every word, over name, line and stack; tick all and none act on what is shown", () => {
    let s = projectsReducer(NO_PROJECTS, { type: "found", batch: pc });
    s = projectsReducer(s, { type: "filter", text: "sqlite  salt" });
    expect(visibleProjects(s).map((p) => p.entry.name)).toEqual(["Saltwater Sync"]);
    s = projectsReducer(s, { type: "filter", text: "re" });
    expect(visibleProjects(s).map((p) => p.entry.name)).toEqual(["Recipe Box", "Fork of Thing"]);
    s = projectsReducer(s, { type: "tickAll" });
    expect(tickedCount(s)).toBe(3);
    s = projectsReducer(s, { type: "filter", text: "" });
    s = projectsReducer(s, { type: "none" });
    expect(tickedCount(s)).toBe(0);
  });

  it("the review takes only ticked projects and the skills seen in them", () => {
    const s = projectsReducer(NO_PROJECTS, { type: "found", batch: pc });
    const resume = batchOf({ kind: "resume", file: "cv.pdf" });
    const out = withTicked([resume, pc], s);
    expect(out[0]).toBe(resume);
    expect(out[1].entries.map((e) => e.name)).toEqual(["Saltwater Sync"]);
    expect(out[1].skills.map((k) => k.name)).toEqual(["Rust", "Docker"]);
    const none = projectsReducer(s, { type: "none" });
    expect(withTicked([resume, pc], none)).toEqual([resume]);
  });

  it("words for the fact card", () => {
    expect(datesLine(card({ firstChange: "2025-02-11T18:20:00Z", lastChange: "2026-11-02T21:05:00Z" }))).toBe("FEB 2025 – NOV 2026");
    expect(datesLine(card({ firstChange: "2025-02-11T00:00:00Z", lastChange: "2025-02-20T00:00:00Z" }))).toBe("FEB 2025");
    expect(datesLine(card())).toBe("");
    expect(yoursLine(card({ commits: 345, yourShare: 92 }))).toBe("YOURS · 92% OF 345 COMMITS");
    expect(yoursLine(card({ commits: 1, yourShare: null }))).toBe("1 COMMIT");
    expect(yoursLine(card())).toBe("");
    const e = entry({ kind: "project", name: "x", skills: ["rust", "Docker"], facts: card({ languages: [{ language: "Rust", files: 3 }], stack: ["Tokio", "Docker"] }) });
    expect(stackChips(e)).toEqual(["Rust", "Tokio", "Docker"]);
    expect(keyOf("Saltwater-Sync!")).toBe("saltwatersync");
  });
});

describe("windowing", () => {
  it("draws only the rows in view, with overscan, and spacers for the rest", () => {
    const s = windowSlice(0, 440, 88, 200, 4);
    expect(s).toEqual({ start: 0, end: 9, top: 0, bottom: (200 - 9) * 88 });
    const mid = windowSlice(88 * 100, 440, 88, 200, 4);
    expect(mid.start).toBe(96);
    expect(mid.end).toBe(109);
    expect(mid.top + (mid.end - mid.start) * 88 + mid.bottom).toBe(200 * 88);
  });

  it("clamps at the ends and with nothing to draw", () => {
    expect(windowSlice(1e9, 440, 88, 10).end).toBe(10);
    expect(windowSlice(-50, 440, 88, 10).start).toBe(0);
    expect(windowSlice(0, 440, 88, 0)).toEqual({ start: 0, end: 0, top: 0, bottom: 0 });
  });

  it("200 projects: a filter and a slice answer fast", () => {
    const many = batchOf(
      { kind: "projects" },
      { entries: Array.from({ length: 200 }, (_, i) => project(`proj ${i}`, i % 2 ? 90 : null, i % 3 ? ["React"] : ["Tokio"])) },
    );
    let s = projectsReducer(NO_PROJECTS, { type: "found", batch: many });
    const t0 = performance.now();
    s = projectsReducer(s, { type: "filter", text: "tokio" });
    const shown = visibleProjects(s);
    windowSlice(0, 440, 88, shown.length);
    expect(performance.now() - t0).toBeLessThan(50);
    expect(shown).toHaveLength(67);
  });
});
