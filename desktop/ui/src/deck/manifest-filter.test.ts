import { describe, expect, it } from "vitest";
import type { Outcome } from "../host/gen";
import {
  NO_FILTER,
  applyFilter,
  chipCounts,
  fold,
  hasOutcomes,
  isFiltering,
  isPageKey,
  pickOutcome,
  pickStatus,
  pickTally,
  queryWords,
  searchText,
  tallyOf,
  type AppFilter,
} from "./manifest-filter.logic";
import type { Status } from "./model";

type Row = { id: string; company: string; role: string; status: Status; outcome: Outcome | null; notes: string };

const row = (id: string, company: string, role: string, status: Status, outcome: Outcome | null = null, notes = ""): Row => ({
  id,
  company,
  role,
  status,
  outcome,
  notes,
});

// Fictional applications across every status.
const ROWS: Row[] = [
  row("a", "Fernway", "Backend Engineer", "needs-you"),
  row("b", "Zürich Ledger Co", "Platform Engineer", "flying"),
  row("c", "Halden", "Site Reliability Engineer", "queued"),
  row("d", "Saltmarsh Energy", "Data Platform Engineer", "submitted", "interviewing", "Call with the hiring lead on Thursday"),
  row("e", "Loomstack", "Frontend Engineer", "submitted", "rejected"),
  row("f", "Northcove Health", "Mobile Engineer", "submitted", null, "Asked about the Ålesund office"),
  row("g", "Kestrel Pay", "Backend Engineer, Payments", "submitted", "waiting"),
  row("h", "Pinecrest Logistics", "SRE", "stopped"),
  row("i", "Glasswing", "Platform Engineer", "submitted", "noReply"),
];

const run = (filter: Partial<AppFilter>) => {
  const f = { ...NO_FILTER, ...filter };
  return applyFilter(ROWS, f, (r) => searchText(r, r.notes));
};
const ids = (rows: Row[]) => rows.map((r) => r.id).join("");

describe("search", () => {
  it("folds case and diacritics, in the text and in the query", () => {
    expect(fold("  Zürich  Łódź Ærø ")).toBe("zurich lodz aero");
    expect(ids(run({ query: "zurich" }).shown)).toBe("b");
    expect(ids(run({ query: "ZÜRICH" }).shown)).toBe("b");
    expect(ids(run({ query: "alesund" }).shown)).toBe("f");
  });

  it("matches the company, the role and the notes", () => {
    expect(ids(run({ query: "fernway" }).shown)).toBe("a");
    expect(ids(run({ query: "frontend" }).shown)).toBe("e");
    expect(ids(run({ query: "thursday" }).shown)).toBe("d");
  });

  it("needs every word, each anywhere, part of a word counts", () => {
    expect(ids(run({ query: "platform eng" }).shown)).toBe("bdi");
    expect(ids(run({ query: "backend pay" }).shown)).toBe("g");
    expect(run({ query: "fernway thursday" }).shown).toEqual([]);
  });

  it("a blank query lets everything through", () => {
    expect(queryWords("   ")).toEqual([]);
    expect(run({ query: "  " }).shown).toBe(ROWS);
  });
});

describe("chips", () => {
  it("one status at a time; IN FLIGHT holds queued too", () => {
    expect(ids(run({ status: "flying" }).shown)).toBe("bc");
    expect(ids(run({ status: "needs-you" }).shown)).toBe("a");
    expect(ids(run({ status: "submitted" }).shown)).toBe("defgi");
    expect(ids(run({ status: "stopped" }).shown)).toBe("h");
    const f = pickStatus(pickOutcome(NO_FILTER, "offer"), "stopped");
    expect(f).toEqual({ ...NO_FILTER, status: "stopped", outcome: null });
  });

  it("an outcome narrows within SENT and turns off again", () => {
    const on = pickOutcome(NO_FILTER, "interviewing");
    expect(on).toEqual({ ...NO_FILTER, status: "submitted", outcome: "interviewing" });
    expect(ids(run(on).shown)).toBe("d");
    expect(ids(run(pickOutcome(on, "noReply")).shown)).toBe("i");
    expect(pickOutcome(on, "interviewing")).toEqual({ ...NO_FILTER, status: "submitted", outcome: null });
  });

  it("search and chips together; the counts follow the search, not the chips", () => {
    const r = run({ query: "platform", status: "submitted" });
    expect(ids(r.searched)).toBe("bdi");
    expect(ids(r.shown)).toBe("di");
    const c = chipCounts(r.searched);
    expect(c).toMatchObject({ all: 3, flying: 1, "needs-you": 0, submitted: 2, stopped: 0, interviewing: 1, noReply: 1, offer: 0 });
  });

  it("counts every status and outcome once", () => {
    expect(chipCounts(ROWS)).toEqual({
      all: 9,
      flying: 2,
      "needs-you": 1,
      submitted: 5,
      stopped: 1,
      interviewing: 1,
      offer: 0,
      rejected: 1,
      noReply: 1,
    });
  });

  it("the outcome chips show only once a sent application has one of their answers", () => {
    expect(hasOutcomes(ROWS)).toBe(true);
    expect(hasOutcomes([row("x", "A", "B", "submitted", "waiting"), row("y", "A", "B", "stopped", "offer")])).toBe(false);
    expect(hasOutcomes([row("x", "A", "B", "submitted", "withdrawn")])).toBe(false);
  });

  it("the tally cells set the same status, and press again for all", () => {
    const f = pickTally(NO_FILTER, "flying");
    expect(f.status).toBe("flying");
    expect(tallyOf(f)).toBe("flying");
    expect(pickTally(f, "flying").status).toBe("all");
    expect(tallyOf(pickStatus(NO_FILTER, "stopped"))).toBeNull();
    // SENT narrowed to an outcome: the SENT cell takes it back to all of SENT.
    expect(pickTally(pickOutcome(NO_FILTER, "offer"), "submitted")).toEqual({ ...NO_FILTER, status: "submitted" });
  });

  it("knows when it is filtering (the empty result offers Clear)", () => {
    expect(isFiltering(NO_FILTER)).toBe(false);
    expect(isFiltering({ ...NO_FILTER, query: " " })).toBe(false);
    expect(isFiltering({ ...NO_FILTER, query: "x" })).toBe(true);
    expect(isFiltering(pickStatus(NO_FILTER, "stopped"))).toBe(true);
    expect(run({ query: "no such company" }).shown).toEqual([]);
  });
});

describe("the / key", () => {
  const key = (target: unknown, mods: Partial<KeyboardEvent> = {}) =>
    isPageKey({ defaultPrevented: false, altKey: false, ctrlKey: false, metaKey: false, target: target as EventTarget, ...mods });
  it("is the page's unless typed in a field or with a modifier", () => {
    const plain = { closest: () => null, isContentEditable: false };
    const field = { closest: () => ({}), isContentEditable: false };
    expect(key(plain)).toBe(true);
    expect(key(field)).toBe(false);
    expect(key(plain, { ctrlKey: true })).toBe(false);
    expect(key(plain, { defaultPrevented: true })).toBe(false);
  });
});

describe("speed", () => {
  it("filters 120 applications well inside a frame", () => {
    const many: Row[] = Array.from({ length: 120 }, (_, i) => ({ ...ROWS[i % ROWS.length], id: `x${i}` }));
    const texts = new Map(many.map((r) => [r.id, searchText(r, r.notes)]));
    const t0 = performance.now();
    for (let i = 0; i < 100; i++) applyFilter(many, { ...NO_FILTER, query: "platform eng", status: "submitted" }, (r) => texts.get(r.id) ?? "");
    const each = (performance.now() - t0) / 100;
    expect(each).toBeLessThan(2);
  });
});
