// What the person has typed into a question, shared by its need card and its Answers row, so
// the two stay in step; plus `Remember` (on by default) and the one mono line a failed action
// shows. Module state, read through useSyncExternalStore. Owned by area 2 (Dossier).

import { useCallback, useSyncExternalStore } from "react";
import { answerNeed } from "../../host/actions";
import type { Need } from "../../host/gen";
import { asHostError } from "../../host/transport";

export type Draft = { text: string; remember: boolean };

const EMPTY: Draft = { text: "", remember: true };
const drafts = new Map<string, Draft>();
const listeners = new Set<() => void>();

function subscribe(fn: () => void) {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
}

function write(needId: string, patch: Partial<Draft>) {
  drafts.set(needId, { ...(drafts.get(needId) ?? starts.get(needId) ?? EMPTY), ...patch });
  listeners.forEach((fn) => fn());
}

/** Round 7: a need's first draft, before anything is typed: the app's suggestion, if any. */
const starts = new Map<string, Draft>();
function startOf(needId: string, text: string): Draft {
  if (!text) return EMPTY;
  const held = starts.get(needId);
  if (held && held.text === text) return held;
  const d = { text, remember: true };
  starts.set(needId, d);
  return d;
}

/**
 * The draft for one need (the same object until it changes), and a setter. `start` (round 7):
 * what the box holds before anything is typed (the need's suggestion).
 */
export function useDraft(needId: string, start = ""): [Draft, (patch: Partial<Draft>) => void] {
  const draft = useSyncExternalStore(
    subscribe,
    () => drafts.get(needId) ?? startOf(needId, start),
    () => drafts.get(needId) ?? startOf(needId, start),
  );
  const set = useCallback((patch: Partial<Draft>) => write(needId, patch), [needId]);
  return [draft, set];
}

/** Answer a question need, saving it to the library when `Remember` is on. */
export async function answerQuestion(appId: string, need: Need, value: string): Promise<void> {
  const remember = (drafts.get(need.id) ?? EMPTY).remember;
  await answerNeed(appId, need.id, value, remember);
}

/** One short mono line for a refused action. */
export function failLine(e: unknown): string {
  const err = asHostError(e);
  switch (err.code) {
    case "unavailable":
    case "timeout":
      return "THE HOST DID NOT ANSWER";
    case "not_found":
      return "ALREADY ANSWERED";
    case "conflict":
      return "ALREADY HANDLED";
    case "in_use":
      return `IN USE ON ${(err.inUseBy ?? "another device").toUpperCase()}`;
    case "forbidden":
      return "ON THAT PC ONLY";
    case "rate_limited":
      return "TOO SOON · TRY AGAIN";
    default:
      return "DID NOT GO THROUGH";
  }
}
