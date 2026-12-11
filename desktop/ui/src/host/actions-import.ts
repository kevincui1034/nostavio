// Round 5 actions: "Bring your work in" (`plans/nostavio-round5-build.md` §2.1, §2.3, §2.5).
// One function per host call, in their own file so the areas do not meet in actions.ts. Long
// ones run through `runLong` with the task names in `LONG_IMPORT` (`useLong(...)`).
// Owner after the foundation: area E (the window); add here, do not move.

import { toBase64 } from "./bytes";
import type { BankSnapshot, ColumnMap, FoundImport, ImportApplied, ImportBatch, ImportReview, ImportSource, PastApplication } from "./gen";
import { getTransport, runLong, setState } from "./store";

const t = () => getTransport();

/** Long-running import tasks (`useLong(LONG_IMPORT.read("resume"))`). */
export const LONG_IMPORT = {
  /** One `import.read` per source kind (several sources can read at once). */
  read: (kind: ImportSource["kind"]) => `import:read:${kind}`,
  withAi: "import:ai",
  findProjects: "import:projects",
  github: "import:github",
  draft: "import:draft",
} as const;

/** Read a source on the host PC with the rules (a file by its host path, or a notes folder). */
export function readSource(source: ImportSource, path: string | null, columns: ColumnMap | null = null): Promise<ImportBatch | undefined> {
  return runLong(LONG_IMPORT.read(source.kind), () => t().call("import.read", { source, path, upload: null, columns }));
}

/** Read a file the window holds (a drop, or on another PC: the only way), by its bytes. */
export function readUpload(source: ImportSource, bytes: Uint8Array, columns: ColumnMap | null = null): Promise<ImportBatch | undefined> {
  return runLong(LONG_IMPORT.read(source.kind), () => t().call("import.read", { source, path: null, upload: toBase64(bytes), columns }));
}

/**
 * One source read with the rules, by host path or by bytes, without the one-per-kind long-call
 * lock (the import screen reads several résumés at once and shows each row's own progress).
 */
export function readOne(source: ImportSource, from: { path: string } | { bytes: Uint8Array }, columns: ColumnMap | null = null): Promise<ImportBatch> {
  const where = "path" in from ? { path: from.path, upload: null } : { path: null, upload: toBase64(from.bytes) };
  return t().call("import.read", { source, ...where, columns });
}

/**
 * `Read with AI` for one row (its own progress). `confirm`: the person said yes to this
 * run (AI USE asks first); without it the host refuses an asking gate with `conflict`.
 */
export function readOneWithAi(file: string, from: { path: string } | { bytes: Uint8Array }, confirm: boolean): Promise<ImportBatch> {
  const where = "path" in from ? { path: from.path, upload: null } : { path: null, upload: toBase64(from.bytes) };
  return t().call("import.read_with_ai", { file, ...where, confirm });
}

/** Draft bullets for the import screen (its own progress; the host's refusal comes back as is). */
export async function draftBulletsNow(noteIds: string[], confirm: boolean): Promise<BankSnapshot> {
  const bank = await t().call("import.draft_bullets", { noteIds, confirm });
  setState({ bank: { status: "ready", value: bank } });
  return bank;
}

/** `Find my projects` for the import screen's row (its own progress). */
export function findProjectsNow(): Promise<ImportBatch> {
  return t().call("import.find_projects", {});
}

/**
 * `Stop` on that row: the host's scan stops between folders and answers `findProjectsNow` with
 * what it found so far (and says what it left out).
 */
export async function stopFindProjects(): Promise<void> {
  await t().call("import.stop_find", {});
}

/** A GitHub user's repositories for the import screen's row (its own progress). */
export function readGithubNow(user: string, includePrivate = false): Promise<ImportBatch> {
  return t().call("import.github", { user, private: includePrivate });
}

/** Web view: the GitHub projects the host found on connect, handed over once. */
export function takeFoundNow(): Promise<FoundImport[]> {
  return t().call("import.take_found", {});
}

/** `Read with AI`: the résumé fallback (one run, behind AI USE). */
export function readWithAi(file: string, from: { path: string } | { bytes: Uint8Array }, confirm = false): Promise<ImportBatch | undefined> {
  const where = "path" in from ? { path: from.path, upload: null } : { path: null, upload: toBase64(from.bytes) };
  return runLong(LONG_IMPORT.withAi, () => t().call("import.read_with_ai", { file, ...where, confirm }));
}

/** Merge batches against the bank into one review list. */
export function reviewBatches(batches: ImportBatch[]): Promise<ImportReview> {
  return t().call("import.review", { batches });
}

/**
 * Apply the review's selected rows. The host's answer is the bank after, the note each applied
 * job or project row landed in, and whether anything changed: the bank goes into the store from
 * the answer at once (an apply that changed nothing raises no `bank.updated`, so nothing waits
 * for one).
 */
export async function applyReview(review: ImportReview): Promise<ImportApplied> {
  const applied = await t().call("import.apply", { review });
  const { notes: _notes, changed, ...bank } = applied;
  setState({ bank: { status: "ready", value: bank } });
  if (changed && review.rows.some((r) => r.selected && r.item.kind === "application")) void listHistory();
  return applied;
}

/** `Find my projects` (host PC only), by the stored scan rules. */
export function findProjects(): Promise<ImportBatch | undefined> {
  return runLong(LONG_IMPORT.findProjects, () => t().call("import.find_projects", {}));
}

/** A GitHub user's repositories (`includePrivate`: through the PC's signed-in `gh`). */
export function readGithub(user: string, includePrivate = false): Promise<ImportBatch | undefined> {
  return runLong(LONG_IMPORT.github, () => t().call("import.github", { user, private: includePrivate }));
}

/** `Draft bullets` / `Draft for all ticked`: one batched run over these notes' fact cards. */
export async function draftBullets(noteIds: string[], confirm = false): Promise<BankSnapshot | undefined> {
  const bank = await runLong(LONG_IMPORT.draft, () => t().call("import.draft_bullets", { noteIds, confirm }));
  if (bank) setState({ bank: { status: "ready", value: bank } });
  return bank;
}

export async function listHistory(): Promise<PastApplication[]> {
  const rows = await t().call("history.list", {});
  setState({ history: { status: "ready", value: rows } });
  return rows;
}

export async function removeHistory(id: string): Promise<void> {
  await t().call("history.remove", { id });
  setState((s) => (s.history.status === "ready" ? { history: { status: "ready", value: s.history.value.filter((h) => h.id !== id) } } : {}));
}
