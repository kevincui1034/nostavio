import { describe, expect, it } from "vitest";
import demo from "../host/fixtures/demo.json";
import type { DemoFixture, ProjectNote, ResumeImport } from "../host/gen";
import {
  addEntryCalls,
  ENTRY_UI,
  FIRST_BULLETS,
  addedWord,
  checkEntry,
  emptyDraft,
  entryReducer,
  experienceOf,
  formatMonthYear,
  importLines,
  keptOf,
  noteFromEntry,
  originTag,
  parseMonthYear,
  proposedOf,
  shownBullets,
  tidyBullet,
  uniqueId,
  withBulletAdded,
  withBulletChecked,
  withBulletEdited,
  withExperience,
  type EntryUi,
} from "./experience.logic";

const fixture = demo as unknown as DemoFixture;
const note = (id: string): ProjectNote => structuredClone(fixture.bank.view.notes.find((n) => n.id === id)!);

describe("origin tags and the proposed block", () => {
  it("names the résumé file, a repository, the user", () => {
    expect(originTag({ kind: "resume", file: "junomarsh_resume.pdf" })).toBe("RESUME · junomarsh_resume.pdf");
    expect(originTag({ kind: "resume", file: "" })).toBe("RESUME");
    expect(originTag({ kind: "repo", sourceId: "repo-ledgerline" })).toBe("REPO");
    expect(originTag({ kind: "user" })).toBe("YOURS");
  });

  it("splits kept and proposed bullets", () => {
    const ll = note("ledgerline");
    expect(keptOf(ll).map((b) => b.id)).toEqual(["ll-core", "ll-grpc"]);
    expect(proposedOf(ll).map((b) => b.id)).toEqual(["ll-idem", "ll-audit"]);
  });

  it("shows the first five, then all of them", () => {
    const six = [1, 2, 3, 4, 5, 6];
    expect(FIRST_BULLETS).toBe(5);
    expect(shownBullets(six, false)).toEqual({ shown: [1, 2, 3, 4, 5], hidden: 1 });
    expect(shownBullets(six, true)).toEqual({ shown: six, hidden: 0 });
    expect(shownBullets([1, 2, 3], false)).toEqual({ shown: [1, 2, 3], hidden: 0 });
    expect(shownBullets([1, 2, 3, 4, 5], false).hidden).toBe(0);
  });
});

describe("bullet edits", () => {
  it("adds the user's bullet, tidied, confirmed and checked", () => {
    const n = withBulletAdded(note("harbor-map"), "  Shipped   an offline\n\n mode for the ferry times.  ")!;
    const b = n.bullets[n.bullets.length - 1];
    expect(b.text).toBe("Shipped an offline\nmode for the ferry times.");
    expect(b).toMatchObject({ confirmed: true, verified: true, origin: { kind: "user" } });
    expect(new Set(n.bullets.map((x) => x.id)).size).toBe(n.bullets.length);
  });

  it("refuses an empty bullet and one already there (case and space blind)", () => {
    const hm = note("harbor-map");
    expect(withBulletAdded(hm, "   \n ")).toBeNull();
    expect(withBulletAdded(hm, `  ${hm.bullets[0].text.toUpperCase()}  `)).toBeNull();
  });

  it("an edited bullet becomes the user's own", () => {
    const bw = note("brightwater");
    const n = withBulletEdited(bw, "bw-kafka", "Moved order events onto **Kafka**.")!;
    const b = n.bullets.find((x) => x.id === "bw-kafka")!;
    expect(b).toMatchObject({ text: "Moved order events onto **Kafka**.", origin: { kind: "user" }, verified: true, confirmed: true });
    expect(n.bullets.length).toBe(bw.bullets.length);
    // Unchanged, empty, or the same as another: nothing to save.
    expect(withBulletEdited(bw, "bw-kafka", bw.bullets[1].text)).toBeNull();
    expect(withBulletEdited(bw, "bw-kafka", "  ")).toBeNull();
    expect(withBulletEdited(bw, "bw-kafka", bw.bullets[0].text)).toBeNull();
    expect(withBulletEdited(bw, "nope", "Text")).toBeNull();
  });

  it("marks a (verify) bullet checked", () => {
    const n = withBulletChecked(note("brightwater"), "bw-oncall");
    expect(n.bullets.find((x) => x.id === "bw-oncall")!.verified).toBe(true);
  });

  it("tidies and caps a long paste", () => {
    expect(tidyBullet("a".repeat(900)).length).toBe(600);
  });

  it("finds a free id", () => {
    expect(uniqueId("tidewatch", ["tidewatch", "tidewatch-2"])).toBe("tidewatch-3");
    expect(uniqueId("", [])).toBe("entry");
  });
});

describe("the entry editor reducer", () => {
  const run = (...actions: Parameters<typeof entryReducer>[1][]): EntryUi => actions.reduce(entryReducer, ENTRY_UI);

  it("add: opens the box, keeps it open and empty after a save", () => {
    let ui = run({ type: "add" }, { type: "addDraft", text: "New bullet" });
    expect(ui.adding).toBe("New bullet");
    ui = entryReducer(entryReducer(ui, { type: "saving" }), { type: "saved", work: "add" });
    expect(ui).toMatchObject({ adding: "", busy: false, mark: { state: "saved" } });
    expect(entryReducer(ui, { type: "addCancel" }).adding).toBeNull();
  });

  it("a failed save keeps the text and says why", () => {
    const ui = run({ type: "add" }, { type: "addDraft", text: "Keep me" }, { type: "saving" }, { type: "failed", work: "add", reason: "The bank file is locked" });
    expect(ui).toMatchObject({ adding: "Keep me", busy: false, mark: { state: "failed", reason: "The bank file is locked" } });
  });

  it("edit: opens on one bullet, takes the draft, closes on save, cancels on Escape", () => {
    let ui = run({ type: "edit", id: "b1", text: "Old" }, { type: "editDraft", text: "New" });
    expect(ui.editing).toEqual({ id: "b1", draft: "New" });
    expect(entryReducer(ui, { type: "editCancel" }).editing).toBeNull();
    ui = run({ type: "edit", id: "b1", text: "Old" }, { type: "saving" }, { type: "saved", work: "edit" });
    expect(ui.editing).toBeNull();
    const failed = run({ type: "edit", id: "b1", text: "Old" }, { type: "editDraft", text: "Mine" }, { type: "saving" }, { type: "failed", work: "edit", reason: "No" });
    expect(failed.editing).toEqual({ id: "b1", draft: "Mine" });
  });

  it("remove: asks once, then goes; cancelling asks nothing", () => {
    expect(run({ type: "ask", id: "b2" }).asking).toBe("b2");
    expect(run({ type: "ask", id: "b2" }, { type: "askCancel" }).asking).toBeNull();
    expect(run({ type: "ask", id: "b2" }, { type: "saving" }, { type: "saved", work: "remove" }).asking).toBeNull();
    // Asking closes an edit in progress.
    expect(run({ type: "edit", id: "b1", text: "x" }, { type: "ask", id: "b2" }).editing).toBeNull();
  });

  it("confirm: the mark shows, then settles", () => {
    const ui = run({ type: "saving" }, { type: "saved", work: "confirm" });
    expect(ui.mark).toEqual({ state: "saved" });
    expect(entryReducer(ui, { type: "settle" }).mark).toBeNull();
    // A save in flight is not settled away.
    expect(entryReducer({ ...ui, busy: true }, { type: "settle" }).mark).toEqual({ state: "saved" });
  });

  it("show all, and back", () => {
    expect(run({ type: "showAll", on: true }).showAll).toBe(true);
    expect(run({ type: "showAll", on: true }, { type: "showAll", on: false }).showAll).toBe(false);
  });
});

describe("month and year", () => {
  it("reads the ways people type them", () => {
    expect(parseMonthYear("Mar 2023")).toEqual({ year: 2023, month: 3 });
    expect(parseMonthYear("march 2023")).toEqual({ year: 2023, month: 3 });
    expect(parseMonthYear("Sept. 2021")).toEqual({ year: 2021, month: 9 });
    expect(parseMonthYear("03/2023")).toEqual({ year: 2023, month: 3 });
    expect(parseMonthYear("3/2023")).toEqual({ year: 2023, month: 3 });
    expect(parseMonthYear("2023-03")).toEqual({ year: 2023, month: 3 });
    expect(parseMonthYear("2024")).toEqual({ year: 2024, month: null });
  });

  it("refuses what is not one", () => {
    for (const bad of ["", "Ma 2023", "13/2023", "Smarch 2023", "1820", "Mar", "next year"]) expect(parseMonthYear(bad)).toBeNull();
  });

  it("writes them back", () => {
    expect(formatMonthYear({ year: 2023, month: 3 })).toBe("Mar 2023");
    expect(formatMonthYear({ year: 2023, month: null })).toBe("2023");
  });
});

describe("the add-entry form", () => {
  const job = { ...emptyDraft("job"), name: "Saltgrass Freight", role: "Platform Engineer" };

  it("needs a name, and a role for a job", () => {
    const r = checkEntry(emptyDraft("job"));
    expect(r.ok).toBe(false);
    if (!r.ok) expect(r.errors).toEqual({ name: "NEEDED", role: "NEEDED" });
    const p = checkEntry({ ...emptyDraft("project"), name: "Kelp Index" });
    expect(p.ok).toBe(true);
  });

  it("writes the dates as the résumé does", () => {
    const ok = (d: Partial<typeof job>) => {
      const r = checkEntry({ ...job, ...d });
      return r.ok ? r.value.dates : `ERR ${JSON.stringify(r.errors)}`;
    };
    expect(ok({ from: "Mar 2023", present: true })).toBe("Mar 2023 – Present");
    expect(ok({ from: "03/2021", to: "feb 2023" })).toBe("Mar 2021 – Feb 2023");
    expect(ok({ from: "2024", to: "2024" })).toBe("2024");
    expect(ok({})).toBe("");
    // Present wins over an end typed before it was ticked.
    expect(ok({ from: "Mar 2023", to: "garbage", present: true })).toBe("Mar 2023 – Present");
  });

  it("refuses dates that do not read or run backwards, an end without a start", () => {
    const errs = (d: Partial<typeof job>) => {
      const r = checkEntry({ ...job, ...d });
      return r.ok ? {} : r.errors;
    };
    expect(errs({ from: "spring" })).toEqual({ from: "MONTH AND YEAR" });
    expect(errs({ from: "Mar 2023", to: "Jan 2023" })).toEqual({ to: "BEFORE THE START" });
    expect(errs({ to: "Jan 2023" })).toEqual({ from: "START NEEDED" });
    expect(errs({ present: true })).toEqual({ from: "START NEEDED" });
  });

  it("checks the link and the name against the file", () => {
    const r = checkEntry({ ...job, link: "not a link" });
    expect(r.ok ? null : r.errors.link).toBe("NOT A LINK");
    expect(checkEntry({ ...job, link: "saltgrass.example" }).ok).toBe(true);
    const dup = checkEntry({ ...job, name: " brightwater  freight " }, fixture.bank.view.notes);
    expect(dup.ok ? null : dup.errors.name).toBe("ALREADY IN THE FILE");
    // A project may share a job's name.
    expect(checkEntry({ ...emptyDraft("project"), name: "Brightwater Freight" }, fixture.bank.view.notes).ok).toBe(true);
    const long = checkEntry({ ...job, name: "x".repeat(81) });
    expect(long.ok ? null : long.errors.name).toBe("AT MOST 80 CHARACTERS");
  });

  it("makes the note: a job's role, a project's line in the summary, a fresh id", () => {
    const r = checkEntry({ ...job, from: "Jan 2020", to: "Dec 2020", location: "  Tacoma,  WA ", link: "saltgrass.example" });
    if (!r.ok) throw new Error("should pass");
    const { note: n, experience } = noteFromEntry(r.value, ["saltgrass-freight"]);
    expect(n).toMatchObject({ id: "saltgrass-freight-2", kind: "job", role: "Platform Engineer", dates: "Jan 2020 – Dec 2020", link: "saltgrass.example", bullets: [], source: { kind: "manual" } });
    expect(experience).toEqual({ id: "saltgrass-freight-2", company: "Saltgrass Freight", title: "Platform Engineer", dates: "Jan 2020 – Dec 2020", location: "Tacoma, WA", link: "saltgrass.example" });
    const p = checkEntry({ ...emptyDraft("project"), name: "Kelp Index", role: "Tide tables as an API", location: "ignored" });
    if (!p.ok) throw new Error("should pass");
    const made = noteFromEntry(p.value, []);
    expect(made.note).toMatchObject({ id: "kelp-index", kind: "project", role: "", summary: "Tide tables as an API" });
    expect(made.experience).toBeNull();
  });
});

describe("adding an entry (round 4 correction)", () => {
  const identity = () => structuredClone(fixture.bank.view.identity);

  it("a job's note always comes with its line on the profile's list (same id), and can be undone", () => {
    const r = checkEntry({ ...emptyDraft("job"), name: "Saltgrass Freight", role: "Platform Engineer", from: "Jan 2020", to: "Dec 2020" });
    if (!r.ok) throw new Error("should pass");
    const before = identity();
    const calls = addEntryCalls(r.value, before, fixture.bank.view.notes.map((n) => n.id));
    expect(calls.note.kind).toBe("job");
    expect(calls.identity).not.toBeNull();
    const line = calls.identity?.experiences.find((e) => e.id === calls.note.id);
    expect(line).toMatchObject({ company: "Saltgrass Freight", title: "Platform Engineer", dates: "Jan 2020 – Dec 2020" });
    // Every line the profile held is still there.
    expect(calls.identity?.experiences.length).toBe(before.experiences.length + 1);
    expect(calls.undo).toBe(calls.note.id);
  });

  it("a project is its note alone", () => {
    const p = checkEntry({ ...emptyDraft("project"), name: "Kelp Index", role: "Tide tables as an API" });
    if (!p.ok) throw new Error("should pass");
    const calls = addEntryCalls(p.value, identity(), []);
    expect(calls).toMatchObject({ identity: null, undo: null });
    expect(calls.note.kind).toBe("project");
  });
});

describe("a job's place", () => {
  it("is read from the profile's experience list and written back", () => {
    const identity = structuredClone(fixture.bank.view.identity);
    const bw = note("brightwater");
    expect(experienceOf(identity, bw)?.location).toBe("Seattle, WA");
    const next = withExperience(identity, bw, { location: "Tacoma, WA" });
    expect(experienceOf(next, bw)?.location).toBe("Tacoma, WA");
    expect(next.experiences.length).toBe(identity.experiences.length);
    const fresh = { ...bw, id: "new-job", name: "New Job" };
    expect(withExperience(identity, fresh, { location: "Remote" }).experiences.length).toBe(identity.experiences.length + 1);
  });
});

describe("the résumé card", () => {
  const imp = (fileName: string, at: string, bulletsAdded: number): ResumeImport => ({ fileName, importedAt: at, notesAdded: 0, bulletsAdded });
  const list = [imp("b.pdf", "2026-10-01T09:00:00Z", 2), imp("c.pdf", "2026-11-01T09:00:00Z", 3), imp("a.pdf", "2026-01-01T09:00:00Z", 1)];

  it("lists the newest two, then all", () => {
    expect(importLines(list, false)).toMatchObject({ shown: [{ fileName: "c.pdf" }, { fileName: "b.pdf" }], more: 1 });
    expect(importLines(list, true).shown.map((i) => i.fileName)).toEqual(["c.pdf", "b.pdf", "a.pdf"]);
    expect(importLines(fixture.bank.view.resumeImports, false).more).toBe(0);
  });

  it("says what each added", () => {
    expect(addedWord(3)).toBe("+3 BULLETS");
    expect(addedWord(1)).toBe("+1 BULLET");
    expect(addedWord(0)).toBe("+0 BULLETS");
  });
});
