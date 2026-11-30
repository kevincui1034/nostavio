// Settings › RULES, pure (round 5, area E; `plans/nostavio-round5-build.md` §2.2): what each of
// the import's tables holds and decides, the user's additions and removals over the built-in
// entries (`TableEdits`), search, the window of rows drawn for a long table, and the check a
// rules file must pass before it reaches the host. No React; tested in import-rules.logic.test.ts.

import type { Ecosystem, EffectiveRules, ResumeSection, RuleSet, RuleTable, ScanRules, Seniority, TableEdits } from "../host/gen";

/** The rules file's version (the host's `RULES_VERSION`): `rules.export` writes it, `rules.import` takes it. */
export const RULES_FILE_VERSION = 1;

/** The import's tables (round 7's answer tables are on Settings › Applying, not here). */
export type TableKey = Exclude<RuleTable, "scan" | AnswerTable>;
/** Round 7: the direct answers' rules, carried through a rules file as they are. */
export type AnswerTable = "answerKinds" | "willingnessTopics" | "answerSimilarity";
export const ANSWER_TABLES: readonly AnswerTable[] = ["answerKinds", "willingnessTopics", "answerSimilarity"];
export type EntryOf<K extends TableKey> = RuleSet[K] extends TableEdits<infer T> ? T : never;

/** One field of an entry, as the add form asks for it. */
export type FieldSpec = { name: string; label: string; placeholder: string; options?: readonly { value: string; label: string }[] };

export type TableSpec<K extends TableKey> = {
  key: K;
  title: string;
  /** One quiet line: what the table decides. */
  decides: string;
  /** The add form's fields, in order. */
  fields: readonly FieldSpec[];
  /** An entry from the form's values; `null` with a field empty. */
  make: (v: Record<string, string>) => EntryOf<K> | null;
  /** The entry in words, for a chip or a row. */
  text: (e: EntryOf<K>) => string;
  /** Identity, case-blind (`Go` and `go` are one skill word). */
  idOf: (e: EntryOf<K>) => string;
};

export const ECOSYSTEMS: readonly Ecosystem[] = ["npm", "pypi", "crates", "go", "maven", "nuget", "rubygems", "pub", "composer", "hex"];
export const LEVELS: readonly Seniority[] = ["intern", "entry", "mid", "senior", "staff", "principal", "manager", "director", "executive"];
export const SECTIONS: readonly ResumeSection[] = ["contact", "summary", "experience", "education", "projects", "skills", "certifications", "languages", "other"];

const opts = (xs: readonly string[]) => xs.map((x) => ({ value: x, label: x.toUpperCase() }));
const clean = (s: string | undefined) => (s ?? "").trim().replace(/\s+/g, " ");
const low = (s: string) => s.trim().toLowerCase();

const word = <K extends "skillWords" | "topics" | "dateFormats">(key: K, title: string, decides: string, label: string, placeholder: string): TableSpec<K> => ({
  key,
  title,
  decides,
  fields: [{ name: "value", label, placeholder }],
  make: (v) => (clean(v.value) ? (clean(v.value) as EntryOf<K>) : null),
  text: (e) => e as string,
  idOf: (e) => low(e as string),
});

export const TABLE_SPECS: { [K in TableKey]: TableSpec<K> } = {
  skillWords: word("skillWords", "SKILL WORDS", "Words read as skills", "Skill", "Phlebotomy"),
  aliases: {
    key: "aliases",
    title: "ALIASES",
    decides: "Other names for one skill",
    fields: [
      { name: "alias", label: "Alias", placeholder: "Postgres" },
      { name: "skill", label: "Skill", placeholder: "PostgreSQL" },
    ],
    make: (v) => (clean(v.alias) && clean(v.skill) ? { alias: clean(v.alias), skill: clean(v.skill) } : null),
    text: (e) => `${e.alias} → ${e.skill}`,
    idOf: (e) => `${low(e.alias)}→${low(e.skill)}`,
  },
  topics: word("topics", "TOPICS", "What a project is about", "Topic", "Grid data"),
  dependencySkills: {
    key: "dependencySkills",
    title: "DEPENDENCY SKILLS",
    decides: "A project's packages, as skills",
    fields: [
      { name: "ecosystem", label: "Ecosystem", placeholder: "npm", options: opts(ECOSYSTEMS) },
      { name: "pattern", label: "Package", placeholder: "@tanstack/*" },
      { name: "skill", label: "Skill", placeholder: "TanStack" },
    ],
    make: (v) =>
      ECOSYSTEMS.includes(v.ecosystem as Ecosystem) && clean(v.pattern) && clean(v.skill)
        ? { ecosystem: v.ecosystem as Ecosystem, pattern: clean(v.pattern), skill: clean(v.skill) }
        : null,
    text: (e) => `${e.pattern} → ${e.skill}`,
    idOf: (e) => `${e.ecosystem}:${low(e.pattern)}→${low(e.skill)}`,
  },
  markerSkills: {
    key: "markerSkills",
    title: "MARKER FILES",
    decides: "Files and folders that name a skill",
    fields: [
      { name: "marker", label: "File or folder", placeholder: "*.tf" },
      { name: "skill", label: "Skill", placeholder: "Terraform" },
    ],
    make: (v) => (clean(v.marker) && clean(v.skill) ? { marker: clean(v.marker), skill: clean(v.skill) } : null),
    text: (e) => `${e.marker} → ${e.skill}`,
    idOf: (e) => `${low(e.marker)}→${low(e.skill)}`,
  },
  levelWords: {
    key: "levelWords",
    title: "LEVEL WORDS",
    decides: "Title words that set a level",
    fields: [
      { name: "word", label: "Word", placeholder: "Lead" },
      { name: "level", label: "Level", placeholder: "senior", options: opts(LEVELS) },
    ],
    make: (v) => (clean(v.word) && LEVELS.includes(v.level as Seniority) ? { word: clean(v.word), level: v.level as Seniority } : null),
    text: (e) => `${e.word} → ${e.level.toUpperCase()}`,
    idOf: (e) => `${low(e.word)}→${e.level}`,
  },
  resumeHeadings: {
    key: "resumeHeadings",
    title: "RESUME HEADINGS",
    decides: "Headings that start a section",
    fields: [
      { name: "word", label: "Heading", placeholder: "Clinical rotations" },
      { name: "section", label: "Section", placeholder: "experience", options: opts(SECTIONS) },
    ],
    make: (v) => (clean(v.word) && SECTIONS.includes(v.section as ResumeSection) ? { word: clean(v.word), section: v.section as ResumeSection } : null),
    text: (e) => `${e.word} → ${e.section.toUpperCase()}`,
    idOf: (e) => `${low(e.word)}→${e.section}`,
  },
  dateFormats: word("dateFormats", "DATE FORMATS", "How dates on a résumé read", "Format", "MMM 'YY"),
};

export const TABLE_KEYS: readonly TableKey[] = ["skillWords", "aliases", "topics", "dependencySkills", "markerSkills", "levelWords", "resumeHeadings", "dateFormats"];

/* ------------------------------------------------------------------ */
/* Edits                                                               */
/* ------------------------------------------------------------------ */

const editsOf = <K extends TableKey>(set: RuleSet, k: K) => set[k] as unknown as TableEdits<EntryOf<K>>;
const withEdits = <K extends TableKey>(set: RuleSet, k: K, e: TableEdits<EntryOf<K>>): RuleSet => ({ ...set, [k]: e });
const has = <K extends TableKey>(k: K, list: readonly EntryOf<K>[], e: EntryOf<K>) => list.some((x) => TABLE_SPECS[k].idOf(x) === TABLE_SPECS[k].idOf(e));

export type EditResult = { set: RuleSet; refused: string | null };

/**
 * Add an entry: a removed built-in one comes back; one already in force (built in or added) is
 * refused with the reason.
 */
export function addEntry<K extends TableKey>(set: RuleSet, builtin: EffectiveRules, k: K, e: EntryOf<K>): EditResult {
  const ed = editsOf(set, k);
  const base = builtin[k] as unknown as EntryOf<K>[];
  const spec = TABLE_SPECS[k];
  if (has(k, ed.remove, e)) return { set: withEdits(set, k, { add: ed.add, remove: ed.remove.filter((x) => spec.idOf(x) !== spec.idOf(e)) }), refused: null };
  if (has(k, base, e)) return { set, refused: "Already built in" };
  if (has(k, ed.add, e)) return { set, refused: "Already added" };
  return { set: withEdits(set, k, { add: [...ed.add, e], remove: ed.remove }), refused: null };
}

/** Remove an entry: one of the user's goes; a built-in one is recorded as removed. */
export function removeEntry<K extends TableKey>(set: RuleSet, builtin: EffectiveRules, k: K, e: EntryOf<K>): RuleSet {
  const ed = editsOf(set, k);
  const spec = TABLE_SPECS[k];
  if (has(k, ed.add, e)) return withEdits(set, k, { add: ed.add.filter((x) => spec.idOf(x) !== spec.idOf(e)), remove: ed.remove });
  const base = builtin[k] as unknown as EntryOf<K>[];
  if (has(k, base, e) && !has(k, ed.remove, e)) return withEdits(set, k, { add: ed.add, remove: [...ed.remove, e] });
  return set;
}

/** A removed built-in entry back in force. */
export function putBack<K extends TableKey>(set: RuleSet, k: K, e: EntryOf<K>): RuleSet {
  const ed = editsOf(set, k);
  const spec = TABLE_SPECS[k];
  return withEdits(set, k, { add: ed.add, remove: ed.remove.filter((x) => spec.idOf(x) !== spec.idOf(e)) });
}

/** One table back to the built-in one (the host's `rules.reset`, for showing at once). */
export function resetTable(set: RuleSet, k: RuleTable): RuleSet {
  if (k === "scan") return { ...set, scan: null };
  if (k === "answerSimilarity") return { ...set, answerSimilarity: undefined };
  if (k === "answerKinds" || k === "willingnessTopics") return { ...set, [k]: { add: [], remove: [] } };
  return withEdits(set, k, { add: [], remove: [] });
}

/** How many differences a table holds. */
export function editCount(set: RuleSet, k: TableKey): { added: number; removed: number } {
  const ed = editsOf(set, k);
  return { added: ed.add.length, removed: ed.remove.length };
}

/** Whether the set holds any difference at all. */
export function anyEdits(set: RuleSet): boolean {
  return set.scan !== null || TABLE_KEYS.some((k) => {
    const c = editCount(set, k);
    return c.added + c.removed > 0;
  });
}

/** The tables `Reset all` names: from another PC every table but `scan` (the host refuses `[]` there). */
export function resetAllTables(remote: boolean): RuleTable[] {
  // Round 7: the answer tables live on Settings › Applying and are not reset from here.
  return remote ? [...TABLE_KEYS] : [...TABLE_KEYS, "scan"];
}

/* ------------------------------------------------------------------ */
/* The list drawn for a table                                          */
/* ------------------------------------------------------------------ */

export type ListRow<K extends TableKey> = { entry: EntryOf<K>; text: string; mine: boolean; removed: boolean };

/**
 * Every entry of a table as one list: built-in ones (removed ones kept, marked) then the user's
 * additions; each with its text, lower-cased once so search is a plain scan.
 */
export function listRows<K extends TableKey>(set: RuleSet, builtin: EffectiveRules, k: K): ListRow<K>[] {
  const spec = TABLE_SPECS[k];
  const ed = editsOf(set, k);
  const removed = new Set(ed.remove.map(spec.idOf));
  const base = (builtin[k] as unknown as EntryOf<K>[]).map((entry) => ({ entry, text: rowText(k, entry), mine: false, removed: removed.has(spec.idOf(entry)) }));
  return [...base, ...ed.add.map((entry) => ({ entry, text: rowText(k, entry), mine: true, removed: false }))];
}

/** What search matches against: the words shown plus the ecosystem, lower case. */
function rowText<K extends TableKey>(k: K, e: EntryOf<K>): string {
  const t = TABLE_SPECS[k].text(e);
  return (k === "dependencySkills" ? `${(e as EntryOf<"dependencySkills">).ecosystem} ${t}` : t).toLowerCase();
}

/** The rows whose text holds every word of the query (case-blind); all of them for an empty query. */
export function searchRows<R extends { text: string }>(rows: readonly R[], query: string): R[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [...rows];
  return rows.filter((r) => words.every((w) => r.text.includes(w)));
}

/** Fixed row height of a long table's list, and the most rows drawn without a window. */
export const ROW_H = 36;
export const LIST_H = 288;
export const OVERSCAN = 6;

/** Which rows a scrolled list draws, and the space standing in for the rest. */
export function windowOf(total: number, scrollTop: number, rowH = ROW_H, viewH = LIST_H, overscan = OVERSCAN): { start: number; end: number; before: number; after: number } {
  const first = Math.max(0, Math.floor(scrollTop / rowH) - overscan);
  const last = Math.min(total, Math.ceil((scrollTop + viewH) / rowH) + overscan);
  const start = Math.min(first, total);
  const end = Math.max(start, last);
  return { start, end, before: start * rowH, after: (total - end) * rowH };
}

/* ------------------------------------------------------------------ */
/* WHERE TO LOOK                                                       */
/* ------------------------------------------------------------------ */

export const DEPTH = { min: 1, max: 4 } as const;

/** A folder added to the scan list (no doubles, case-blind as Windows paths are). */
export function addFolder(scan: ScanRules, path: string): ScanRules {
  const p = path.trim();
  if (!p || scan.folders.some((f) => f.toLowerCase() === p.toLowerCase())) return scan;
  return { ...scan, folders: [...scan.folders, p] };
}

export function removeFolder(scan: ScanRules, path: string): ScanRules {
  return { ...scan, folders: scan.folders.filter((f) => f !== path) };
}

/* ------------------------------------------------------------------ */
/* A rules file                                                        */
/* ------------------------------------------------------------------ */

export type FileCheck = { ok: true; set: RuleSet } | { ok: false; reason: string };

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const isStr = (v: unknown): v is string => typeof v === "string";

const ENTRY_CHECK: { [K in TableKey]: (v: unknown) => boolean } = {
  skillWords: isStr,
  topics: isStr,
  dateFormats: isStr,
  aliases: (v) => isObj(v) && isStr(v.alias) && isStr(v.skill),
  dependencySkills: (v) => isObj(v) && ECOSYSTEMS.includes(v.ecosystem as Ecosystem) && isStr(v.pattern) && isStr(v.skill),
  markerSkills: (v) => isObj(v) && isStr(v.marker) && isStr(v.skill),
  levelWords: (v) => isObj(v) && isStr(v.word) && LEVELS.includes(v.level as Seniority),
  resumeHeadings: (v) => isObj(v) && isStr(v.word) && SECTIONS.includes(v.section as ResumeSection),
};

const KNOWN = new Set<string>([...TABLE_KEYS, "scan", ...ANSWER_TABLES]);

/**
 * The text of a rules file, checked before it is sent: JSON, an object of the tables
 * (`{ add, remove }` each, entries of the table's shape) and an optional `scan`. Missing tables
 * are empty. The reason is one short line.
 */
export function checkRulesFile(text: string): FileCheck {
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch {
    return { ok: false, reason: "Not a JSON file" };
  }
  if (!isObj(data)) return { ok: false, reason: "Not a rules file" };
  // The host's rules document (`rules.export`): `{ nostavio: "rules", version, rules }`.
  if ("nostavio" in data) {
    if (data.nostavio !== "rules" || typeof data.version !== "number" || !isObj(data.rules)) return { ok: false, reason: "Not a rules file" };
    if (data.version > RULES_FILE_VERSION) return { ok: false, reason: "From a newer version of the app" };
    data = data.rules;
    if (!isObj(data)) return { ok: false, reason: "Not a rules file" };
  }
  const keys = Object.keys(data);
  if (keys.length === 0 || !keys.some((k) => KNOWN.has(k))) return { ok: false, reason: "Not a rules file" };
  const unknown = keys.find((k) => !KNOWN.has(k));
  if (unknown) return { ok: false, reason: `Unknown table: ${unknown}` };
  const set = emptySet();
  for (const k of TABLE_KEYS) {
    const t = data[k];
    if (t === undefined) continue;
    if (!isObj(t) || !Array.isArray(t.add) || !Array.isArray(t.remove)) return { ok: false, reason: `${TABLE_SPECS[k].title}: not a table` };
    const bad = [...t.add, ...t.remove].find((e) => !ENTRY_CHECK[k](e));
    if (bad !== undefined) return { ok: false, reason: `${TABLE_SPECS[k].title}: an entry does not read` };
    (set as Record<TableKey, unknown>)[k] = { add: t.add, remove: t.remove };
  }
  // Round 7: the answer tables, checked for their shape only (the host validates the rest).
  for (const k of ["answerKinds", "willingnessTopics"] as const) {
    const t = data[k];
    if (t === undefined) continue;
    if (!isObj(t) || !Array.isArray(t.add) || !Array.isArray(t.remove) || ![...t.add, ...t.remove].every(isObj)) {
      return { ok: false, reason: k === "answerKinds" ? "QUESTION KINDS: not a table" : "WILLINGNESS TOPICS: not a table" };
    }
    (set as Record<string, unknown>)[k] = { add: t.add, remove: t.remove };
  }
  const similarity = data.answerSimilarity;
  if (similarity !== undefined && similarity !== null) {
    if (typeof similarity !== "number" || !Number.isInteger(similarity)) return { ok: false, reason: "SIMILARITY does not read" };
    set.answerSimilarity = similarity;
  }
  const scan = data.scan;
  if (scan !== undefined && scan !== null) {
    if (
      !isObj(scan) ||
      (scan.mode !== "usualPlaces" && scan.mode !== "pickedFolders") ||
      !Array.isArray(scan.folders) ||
      !scan.folders.every(isStr) ||
      typeof scan.depth !== "number" ||
      !Number.isInteger(scan.depth) ||
      scan.depth < DEPTH.min ||
      scan.depth > DEPTH.max ||
      !Array.isArray(scan.skip) ||
      !scan.skip.every(isStr)
    ) {
      return { ok: false, reason: "WHERE TO LOOK does not read" };
    }
    set.scan = { mode: scan.mode, folders: scan.folders, depth: scan.depth, skip: scan.skip };
  }
  return { ok: true, set };
}

export function emptySet(): RuleSet {
  return {
    skillWords: { add: [], remove: [] },
    aliases: { add: [], remove: [] },
    topics: { add: [], remove: [] },
    dependencySkills: { add: [], remove: [] },
    markerSkills: { add: [], remove: [] },
    levelWords: { add: [], remove: [] },
    resumeHeadings: { add: [], remove: [] },
    dateFormats: { add: [], remove: [] },
    scan: null,
  };
}
