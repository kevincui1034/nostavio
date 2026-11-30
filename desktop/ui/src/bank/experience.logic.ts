// Bank › Experience, pure (round 4, D14 and D6): origin tags, which bullets show, the bullet
// edits (add, edit, check), the entry's editor state (a reducer), the add-a-job / add-a-project
// form (month-year dates, validation, the new note), the job's place, and the résumé card's
// import lines. No React; tested in experience.logic.test.ts.

import type { BulletOrigin, ExperienceEntry, Identity, NoteBullet, NoteKind, ProjectNote, ResumeImport } from "../host/gen";

/* ------------------------------------------------------------------ */
/* Bullets                                                            */
/* ------------------------------------------------------------------ */

/** How many bullets an entry shows before `SHOW ALL n`. */
export const FIRST_BULLETS = 5;

/** The most characters a bullet keeps (a long paste is cut, never refused). */
export const BULLET_MAX = 600;

/** Where a bullet came from: `RESUME · file name`, `REPO`, `YOURS`. */
export function originTag(o: BulletOrigin): string {
  if (o.kind === "resume") return o.file ? `RESUME · ${o.file}` : "RESUME";
  return o.kind === "repo" ? "REPO" : "YOURS";
}

/** Bullets the user has accepted (the only ones a résumé may use, once checked). */
export const keptOf = (note: Pick<ProjectNote, "bullets">): NoteBullet[] => note.bullets.filter((b) => b.confirmed);

/** Bullets waiting for `Confirm` or `Remove` (never used until confirmed). */
export const proposedOf = (note: Pick<ProjectNote, "bullets">): NoteBullet[] => note.bullets.filter((b) => !b.confirmed);

/** The first `limit` bullets unless every one is asked for; `hidden` is how many wait. */
export function shownBullets<T>(list: readonly T[], showAll: boolean, limit = FIRST_BULLETS): { shown: T[]; hidden: number } {
  if (showAll || list.length <= limit) return { shown: [...list], hidden: 0 };
  return { shown: list.slice(0, limit), hidden: list.length - limit };
}

/** A bullet as typed, tidied: each line trimmed, inner runs of spaces folded, blank lines dropped. */
export function tidyBullet(text: string): string {
  return text
    .split(/\r?\n/)
    .map((l) => l.replace(/[ \t]+/g, " ").trim())
    .filter(Boolean)
    .join("\n")
    .slice(0, BULLET_MAX);
}

/** The key two bullets are compared on (whitespace and case blind, like the host). */
export const bulletKey = (text: string): string => text.replace(/\s+/g, " ").trim().toLowerCase();

const slug = (s: string): string =>
  s
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");

/** A fresh id that no other id in `taken` uses: `base`, `base-2`, `base-3`… */
export function uniqueId(base: string, taken: Iterable<string>): string {
  const used = new Set(taken);
  const b = base || "entry";
  if (!used.has(b)) return b;
  for (let i = 2; ; i++) if (!used.has(`${b}-${i}`)) return `${b}-${i}`;
}

/** The note with the user's new bullet at the end; `null` when empty or already there. */
export function withBulletAdded(note: ProjectNote, text: string): ProjectNote | null {
  const t = tidyBullet(text);
  if (!t) return null;
  if (note.bullets.some((b) => bulletKey(b.text) === bulletKey(t))) return null;
  const id = uniqueId(`${note.id}-${slug(t).split("-").slice(0, 3).join("-")}`, note.bullets.map((b) => b.id));
  const bullet: NoteBullet = { id, text: t, verified: true, confirmed: true, origin: { kind: "user" } };
  return { ...note, bullets: [...note.bullets, bullet] };
}

/**
 * The note with one bullet's text changed. The edited bullet is the user's own now (`YOURS`)
 * and checked. `null` when the text is empty, unchanged, or the same as another bullet.
 */
export function withBulletEdited(note: ProjectNote, bulletId: string, text: string): ProjectNote | null {
  const t = tidyBullet(text);
  const b = note.bullets.find((x) => x.id === bulletId);
  if (!t || !b || t === b.text) return null;
  if (note.bullets.some((x) => x.id !== bulletId && bulletKey(x.text) === bulletKey(t))) return null;
  return { ...note, bullets: note.bullets.map((x) => (x.id === bulletId ? { ...x, text: t, verified: true, origin: { kind: "user" } } : x)) };
}

/** The note with a `(verify)` bullet marked checked by the user. */
export function withBulletChecked(note: ProjectNote, bulletId: string): ProjectNote {
  return { ...note, bullets: note.bullets.map((x) => (x.id === bulletId ? { ...x, verified: true } : x)) };
}

/* ------------------------------------------------------------------ */
/* One entry's editor state                                           */
/* ------------------------------------------------------------------ */

export type EntryMark = { state: "saved" } | { state: "failed"; reason: string } | null;

export type EntryUi = {
  /** The add box's text; `null` while it is closed. */
  adding: string | null;
  /** The bullet being edited in place, with its draft. */
  editing: { id: string; draft: string } | null;
  /** The bullet whose `Remove` is asking. */
  asking: string | null;
  showAll: boolean;
  busy: boolean;
  mark: EntryMark;
};

export const ENTRY_UI: EntryUi = { adding: null, editing: null, asking: null, showAll: false, busy: false, mark: null };

export type EntryWork = "add" | "edit" | "remove" | "confirm" | "fields";

export type EntryAction =
  | { type: "add" }
  | { type: "addDraft"; text: string }
  | { type: "addCancel" }
  | { type: "edit"; id: string; text: string }
  | { type: "editDraft"; text: string }
  | { type: "editCancel" }
  | { type: "ask"; id: string }
  | { type: "askCancel" }
  | { type: "showAll"; on: boolean }
  | { type: "saving" }
  | { type: "saved"; work: EntryWork }
  | { type: "failed"; work: EntryWork; reason: string }
  /** The save mark's moment is over. */
  | { type: "settle" };

export function entryReducer(ui: EntryUi, a: EntryAction): EntryUi {
  switch (a.type) {
    case "add":
      return { ...ui, adding: ui.adding ?? "", editing: null, asking: null };
    case "addDraft":
      return ui.adding === null ? ui : { ...ui, adding: a.text };
    case "addCancel":
      return { ...ui, adding: null, mark: ui.mark?.state === "failed" ? null : ui.mark };
    case "edit":
      return { ...ui, editing: { id: a.id, draft: a.text }, asking: null, adding: ui.adding ? ui.adding : null };
    case "editDraft":
      return ui.editing ? { ...ui, editing: { ...ui.editing, draft: a.text } } : ui;
    case "editCancel":
      return { ...ui, editing: null, mark: ui.mark?.state === "failed" ? null : ui.mark };
    case "ask":
      return { ...ui, asking: a.id, editing: null };
    case "askCancel":
      return { ...ui, asking: null };
    case "showAll":
      return { ...ui, showAll: a.on };
    case "saving":
      return { ...ui, busy: true, mark: null };
    case "saved": {
      const next: EntryUi = { ...ui, busy: false, mark: { state: "saved" } };
      // The add box stays open and empty for the next bullet; the others close.
      if (a.work === "add") next.adding = "";
      if (a.work === "edit") next.editing = null;
      if (a.work === "remove") next.asking = null;
      return next;
    }
    case "failed":
      // Whatever was typed stays where it was; the reason shows by the entry's name.
      return { ...ui, busy: false, asking: a.work === "remove" ? null : ui.asking, mark: { state: "failed", reason: a.reason } };
    case "settle":
      return ui.busy ? ui : { ...ui, mark: null };
  }
}

/* ------------------------------------------------------------------ */
/* Add a job or a project                                             */
/* ------------------------------------------------------------------ */

export type MonthYear = { year: number; month: number | null };

const MONTHS = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
const MONTH_WORDS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/**
 * A month and year as people type them: `Mar 2023`, `March 2023`, `03/2023`, `3/2023`,
 * `2023-03`, or a year alone (`2023`). Years 1950 to 2100. `null` when it is not one.
 */
export function parseMonthYear(text: string): MonthYear | null {
  const t = text.trim().toLowerCase().replace(/[.,]/g, " ").replace(/\s+/g, " ");
  const year = (y: string) => {
    const n = Number(y);
    return n >= 1950 && n <= 2100 ? n : null;
  };
  let m: RegExpExecArray | null;
  if ((m = /^(\d{4})$/.exec(t))) {
    const y = year(m[1]);
    return y === null ? null : { year: y, month: null };
  }
  if ((m = /^(\d{1,2})\s?[/-]\s?(\d{4})$/.exec(t)) || (m = /^(\d{4})\s?[/-]\s?(\d{1,2})$/.exec(t))) {
    const [a, b] = m[1].length === 4 ? [m[2], m[1]] : [m[1], m[2]];
    const mo = Number(a);
    const y = year(b);
    return y === null || mo < 1 || mo > 12 ? null : { year: y, month: mo };
  }
  if ((m = /^([a-z]+) (\d{4})$/.exec(t))) {
    const word = m[1];
    const at = word.length >= 3 ? MONTHS.findIndex((full) => full.startsWith(word)) : -1;
    const y = year(m[2]);
    return at < 0 || y === null ? null : { year: y, month: at + 1 };
  }
  return null;
}

/** `{ 2023, 3 }` → `Mar 2023`; a year alone → `2023`. */
export function formatMonthYear(d: MonthYear): string {
  return d.month === null ? String(d.year) : `${MONTH_WORDS[d.month - 1]} ${d.year}`;
}

const order = (d: MonthYear) => d.year * 100 + (d.month ?? 0);

export type EntryDraft = {
  kind: NoteKind;
  name: string;
  /** A job's role, or a project's one-line description. */
  role: string;
  from: string;
  to: string;
  present: boolean;
  link: string;
  /** Jobs only. */
  location: string;
};

export const emptyDraft = (kind: NoteKind): EntryDraft => ({ kind, name: "", role: "", from: "", to: "", present: false, link: "", location: "" });

export type DraftField = "name" | "role" | "from" | "to" | "link" | "location";

/** What the form saves: the display dates (`Mar 2023 – Present`) and the cleaned fields. */
export type EntryValue = { kind: NoteKind; name: string; role: string; dates: string; link: string; location: string };

export const ENTRY_LIMITS = { name: 80, role: 140, link: 200, location: 80 } as const;

/**
 * The add form's check. Errors are short mono words by the field; nothing reaches the host
 * until every field reads. A name is needed (and a role for a job); dates are optional but
 * must read as month and year, the end not before the start; a link has no spaces and a dot.
 */
export function checkEntry(d: EntryDraft, existing: readonly Pick<ProjectNote, "name" | "kind">[] = []): { ok: true; value: EntryValue } | { ok: false; errors: Partial<Record<DraftField, string>> } {
  const errors: Partial<Record<DraftField, string>> = {};
  const clean = (s: string) => s.replace(/\s+/g, " ").trim();
  const name = clean(d.name);
  const role = clean(d.role);
  const link = d.link.trim();
  const location = d.kind === "job" ? clean(d.location) : "";
  if (!name) errors.name = "NEEDED";
  else if (name.length > ENTRY_LIMITS.name) errors.name = `AT MOST ${ENTRY_LIMITS.name} CHARACTERS`;
  else if (existing.some((n) => n.kind === d.kind && clean(n.name).toLowerCase() === name.toLowerCase())) errors.name = "ALREADY IN THE FILE";
  if (d.kind === "job" && !role) errors.role = "NEEDED";
  else if (role.length > ENTRY_LIMITS.role) errors.role = `AT MOST ${ENTRY_LIMITS.role} CHARACTERS`;
  if (location.length > ENTRY_LIMITS.location) errors.location = `AT MOST ${ENTRY_LIMITS.location} CHARACTERS`;
  if (link && (/\s/.test(link) || !/\.[a-z]{2,}/i.test(link) || link.length > ENTRY_LIMITS.link)) errors.link = "NOT A LINK";

  const from = d.from.trim() ? parseMonthYear(d.from) : null;
  const to = !d.present && d.to.trim() ? parseMonthYear(d.to) : null;
  if (d.from.trim() && !from) errors.from = "MONTH AND YEAR";
  if (!d.present && d.to.trim() && !to) errors.to = "MONTH AND YEAR";
  if (!d.from.trim() && (d.present || d.to.trim())) errors.from = "START NEEDED";
  if (from && to && order(to) < order(from)) errors.to = "BEFORE THE START";

  if (Object.keys(errors).length > 0) return { ok: false, errors };
  let dates = "";
  if (from) {
    const start = formatMonthYear(from);
    if (d.present) dates = `${start} – Present`;
    else if (to && order(to) !== order(from)) dates = `${start} – ${formatMonthYear(to)}`;
    else dates = start;
  }
  return { ok: true, value: { kind: d.kind, name, role, dates, link, location } };
}

/**
 * The new note for a checked entry: a job keeps its role in `role`; a project's one-line
 * description goes in `summary`. A job also gets its place on the profile's experience list.
 */
export function noteFromEntry(v: EntryValue, takenIds: Iterable<string>): { note: ProjectNote; experience: ExperienceEntry | null } {
  const id = uniqueId(slug(v.name), takenIds);
  const note: ProjectNote = {
    id,
    name: v.name,
    kind: v.kind,
    role: v.kind === "job" ? v.role : "",
    dates: v.dates,
    link: v.link,
    summary: v.kind === "project" ? v.role : "",
    skills: [],
    tech: [],
    domains: [],
    bullets: [],
    source: { kind: "manual", ref: "described by user", lastSynced: null },
  };
  const experience = v.kind === "job" ? { id, company: v.name, title: v.role, dates: v.dates, location: v.location, link: v.link } : null;
  return { note, experience };
}

/**
 * The host calls that add an entry (round 4 correction): a job's note and its line on the
 * profile's experience list always go together; a project is its note alone. `undo` is what
 * takes the note back out if the second call is refused, so a job note never stays in the bank
 * without its line.
 */
export function addEntryCalls(v: EntryValue, identity: Identity, takenIds: Iterable<string>): { note: ProjectNote; identity: Identity | null; undo: string | null } {
  const { note, experience } = noteFromEntry(v, takenIds);
  if (!experience) return { note, identity: null, undo: null };
  return { note, identity: { ...identity, experiences: [...identity.experiences.filter((e) => e.id !== experience.id), experience] }, undo: note.id };
}

/* ------------------------------------------------------------------ */
/* A job's place (kept on the profile's experience list)              */
/* ------------------------------------------------------------------ */

/** The profile's line for this job: by note id, else by company name. */
export function experienceOf(identity: Pick<Identity, "experiences">, note: Pick<ProjectNote, "id" | "name">): ExperienceEntry | null {
  return identity.experiences.find((e) => e.id === note.id) ?? identity.experiences.find((e) => e.company.trim().toLowerCase() === note.name.trim().toLowerCase()) ?? null;
}

/** The experience list with this job's line written (added when it has none). */
export function withExperience(identity: Identity, note: ProjectNote, patch: Partial<Omit<ExperienceEntry, "id">>): Identity {
  const cur = experienceOf(identity, note);
  const base: ExperienceEntry = cur ?? { id: note.id, company: note.name, title: note.role, dates: note.dates, location: "", link: note.link };
  const next = { ...base, ...patch };
  const experiences = cur ? identity.experiences.map((e) => (e === cur ? next : e)) : [...identity.experiences, next];
  return { ...identity, experiences };
}

/* ------------------------------------------------------------------ */
/* The résumé card: every import, newest first                        */
/* ------------------------------------------------------------------ */

/** The imports the card shows: the two newest, or all of them. */
export function importLines(imports: readonly ResumeImport[], all: boolean, first = 2): { shown: ResumeImport[]; more: number } {
  const sorted = [...imports].sort((a, b) => Date.parse(b.importedAt) - Date.parse(a.importedAt));
  return all || sorted.length <= first ? { shown: sorted, more: 0 } : { shown: sorted.slice(0, first), more: sorted.length - first };
}

/** `+3 BULLETS`, `+1 BULLET`. */
export function addedWord(n: number): string {
  return `+${n} ${n === 1 ? "BULLET" : "BULLETS"}`;
}
