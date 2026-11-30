// The view router: the hash is the route (`#/home`, `#/deck`, `#/deck/a/<id>`, `#/deck/a/<id>/<sheet>`, `#/jobs`, `#/jobs/j/<key>`, `#/bank/<sheet>`,
// `#/chat`, `#/chat/<id>`, `#/terminals`, `#/devices`, `#/settings`, `#/settings/<page>`, `#/settings/<page>/<row>`,
// `#/boarding`, `#/import`, `#/takeover/<id>`). An empty hash is Home (the landing; first run is
// sent on to boarding by the shell). An external store
// over `hashchange`/`popstate` plus our own pushState/replaceState writes.
// Shared file: other areas may add routes, not change these.

import { useSyncExternalStore } from "react";
import type { SheetId } from "../deck/model";

/** The dossier's sheets a link may name (`#/deck/a/<id>/track`): the follow-up lives on TRACK. */
export const DOSSIER_SHEETS: readonly SheetId[] = ["proof", "resume", "answers", "log", "track", "posting"];

/** A dossier sheet from the hash (`null`: none named, or not a sheet). */
export function dossierSheetOf(name: string | null | undefined): SheetId | null {
  return name && (DOSSIER_SHEETS as readonly string[]).includes(name) ? (name as SheetId) : null;
}

/**
 * Round 5: the Bank's five sheets (`plans/nostavio-import-simplify.md` §6). `you` is Profile and
 * Forms together, `work` is Experience with Sources folded in.
 */
export type BankSheet = "you" | "work" | "skills" | "answers" | "template";
export const BANK_SHEETS: BankSheet[] = ["you", "work", "skills", "answers", "template"];

/** The sheet names before round 5; their routes and deep links still work (redirected). */
export type OldBankSheet = "profile" | "forms" | "experience" | "sources";
export const BANK_REDIRECT: Readonly<Record<OldBankSheet, BankSheet>> = {
  profile: "you",
  forms: "you",
  experience: "work",
  sources: "work",
};

/** A sheet name as it is now, from a new or an old name (`null`: not a sheet). */
export function bankSheetOf(name: string | null | undefined): BankSheet | null {
  if (!name) return null;
  if ((BANK_SHEETS as string[]).includes(name)) return name as BankSheet;
  return Object.hasOwn(BANK_REDIRECT, name) ? BANK_REDIRECT[name as OldBankSheet] : null;
}

/**
 * The Settings pages (`settings/pages.ts` holds their titles, levels and rows). A bare
 * `#/settings` opens the last page viewed in this session, else the first.
 */
export const SETTINGS_PAGE_IDS = [
  "looking",
  "boards",
  "matching",
  "resume",
  "applying",
  "sites",
  "importing",
  "agents",
  "ai-use",
  "automation",
  "permissions",
  "chrome",
  "web-view",
  "about",
] as const;
export type SettingsPageId = (typeof SETTINGS_PAGE_IDS)[number];

/** A page id from the hash (`null`: not a page; the bare route then applies). */
export function settingsPageOf(name: string | null | undefined): SettingsPageId | null {
  // Web view was the Website page: an old link still lands there.
  if (name === "website") return "web-view";
  return name && (SETTINGS_PAGE_IDS as readonly string[]).includes(name) ? (name as SettingsPageId) : null;
}

export type Route =
  /** The landing for a user who has finished first run (`home/`). */
  | { view: "home" }
  /**
   * `sheet`: the dossier sheet a link asks to bring forward (Home's follow-up rows ask for
   * `track`). Optional and only with an application; the deck decides whether it honours it.
   */
  | { view: "deck"; appId: string | null; sheet?: SheetId }
  /** Round 3: the jobs catalog; `key` is the open job's posting key. */
  | { view: "jobs"; key: string | null }
  /** Round 5: an old sheet name may be given; it is redirected (`bankSheetOf`). */
  | { view: "bank"; sheet: BankSheet | OldBankSheet | null }
  /** Round 5: the Chat tab; `chatId` is the open chat (area G). */
  | { view: "chat"; chatId: string | null }
  | { view: "terminals"; sessionId: string | null }
  | { view: "devices" }
  /** A page of Settings and, optionally, one row on it to bring into view. */
  | { view: "settings"; page?: SettingsPageId; row?: string }
  | { view: "boarding" }
  /** Round 5: "Bring your work in" (area E). Not in the top bar; reached from the Bank's import card (`?import` until E). */
  | { view: "import" }
  | { view: "takeover"; appId: string };

export type ViewName = Route["view"];

/** The views in the top bar, in order. */
export const NAV: { view: Exclude<ViewName, "boarding" | "takeover" | "import">; label: string }[] = [
  { view: "home", label: "HOME" },
  { view: "deck", label: "DECK" },
  { view: "jobs", label: "JOBS" },
  { view: "bank", label: "BANK" },
  { view: "chat", label: "CHAT" },
  { view: "terminals", label: "TERMINALS" },
  { view: "devices", label: "DEVICES" },
  { view: "settings", label: "SETTINGS" },
];

function decode(s: string | undefined): string | null {
  if (!s) return null;
  try {
    return decodeURIComponent(s) || null;
  } catch {
    return null;
  }
}

export function parseHash(hash: string): Route {
  const parts = hash.replace(/^#\/?/, "").split("/");
  switch (parts[0]) {
    case "":
    case "home":
      return { view: "home" };
    case "bank": {
      return { view: "bank", sheet: bankSheetOf(parts[1]) };
    }
    case "jobs":
      return { view: "jobs", key: parts[1] === "j" ? decode(parts[2]) : null };
    case "chat":
      return { view: "chat", chatId: decode(parts[1]) };
    case "terminals":
      return { view: "terminals", sessionId: decode(parts[1]) };
    case "import":
      return { view: "import" };
    case "devices":
      return { view: "devices" };
    case "settings": {
      const page = settingsPageOf(decode(parts[1]));
      if (!page) return { view: "settings" };
      const row = decode(parts[2]);
      return row ? { view: "settings", page, row } : { view: "settings", page };
    }
    case "boarding":
      return { view: "boarding" };
    case "takeover": {
      const appId = decode(parts[1]);
      return appId ? { view: "takeover", appId } : { view: "deck", appId: null };
    }
    case "deck":
    default: {
      const appId = parts[1] === "a" ? decode(parts[2]) : null;
      const sheet = appId ? dossierSheetOf(decode(parts[3])) : null;
      return sheet ? { view: "deck", appId, sheet } : { view: "deck", appId };
    }
  }
}

export function hrefOf(route: Route): string {
  switch (route.view) {
    case "deck":
      if (!route.appId) return "#/deck";
      return route.sheet ? `#/deck/a/${encodeURIComponent(route.appId)}/${route.sheet}` : `#/deck/a/${encodeURIComponent(route.appId)}`;
    case "jobs":
      return route.key ? `#/jobs/j/${encodeURIComponent(route.key)}` : "#/jobs";
    case "bank":
      return route.sheet ? `#/bank/${bankSheetOf(route.sheet) ?? ""}` : "#/bank";
    case "chat":
      return route.chatId ? `#/chat/${encodeURIComponent(route.chatId)}` : "#/chat";
    case "terminals":
      return route.sessionId ? `#/terminals/${encodeURIComponent(route.sessionId)}` : "#/terminals";
    case "takeover":
      return `#/takeover/${encodeURIComponent(route.appId)}`;
    case "settings":
      if (!route.page) return "#/settings";
      return route.row ? `#/settings/${route.page}/${encodeURIComponent(route.row)}` : `#/settings/${route.page}`;
    default:
      return `#/${route.view}`;
  }
}

const listeners = new Set<() => void>();

function subscribe(fn: () => void) {
  listeners.add(fn);
  window.addEventListener("hashchange", fn);
  window.addEventListener("popstate", fn);
  return () => {
    listeners.delete(fn);
    window.removeEventListener("hashchange", fn);
    window.removeEventListener("popstate", fn);
  };
}

const readHash = () => window.location.hash;

/** The current route. */
export function useRoute(): Route {
  const hash = useSyncExternalStore(subscribe, readHash, readHash);
  return parseHash(hash);
}

/** History entries we pushed (so `back()` closes a dossier instead of leaving the app). */
type Marked = { nostavio?: boolean };

/** Go to a route. `push` adds a history entry (Back returns); `replace` does not. */
export function navigate(route: Route, mode: "push" | "replace" = "push"): void {
  const url = `${window.location.pathname}${window.location.search}${hrefOf(route)}`;
  if (mode === "push") window.history.pushState({ nostavio: true } satisfies Marked, "", url);
  else window.history.replaceState({ nostavio: (window.history.state as Marked | null)?.nostavio === true }, "", url);
  listeners.forEach((fn) => fn());
}

/** Whether the current history entry is one we pushed (Back stays in the app). */
export function canGoBack(): boolean {
  return (window.history.state as Marked | null)?.nostavio === true;
}
