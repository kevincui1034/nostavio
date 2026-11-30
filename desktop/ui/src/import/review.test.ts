import { describe, expect, it } from "vitest";
import type { ReviewRow } from "../host/gen";
import {
  appliedParts,
  applyPayload,
  draftsFor,
  draftsSkippedWord,
  fieldWord,
  groupsOf,
  newBulletIndexes,
  otherAdds,
  rebase,
  reviewReducer,
  seenWords,
  startReview,
  totals,
  whereWords,
  type ReviewModel,
} from "./review";
import { bullet, card, entry, reviewOf, rowOf } from "./test-fixtures";

/** One row of every state, as the host would send them. */
function fixture() {
  const phone = rowOf(
    { kind: "fact", fact: { field: "phone", value: "555-0199", from: "résumé, contact block" } },
    { state: "conflict", conflicts: [{ field: "phone", held: "555-0187", found: "555-0199", takeFound: false }] },
  );
  const email = rowOf({ kind: "fact", fact: { field: "email", value: "juno@marsh.example", from: "résumé" } }, { state: "same" });
  const quill = rowOf(
    { kind: "entry", entry: entry({ kind: "job", name: "Quillmark", role: "Backend Engineer", dates: "Jul 2021 – Feb 2023", bullets: [bullet("Held one."), bullet("New one."), bullet("Another new.")] }) },
    { state: "adds", heldId: "quillmark", adds: ["New one.", "Another new.", "link"] },
  );
  const fern = rowOf(
    { kind: "entry", entry: entry({ kind: "job", name: "Fernway", dates: "Mar 2019 – Dec 2021" }) },
    { state: "conflict", heldId: "fernway", conflicts: [{ field: "dates", held: "Mar 2019 – Nov 2021", found: "Mar 2019 – Dec 2021", takeFound: false }] },
  );
  const brindle = rowOf({ kind: "entry", entry: entry({ kind: "job", name: "Brindle Labs", role: "Intern", bullets: [bullet("Wrote the harness."), bullet("Fixed builds.")] }) });
  const salt = rowOf({ kind: "entry", entry: entry({ kind: "project", name: "Saltwater Sync", facts: card({ yourShare: 92, commits: 345 }) }) }, { sources: ["Projects on this PC"], foundIn: [{ kind: "projects" }] });
  const go = rowOf({ kind: "skill", skill: { name: "Go", category: "Languages", seenIn: ["résumé"] } }, { state: "same" });
  const flink = rowOf({ kind: "skill", skill: { name: "Apache Flink", category: null, seenIn: ["résumé", "Saltwater Sync", "Skills.csv"] } });
  const app = rowOf({ kind: "application", application: { company: "Alder Works", role: "Platform Engineer", date: "2026-10-02", status: "Phone screen", outcome: "interviewing", link: "", notes: "" } });
  const rows = [phone, email, quill, fern, brindle, salt, go, flink, app];
  const review = reviewOf(rows, {
    notImported: [{ what: "LinkedIn: Certifications.csv", why: "no dates to place them" }],
    sources: [{ kind: "resume", file: "cv.pdf" }, { kind: "projects" }, { kind: "linkedin", file: "export.zip" }],
  });
  return { review, phone, email, quill, fern, brindle, salt, go, flink, app };
}

const run = (m: ReviewModel, ...actions: Parameters<typeof reviewReducer>[1][]) => actions.reduce(reviewReducer, m);
const rowIn = (m: ReviewModel, id: string): ReviewRow => {
  const r = m.rows.find((x) => x.id === id);
  if (!r) throw new Error(id);
  return r;
};

describe("the review's rows", () => {
  it("starts as the host chose: new and adds ticked, conflicts not, same folded", () => {
    const f = fixture();
    const m = startReview(f.review);
    expect(m.rows.map((r) => [r.state, r.selected])).toEqual([
      ["conflict", false],
      ["same", false],
      ["adds", true],
      ["conflict", false],
      ["new", true],
      ["new", true],
      ["same", false],
      ["new", true],
      ["new", true],
    ]);
    const groups = groupsOf(m);
    expect(groups.map((g) => [g.group, g.rows.length, g.same.length])).toEqual([
      ["you", 1, 1],
      ["work", 4, 0],
      ["skills", 1, 1],
      ["applications", 1, 0],
    ]);
    // The host's row is not touched by the working copy.
    expect(f.review.rows[0].selected).toBe(false);
  });

  it("knows which bullets are new, and what else an adds row adds", () => {
    const f = fixture();
    expect(newBulletIndexes(f.quill)).toEqual([1, 2]);
    expect(otherAdds(f.quill)).toEqual(["link"]);
    expect(newBulletIndexes(f.brindle)).toEqual([0, 1]);
    expect(newBulletIndexes(f.go)).toEqual([]);
  });

  it("same rows cannot be ticked", () => {
    const f = fixture();
    const m = run(startReview(f.review), { type: "tick", id: f.email.id });
    expect(rowIn(m, f.email.id).selected).toBe(false);
  });

  it("per-bullet ticks: an adds row with none ticked adds nothing; ticking it again brings them back", () => {
    const f = fixture();
    let m = run(startReview(f.review), { type: "tickBullet", id: f.quill.id, index: 1 });
    expect(m.picks[f.quill.id]).toEqual([false, false, true]);
    expect(rowIn(m, f.quill.id).selected).toBe(true);
    m = run(m, { type: "tickBullet", id: f.quill.id, index: 2 });
    expect(rowIn(m, f.quill.id).selected).toBe(false);
    m = run(m, { type: "tick", id: f.quill.id });
    expect(m.picks[f.quill.id]).toEqual([false, true, true]);
    // A held bullet is not a pick.
    expect(run(m, { type: "tickBullet", id: f.quill.id, index: 0 })).toBe(m);
  });

  it("a new entry stays itself when its bullets are all unticked", () => {
    const f = fixture();
    const m = run(startReview(f.review), { type: "tickBullet", id: f.brindle.id, index: 0 }, { type: "tickBullet", id: f.brindle.id, index: 1 });
    expect(rowIn(m, f.brindle.id).selected).toBe(true);
    const sent = applyPayload(m).rows.find((r) => r.id === f.brindle.id);
    expect(sent?.item.kind === "entry" && sent.item.entry.bullets).toEqual([]);
  });

  it("a conflict: choosing the found value ticks it, keeping yours unticks it", () => {
    const f = fixture();
    let m = run(startReview(f.review), { type: "choose", id: f.fern.id, field: "dates", takeFound: true });
    expect(rowIn(m, f.fern.id)).toMatchObject({ selected: true, conflicts: [{ takeFound: true }] });
    m = run(m, { type: "choose", id: f.fern.id, field: "dates", takeFound: false });
    expect(rowIn(m, f.fern.id)).toMatchObject({ selected: false, conflicts: [{ takeFound: false }] });
  });

  it("ticking a conflict with nothing chosen takes the found value", () => {
    const f = fixture();
    const m = run(startReview(f.review), { type: "tick", id: f.phone.id });
    expect(rowIn(m, f.phone.id)).toMatchObject({ selected: true, conflicts: [{ takeFound: true }] });
  });

  it("edits change the value in place, and the conflict's found side with it", () => {
    const f = fixture();
    let m = run(startReview(f.review), { type: "edit", id: f.phone.id, field: "value", value: "  555-0100 " });
    const phone = rowIn(m, f.phone.id);
    expect(phone.item.kind === "fact" && phone.item.fact.value).toBe("555-0100");
    expect(phone.conflicts[0].found).toBe("555-0100");
    expect(m.edited[f.phone.id]).toBe(true);
    m = run(m, { type: "edit", id: f.app.id, field: "date", value: "" });
    const app = rowIn(m, f.app.id);
    expect(app.item.kind === "application" && app.item.application.date).toBeNull();
    // An unknown field changes nothing.
    expect(run(m, { type: "edit", id: f.flink.id, field: "category", value: "x" })).toBe(m);
  });

  it("an edited new bullet stays the new one", () => {
    const f = fixture();
    const m = run(startReview(f.review), { type: "editBullet", id: f.quill.id, index: 1, value: "New one, reworded." });
    const q = rowIn(m, f.quill.id);
    expect(q.adds).toEqual(["New one, reworded.", "Another new.", "link"]);
    expect(newBulletIndexes(q)).toEqual([1, 2]);
  });

  it("Confirm all ticks a group's new and adds rows and their bullets, never a conflict; None unticks all", () => {
    const f = fixture();
    let m = run(startReview(f.review), { type: "group", group: "work", on: false });
    expect(groupsOf(m).find((g) => g.group === "work")?.selected).toBe(0);
    m = run(m, { type: "tickBullet", id: f.quill.id, index: 1 }, { type: "choose", id: f.fern.id, field: "dates", takeFound: true });
    m = run(m, { type: "group", group: "work", on: true });
    expect([f.quill, f.brindle, f.salt].map((r) => rowIn(m, r.id).selected)).toEqual([true, true, true]);
    expect(m.picks[f.quill.id]).toEqual([false, true, true]);
    // The conflict keeps what was chosen for it.
    expect(rowIn(m, f.fern.id).selected).toBe(true);
    m = run(m, { type: "group", group: "work", on: false });
    expect(rowIn(m, f.fern.id).selected).toBe(false);
    // Other groups untouched.
    expect(rowIn(m, f.flink.id).selected).toBe(true);
  });
});

describe("counts and the payload", () => {
  it("counts new things to add and changes to held ones", () => {
    const f = fixture();
    let m = startReview(f.review);
    expect(totals(m)).toEqual({ toAdd: 4, changes: 1 });
    m = run(m, { type: "choose", id: f.phone.id, field: "phone", takeFound: true }, { type: "tick", id: f.app.id });
    expect(totals(m)).toEqual({ toAdd: 3, changes: 2 });
  });

  it("sends only what is selected, with the edits, choices and only the ticked new bullets", () => {
    const f = fixture();
    const m = run(
      startReview(f.review),
      { type: "tickBullet", id: f.quill.id, index: 2 },
      { type: "choose", id: f.fern.id, field: "dates", takeFound: true },
      { type: "tick", id: f.flink.id },
      { type: "edit", id: f.brindle.id, field: "role", value: "Software Engineer Intern" },
    );
    const p = applyPayload(m);
    // The ticked rows, and the unticked skill row (the host keeps it as a proposed skill).
    expect(p.rows.map((r) => r.id)).toEqual([f.quill.id, f.fern.id, f.brindle.id, f.salt.id, f.flink.id, f.app.id]);
    expect(p.rows.filter((r) => r.selected).map((r) => r.id)).toEqual([f.quill.id, f.fern.id, f.brindle.id, f.salt.id, f.app.id]);
    expect(p.rows.find((r) => r.id === f.flink.id)?.selected).toBe(false);
    const quill = p.rows[0];
    expect(quill.item.kind === "entry" && quill.item.entry.bullets.map((b) => b.text)).toEqual(["Held one.", "New one."]);
    expect(quill.adds).toEqual(["New one.", "link"]);
    expect(p.rows[1].conflicts[0].takeFound).toBe(true);
    const brindle = p.rows[2];
    expect(brindle.item.kind === "entry" && brindle.item.entry.role).toBe("Software Engineer Intern");
    expect(p.notImported).toEqual(f.review.notImported);
    expect(p.sources).toEqual(f.review.sources);
    // The working copy is not shared with the payload.
    expect(p.rows[0]).not.toBe(rowIn(m, f.quill.id));
  });

  it("an empty selection sends no rows", () => {
    const f = fixture();
    let m = startReview(f.review);
    for (const g of ["you", "work", "skills", "applications"] as const) m = run(m, { type: "group", group: g, on: false });
    // Only the unticked new skill goes, unticked: kept as a proposed skill, never confirmed.
    expect(applyPayload(m).rows.map((r) => [r.id, r.selected])).toEqual([[f.flink.id, false]]);
    expect(appliedParts(applyPayload(m))).toEqual(["1 SKILL KEPT AS PROPOSED"]);
    expect(totals(m)).toEqual({ toAdd: 0, changes: 0 });
  });

  it("says what was added", () => {
    const f = fixture();
    const parts = appliedParts(applyPayload(startReview(f.review)));
    expect(parts).toEqual(["1 JOB", "1 PROJECT", "4 BULLETS", "1 SKILL", "1 APPLICATION"]);
    const notes = reviewOf([rowOf({ kind: "coverPoint", text: "a" }), rowOf({ kind: "coverPoint", text: "b" }), rowOf({ kind: "voice", text: "Plain." })]);
    expect(appliedParts(applyPayload(startReview(notes)))).toEqual(["2 COVER POINTS", "VOICE"]);
  });
});

describe("a second review keeps what was decided", () => {
  it("matches rows by what was found", () => {
    const f = fixture();
    let m = run(startReview(f.review), { type: "tick", id: f.flink.id }, { type: "edit", id: f.brindle.id, field: "role", value: "Intern II" }, { type: "tickBullet", id: f.quill.id, index: 1 });
    const again = fixture(); // new row ids, same things
    m = rebase(m, again.review);
    expect(rowIn(m, again.flink.id).selected).toBe(false);
    const b = rowIn(m, again.brindle.id);
    expect(b.item.kind === "entry" && b.item.entry.role).toBe("Intern II");
    expect(m.edited[again.brindle.id]).toBe(true);
    expect(m.picks[again.quill.id]).toEqual([false, false, true]);
    expect(rebase(null, again.review).rows[0].id).toBe(again.phone.id);
  });
});

describe("drafts", () => {
  it("Automatic drafts every ticked project unless turned off; Ask only those asked", () => {
    const f = fixture();
    let m = startReview(f.review);
    const salt = rowIn(m, f.salt.id);
    expect(draftsFor(m, salt, true)).toBe(true);
    expect(draftsFor(m, salt, false)).toBe(false);
    m = run(m, { type: "draft", ids: [f.salt.id], mark: "queued" });
    expect(draftsFor(m, rowIn(m, f.salt.id), false)).toBe(true);
    m = run(m, { type: "draft", ids: [f.salt.id], mark: "off" });
    expect(draftsFor(m, rowIn(m, f.salt.id), true)).toBe(false);
    m = run(m, { type: "draft", ids: [f.salt.id], mark: null }, { type: "tick", id: f.salt.id });
    expect(draftsFor(m, rowIn(m, f.salt.id), true)).toBe(false);
    // A job is never drafted.
    expect(draftsFor(m, rowIn(m, f.brindle.id), true)).toBe(false);
  });
});

describe("where each row was read", () => {
  it("a school's lines are never offered as bullets (the host does not import them)", () => {
    const school = rowOf({ kind: "entry", entry: entry({ kind: "education", name: "Cascade State University", bullets: [bullet("Robotics club")] }) });
    expect(newBulletIndexes(school)).toEqual([]);
  });

  it("an adds row's other adds never repeat the host's count of its bullets", () => {
    const f = fixture();
    const row = { ...f.quill, adds: ["+1 BULLETS", "New one.", "link", "skill: PostgreSQL"] };
    expect(otherAdds(row)).toEqual(["link", "skill: PostgreSQL"]);
  });

  it("names the door and the file", () => {
    const f = fixture();
    const sources = f.review.sources;
    expect(whereWords(f.quill, sources)).toEqual(["RESUME · cv.pdf"]);
    const linkedin = { kind: "linkedin" as const, file: "Basic_LinkedInDataExport.zip" };
    expect(whereWords({ ...f.quill, sources: ["cv.pdf", "LinkedIn"], foundIn: [{ kind: "resume", file: "cv.pdf" }, linkedin] }, sources)).toEqual(["RESUME · cv.pdf", "LINKEDIN"]);
    // From the host's structured sources, never by matching the label against the review's.
    expect(whereWords({ ...f.quill, sources: ["LinkedIn"], foundIn: [linkedin] }, [])).toEqual(["LINKEDIN"]);
    expect(whereWords(f.salt, sources)).toEqual(["THIS PC"]);
    const notesSource = { kind: "notesFolder" as const, path: "C:\\Users\\demo\\resume-notes", layout: "resumeTailor" as const };
    const notes = { ...f.phone, sources: ["resume-notes"], foundIn: [notesSource], item: { kind: "fact" as const, fact: { field: "website", value: "x", from: "identity.md" } } };
    expect(whereWords(notes, [{ kind: "notesFolder", path: "C:\\Users\\demo\\resume-notes", layout: "resumeTailor" }])).toEqual(["NOTES · identity.md"]);
    expect(whereWords({ ...f.app, sources: ["GitHub juno"], foundIn: [{ kind: "github", user: "juno" }] }, [{ kind: "github", user: "juno" }])).toEqual(["GITHUB · juno"]);
  });

  it("skills: the places, with the projects folded into one count", () => {
    const names = new Set(["saltwatersync", "tidewatch", "harbormap", "recipebox"]);
    expect(seenWords(["résumé", "Saltwater Sync", "Tidewatch", "Harbor Map", "Recipe Box"], names)).toBe("résumé, 4 projects");
    expect(seenWords(["résumé", "Saltwater Sync"], names)).toBe("résumé, 1 project");
    expect(seenWords(["Skills.csv", "Skills.csv"], names)).toBe("Skills.csv");
  });
});

describe("proposals in working notes", () => {
  it("keeps proposals and sensitive rows out of automatic selections and sends just the chosen bullet", () => {
    const { brindle, salt, flink } = fixture();
    const notes = rowOf(brindle.item, { under: brindle.id, proposed: true, state: "adds" });
    const unknown = rowOf({ kind: "skill", skill: { name: "HarborScript", proposed: true, seenIn: [], category: null } });
    const flagged = { ...flink, proposed: true };
    const sensitive = rowOf({ kind: "fact", fact: { field: "profile.gender", value: "Prefer not to say", from: "notes" } }, { sensitive: true });
    const base = startReview(reviewOf([notes, salt, brindle, unknown, flagged, sensitive]));
    const bulk = run(base, ...(["skills", "work", "you"] as const).map((group) => ({ type: "group" as const, on: true, group })));
    for (const model of [base, bulk]) {
      for (const r of [notes, unknown, flagged, sensitive]) expect(rowIn(model, r.id).selected).toBe(false);
      expect(model.picks[notes.id]).toEqual([false, false]);
    }
    expect(groupsOf(base).find((g) => g.group === "work")?.rows.map((r) => r.id)).toEqual([salt.id, brindle.id, notes.id]);
    const pick = { type: "tickBullet", id: notes.id, index: 1 } as const;
    const chosen = run(bulk, pick);
    const changed = rowOf({ kind: "entry", entry: entry({ kind: "job", name: "Brindle Labs", bullets: [bullet("Fixed builds."), bullet("A new note.")] }) }, { under: brindle.id, state: "adds", proposed: true });
    expect(rebase(chosen, reviewOf([brindle, changed])).picks[changed.id]).toEqual([true, false]);
    const payload = applyPayload(chosen);
    expect(payload.rows.find((r) => r.id === notes.id)).toMatchObject({
      under: brindle.id, selected: true, proposed: true, item: { entry: { bullets: [bullet("Fixed builds.")] } },
    });
    expect(payload.rows.filter((r) => r.item.kind === "skill").map((r) => r.selected)).toEqual([false, false]);
    expect(payload.rows.some((r) => r.id === sensitive.id)).toBe(false);
    expect(applyPayload(run(chosen, pick)).rows.some((r) => r.id === notes.id)).toBe(false);
  });

  it("shows the applications header even when all applications were drafts", () => {
    expect(groupsOf(startReview(reviewOf([], { draftsSkipped: 2 }))).map((g) => g.group)).toEqual(["applications"]);
    expect(draftsSkippedWord(2)).toBe("2 DRAFTS NOT IMPORTED");
    expect(draftsSkippedWord()).toBeNull();
  });
});

it.each([
  ["address.line1", "ADDRESS · LINE 1"],
  ["address.postalCode", "ADDRESS · POSTAL CODE"],
  ["profile.citizenship", "CITIZENSHIP"],
  ["profile.workPermit", "WORK PERMIT"],
  ["profile.residencePermit", "RESIDENCE PERMIT"],
  ["profile.ratingDefault", "SELF-RATING · DEFAULT"],
  ["profile.ratingTop", "SELF-RATING · TOP SUBJECTS"],
  ["other.contact_method", "OTHER · CONTACT METHOD"],
])("labels %s as %s", (field, label) => {
  expect(fieldWord(field)).toBe(label);
});
