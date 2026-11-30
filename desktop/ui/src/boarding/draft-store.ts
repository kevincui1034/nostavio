// First run's entries for the life of the window (round 4 correction). The drafts used to live in
// `useBoarding`'s React state, so `Look around first` (which unmounts the boarding view) and
// coming back lost everything typed. They live here instead, outside any view, until the flow
// ends (`Find my roles` clears them); a restart starts clean (nothing is stored). Tested in
// draft-store.test.ts. Round 5 adds the flow's own memory (YOUR WORK skipped, TOOLS shown) below.

import { useSyncExternalStore } from "react";
import { NO_DRAFTS, withDraft, type DraftStep, type Drafts } from "./drafts";

let current: Drafts = NO_DRAFTS;
const listeners = new Set<() => void>();

function publish(next: Drafts) {
  if (next === current) return;
  current = next;
  listeners.forEach((fn) => fn());
}

/** The drafts as they are now (whichever view asks). */
export function getDrafts(): Drafts {
  return current;
}

/** Replace one step's entry; the other steps keep theirs. */
export function setDraft<K extends DraftStep>(step: K, value: NonNullable<Drafts[K]>): void {
  publish(withDraft(current, step, value));
}

/** The flow has ended: every entry is saved, so the drafts go. */
export function clearDrafts(): void {
  publish(NO_DRAFTS);
}

function subscribe(fn: () => void): () => void {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
}

export function useDrafts(): Drafts {
  return useSyncExternalStore(subscribe, getDrafts, getDrafts);
}

/* ------------------------------------------------------------------ */
/* Round 5: what first run remembers about the flow itself            */
/* ------------------------------------------------------------------ */

/**
 * For the window's life (not stored, not cleared with the drafts): `workDone`, YOUR WORK was
 * skipped (`Skip for now`) or a review was applied there; `toolsShown`, TOOLS has been on the
 * track (it then stays, ticked, so the numbering never jumps).
 */
export type FlowMemory = { workDone: boolean; toolsShown: boolean };

let memory: FlowMemory = { workDone: false, toolsShown: false };
const memoryListeners = new Set<() => void>();

export function getFlowMemory(): FlowMemory {
  return memory;
}

export function remember(patch: Partial<FlowMemory>): void {
  const next = { ...memory, ...patch };
  if (next.workDone === memory.workDone && next.toolsShown === memory.toolsShown) return;
  memory = next;
  memoryListeners.forEach((fn) => fn());
}

/** Tests only: a fresh window. */
export function forgetFlow(): void {
  memory = { workDone: false, toolsShown: false };
  memoryListeners.forEach((fn) => fn());
}

function subscribeMemory(fn: () => void): () => void {
  memoryListeners.add(fn);
  return () => {
    memoryListeners.delete(fn);
  };
}

export function useFlowMemory(): FlowMemory {
  return useSyncExternalStore(subscribeMemory, getFlowMemory, getFlowMemory);
}
