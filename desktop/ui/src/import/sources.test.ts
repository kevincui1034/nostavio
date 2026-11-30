import { describe, expect, it } from "vitest";
import { batchParts, count, readBatches, resultLine, sourcesReducer, stillReading, type SourceRow } from "./sources";
import { batchOf, bullet, entry } from "./test-fixtures";

const b = bullet;

const row = (id: string, patch: Partial<SourceRow> = {}): SourceRow => ({
  id,
  name: "cv.pdf",
  source: { kind: "resume", file: "cv.pdf" },
  via: { path: "C:\\cv.pdf" },
  state: "reading",
  batch: null,
  error: null,
  started: 0,
  aiReader: null,
  ...patch,
});

const resume = batchOf(
  { kind: "resume", file: "cv.pdf" },
  {
    entries: [
      entry({ kind: "job", name: "Quillmark", bullets: [b("a"), b("b"), b("c")] }),
      entry({ kind: "job", name: "Fernway", bullets: [b("d")] }),
      entry({ kind: "job", name: "Brindle" }),
      entry({ kind: "education", name: "Harbor State" }),
    ],
    skills: Array.from({ length: 22 }, (_, i) => ({ name: `S${i}`, category: null, seenIn: ["résumé"] })),
  },
);

describe("source rows", () => {
  it("reads, fails and retries each row on its own", () => {
    let rows = sourcesReducer([], { type: "add", row: row("a") });
    rows = sourcesReducer(rows, { type: "add", row: row("b", { name: "other.pdf", source: { kind: "resume", file: "other.pdf" } }) });
    expect(stillReading(rows)).toBe(2);
    rows = sourcesReducer(rows, { type: "read", id: "a", batch: resume });
    rows = sourcesReducer(rows, { type: "failed", id: "b", reason: "no text layer" });
    expect(rows.map((r) => r.state)).toEqual(["read", "failed"]);
    expect(rows[1].error).toBe("no text layer");
    rows = sourcesReducer(rows, { type: "retry", id: "b", at: 5 });
    expect(rows[1]).toMatchObject({ state: "reading", error: null, started: 5 });
    expect(readBatches(rows)).toEqual([resume]);
  });

  it("the same file dropped again replaces its row", () => {
    let rows = sourcesReducer([], { type: "add", row: row("a") });
    rows = sourcesReducer(rows, { type: "read", id: "a", batch: resume });
    rows = sourcesReducer(rows, { type: "add", row: row("z") });
    expect(rows.map((r) => r.id)).toEqual(["z"]);
    expect(rows[0].state).toBe("reading");
  });

  it("a late answer for a row that moved on is ignored", () => {
    let rows = sourcesReducer([], { type: "add", row: row("a") });
    rows = sourcesReducer(rows, { type: "failed", id: "a", reason: "x" });
    rows = sourcesReducer(rows, { type: "read", id: "a", batch: resume });
    expect(rows[0].state).toBe("failed");
  });

  it("a poor résumé read offers an agent, whose read replaces it while a failure keeps the rules' read", () => {
    const poor = { ...resume, reader: { reader: "resume", score: 38, unplaced: ["Selected talks"], poor: true } };
    let rows = sourcesReducer([], { type: "add", row: row("a") });
    rows = sourcesReducer(rows, { type: "read", id: "a", batch: poor });
    expect(rows[0].state).toBe("poor");
    expect(resultLine(rows[0], 0)).toBe("COULD NOT BE READ BY RULES");
    rows = sourcesReducer(rows, { type: "ai", id: "a", at: 9, agent: "Codex" });
    expect(rows[0].state).toBe("ai");
    expect(resultLine(rows[0], 4)).toBe("CODEX IS READING 4s");
    rows = sourcesReducer(rows, { type: "aiFailed", id: "a", reason: "off in AI USE" });
    expect(rows[0]).toMatchObject({ state: "poor", error: "off in AI USE", batch: poor });
    expect(readBatches(rows)).toEqual([poor]);
    rows = sourcesReducer(rows, { type: "ai", id: "a", at: 10, agent: "Codex" });
    rows = sourcesReducer(rows, { type: "aiRead", id: "a", batch: { ...resume, reader: { reader: "resume (Codex)", score: 95, unplaced: [], poor: false } } });
    expect(rows[0].state).toBe("read");
    expect(resultLine(rows[0], 0).startsWith("READ BY CODEX · 3 JOBS")).toBe(true);
  });

  it("only a résumé is poor: other readers' low scores stand as read", () => {
    const tracker = batchOf({ kind: "applications", file: "t.csv" }, { reader: { reader: "applications", score: 20, unplaced: [], poor: true } });
    let rows = sourcesReducer([], { type: "add", row: row("t", { name: "t.csv", source: tracker.source }) });
    rows = sourcesReducer(rows, { type: "read", id: "t", batch: tracker });
    expect(rows[0].state).toBe("read");
  });

  it("removes a row", () => {
    const rows = sourcesReducer([row("a")], { type: "remove", id: "a" });
    expect(rows).toEqual([]);
  });
});

describe("result lines", () => {
  it("says what was read, most telling first", () => {
    const r = row("a", { state: "read", batch: resume });
    expect(resultLine(r, 0)).toBe("READ · 3 JOBS · 1 SCHOOL · 4 BULLETS · 22 SKILLS");
  });

  it("includes all nonempty categories before skipped items", () => {
    const batch = batchOf(resume.source, {
      ...resume,
      entries: [...resume.entries, entry({ kind: "project", name: "Cloud Atlas" })],
      answers: [{ question: "Start date?", answer: "June", kind: "fact", from: "notes" }],
      coverPoints: ["Survey design", "Team training"],
      applications: [{ company: "Quillmark", role: "Editor", date: null, status: "Sent", outcome: null, link: "", notes: "" }],
      draftsSkipped: 2,
      notImported: [{ what: "Awards", why: "Missing dates" }],
    });
    expect(resultLine(row("a", { state: "read", batch }), 0)).toBe(
      "READ · 3 JOBS · 1 PROJECT · 1 SCHOOL · 4 BULLETS · 22 SKILLS · 1 ANSWER · 2 COVER POINTS · 1 APPLICATION · 2 DRAFTS SKIPPED · 1 NOT IMPORTED",
    );
  });

  it("counts not-imported things after", () => {
    const li = batchOf({ kind: "linkedin", file: "x.zip" }, { entries: [entry({ kind: "job", name: "A", bullets: [b("x")] })], notImported: [{ what: "Certifications.csv", why: "no dates" }] });
    expect(resultLine(row("l", { state: "read", batch: li }), 0)).toBe("READ · 1 JOB · 1 BULLET · 1 NOT IMPORTED");
  });

  it("projects are FOUND; GitHub has repositories", () => {
    const pc = batchOf({ kind: "projects" }, { entries: [entry({ kind: "project", name: "A" }), entry({ kind: "project", name: "B" })] });
    expect(resultLine(row("p", { state: "read", batch: pc }), 0)).toBe("FOUND · 2 PROJECTS");
    const gh = batchOf({ kind: "github", user: "juno" }, { entries: [entry({ kind: "project", name: "A" })] });
    expect(resultLine(row("g", { state: "read", batch: gh }), 0)).toBe("READ · 1 REPOSITORY");
    expect(resultLine(row("g", { state: "read", batch: batchOf({ kind: "github", user: "x" }) }), 0)).toBe("READ · NONE FOUND");
  });

  it("progress and failure words", () => {
    expect(resultLine(row("a"), 3)).toBe("READING 3s");
    expect(resultLine(row("p", { source: { kind: "projects" } }), 2)).toBe("LOOKING 2s");
    expect(resultLine(row("a", { state: "failed", error: "x" }), 0)).toBe("NOT A FILE WE CAN READ");
    expect(resultLine(row("a", { state: "unreadable", source: null }), 0)).toBe("NOT A FILE WE CAN READ");
    expect(resultLine(row("g", { state: "failed", source: { kind: "github", user: "juno" } }), 0)).toBe("GITHUB COULD NOT BE READ");
    expect(resultLine(row("p", { state: "failed", source: { kind: "projects" } }), 0)).toBe("COULD NOT LOOK");
    expect(resultLine(row("n", { state: "failed", source: { kind: "notesFolder", path: "x", layout: null } }), 0)).toBe("NOT A FOLDER WE CAN READ");
  });

  it("plurals", () => {
    expect(count(1, "REPOSITORY")).toBe("1 REPOSITORY");
    expect(count(2, "REPOSITORY")).toBe("2 REPOSITORIES");
    expect(count(0, "JOB")).toBe("0 JOBS");
    expect(batchParts(batchOf({ kind: "notesFolder", path: "n", layout: null }, { identity: [{ field: "website", value: "x", from: "identity.md" }] }))).toEqual(["1 FACT"]);
  });
});
