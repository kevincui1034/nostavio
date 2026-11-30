// Fictional shapes for the import tests (never imported by the app).

import type { FactCard, FoundEntry, ImportBatch, ImportReview, ImportSource, ReviewItem, ReviewRow } from "../host/gen";

export const entry = (e: Partial<FoundEntry> & Pick<FoundEntry, "kind" | "name">): FoundEntry => ({
  role: "",
  summary: "",
  dates: "",
  location: "",
  link: "",
  bullets: [],
  skills: [],
  facts: null,
  confidence: 90,
  ...e,
});

export const bullet = (text: string) => ({ text, origin: { kind: "user" as const } });

export function card(c: Partial<FactCard> = {}): FactCard {
  return {
    languages: [],
    stack: [],
    files: 0,
    lines: 0,
    firstChange: null,
    lastChange: null,
    commits: null,
    yourShare: null,
    readmeTitle: null,
    readmeLine: null,
    manifests: [],
    remote: null,
    folder: null,
    ...c,
  };
}

export function batchOf(source: ImportSource, patch: Partial<ImportBatch> = {}): ImportBatch {
  return {
    source,
    identity: [],
    entries: [],
    skills: [],
    applications: [],
    answers: [],
    coverPoints: [],
    voice: null,
    notImported: [],
    reader: { reader: "resume", score: 91, unplaced: [], poor: false },
    columns: null,
    ...patch,
  };
}

let n = 0;

export function rowOf(item: ReviewItem, patch: Partial<ReviewRow> = {}): ReviewRow {
  const state = patch.state ?? "new";
  return {
    id: `row-${++n}`,
    group: item.kind === "fact" || item.kind === "answer" || item.kind === "voice" ? "you" : item.kind === "entry" || item.kind === "coverPoint" ? "work" : item.kind === "skill" ? "skills" : "applications",
    state,
    selected: state === "new" || state === "adds",
    item,
    heldId: null,
    adds: [],
    conflicts: [],
    sources: ["cv.pdf"],
    foundIn: [{ kind: "resume", file: "cv.pdf" }],
    sensitive: false,
    ...patch,
  };
}

export function reviewOf(rows: ReviewRow[], patch: Partial<ImportReview> = {}): ImportReview {
  return { rows, notImported: [], readers: [{ reader: "resume", score: 91, unplaced: [], poor: false }], sources: [{ kind: "resume", file: "cv.pdf" }], ...patch };
}
