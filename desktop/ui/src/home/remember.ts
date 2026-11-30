// The window's memory for Home, live: one mirror per host of what memory.ts keeps in storage
// (so a storage that throws still works for this page's life), the session per host (when this
// page first saw that host, and when the window was last here before that), and the recorder
// the shell runs: it notes the place with an object when the user enters it and again when
// they leave it or the window hides or closes, and the time the window was last here (on hide,
// on close, on leaving a host, and once a minute while visible). Home itself is never recorded
// (it has no object), and nothing is written on render: only on those events.

import { useEffect, useRef, useSyncExternalStore } from "react";
import { frontSheetOf } from "../deck/front-sheet";
import type { DeckApp, SheetId } from "../deck/model";
import { deckStatus } from "../host/adapter";
import { getState, useConn } from "../host/store";
import { nowMs } from "../host/time";
import { getSession as getImportSession } from "../import/session";
import { hrefOf, type Route } from "../shell/router";
import { EMPTY_MEMORY, browserStorage, hostKeyOf, placeOf, readMemory, writeMemory, type Memory, type Place, type PlaceObject, type StorageRef } from "./memory";

/** When this page first saw a host, and when the window was last here before that. */
export type HostSession = { previous: number | null; start: number };

const LAST_HERE_EVERY_MS = 60_000;

let storage: StorageRef = browserStorage;
const mirror = new Map<string, Memory>();
const sessions = new Map<string, HostSession>();
const listeners = new Set<() => void>();
const notify = () => listeners.forEach((fn) => fn());

/** Tests: another storage, and forget everything this page held. */
export function resetRemember(next: StorageRef = browserStorage): void {
  storage = next;
  mirror.clear();
  sessions.clear();
  notify();
}

function memoryOf(hostKey: string): Memory {
  let m = mirror.get(hostKey);
  if (!m) {
    m = readMemory(storage, hostKey);
    mirror.set(hostKey, m);
  }
  return m;
}

function update(hostKey: string, patch: Partial<Memory>): void {
  mirror.set(hostKey, { ...memoryOf(hostKey), ...patch });
  writeMemory(storage, hostKey, patch);
  notify();
}

/** Start (once per page life) the session for a host: its previous last-here, then now. */
export function beginSession(hostKey: string, now: number = nowMs()): HostSession {
  const held = sessions.get(hostKey);
  if (held) return held;
  const session = { previous: memoryOf(hostKey).lastHere, start: now };
  sessions.set(hostKey, session);
  update(hostKey, { lastHere: now });
  return session;
}

/** The window is here now (a tick, a hide, a close, leaving the host). */
export function markHere(hostKey: string, now: number = nowMs()): void {
  // Quiet: the mirror's last-here is read by nobody on screen, so no re-render.
  mirror.set(hostKey, { ...memoryOf(hostKey), lastHere: now });
  writeMemory(storage, hostKey, { lastHere: now });
}

/** The user is at (or just left) a place with an object. */
export function notePlace(hostKey: string, place: PlaceObject, now: number = nowMs()): void {
  update(hostKey, { place: { ...place, at: now } as Place });
}

export function sessionFor(hostKey: string | null): HostSession | null {
  return hostKey ? (sessions.get(hostKey) ?? null) : null;
}

export function placeFor(hostKey: string | null): Place | null {
  return hostKey ? (mirror.get(hostKey) ?? EMPTY_MEMORY).place : null;
}

function subscribe(fn: () => void) {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
}

/** The current host's key (null while the host is not known). */
export function useHostKey(): string | null {
  const { conn, host, sandbox, demo } = useConn();
  return hostKeyOf(conn, host, { sandbox, demo });
}

/** This host's session (Home reads `previous` for `LAST HERE` and "while you were away"). */
export function useHostSession(hostKey: string | null): HostSession | null {
  return useSyncExternalStore(subscribe, () => sessionFor(hostKey), () => sessionFor(hostKey));
}

/** This host's remembered place (raw: Home validates it against live data). */
export function useRememberedPlace(hostKey: string | null): Place | null {
  return useSyncExternalStore(subscribe, () => placeFor(hostKey), () => placeFor(hostKey));
}

/** The sheet the dossier opens an application on (its pile's own turns are not in the route). */
function appSheetOf(id: string): SheetId | null {
  const apps = getState().apps;
  const app = apps.status === "ready" ? apps.value.find((a) => a.id === id) : undefined;
  if (!app) return null;
  const { status } = deckStatus(app);
  const awaitingApproval = app.needs.some((n) => n.kind === "approveVersion");
  return frontSheetOf({ status, stage: app.stage, needs: app.needs, resume: { awaitingApproval } as DeckApp["resume"] });
}

/** The place a route stands for, read at the moment it is noted. */
function placeAt(route: Route): PlaceObject | null {
  const imp = getImportSession();
  return placeOf(route, { importReview: imp.phase === "review" && imp.review !== null, appSheet: appSheetOf });
}

/**
 * The shell's recorder, for the current route. Reads the store at the moment it notes (it
 * subscribes to nothing, so the shell never re-renders for it).
 */
export function useRecordPlaces(route: Route): void {
  const hostKey = useHostKey();
  const href = hrefOf(route);
  const latest = useRef(route);
  useEffect(() => {
    latest.current = route;
  });

  // The session, and the last-here time while this host is the one in use.
  useEffect(() => {
    if (!hostKey) return;
    beginSession(hostKey);
    const away = () => {
      markHere(hostKey);
      const place = placeAt(latest.current);
      if (place) notePlace(hostKey, place);
    };
    const onVisibility = () => {
      if (document.visibilityState === "hidden") away();
    };
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") markHere(hostKey);
    }, LAST_HERE_EVERY_MS);
    window.addEventListener("pagehide", away);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("pagehide", away);
      document.removeEventListener("visibilitychange", onVisibility);
      // Leaving this host (another PC chosen) counts as the window leaving it.
      markHere(hostKey);
    };
  }, [hostKey]);

  // The place: noted on entering and again on leaving (its time is when the user left it).
  // The cleanup runs before `latest` moves on, so it notes the place being left.
  useEffect(() => {
    if (!hostKey) return;
    const note = () => {
      const place = placeAt(latest.current);
      if (place) notePlace(hostKey, place);
    };
    note();
    return note;
  }, [hostKey, href]);
}
