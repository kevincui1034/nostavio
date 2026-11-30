// The review list's model (round 5, area E; `import-simplify` §4, round 5 build §2.1): the
// host's `ImportReview` as a working copy the person ticks, edits and decides, then the payload
// `import.apply` takes (only what is selected). Pure; tested in review.test.ts.
//
// Row states (the host's): `new` ticked; `adds` ticked, each new bullet tickable; `same`
// collapsed under `ALREADY HERE · n`, never applied; `conflict` unticked until a value is
// chosen (ticking it takes the found value, as the host applies a ticked conflict). An entry
// that both adds bullets and conflicts arrives as two rows (an `adds` and a `conflict`).
// A `sensitive` row (self-identification) is never ticked by default nor by `Confirm all`.
// `Confirm all` ticks a group's new and adds rows and every new bullet in them, never deciding
// a conflict or a sensitive answer for the person; `None` unticks the whole group. An unticked
// skill row is still sent: the host keeps it as a proposed skill (`KEPT AS PROPOSED`).

import type { FoundEntry, ImportReview, ImportSource, ReviewGroup, ReviewItem, ReviewRow } from "../host/gen";
import { keyOf } from "./projects";
import { KIND_WORD } from "./kinds";
import { count } from "./sources";

const FIELD_WORD: Record<string, string> = {
  name: "NAME",
  email: "EMAIL",
  phone: "PHONE",
  website: "WEBSITE",
  linkedin: "LINKEDIN",
  github: "GITHUB",
  location: "PLACE",
  gender: "GENDER",
  race: "ETHNICITY",
  veteran: "VETERAN STATUS",
  disability: "DISABILITY",
  dateOfBirth: "DATE OF BIRTH",
  citizenship: "CITIZENSHIP",
  workPermit: "WORK PERMIT",
  residencePermit: "RESIDENCE PERMIT",
  ratingDefault: "SELF-RATING · DEFAULT",
  ratingTop: "SELF-RATING · TOP SUBJECTS",
  dates: "DATES",
  role: "ROLE",
  answer: "ANSWER",
};

export function fieldWord(field: string): string {
  const f = field.startsWith("profile.") ? field.slice(8) : field;
  return FIELD_WORD[f] ?? f.replace(/\.+/g, " · ").replace(/[_-]+/g, " ").replace(/([a-z])(\d+)/gi, "$1 $2").replace(/([a-z])([A-Z])/g, "$1 $2").toUpperCase();
}

export function isProposed(row: ReviewRow): boolean {
  return !!(row.proposed || row.under || (row.item.kind === "skill" && row.item.skill.proposed));
}

export const GROUPS: readonly ReviewGroup[] = ["you", "work", "skills", "applications"];
export const GROUP_WORD: Record<ReviewGroup, string> = { you: "YOU", work: "WORK", skills: "SKILLS", applications: "APPLICATIONS" };

/**
 * Drafting bullets for a project row once it is added (`Draft bullets`, round 5 §2.2): `queued`
 * asked for, `off` turned off. Unmarked rows follow the AI USE position (Automatic drafts every
 * ticked project; Ask drafts none until asked): `draftsFor`.
 */
export type DraftMark = "queued" | "off";

export type ReviewModel = {
  /** As the host gave it (rows untouched): keys for a re-review, the sources. */
  base: ImportReview;
  /** The working rows, in the host's order. */
  rows: ReviewRow[];
  /** Per entry row: which of its bullets are taken (by index into `item.entry.bullets`). */
  picks: Record<string, boolean[]>;
  /** Rows the person edited. */
  edited: Record<string, true>;
  /** Project rows to draft bullets for once added (new projects have no note yet). */
  draft: Record<string, DraftMark>;
};

export type ReviewAction =
  | { type: "tick"; id: string }
  | { type: "tickBullet"; id: string; index: number }
  | { type: "choose"; id: string; field: string; takeFound: boolean }
  | { type: "group"; group: ReviewGroup; on: boolean }
  | { type: "edit"; id: string; field: string; value: string }
  | { type: "editBullet"; id: string; index: number; value: string }
  | { type: "draft"; ids: string[]; mark: DraftMark | null };

const norm = (s: string) => s.replace(/\*\*/g, "").replace(/\s+/g, " ").trim().toLowerCase();

/* ------------------------------------------------------------------ */
/* Which bullets are new                                               */
/* ------------------------------------------------------------------ */

/** The indexes of an entry row's bullets that are new (all of them on a `new` row). */
export function newBulletIndexes(row: ReviewRow): number[] {
  // The bank keeps no lines under a school (the host lists them as not imported).
  if (row.item.kind !== "entry" || row.item.entry.kind === "education") return [];
  const bullets = row.item.entry.bullets;
  if (row.under || row.state === "new") return bullets.map((_, i) => i);
  const adds = new Set(row.adds.map(norm));
  return bullets.flatMap((b, i) => (adds.has(norm(b.text)) ? [i] : []));
}

/** The host's count line in `adds` (`+5 BULLETS`): the bullets themselves follow it. */
const COUNT_LINE = /^\+\d+ BULLETS?$/i;

/** What an `adds` row adds that is not one of its bullets (`link: …`, `skill: …`), as the host
 * words it; never the host's own count of the bullets. */
export function otherAdds(row: ReviewRow): string[] {
  if (row.item.kind !== "entry") return row.adds;
  const texts = new Set(row.item.entry.bullets.map((b) => norm(b.text)));
  return row.adds.filter((a) => !texts.has(norm(a)) && !COUNT_LINE.test(a.trim()));
}

/* ------------------------------------------------------------------ */
/* Building and rebasing                                               */
/* ------------------------------------------------------------------ */

/** A stable key for a row across two reviews: what was found and its state (an entry's adds
 * and conflict rows are two rows of the same thing). */
export function rowKey(row: ReviewRow): string {
  return `${itemKey(row.item)}#${row.state}#${isProposed(row) ? "proposal" : "regular"}`;
}

/** A stable key for a found thing across two reviews (`entry:job:quillmark`). */
export function itemKey(item: ReviewItem): string {
  switch (item.kind) {
    case "fact":
      return `fact:${item.fact.field}`;
    case "entry":
      return `entry:${item.entry.kind}:${keyOf(item.entry.name)}`;
    case "skill":
      return `skill:${keyOf(item.skill.name)}`;
    case "application":
      return `app:${keyOf(item.application.company)}:${keyOf(item.application.role)}`;
    case "answer":
      return `answer:${keyOf(item.answer.question)}`;
    case "coverPoint":
      return `cover:${keyOf(item.text)}`;
    case "voice":
      return "voice";
  }
}

function freshPicks(row: ReviewRow): boolean[] {
  if (row.item.kind !== "entry") return [];
  const fresh = new Set(newBulletIndexes(row));
  return row.item.entry.bullets.map((_, i) => fresh.has(i));
}

/** A working copy of a review, every row as the host chose it (a conflict shows the value that
 * applying would keep: the found one only while ticked). */
export function startReview(review: ImportReview): ReviewModel {
  const rows = structuredClone(review.rows);
  const picks: Record<string, boolean[]> = {};
  for (const r of rows) {
    if (isProposed(r) || r.sensitive) r.selected = false;
    if (r.state === "conflict" && !r.selected) {
      for (const conflict of r.conflicts) conflict.takeFound = false;
    }
    if (r.item.kind === "entry") picks[r.id] = isProposed(r) ? r.item.entry.bullets.map(() => false) : freshPicks(r);
  }
  return { base: review, rows, picks, edited: {}, draft: {} };
}

/**
 * A new review of more sources, keeping what the person already decided for the same things
 * (ticks, chosen values, edits, bullet ticks, drafts): matched by what was found, not row id.
 */
export function rebase(prev: ReviewModel | null, review: ImportReview): ReviewModel {
  const next = startReview(review);
  if (!prev) return next;
  const before = new Map<string, string>();
  prev.base.rows.forEach((r) => before.set(rowKey(r), r.id));
  const work = new Map(prev.rows.map((r) => [r.id, r]));
  next.rows = next.rows.map((r) => {
    const oldId = before.get(rowKey(r));
    const old = oldId ? work.get(oldId) : undefined;
    if (!old || old.state !== r.state) return r;
    const out: ReviewRow = { ...r, selected: old.selected };
    if (prev.edited[old.id]) {
      out.item = structuredClone(old.item);
      next.edited[r.id] = true;
    }
    out.conflicts = r.conflicts.map((c) => {
      const was = old.conflicts.find((o) => o.field === c.field);
      return was ? { ...c, takeFound: was.takeFound, found: prev.edited[old.id] ? was.found : c.found } : c;
    });
    const oldPicks = prev.picks[old.id];
    if (oldPicks && out.item.kind === "entry" && old.item.kind === "entry") {
      if (r.under) {
        const kept = new Set(old.item.entry.bullets.filter((_, i) => oldPicks[i]).map((b) => norm(b.text)));
        next.picks[r.id] = out.item.entry.bullets.map((b) => kept.has(norm(b.text)));
        out.selected = next.picks[r.id].some(Boolean);
      } else if (out.item.entry.bullets.length === oldPicks.length) {
        next.picks[r.id] = [...oldPicks];
      }
    }
    if (prev.draft[old.id]) next.draft[r.id] = prev.draft[old.id];
    return out;
  });
  return next;
}

/* ------------------------------------------------------------------ */
/* The reducer                                                         */
/* ------------------------------------------------------------------ */

/** The fields a row's value can be edited by, per kind (what the review shows). */
export const EDIT_FIELDS: Record<ReviewItem["kind"], readonly string[]> = {
  fact: ["value"],
  entry: ["name", "role", "dates", "location", "summary"],
  skill: ["name"],
  application: ["company", "role", "date", "status"],
  answer: ["answer"],
  coverPoint: ["text"],
  voice: ["text"],
};

function editItem(item: ReviewItem, field: string, value: string): ReviewItem {
  switch (item.kind) {
    case "fact":
      return field === "value" ? { ...item, fact: { ...item.fact, value } } : item;
    case "entry":
      return EDIT_FIELDS.entry.includes(field) ? { ...item, entry: { ...item.entry, [field]: value } } : item;
    case "skill":
      return field === "name" ? { ...item, skill: { ...item.skill, name: value } } : item;
    case "application":
      if (!EDIT_FIELDS.application.includes(field)) return item;
      return { ...item, application: { ...item.application, [field]: field === "date" ? value || null : value } };
    case "answer":
      return field === "answer" ? { ...item, answer: { ...item.answer, answer: value } } : item;
    case "coverPoint":
    case "voice":
      return field === "text" ? { ...item, text: value } : item;
  }
}

/** The conflict field an edit of `field` changes (a fact's value is its field's conflict). */
function conflictField(item: ReviewItem, field: string): string {
  if (item.kind === "fact" && field === "value") return item.fact.field;
  return field;
}

function anyBulletPicked(model: ReviewModel, row: ReviewRow): boolean {
  const picks = model.picks[row.id] ?? [];
  return newBulletIndexes(row).some((i) => picks[i]);
}

export function reviewReducer(model: ReviewModel, action: ReviewAction): ReviewModel {
  const at = model.rows.findIndex((r) => "id" in action && r.id === action.id);
  const put = (row: ReviewRow, extra: Partial<ReviewModel> = {}): ReviewModel => {
    const rows = [...model.rows];
    rows[at] = row;
    return { ...model, ...extra, rows };
  };
  switch (action.type) {
    case "tick": {
      const row = model.rows[at];
      if (!row || row.state === "same") return model;
      const on = !row.selected;
      if (row.state === "conflict") {
        // Ticking a conflict takes the found values (as the host applies a ticked conflict);
        // unticking keeps yours.
        const none = !row.conflicts.some((c) => c.takeFound);
        const conflicts = on ? (none ? row.conflicts.map((c) => ({ ...c, takeFound: true })) : row.conflicts) : row.conflicts.map((c) => ({ ...c, takeFound: false }));
        return put({ ...row, selected: on, conflicts });
      }
      if (row.state === "adds" && on && !anyBulletPicked(model, row)) {
        // Ticked again with every new bullet off: they come back on.
        const picks = { ...model.picks, [row.id]: freshPicks(row) };
        return put({ ...row, selected: true }, { picks });
      }
      return put({ ...row, selected: on });
    }
    case "tickBullet": {
      const row = model.rows[at];
      if (!row || row.item.kind !== "entry" || !newBulletIndexes(row).includes(action.index)) return model;
      const picks = [...(model.picks[row.id] ?? freshPicks(row))];
      picks[action.index] = !picks[action.index];
      const some = newBulletIndexes(row).some((i) => picks[i]);
      // An adds row is its new bullets: none ticked, nothing to add. A new entry stays itself
      // (a job with no bullets is still a job); a conflict keeps whatever value was taken.
      const selected =
        row.under || row.state === "adds" ? some : row.state === "conflict" ? some || row.conflicts.some((c) => c.takeFound) : picks[action.index] ? true : row.selected;
      return put({ ...row, selected }, { picks: { ...model.picks, [row.id]: picks } });
    }
    case "choose": {
      const row = model.rows[at];
      if (!row || row.state !== "conflict") return model;
      const conflicts = row.conflicts.map((c) => (c.field === action.field ? { ...c, takeFound: action.takeFound } : c));
      const takes = conflicts.some((c) => c.takeFound);
      return put({ ...row, conflicts, selected: takes || anyBulletPicked(model, row) });
    }
    case "group": {
      const picks = { ...model.picks };
      const rows = model.rows.map((r) => {
        if (r.group !== action.group || r.state === "same") return r;
        if (!action.on) {
          if (r.under) picks[r.id] = picks[r.id]?.map(() => false) ?? [];
          return r.state === "conflict" ? { ...r, selected: false, conflicts: r.conflicts.map((c) => ({ ...c, takeFound: false })) } : { ...r, selected: false };
        }
        if (r.state === "conflict" || r.sensitive || isProposed(r)) return r;
        if (r.item.kind === "entry") picks[r.id] = freshPicks(r);
        return { ...r, selected: true };
      });
      return { ...model, rows, picks };
    }
    case "edit": {
      const row = model.rows[at];
      if (!row) return model;
      const value = action.value.trim();
      const item = editItem(row.item, action.field, value);
      if (item === row.item) return model;
      const cf = conflictField(row.item, action.field);
      const conflicts = row.conflicts.map((c) => (c.field === cf ? { ...c, found: value } : c));
      return put({ ...row, item, conflicts }, { edited: { ...model.edited, [row.id]: true } });
    }
    case "editBullet": {
      const row = model.rows[at];
      if (!row || row.item.kind !== "entry") return model;
      const old = row.item.entry.bullets[action.index];
      const text = action.value.trim();
      if (!old || !text) return model;
      const bullets = row.item.entry.bullets.map((b, i) => (i === action.index ? { ...b, text } : b));
      // An added bullet keeps being "the new one" under its new words.
      const adds = row.adds.map((a) => (norm(a) === norm(old.text) ? text : a));
      return put({ ...row, item: { ...row.item, entry: { ...row.item.entry, bullets } }, adds }, { edited: { ...model.edited, [row.id]: true } });
    }
    case "draft": {
      const draft = { ...model.draft };
      for (const id of action.ids) {
        if (action.mark === null) delete draft[id];
        else draft[id] = action.mark;
      }
      return { ...model, draft };
    }
  }
}

/** A project row that can have bullets drafted: a project with a fact card. */
export function canDraft(row: ReviewRow): boolean {
  return !row.under && row.item.kind === "entry" && row.item.entry.kind === "project" && row.item.entry.facts !== null;
}

/** Whether a row's bullets are drafted once added (`auto`: AI USE runs without asking). */
export function draftsFor(model: ReviewModel, row: ReviewRow, auto: boolean): boolean {
  if (!canDraft(row) || !row.selected) return false;
  const mark = model.draft[row.id];
  return mark === "queued" || (auto && mark !== "off");
}

/* ------------------------------------------------------------------ */
/* Counts and the payload                                              */
/* ------------------------------------------------------------------ */

/** `n TO ADD · m CHANGES`: new things ticked; held things changed (bullets added, values taken). */
export function totals(model: ReviewModel): { toAdd: number; changes: number } {
  let toAdd = 0;
  let changes = 0;
  for (const r of model.rows) {
    if (!r.selected) continue;
    // A ticked skill row confirms the skill.
    if (r.state === "new") toAdd += 1;
    else if (r.state === "adds" && anyBulletPicked(model, r)) changes += 1;
    else if (r.state === "adds" && r.item.kind !== "entry") changes += 1;
    else if (r.state === "conflict" && (r.conflicts.some((c) => c.takeFound) || anyBulletPicked(model, r))) changes += 1;
  }
  return { toAdd, changes };
}

export function draftsSkippedWord(n = 0): string | null {
  return n > 0 ? `${count(n, "DRAFT")} NOT IMPORTED` : null;
}

export type GroupView = { group: ReviewGroup; rows: ReviewRow[]; same: ReviewRow[]; selected: number };

/** The list as shown: per group, the rows to decide and the ones already held. */
export function groupsOf(model: ReviewModel): GroupView[] {
  return GROUPS.map((group) => {
    const all = model.rows.filter((r) => r.group === group);
    const children = new Map<string, ReviewRow[]>();
    const ids = new Set(all.map((r) => r.id));
    for (const r of all) {
      if (r.under && ids.has(r.under)) children.set(r.under, [...(children.get(r.under) ?? []), r]);
    }
    const parents = all.filter((r) => !r.under || !ids.has(r.under));
    const rows = parents.filter((r) => r.state !== "same" || children.has(r.id)).flatMap((r) => [r, ...(children.get(r.id) ?? [])]);
    return { group, rows, same: parents.filter((r) => r.state === "same" && !children.has(r.id)), selected: rows.filter((r) => r.selected).length };
  }).filter((g) => g.rows.length + g.same.length > 0 || (g.group === "applications" && (model.base.draftsSkipped ?? 0) > 0));
}

function pruneEntry(entry: FoundEntry, row: ReviewRow, picks: boolean[] | undefined): FoundEntry {
  const fresh = new Set(newBulletIndexes(row));
  return { ...entry, bullets: entry.bullets.filter((_, i) => !fresh.has(i) || (picks?.[i] ?? true)) };
}

/** An unticked skill row: the host keeps the skill as a proposal, never confirmed. */
export function keptAsProposed(row: ReviewRow): boolean {
  return row.item.kind === "skill" && !row.selected && row.state !== "same";
}

/**
 * What `import.apply` gets: the selected rows, with the person's edits and chosen values, and
 * only the new bullets they ticked (in the entry and in `adds`); and every unticked skill row
 * (`selected: false`), which the host keeps as a proposed skill (`KEPT AS PROPOSED`).
 */
export function applyPayload(model: ReviewModel): ImportReview {
  const rows = model.rows
    .filter((r) => (r.selected && r.state !== "same") || keptAsProposed(r))
    .map((r) => {
      if (r.item.kind !== "entry") return structuredClone(r);
      const picks = model.picks[r.id];
      const entry = pruneEntry(r.item.entry, r, picks);
      const dropped = new Set(r.item.entry.bullets.filter((b) => !entry.bullets.includes(b)).map((b) => norm(b.text)));
      return structuredClone({ ...r, item: { ...r.item, entry }, adds: r.adds.filter((a) => !dropped.has(norm(a))) });
    });
  return { ...model.base, rows };
}

/** What an apply added, in words (`3 JOBS · 12 BULLETS · 9 SKILLS`). */
export function appliedParts(payload: ImportReview): string[] {
  const n = { job: 0, project: 0, education: 0, bullet: 0, skill: 0, proposed: 0, app: 0, answer: 0, fact: 0, cover: 0, voice: 0 };
  for (const r of payload.rows) {
    const it = r.item;
    if (keptAsProposed(r)) {
      n.proposed += 1;
      continue;
    }
    if (it.kind === "entry") {
      if (r.state === "new") n[it.entry.kind] += 1;
      if (it.entry.kind !== "education") n.bullet += r.state === "new" ? it.entry.bullets.length : newBulletIndexes(r).length;
    } else if (it.kind === "skill") n.skill += 1;
    else if (it.kind === "application") n.app += 1;
    else if (it.kind === "answer") n.answer += 1;
    else if (it.kind === "fact") n.fact += 1;
    else if (it.kind === "voice") n.voice += 1;
    else n.cover += 1;
  }
  const parts: [number, string][] = [
    [n.job, "JOB"],
    [n.project, "PROJECT"],
    [n.education, "SCHOOL"],
    [n.bullet, "BULLET"],
    [n.skill, "SKILL"],
    [n.app, "APPLICATION"],
    [n.answer, "ANSWER"],
    [n.fact, "FACT"],
    [n.cover, "COVER POINT"],
  ];
  const out = parts.filter(([k]) => k > 0).map(([k, w]) => count(k, w));
  if (n.proposed > 0) out.push(`${count(n.proposed, "SKILL")} KEPT AS PROPOSED`);
  return n.voice > 0 ? [...out, "VOICE"] : out;
}

/* ------------------------------------------------------------------ */
/* Where each row was read                                             */
/* ------------------------------------------------------------------ */

/** The words a source goes by in `ReviewRow.sources` (the host's labels). */
export function sourceLabel(s: ImportSource): string {
  switch (s.kind) {
    case "resume":
    case "applications":
    case "linkedin":
      return s.kind === "linkedin" ? "LinkedIn" : s.file;
    case "projects":
      return "Projects on this PC";
    case "github":
      return `GitHub ${s.user}`;
    case "notesFolder":
      return s.path.split(/[\\/]/).filter(Boolean).pop() ?? s.path;
  }
}

/** A notes file a row was read from (`identity.md`), when the item says. */
function fromFile(item: ReviewItem): string {
  if (item.kind === "fact") return item.fact.from;
  if (item.kind === "answer") return item.answer.from;
  return "";
}

/**
 * `RESUME · junomarsh_resume.pdf`, `LINKEDIN`, `NOTES · identity.md`, `THIS PC`, `GITHUB · juno`:
 * from the host's structured sources (`ReviewRow.foundIn`); the label as written when a host
 * sent none.
 */
export function whereWords(row: ReviewRow, sources: readonly ImportSource[]): string[] {
  return row.sources.map((label, i) => {
    const s = row.foundIn.length > 0 ? row.foundIn[i] : sources.find((x) => sourceLabel(x) === label);
    if (!s) return label;
    switch (s.kind) {
      case "linkedin":
        return KIND_WORD.linkedin;
      case "projects":
        return "THIS PC";
      case "github":
        return `${KIND_WORD.github} · ${s.user}`;
      case "notesFolder": {
        const file = fromFile(row.item);
        const folder = s.path.split(/[\\/]/).filter(Boolean).pop() ?? label;
        return `${KIND_WORD.notesFolder} · ${file && !file.includes(" ") ? file : folder}`;
      }
      default:
        return `${KIND_WORD[s.kind]} · ${label}`;
    }
  });
}

/**
 * `SEEN IN résumé, 4 projects`: the places a skill was seen, the found projects folded into one
 * count (`projectNames`: every project the review holds, by `keyOf`).
 */
export function seenWords(seenIn: readonly string[], projectNames: ReadonlySet<string>): string {
  const places: string[] = [];
  let projects = 0;
  for (const w of seenIn) {
    if (projectNames.has(keyOf(w))) projects += 1;
    else if (!places.includes(w)) places.push(w);
  }
  if (projects > 0) places.push(projects === 1 ? "1 project" : `${projects} projects`);
  return places.join(", ");
}

/** Every project name in a review (for `seenWords`). */
export function projectNamesOf(model: ReviewModel): Set<string> {
  return new Set(model.rows.flatMap((r) => (r.item.kind === "entry" && r.item.entry.kind === "project" ? [keyOf(r.item.entry.name)] : [])));
}
