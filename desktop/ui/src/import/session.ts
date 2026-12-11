// "Bring your work in"'s state for the window's life (round 5, area E): the sources read, the
// found projects and their ticks, the answer to `Do you have code projects?`, the review being
// decided and what the last apply added. Held outside the view (an external store), so leaving
// the screen, or first run's pass turning, and coming back keeps everything.
//
// The flows that call the host live here too (each one host call, through host/actions-import):
// reading files and folders, `Find my projects`, GitHub, `Read with AI`, the review, the
// apply and the bullet drafts after it.

import { useSyncExternalStore } from "react";
import { draftBulletsNow, findProjectsNow, stopFindProjects, readGithubNow, readOne, readOneWithAi, reviewBatches, applyReview, takeFoundNow } from "../host/actions-import";
import type { AppliedNote, ColumnMap, FoundImport, ImportApplied, ImportBatch } from "../host/gen";
import { onHostEvent, onRefreshAll } from "../host/store";
import { nowMs } from "../host/time";
import { asHostError } from "../host/transport";
import { noticeFailure } from "../host/notice";
import { familiesOf, type FamilyKey } from "../boarding/roles";
import { baseName, kindOf, sourceFor } from "./kinds";
import { NO_PROJECTS, projectsReducer, withTicked, type ProjectsAction, type ProjectsState } from "./projects";
import { applyPayload, appliedParts, draftsFor, rebase, reviewReducer, type ReviewAction, type ReviewModel } from "./review";
import { readBatches, sourcesReducer, type SourceRow, type SourcesAction, type Via } from "./sources";

export type Phase = "gather" | "review" | "applied";

export type Applied = {
  parts: string[];
  /** Bullet drafts for the projects just added (`Draft bullets` queued, or Automatic). */
  drafting: "none" | "running" | "done" | "failed";
  draftFor: number;
  draftReason: string | null;
  /** When the drafts started (window clock, ms). */
  draftAt: number;
};

/** A held project's drafts asked from the review (the note exists, so they run at once). */
export type HeldDraft = { state: "running"; at: number } | { state: "done"; count: number } | { state: "failed"; reason: string };

export type ImportSession = {
  sources: SourceRow[];
  projects: ProjectsState;
  /** The person's answer to `Do you have code projects?`; `null` until they answer. */
  coder: boolean | null;
  /** The answer the résumé's role family suggests; `null` until a résumé is read. */
  suggested: boolean | null;
  phase: Phase;
  review: ReviewModel | null;
  reviewing: boolean;
  reviewError: string | null;
  applying: boolean;
  applyError: string | null;
  /** When the review or the apply in flight started (window clock, ms). */
  since: number;
  applied: Applied | null;
  held: Record<string, HeldDraft>;
  /** One line from the drop area (`DROPPED FILES CANNOT BE UPLOADED`), until the next drop. */
  note: string | null;
  /** Web view: the review's headline when the host found projects by itself
   *  (`Projects found on GitHub for juno-marsh`), until the next apply or a fresh screen. */
  found: string | null;
  /** Security round (H7): where that GitHub name came from, one plain sentence the review shows
   *  quietly under its headline (`FoundImport.from`; empty in batches kept from before). */
  foundFrom: string | null;
};

const FRESH: ImportSession = {
  sources: [],
  projects: NO_PROJECTS,
  coder: null,
  suggested: null,
  phase: "gather",
  review: null,
  reviewing: false,
  reviewError: null,
  applying: false,
  applyError: null,
  since: 0,
  applied: null,
  held: {},
  note: null,
  found: null,
  foundFrom: null,
};

let state: ImportSession = FRESH;
const listeners = new Set<() => void>();

export function getSession(): ImportSession {
  return state;
}

function set(patch: Partial<ImportSession> | ((s: ImportSession) => Partial<ImportSession>)): void {
  const p = typeof patch === "function" ? patch(state) : patch;
  state = { ...state, ...p };
  listeners.forEach((fn) => fn());
}

export function useSession(): ImportSession {
  return useSyncExternalStore(
    (fn) => {
      listeners.add(fn);
      return () => {
        listeners.delete(fn);
      };
    },
    () => state,
    () => state,
  );
}

/** Tests and `Bring more in`: back to an empty screen (the code-projects answer stays). */
export function resetSession(keepAnswer = true): void {
  set({ ...FRESH, coder: keepAnswer ? state.coder : null, suggested: keepAnswer ? state.suggested : null });
}

const sources = (a: SourcesAction) => set((s) => ({ sources: sourcesReducer(s.sources, a) }));
export const projects = (a: ProjectsAction) => set((s) => ({ projects: projectsReducer(s.projects, a) }));
export const decide = (a: ReviewAction) => set((s) => (s.review ? { review: reviewReducer(s.review, a) } : {}));

export function setCoder(on: boolean): void {
  set({ coder: on });
}

let seq = 0;
const rowId = () => `src-${++seq}`;

/* ------------------------------------------------------------------ */
/* Code projects: the résumé's role family                             */
/* ------------------------------------------------------------------ */

/** Families whose people usually have code projects. */
export const CODE_FAMILIES: ReadonlySet<FamilyKey> = new Set(["frontend", "fullstack", "backend", "platform", "mobile", "ml", "data"]);

/** Does a résumé point to work with code projects? `null` when it names no family. */
export function codeFromResume(batch: ImportBatch): boolean | null {
  const titles = batch.entries.filter((e) => e.kind === "job").map((e) => e.role).filter(Boolean);
  const skills = [...batch.skills.map((s) => s.name), ...batch.entries.flatMap((e) => e.skills)];
  const families = familiesOf({ titles, skills });
  return families.length === 0 ? null : CODE_FAMILIES.has(families[0]);
}

/* ------------------------------------------------------------------ */
/* Reading                                                             */
/* ------------------------------------------------------------------ */

export type Incoming = { name: string; path?: string; bytes?: Uint8Array; folder?: boolean };

function onRead(id: string, batch: ImportBatch): void {
  sources({ type: "read", id, batch });
  if (batch.source.kind === "resume" && state.suggested === null) {
    const code = codeFromResume(batch);
    if (code !== null) set({ suggested: code });
  }
  if (batch.source.kind === "projects" || batch.source.kind === "github") projects({ type: "found", batch });
}

async function read(row: SourceRow, columns: ColumnMap | null = null): Promise<void> {
  if (!row.source || !row.via) return;
  try {
    const batch = await readOne(row.source, row.via, columns);
    onRead(row.id, batch);
  } catch (e) {
    sources({ type: "failed", id: row.id, reason: asHostError(e).message });
  }
}

/**
 * Files dropped or chosen. Each is recognised by its name; one we cannot read is listed with the
 * reason and never sent. `upload`: send the bytes (another PC; the browser's drop), else the path.
 */
export function addFiles(files: readonly Incoming[]): SourceRow[] {
  const added: SourceRow[] = [];
  set({ note: null });
  for (const f of files) {
    const name = baseName(f.name);
    const kind = kindOf(name, f.folder === true);
    const via: Via = f.bytes ? { bytes: f.bytes } : f.path ? { path: f.path } : null;
    if (kind.kind === "unreadable") {
      const row: SourceRow = { id: rowId(), name, source: null, via: null, state: "unreadable", batch: null, error: kind.why, started: nowMs(), aiReader: null };
      sources({ type: "add", row });
      added.push(row);
      continue;
    }
    const row: SourceRow = { id: rowId(), name, source: sourceFor(kind, kind.kind === "notesFolder" ? (f.path ?? name) : name), via, state: "reading", batch: null, error: null, started: nowMs(), aiReader: null };
    sources({ type: "add", row });
    added.push(row);
    void read(row);
  }
  return added;
}

export function setNote(note: string | null): void {
  set({ note });
}

/** A tracker read again with the person's column choices. */
export function readWithColumns(id: string, columns: ColumnMap): void {
  const row = state.sources.find((r) => r.id === id);
  if (!row || !row.source) return;
  const again: SourceRow = { ...row, state: "reading", batch: null, error: null, started: nowMs() };
  sources({ type: "add", row: again });
  void read(again, columns);
}

export function retryRow(id: string): void {
  const row = state.sources.find((r) => r.id === id);
  if (!row) return;
  const at = nowMs();
  sources({ type: "retry", id, at });
  if (row.source?.kind === "projects") void runProjects({ ...row, state: "reading", started: at });
  else if (row.source?.kind === "github") void runGithub({ ...row, state: "reading", started: at }, false);
  else void read({ ...row, state: "reading", started: at });
}

export function removeRow(id: string): void {
  const row = state.sources.find((r) => r.id === id);
  sources({ type: "remove", id });
  if (row?.source?.kind === "projects") projects({ type: "drop", from: "pc" });
  if (row?.source?.kind === "github") projects({ type: "drop", from: "github" });
}

/** `Read with AI` on a résumé the rules read poorly (the AI USE gate is the caller's). */
export async function readRowWithAi(id: string, confirm: boolean, agent: string): Promise<void> {
  const row = state.sources.find((r) => r.id === id);
  if (!row || row.state !== "poor" || !row.via) return;
  sources({ type: "ai", id, at: nowMs(), agent });
  try {
    const batch = await readOneWithAi(row.name, row.via, confirm);
    sources({ type: "aiRead", id, batch });
  } catch (e) {
    sources({ type: "aiFailed", id, reason: asHostError(e).message });
  }
}

async function runProjects(row: SourceRow): Promise<void> {
  try {
    const batch = await findProjectsNow();
    onRead(row.id, batch);
  } catch (e) {
    sources({ type: "failed", id: row.id, reason: asHostError(e).message });
  }
}

/**
 * `Stop` on the projects row while it is looking: the row then ends with what was found so far.
 * A refusal (the host went away) is said; the row goes on as it was.
 */
export function stopProjects(): Promise<void> {
  return stopFindProjects().catch(noticeFailure("The scan was not stopped"));
}

/** `Find my projects` (host PC only), by the stored scan rules. */
export function findMyProjects(): void {
  const row: SourceRow = { id: rowId(), name: "Projects on this PC", source: { kind: "projects" }, via: null, state: "reading", batch: null, error: null, started: nowMs(), aiReader: null };
  sources({ type: "add", row });
  void runProjects(row);
}

async function runGithub(row: SourceRow, includePrivate: boolean): Promise<void> {
  if (row.source?.kind !== "github") return;
  try {
    const batch = await readGithubNow(row.source.user, includePrivate);
    onRead(row.id, batch);
  } catch (e) {
    sources({ type: "failed", id: row.id, reason: asHostError(e).message });
  }
}

/** GitHub by user name (public), or with the PC's signed-in `gh` (private too). */
export function readGithub(user: string, includePrivate: boolean): void {
  const name = user.trim().replace(/^@/, "");
  if (!name) return;
  const row: SourceRow = { id: rowId(), name: `GitHub ${name}`, source: { kind: "github", user: name }, via: null, state: "reading", batch: null, error: null, started: nowMs(), aiReader: null };
  sources({ type: "add", row });
  void runGithub(row, includePrivate);
}

/* ------------------------------------------------------------------ */
/* Review and apply                                                    */
/* ------------------------------------------------------------------ */

/* ------------------------------------------------------------------ */
/* Web view: projects the host found on GitHub by itself               */
/* ------------------------------------------------------------------ */

/**
 * Put a batch the host found (Web view's GitHub look-up on connect) on the screen as an already
 * read `GitHub <user>` row, its projects ticked for the review, and open the review with its
 * headline. Nothing is added until `Add to my bank`.
 */
export function raiseFound(f: FoundImport): void {
  if (f.batch.source.kind !== "github") return;
  const name = `GitHub ${f.user}`;
  const old = state.sources.filter((r) => r.source?.kind === "github" && r.name === name);
  old.forEach((r) => sources({ type: "remove", id: r.id }));
  const row: SourceRow = { id: rowId(), name, source: f.batch.source, via: null, state: "reading", batch: null, error: null, started: nowMs(), aiReader: null };
  sources({ type: "add", row });
  sources({ type: "read", id: row.id, batch: f.batch });
  projects({ type: "found", batch: f.batch });
  // Every project found is offered in the review; the review's own ticks decide what is added.
  for (const p of state.projects.items) if (p.from === "github" && !p.ticked) projects({ type: "tick", key: p.key });
  set((s) => ({ coder: s.coder ?? true, found: f.title, foundFrom: f.from.trim() || null }));
  void startReview();
}

/** Ask the host for what it found (once each: it hands them over and forgets them). */
async function pickUpFound(): Promise<void> {
  try {
    const found = await takeFoundNow();
    found.forEach(raiseFound);
  } catch {
    // Not connected yet, or another PC that has nothing: the next reload asks again.
  }
}

let watching = false;
/** The main window: take found projects on `import.found` and after every full reload. */
export function watchFound(): void {
  if (watching) return;
  watching = true;
  onHostEvent((env) => {
    if (env.event.type === "import.found") void pickUpFound();
  });
  onRefreshAll(() => void pickUpFound());
}

/** `Review what we found`: every batch read (projects: the ticked ones) as one review list. */
export async function startReview(): Promise<void> {
  const batches = withTicked(readBatches(state.sources), state.projects);
  if (batches.length === 0 || state.reviewing) return;
  set({ reviewing: true, reviewError: null, since: nowMs() });
  try {
    const review = await reviewBatches(batches);
    set((s) => ({ review: rebase(s.review, review), reviewing: false, phase: "review" }));
  } catch (e) {
    set({ reviewing: false, reviewError: asHostError(e).message });
  }
}

export function backToSources(): void {
  set({ phase: "gather" });
}

/** The notes the host says these applied project rows landed in (`ImportApplied.notes`). */
export function noteIdsFor(applied: readonly AppliedNote[], rowIds: readonly string[]): string[] {
  const want = new Set(rowIds);
  return applied.filter((n) => n.kind === "project" && want.has(n.rowId)).map((n) => n.noteId);
}

/**
 * `Add to my bank`: only what is selected. Then, for the new projects marked to draft (asked,
 * or Automatic), one batched `Draft bullets` run over their fact cards.
 */
export async function applyNow(autoDraft: boolean, onApplied?: () => void): Promise<void> {
  const model = state.review;
  if (!model || state.applying) return;
  const payload = applyPayload(model);
  if (payload.rows.length === 0) return;
  set({ applying: true, applyError: null, since: nowMs() });
  let applied: ImportApplied;
  try {
    applied = await applyReview(payload);
  } catch (e) {
    set({ applying: false, applyError: asHostError(e).message });
    return;
  }
  const draftRows = model.rows.flatMap((r) => (draftsFor(model, r, autoDraft) && r.item.kind === "entry" ? [r.id] : []));
  const ids = noteIdsFor(applied.notes, draftRows);
  set({
    applying: false,
    phase: "applied",
    review: null,
    found: null,
    foundFrom: null,
    held: {},
    applied: { parts: appliedParts(payload), drafting: ids.length > 0 ? "running" : "none", draftFor: ids.length, draftReason: null, draftAt: nowMs() },
  });
  onApplied?.();
  if (ids.length === 0) return;
  try {
    // Under Ask every queued draft was asked for; under Automatic the host runs without a yes.
    await draftBulletsNow(ids, !autoDraft);
    set((s) => (s.applied ? { applied: { ...s.applied, drafting: "done" } } : {}));
  } catch (e) {
    set((s) => (s.applied ? { applied: { ...s.applied, drafting: "failed", draftReason: asHostError(e).message } } : {}));
  }
}

/** `Draft bullets` on a project the bank already holds: one run now, proposals land in the bank. */
export async function draftHeld(rowId: string, noteId: string, before: number, confirm: boolean): Promise<void> {
  set((s) => ({ held: { ...s.held, [rowId]: { state: "running", at: nowMs() } } }));
  try {
    const bank = await draftBulletsNow([noteId], confirm);
    const note = bank.view.notes.find((n) => n.id === noteId);
    const count = Math.max(0, (note?.bullets.filter((b) => !b.confirmed).length ?? 0) - before);
    set((s) => ({ held: { ...s.held, [rowId]: { state: "done", count } } }));
  } catch (e) {
    set((s) => ({ held: { ...s.held, [rowId]: { state: "failed", reason: asHostError(e).message } } }));
  }
}

/** After an apply: `Bring more in` starts an empty screen. */
export function bringMore(): void {
  resetSession(true);
}
