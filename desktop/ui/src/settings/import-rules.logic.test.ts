import { describe, expect, it } from "vitest";
import { BUILTIN, DEPENDENCY_ROWS, EMPTY_SET, effective } from "../host/mock-rules";
import {
  TABLE_KEYS,
  TABLE_SPECS,
  addEntry,
  addFolder,
  anyEdits,
  checkRulesFile,
  editCount,
  listRows,
  putBack,
  removeEntry,
  removeFolder,
  resetAllTables,
  resetTable,
  searchRows,
  windowOf,
} from "./import-rules.logic";

describe("the rules tables: add, remove, put back, reset", () => {
  it("adds a new entry and refuses one already in force, case-blind", () => {
    const a = addEntry(EMPTY_SET(), BUILTIN, "skillWords", "Phlebotomy");
    expect(a.refused).toBeNull();
    expect(a.set.skillWords.add).toEqual(["Phlebotomy"]);
    expect(addEntry(a.set, BUILTIN, "skillWords", "phlebotomy").refused).toBe("Already added");
    expect(addEntry(a.set, BUILTIN, "skillWords", "go").refused).toBe("Already built in");
    expect(effective(a.set).skillWords).toContain("Phlebotomy");
  });

  it("removes a built-in entry as a removal and the user's own outright", () => {
    let set = removeEntry(EMPTY_SET(), BUILTIN, "aliases", { alias: "k8s", skill: "Kubernetes" });
    expect(set.aliases.remove).toEqual([{ alias: "k8s", skill: "Kubernetes" }]);
    expect(effective(set).aliases.some((a) => a.alias === "k8s")).toBe(false);
    set = addEntry(set, BUILTIN, "aliases", { alias: "Mongo", skill: "MongoDB" }).set;
    set = removeEntry(set, BUILTIN, "aliases", { alias: "mongo", skill: "mongodb" });
    expect(set.aliases.add).toEqual([]);
    // Removing twice records it once.
    expect(removeEntry(set, BUILTIN, "aliases", { alias: "k8s", skill: "Kubernetes" }).aliases.remove).toHaveLength(1);
  });

  it("puts a removed entry back, by Put back or by adding it again", () => {
    const e = { ecosystem: "pypi" as const, pattern: "torch", skill: "PyTorch" };
    const removed = removeEntry(EMPTY_SET(), BUILTIN, "dependencySkills", e);
    expect(editCount(removed, "dependencySkills")).toEqual({ added: 0, removed: 1 });
    expect(putBack(removed, "dependencySkills", e).dependencySkills.remove).toEqual([]);
    const again = addEntry(removed, BUILTIN, "dependencySkills", e);
    expect(again.refused).toBeNull();
    expect(again.set.dependencySkills).toEqual({ add: [], remove: [] });
  });

  it("resets one table, or everything; from another PC Reset all names every table but scan", () => {
    let set = addEntry(EMPTY_SET(), BUILTIN, "topics", "Tides").set;
    set = removeEntry(set, BUILTIN, "levelWords", { word: "Sr.", level: "senior" });
    set = { ...set, scan: { ...BUILTIN.scan, depth: 3 } };
    expect(anyEdits(set)).toBe(true);
    const one = resetTable(set, "topics");
    expect(one.topics).toEqual({ add: [], remove: [] });
    expect(one.levelWords.remove).toHaveLength(1);
    expect(resetTable(set, "scan").scan).toBeNull();
    expect(anyEdits(EMPTY_SET())).toBe(false);
    expect(resetAllTables(false)).toEqual([...TABLE_KEYS, "scan"]);
    expect(resetAllTables(false)).not.toContain("willingnessTopics");
    expect(resetAllTables(true)).toEqual([...TABLE_KEYS]);
    expect(resetAllTables(true)).not.toContain("scan");
  });

  it("makes entries from the add form only when every field is filled and valid", () => {
    expect(TABLE_SPECS.levelWords.make({ word: " Lead ", level: "senior" })).toEqual({ word: "Lead", level: "senior" });
    expect(TABLE_SPECS.levelWords.make({ word: "Lead", level: "guru" })).toBeNull();
    expect(TABLE_SPECS.aliases.make({ alias: "Pg", skill: "" })).toBeNull();
    expect(TABLE_SPECS.dateFormats.make({ value: "  " })).toBeNull();
    expect(TABLE_SPECS.dependencySkills.make({ ecosystem: "npm", pattern: "@tanstack/*", skill: "TanStack" })).toEqual({ ecosystem: "npm", pattern: "@tanstack/*", skill: "TanStack" });
  });
});

describe("the list drawn for a table", () => {
  it("lists built-in rows (removed ones marked) then the user's", () => {
    let set = addEntry(EMPTY_SET(), BUILTIN, "markerSkills", { marker: "Makefile", skill: "Make" }).set;
    set = removeEntry(set, BUILTIN, "markerSkills", { marker: "Dockerfile", skill: "Docker" });
    const rows = listRows(set, BUILTIN, "markerSkills");
    expect(rows).toHaveLength(BUILTIN.markerSkills.length + 1);
    expect(rows.find((r) => r.text.startsWith("dockerfile"))?.removed).toBe(true);
    expect(rows.at(-1)).toMatchObject({ mine: true, removed: false });
  });

  it("searches every word of the query, case-blind, including the ecosystem", () => {
    const rows = listRows(EMPTY_SET(), BUILTIN, "dependencySkills");
    expect(rows).toHaveLength(DEPENDENCY_ROWS);
    expect(searchRows(rows, "")).toHaveLength(DEPENDENCY_ROWS);
    const torch = searchRows(rows, "PYPI torch");
    expect(torch.map((r) => r.text)).toContain("pypi torch → pytorch");
    expect(searchRows(rows, "crates").every((r) => r.text.startsWith("crates "))).toBe(true);
    expect(searchRows(rows, "no-such-package-anywhere")).toEqual([]);
  });

  it("answers a dependency search in well under 50 ms", () => {
    const rows = listRows(EMPTY_SET(), BUILTIN, "dependencySkills");
    const queries = ["r", "re", "rea", "react", "react grid", "spring", "pypi", "tide", "→ docker", "x"];
    const t0 = performance.now();
    for (let i = 0; i < 10; i++) for (const q of queries) searchRows(rows, q);
    const per = (performance.now() - t0) / (10 * queries.length);
    // Listing the rows (once per render) and one search, together.
    const t1 = performance.now();
    searchRows(listRows(EMPTY_SET(), BUILTIN, "dependencySkills"), "react");
    const whole = performance.now() - t1;
    console.info(`dependency search: ${per.toFixed(3)} ms per query, ${whole.toFixed(2)} ms with listing (${rows.length} rows)`);
    expect(per).toBeLessThan(50);
    expect(whole).toBeLessThan(50);
  });

  it("draws a window of rows with the space for the rest", () => {
    expect(windowOf(700, 0)).toEqual({ start: 0, end: 14, before: 0, after: (700 - 14) * 36 });
    const mid = windowOf(700, 3600);
    expect(mid.start).toBe(94);
    expect(mid.end).toBe(114);
    expect(mid.before + (mid.end - mid.start) * 36 + mid.after).toBe(700 * 36);
    const end = windowOf(700, 700 * 36);
    expect(end.end).toBe(700);
    expect(end.after).toBe(0);
    expect(windowOf(3, 0)).toEqual({ start: 0, end: 3, before: 0, after: 0 });
    expect(windowOf(0, 0)).toEqual({ start: 0, end: 0, before: 0, after: 0 });
  });
});

describe("where to look", () => {
  it("adds a folder once (case-blind) and removes it", () => {
    const s = addFolder(BUILTIN.scan, "D:\\work");
    expect(s.folders).toEqual(["D:\\work"]);
    expect(addFolder(s, "d:\\WORK")).toBe(s);
    expect(addFolder(s, "  ")).toBe(s);
    expect(removeFolder(s, "D:\\work").folders).toEqual([]);
  });
});

describe("a rules file", () => {
  it("accepts an exported set and missing tables as empty", () => {
    const set = { ...EMPTY_SET(), topics: { add: ["Tides"], remove: [] }, scan: { mode: "pickedFolders" as const, folders: ["D:\\work"], depth: 3, skip: ["old"] } };
    const ok = checkRulesFile(JSON.stringify(set, null, 2));
    expect(ok).toEqual({ ok: true, set });
    const partial = checkRulesFile(JSON.stringify({ skillWords: { add: ["Triage"], remove: [] } }));
    expect(partial.ok && partial.set.aliases).toEqual({ add: [], remove: [] });
    expect(partial.ok && partial.set.scan).toBeNull();
  });

  it("refuses what does not parse, with the reason", () => {
    // The host's rules document (what `rules.export` writes) reads; a newer one is refused.
    const doc = checkRulesFile(JSON.stringify({ nostavio: "rules", version: 1, rules: { skillWords: { add: ["Triage"], remove: [] } } }));
    expect(doc.ok && doc.set.skillWords.add).toEqual(["Triage"]);
    expect(checkRulesFile(JSON.stringify({ nostavio: "rules", version: 9, rules: {} }))).toEqual({ ok: false, reason: "From a newer version of the app" });
    expect(checkRulesFile(JSON.stringify({ nostavio: "bank", version: 1, rules: {} }))).toEqual({ ok: false, reason: "Not a rules file" });
    expect(checkRulesFile("{ not json")).toEqual({ ok: false, reason: "Not a JSON file" });
    expect(checkRulesFile("[1, 2]")).toEqual({ ok: false, reason: "Not a rules file" });
    expect(checkRulesFile(JSON.stringify({ name: "a résumé" }))).toEqual({ ok: false, reason: "Not a rules file" });
    expect(checkRulesFile(JSON.stringify({ topics: { add: [], remove: [] }, weights: {} }))).toEqual({ ok: false, reason: "Unknown table: weights" });
    expect(checkRulesFile(JSON.stringify({ topics: ["Tides"] }))).toEqual({ ok: false, reason: "TOPICS: not a table" });
    expect(checkRulesFile(JSON.stringify({ levelWords: { add: [{ word: "Lead", level: "guru" }], remove: [] } }))).toEqual({ ok: false, reason: "LEVEL WORDS: an entry does not read" });
    expect(checkRulesFile(JSON.stringify({ dependencySkills: { add: [{ ecosystem: "cpan", pattern: "x", skill: "Perl" }], remove: [] } })).ok).toBe(false);
    expect(checkRulesFile(JSON.stringify({ scan: { mode: "usualPlaces", folders: [], depth: 9, skip: [] } }))).toEqual({ ok: false, reason: "WHERE TO LOOK does not read" });
  });
});
