// The Résumé sheet's two documents and the differences between them (design spec section 7,
// "Résumé"). Pure, no React; unit-tested in resume-diff.test.ts. Owned by area 2 (Dossier).
//
// - `originalDoc(view)`: the whole bank as one page: every job and project with every
//   CONFIRMED bullet (`verified`), and every confirmed skill, grouped as the template groups them.
// - `withOverlay(doc, added, skills)`: this application's version with the posting keywords of
//   `All posting keywords` appended to the skills section (the host's `apply_overlay`).
// - `diffResume(original, tailored, opts)`: one list of page rows for both layers of the wipe
//   (every row present in either document, in the tailored order), each row knowing what it
//   holds on each side, plus numbered differences with their `WAS` and `WHY`.
//
// Bullets are matched by id (the version's `ResumeBullet.id`, else its `bankId`, against the
// note's `NoteBullet.id`), never by comparing text.

import type { ResumeDoc, ResumeEducation, ResumeEntry, Skill, SkillLine, WorkspaceView } from "./gen";

/** The skills section's groups, in the template's order. */
export const SKILL_ORDER = ["Languages", "Frameworks/Libraries", "Database", "Tools/Platforms"] as const;

const rank = (category: string) => {
  const i = (SKILL_ORDER as readonly string[]).indexOf(category);
  return i < 0 ? SKILL_ORDER.length : i;
};

const lower = (s: string) => s.trim().toLowerCase();

/* ------------------------------------------------------------------ */
/* Bold                                                               */
/* ------------------------------------------------------------------ */

/** `**bold**` markers out. */
export function plain(text: string): string {
  return text.replace(/\*\*/g, "");
}

/** `Moved to **Kubernetes** with **Terraform**` → spans, bold flagged. Unpaired `**` stay text. */
export function boldSegments(text: string): { text: string; bold: boolean }[] {
  const out: { text: string; bold: boolean }[] = [];
  const re = /\*\*(.+?)\*\*/g;
  let at = 0;
  for (let m = re.exec(text); m; m = re.exec(text)) {
    if (m.index > at) out.push({ text: text.slice(at, m.index), bold: false });
    out.push({ text: m[1], bold: true });
    at = m.index + m[0].length;
  }
  if (at < text.length) out.push({ text: text.slice(at), bold: false });
  return out;
}

/** The bold spans of a bullet, in order. */
export function boldTerms(text: string): string[] {
  return boldSegments(text)
    .filter((s) => s.bold)
    .map((s) => s.text);
}

/* ------------------------------------------------------------------ */
/* The two documents                                                  */
/* ------------------------------------------------------------------ */

/** The whole bank as one page (the wipe's Original layer). */
export function originalDoc(view: WorkspaceView): ResumeDoc {
  const id = view.identity;
  const notes = view.notes;
  const bankIds = new Set(view.bank.bullets.map((b) => b.id));
  const bulletsOf = (noteId: string) =>
    (notes.find((n) => n.id === noteId)?.bullets ?? [])
      .filter((b) => b.verified)
      .map((b) => ({ id: b.id, text: b.text, noteId, bankId: bankIds.has(b.id) ? b.id : null }));

  const jobIds = new Set(id.experiences.map((e) => e.id));
  const experience: ResumeEntry[] = [
    ...id.experiences.map((e) => ({
      noteId: e.id,
      heading: e.company,
      sub: e.title,
      dates: e.dates,
      location: e.location,
      link: e.link,
      bullets: bulletsOf(e.id),
    })),
    // A job note the identity does not list yet still belongs to the bank.
    ...notes
      .filter((n) => n.kind === "job" && !jobIds.has(n.id))
      .map((n) => ({ noteId: n.id, heading: n.name, sub: n.role, dates: n.dates, location: "", link: n.link, bullets: bulletsOf(n.id) })),
  ];
  const projects: ResumeEntry[] = notes
    .filter((n) => n.kind === "project")
    .map((n) => ({ noteId: n.id, heading: n.name, sub: n.role, dates: n.dates, location: "", link: n.link, bullets: bulletsOf(n.id) }));

  const education: ResumeEducation[] = id.education.map((e, i) => ({
    school: e.school,
    degree: e.degree,
    dates: e.dates,
    location: e.location,
    coursework: i === 0 ? id.coursework : [],
  }));

  return {
    name: id.name,
    contact: [id.phone, id.email, id.website, id.linkedin, id.github].filter((c) => c.trim() !== ""),
    education,
    experience,
    projects,
    skills: skillLines(view.skills.filter((s) => s.confirmed)),
  };
}

/** Skills grouped by category, the template's groups first, each in the bank's order. */
export function skillLines(skills: Skill[]): SkillLine[] {
  const cats = [...new Set(skills.map((s) => s.category as string))].sort((a, b) => rank(a) - rank(b));
  return cats.map((category) => ({ category, items: skills.filter((s) => s.category === category).map((s) => s.name) }));
}

/** The category a posting keyword goes under: the bank's own skill (name or alias), else Tools/Platforms. */
export function categoryOf(keyword: string, skills: Skill[]): string {
  const k = lower(keyword);
  const hit = skills.find((s) => lower(s.name) === k || s.aliases.some((a) => lower(a) === k));
  return hit?.category ?? "Tools/Platforms";
}

/** The version with the overlay's keywords appended to the skills section (only there). */
export function withOverlay(doc: ResumeDoc, added: string[], skills: Skill[]): ResumeDoc {
  if (added.length === 0) return doc;
  const lines: SkillLine[] = doc.skills.map((l) => ({ category: l.category, items: [...l.items] }));
  for (const raw of added) {
    const kw = raw.trim();
    if (!kw) continue;
    const category = categoryOf(kw, skills);
    const line = lines.find((l) => l.category === category);
    if (line) {
      if (!line.items.some((i) => lower(i) === lower(kw))) line.items.push(kw);
    } else {
      const at = lines.findIndex((l) => rank(l.category) > rank(category));
      lines.splice(at < 0 ? lines.length : at, 0, { category, items: [kw] });
    }
  }
  return { ...doc, skills: lines };
}

/* ------------------------------------------------------------------ */
/* Rows and differences                                               */
/* ------------------------------------------------------------------ */

export type EntryHead = { heading: string; sub: string; dates: string; location: string };

/** What one row of the page holds on each side (`o` Original, `t` Tailored; absent = empty). */
export type PageRow =
  | { key: string; kind: "section"; title: string; o: boolean; t: boolean }
  | { key: string; kind: "entry"; o?: EntryHead; t?: EntryHead }
  | { key: string; kind: "bullet"; o?: string; t?: string }
  | { key: string; kind: "skills"; category: string; o?: string[]; t?: string[]; added: string[] };

/**
 * A numbered difference: `WAS` (null when there was nothing) and the reasons (`WHY`). `items`:
 * a folded run's left-out rows (`foldForPage`).
 */
export type Difference = { n: number; key: string; was: string | null; why: string[]; items?: string[] };

export type DiffRow = PageRow & { diff?: Difference };

export type ResumeDiff = { rows: DiffRow[]; differences: Difference[] };

export const WHY = {
  notAsked: "Not asked for",
  reordered: "Skills reordered",
  posting: "From the posting",
  boldTo: (k: string) => `Bold moved to ${k}`,
  boldMoved: "Bold moved",
  writtenFor: (k: string) => `Written for ${k}`,
} as const;

/**
 * Merge two keyed lists: the tailored order, with items only in the original placed just
 * before the first shared item that follows them there (the rest at the end).
 */
export function mergeKeyed<T>(original: T[], tailored: T[], key: (item: T) => string): { key: string; o?: T; t?: T }[] {
  const oKeys = original.map(key);
  const tKeys = new Set(tailored.map(key));
  const byKey = new Map(original.map((item, i) => [oKeys[i], item]));
  const out: { key: string; o?: T; t?: T }[] = [];
  const placed = new Set<string>();
  for (const t of tailored) {
    const k = key(t);
    const at = oKeys.indexOf(k);
    if (at >= 0) {
      for (let i = 0; i < at; i++) {
        const ok = oKeys[i];
        if (!tKeys.has(ok) && !placed.has(ok)) {
          placed.add(ok);
          out.push({ key: ok, o: original[i] });
        }
      }
    }
    out.push({ key: k, ...(byKey.has(k) ? { o: byKey.get(k) } : {}), t });
  }
  original.forEach((o, i) => {
    const ok = oKeys[i];
    if (!tKeys.has(ok) && !placed.has(ok)) out.push({ key: ok, o });
  });
  return out;
}

function pickKeyword(candidates: string[], keywords: string[]): string | undefined {
  const wanted = new Set(keywords.map(lower));
  return candidates.find((c) => wanted.has(lower(c))) ?? candidates[0];
}

/** Why a bullet only in the tailored version is there: the posting keyword it was written for. */
export function writtenFor(text: string, keywords: string[]): string {
  const bold = pickKeyword(boldTerms(text), keywords);
  if (bold) return WHY.writtenFor(bold);
  const body = lower(plain(text));
  const named = keywords.find((k) => k.trim() && body.includes(lower(k)));
  return WHY.writtenFor(named ?? "the posting");
}

/** Why a kept bullet differs: its bold moved, or its words were written for a keyword. */
export function bulletChange(was: string, now: string, keywords: string[]): string | null {
  if (plain(was) !== plain(now)) return writtenFor(now, keywords);
  const before = new Set(boldTerms(was).map(lower));
  const after = boldTerms(now);
  if (before.size === after.length && after.every((b) => before.has(lower(b)))) return null;
  const moved = pickKeyword(
    after.filter((b) => !before.has(lower(b))),
    keywords,
  );
  return moved ? WHY.boldTo(moved) : WHY.boldMoved;
}

const head = (e: ResumeEntry): EntryHead => ({ heading: e.heading, sub: e.sub, dates: e.dates, location: e.location });
const eduHead = (e: ResumeEducation): EntryHead => ({ heading: e.school, sub: e.degree, dates: e.dates, location: e.location });

export type DiffOptions = {
  /** The overlay's keywords (`ADDED FROM POSTING`), shown in the tailored skills. */
  added?: string[];
  /** The posting's keywords, to name what a bullet was written for. */
  keywords?: string[];
};

/** One page of rows for both layers, and the numbered differences in reading order. */
export function diffResume(original: ResumeDoc, tailored: ResumeDoc, opts: DiffOptions = {}): ResumeDiff {
  const keywords = opts.keywords ?? [];
  const added = new Set((opts.added ?? []).map(lower));
  const rows: DiffRow[] = [];
  const pending: { row: DiffRow; was: string | null; why: string[] }[] = [];
  const mark = (row: DiffRow, was: string | null, why: string[]) => {
    if (why.length > 0) pending.push({ row, was, why });
  };
  const section = (key: string, title: string, o: boolean, t: boolean) => {
    if (o || t) rows.push({ key: `s:${key}`, kind: "section", title, o, t });
  };

  // Education: the same facts on both sides, matched by school.
  section("edu", "Education", original.education.length > 0, tailored.education.length > 0);
  for (const m of mergeKeyed(original.education, tailored.education, (e) => lower(e.school))) {
    rows.push({ key: `edu:${m.key}`, kind: "entry", ...(m.o ? { o: eduHead(m.o) } : {}), ...(m.t ? { t: eduHead(m.t) } : {}) });
  }

  const entries = (kind: "exp" | "proj", title: string, o: ResumeEntry[], t: ResumeEntry[]) => {
    section(kind, title, o.length > 0, t.length > 0);
    for (const m of mergeKeyed(o, t, (e) => e.noteId)) {
      const entryKey = `${kind}:${m.key}`;
      const row: DiffRow = { key: entryKey, kind: "entry", ...(m.o ? { o: head(m.o) } : {}), ...(m.t ? { t: head(m.t) } : {}) };
      rows.push(row);
      const dropped = m.o && !m.t;
      // A whole entry left out carries one mark; its bullets carry none.
      if (dropped && m.o) mark(row, m.o.heading, [WHY.notAsked]);

      const oBullets = m.o?.bullets ?? [];
      const oIds = new Set(oBullets.map((b) => b.id));
      // A tailored bullet is the original one with the same id, else the one its bank id names.
      const tBullets = (m.t?.bullets ?? []).map((b) => ({
        ...b,
        id: oIds.has(b.id) ? b.id : b.bankId && oIds.has(b.bankId) ? b.bankId : b.id,
      }));
      for (const b of mergeKeyed(oBullets, tBullets, (x) => x.id)) {
        const brow: DiffRow = {
          key: `b:${entryKey}:${b.key}`,
          kind: "bullet",
          ...(b.o ? { o: b.o.text } : {}),
          ...(b.t ? { t: b.t.text } : {}),
        };
        rows.push(brow);
        if (b.o && !b.t && !dropped) mark(brow, b.o.text, [WHY.notAsked]);
        else if (!b.o && b.t) mark(brow, null, [writtenFor(b.t.text, keywords)]);
        else if (b.o && b.t) {
          const why = bulletChange(b.o.text, b.t.text, keywords);
          if (why) mark(brow, b.o.text, [why]);
        }
      }
    }
  };
  entries("exp", "Experience", original.experience, tailored.experience);
  entries("proj", "Projects", original.projects, tailored.projects);

  // Skills: one row per group.
  section("skills", "Skills", original.skills.length > 0, tailored.skills.length > 0);
  const oLines = [...original.skills].sort((a, b) => rank(a.category) - rank(b.category));
  for (const m of mergeKeyed(oLines, tailored.skills, (l) => l.category)) {
    const tItems = m.t?.items ?? [];
    const rowAdded = tItems.filter((i) => added.has(lower(i)));
    const row: DiffRow = {
      key: `k:${m.key}`,
      kind: "skills",
      category: m.key,
      ...(m.o ? { o: m.o.items } : {}),
      ...(m.t ? { t: tItems } : {}),
      added: rowAdded,
    };
    rows.push(row);
    const was = m.o ? m.o.items.join(", ") : null;
    if (m.o && !m.t) {
      mark(row, was, [WHY.notAsked]);
      continue;
    }
    const why: string[] = [];
    if (m.o && m.t) {
      const oSet = new Set(m.o.items.map(lower));
      const tOwn = tItems.filter((i) => !added.has(lower(i)) && oSet.has(lower(i))).map(lower);
      const tSet = new Set(tOwn);
      const oCommon = m.o.items.map(lower).filter((i) => tSet.has(i));
      if (oCommon.join("\u0000") !== tOwn.join("\u0000")) why.push(WHY.reordered);
    }
    if (rowAdded.length > 0) why.push(WHY.posting);
    mark(row, why.length > 0 ? was : null, why);
  }

  const differences: Difference[] = pending.map((p, i) => {
    const d: Difference = { n: i + 1, key: p.row.key, was: p.was, why: p.why };
    p.row.diff = d;
    return d;
  });
  return { rows, differences };
}

/* ------------------------------------------------------------------ */
/* The page as drawn: dropped runs folded                             */
/* ------------------------------------------------------------------ */

/** A run of rows the version left out, drawn on the tailored page as one thin marker row. */
export type DroppedRow = { key: string; kind: "dropped"; items: string[]; diff: Difference };

export type TailoredRow = DiffRow | DroppedRow;

export type PageModel = {
  /** The Original layer: every row the bank holds, in page order. */
  original: DiffRow[];
  /** The Tailored layer (and the markers): what the version holds, each left-out run as one row. */
  tailored: TailoredRow[];
  /** Numbered in the tailored page's reading order; a folded run is one. */
  differences: Difference[];
  /** Original rows that differ from the version (washed on the Original layer). */
  changed: Set<string>;
};

/** Holds something on the Original side only. */
function originalOnly(row: DiffRow): boolean {
  switch (row.kind) {
    case "section":
      return row.o && !row.t;
    case "entry":
      return !!row.o && !row.t;
    case "bullet":
      return row.o !== undefined && row.t === undefined;
    case "skills":
      return !!row.o && !row.t;
  }
}

function hasOriginal(row: DiffRow): boolean {
  return row.kind === "section" ? row.o : row.kind === "bullet" ? row.o !== undefined : !!row.o;
}

/** What the run's note lists for one left-out row (`null`: nothing to list, a heading). */
function droppedItem(row: DiffRow): string | null {
  switch (row.kind) {
    case "section":
      return null;
    case "entry":
      return row.o ? row.o.heading : null;
    case "bullet":
      return row.o !== undefined ? plain(row.o) : null;
    case "skills":
      return row.o ? `${row.category}: ${row.o.join(", ")}` : null;
  }
}

/**
 * The page the sheet draws. The Tailored side reads like the PDF: each run of rows the version
 * left out (bullets, a whole entry, a skills line) becomes one row, numbered once, whose note
 * lists them (`3 NOT ASKED FOR`). The Original side keeps every row it has.
 */
export function foldForPage(diff: ResumeDiff): PageModel {
  const changed = new Set<string>();
  const tailored: TailoredRow[] = [];
  const differences: Difference[] = [];
  const number = (d: Omit<Difference, "n">): Difference => {
    const out = { ...d, n: differences.length + 1 };
    differences.push(out);
    return out;
  };

  let run: DiffRow[] = [];
  const flush = () => {
    if (run.length === 0) return;
    const items = run.map(droppedItem).filter((i): i is string => i !== null);
    for (const r of run) changed.add(r.key);
    if (items.length > 0) {
      const key = `drop:${run[0].key}`;
      tailored.push({ key, kind: "dropped", items, diff: number({ key, was: null, why: [WHY.notAsked], items }) });
    }
    run = [];
  };

  for (const row of diff.rows) {
    if (originalOnly(row)) {
      run.push(row);
      continue;
    }
    flush();
    if (row.diff) {
      if (hasOriginal(row)) changed.add(row.key);
      const { key, was, why } = row.diff;
      tailored.push({ ...row, diff: number({ key, was, why }) });
    } else {
      tailored.push(row);
    }
  }
  flush();

  return { original: diff.rows.filter(hasOriginal), tailored, differences, changed };
}
