// The record of applications an update interrupted, live: one mirror per host of what
// `settings/interrupted.logic.ts` keeps in this browser's storage (`nostavio.interrupted.<host>`),
// so a storage that throws still works for the page's life. `recordInterrupted` is called by the
// update store (`host/updates.ts`) just before it asks the shell to install; the marks are read
// and pruned through `host/interrupted-marks.ts`. Never another host's record: every read and
// write names its host key.

import { interruptedOf, readInterrupted, writeInterrupted, type Interrupted, type InterruptedStorage, type WaitingApp } from "../settings/interrupted.logic";
import { nowMs } from "./time";

const browserStorage: InterruptedStorage = () => {
  try {
    return typeof window === "undefined" ? null : window.localStorage;
  } catch {
    return null;
  }
};

let storage: InterruptedStorage = browserStorage;
const mirror = new Map<string, Interrupted | null>();
const listeners = new Set<() => void>();

/** Tests: another storage, and forget everything this page held. */
export function resetInterrupted(next: InterruptedStorage = browserStorage): void {
  storage = next;
  mirror.clear();
  listeners.forEach((fn) => fn());
}

/** One host's record (read from storage once, then from the mirror). */
export function getInterrupted(hostKey: string | null): Interrupted | null {
  if (!hostKey) return null;
  if (!mirror.has(hostKey)) mirror.set(hostKey, readInterrupted(storage, hostKey));
  return mirror.get(hostKey) ?? null;
}

/** Replace (or, with null, remove) one host's record. */
export function putInterrupted(hostKey: string, record: Interrupted | null): void {
  mirror.set(hostKey, record);
  writeInterrupted(storage, hostKey, record);
  listeners.forEach((fn) => fn());
}

/**
 * Just before the installer is asked to start: the applications waiting on this PC's host, the
 * version being installed and the time. Nothing waiting removes an older record, so marks only
 * ever come from the install that happened.
 */
export function recordInterrupted(hostKey: string, version: string, apps: readonly WaitingApp[], at: number = nowMs()): void {
  putInterrupted(hostKey, interruptedOf(apps, version, at));
}

export function subscribeInterrupted(fn: () => void): () => void {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
}
