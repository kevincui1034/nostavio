// What this window remembers on this PC for Home, pure: per host (this PC, its sandbox, each
// paired PC, the demo are separate entries, so one PC's last place is never shown as another's),
// the time the window was last here (`lastHere`) and the last place with an object the user had
// open (`place`: an application's dossier, a job, a chat, a Bank sheet, an import review) with
// when. Kept in this browser's storage under `nostavio.home.<host>`, read and written in
// try/catch: a storage that throws reads as nothing remembered and writes are dropped. Tested
// in memory.test.ts.

import type { SheetId } from "../deck/model";
import type { ConnView, HostView } from "../host/transport";
import { BANK_SHEETS, bankSheetOf, dossierSheetOf, type BankSheet, type Route } from "../shell/router";

export const MEMORY_PREFIX = "nostavio.home.";

/** Where the user was, with its object. */
export type PlaceObject =
  | { kind: "app"; id: string; sheet: SheetId | null }
  | { kind: "job"; key: string }
  | { kind: "chat"; id: string }
  | { kind: "bank"; sheet: BankSheet }
  | { kind: "import" };

/** A remembered place and when the user was last there (window clock, ms). */
export type Place = PlaceObject & { at: number };

export type Memory = { lastHere: number | null; place: Place | null };

export const EMPTY_MEMORY: Memory = { lastHere: null, place: null };

type StorageLike = Pick<Storage, "getItem" | "setItem">;
export type StorageRef = () => StorageLike | null | undefined;

/** The browser's storage, or null where reading it throws (blocked, a sandboxed frame). */
export const browserStorage: StorageRef = () => {
  try {
    return typeof window === "undefined" ? null : window.localStorage;
  } catch {
    return null;
  }
};

/**
 * The host an entry belongs to, or null while it is not known yet (the first connection: the
 * window has not heard which host it is on). While reconnecting the host is the one it was, so
 * Home keeps its page. The sandbox and the demo are kept apart from this PC's real host; a
 * paired PC by its device id.
 */
export function hostKeyOf(conn: ConnView, host: HostView, flags: { sandbox: boolean; demo: boolean }): string | null {
  if (conn.state === "connecting") return null;
  const base = host.kind === "remote" ? `remote:${host.id}` : "local";
  const mode = flags.demo || conn.state === "demo" ? ":demo" : flags.sandbox ? ":sandbox" : "";
  return `${base}${mode}`;
}

/** The storage key for one host. */
export const memoryKey = (hostKey: string) => `${MEMORY_PREFIX}${hostKey}`;

const isNum = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);
const isStr = (v: unknown): v is string => typeof v === "string" && v.length > 0;

/** A place read back from storage, checked field by field (anything else: none). */
export function parsePlace(raw: unknown): Place | null {
  if (!raw || typeof raw !== "object") return null;
  const p = raw as Record<string, unknown>;
  if (!isNum(p.at)) return null;
  switch (p.kind) {
    case "app":
      return isStr(p.id) ? { kind: "app", id: p.id, sheet: dossierSheetOf(typeof p.sheet === "string" ? p.sheet : null), at: p.at } : null;
    case "job":
      return isStr(p.key) ? { kind: "job", key: p.key, at: p.at } : null;
    case "chat":
      return isStr(p.id) ? { kind: "chat", id: p.id, at: p.at } : null;
    case "bank": {
      const sheet = typeof p.sheet === "string" ? bankSheetOf(p.sheet) : null;
      return sheet ? { kind: "bank", sheet, at: p.at } : null;
    }
    case "import":
      return { kind: "import", at: p.at };
    default:
      return null;
  }
}

/** The memory read from its stored text (anything unreadable: nothing remembered). */
export function parseMemory(text: string | null | undefined): Memory {
  if (!text) return EMPTY_MEMORY;
  try {
    const raw = JSON.parse(text) as unknown;
    if (!raw || typeof raw !== "object") return EMPTY_MEMORY;
    const m = raw as Record<string, unknown>;
    return { lastHere: isNum(m.lastHere) ? m.lastHere : null, place: parsePlace(m.place) };
  } catch {
    return EMPTY_MEMORY;
  }
}

/** One host's memory; nothing remembered when storage is missing or throws. */
export function readMemory(storage: StorageRef, hostKey: string): Memory {
  try {
    return parseMemory(storage()?.getItem(memoryKey(hostKey)));
  } catch {
    return EMPTY_MEMORY;
  }
}

/** Change one host's memory (`false`: not kept, storage missing or throwing). */
export function writeMemory(storage: StorageRef, hostKey: string, patch: Partial<Memory>): boolean {
  try {
    const s = storage();
    if (!s) return false;
    const next: Memory = { ...parseMemory(s.getItem(memoryKey(hostKey))), ...patch };
    s.setItem(memoryKey(hostKey), JSON.stringify(next));
    return true;
  } catch {
    return false;
  }
}

/**
 * The place a route stands for, or null for a place with no object (Home, the deck with
 * nothing open, Jobs with no job, Settings, Devices, Terminals, boarding, the takeover).
 * `importReview`: an import review is waiting (the import screen with nothing to review is no
 * place to return to). `appSheet`: the sheet the dossier shows for that application.
 */
export function placeOf(route: Route, ctx: { importReview: boolean; appSheet?: (id: string) => SheetId | null }): PlaceObject | null {
  switch (route.view) {
    case "deck":
      return route.appId ? { kind: "app", id: route.appId, sheet: route.sheet ?? ctx.appSheet?.(route.appId) ?? null } : null;
    case "jobs":
      return route.key ? { kind: "job", key: route.key } : null;
    case "chat":
      return route.chatId ? { kind: "chat", id: route.chatId } : null;
    case "bank": {
      const sheet = bankSheetOf(route.sheet);
      return sheet && BANK_SHEETS.includes(sheet) ? { kind: "bank", sheet } : null;
    }
    case "import":
      return ctx.importReview ? { kind: "import" } : null;
    default:
      return null;
  }
}

/** Two places with the same object (the time aside). */
export function samePlace(a: PlaceObject | null, b: PlaceObject | null): boolean {
  if (!a || !b || a.kind !== b.kind) return false;
  switch (a.kind) {
    case "app":
      return b.kind === "app" && a.id === b.id;
    case "job":
      return b.kind === "job" && a.key === b.key;
    case "chat":
      return b.kind === "chat" && a.id === b.id;
    case "bank":
      return b.kind === "bank" && a.sheet === b.sheet;
    case "import":
      return true;
  }
}
