// Settings › About › UPDATES, pure: the shell's update state as the page words it (the status
// line, the buttons the state needs, the reason installing waits), the top bar's chip and the
// rail's dot, release notes as plain text with clickable https links, and the `Automatic updates`
// choice kept in this window's storage (as Basic and Advanced are, level.logic.ts). The shell
// owns the state (nv-shell `updates.rs`); nothing here touches the network. Tested in
// updates.logic.test.ts.

import type { AppStatus, Application } from "../host/gen";
import type { HostView } from "../host/transport";
import type { WarningWords } from "./interrupted.logic";

/** A version the manifest offers (the shell's `Offer`). */
export type Offer = { version: string; notes: string; date: string | null };

/** The shell's `Phase` (wire `state`). */
export type UpdatePhase =
  | { state: "notInstalled" }
  | { state: "idle" }
  | { state: "checking" }
  | { state: "upToDate" }
  | { state: "noInfo" }
  | { state: "available"; offer: Offer }
  | { state: "downloading"; offer: Offer; received: number; total: number | null }
  | { state: "ready"; offer: Offer }
  | { state: "installing"; offer: Offer }
  | { state: "failed"; sentence: string; retry: "check" | "download"; offer: Offer | null };

/** `update_state`, every command's answer and `update://state`. */
export type UpdateView = { current: string; checkedAt: number | null } & UpdatePhase;

/** When the window checks by itself: about 10 s after it starts, then every 6 hours. */
export const FIRST_CHECK_MS = 10_000;
export const CHECK_EVERY_MS = 6 * 60 * 60 * 1000;

/** The longest release notes the page shows (the shell already caps at the same length). */
export const NOTES_MAX = 2000;

/* ------------------------------------------------------------------ */
/* Running applications                                                */
/* ------------------------------------------------------------------ */

/** The statuses this PC's host counts as running (nv-store `in_flight`). */
const RUNNING: readonly AppStatus[] = ["working", "submitting"];

/**
 * Applications running on THIS PC's host, from what the page already has: the applications list
 * when the window is attached to this PC. On a paired PC's view the list is that PC's, so the
 * page counts none and leaves it to the shell, which asks this PC's host before installing.
 */
export function runningHere(apps: readonly Pick<Application, "status">[] | null, host: HostView): number {
  if (host.kind !== "local" || !apps) return 0;
  return apps.filter((a) => RUNNING.includes(a.status)).length;
}

/** `2 applications are running. Install when they finish.` (the shell says the same). */
export function runningSentence(n: number): string {
  return n === 1 ? "1 application is running. Install when it finishes." : `${n} applications are running. Install when they finish.`;
}

/* ------------------------------------------------------------------ */
/* The status row                                                      */
/* ------------------------------------------------------------------ */

export type UpdateAction = "check" | "download" | "cancel" | "install" | "later" | "retry" | "anyway";

export type ActionButton = { id: UpdateAction; label: string; disabled: boolean };

/** The warning's two answers: go ahead (the shell is told the user agreed), or not now. */
const ANYWAY: ActionButton = { id: "anyway", label: "Update anyway", disabled: false };
const NOT_NOW: ActionButton = { id: "later", label: "Later", disabled: false };
/** While downloading: stop it (the update is offered again, nothing is installed). */
const CANCEL: ActionButton = { id: "cancel", label: "Cancel", disabled: false };

export type UpdateDisplay = {
  /** Plain words: `Up to date`, `0.3.2 is available`, `Downloading 42%`. */
  line: string;
  /** The mono part after the dot: `CHECKED 2 MIN AGO`, `RESTART TO UPDATE`. */
  mono: string | null;
  /** 0..1 while downloading with a known size (the hairline). */
  progress: number | null;
  buttons: readonly ActionButton[];
  /** Why installing waits (running applications, or the shell's refusal). */
  blocked: string | null;
  /** The offer whose notes the block shows (`What's new in 0.3.2`). */
  offer: Offer | null;
  tone: "quiet" | "offer" | "fail";
  /** Applications waiting on the user whose tabs the install closes (the buttons are then `Update anyway`, `Later`). */
  warning: WarningWords | null;
};

export type DisplayInput = {
  view: UpdateView | null;
  /** Applications running on this PC's host (`runningHere`). */
  running: number;
  /** The version `Later` put aside this session. */
  dismissed: string | null;
  /** The shell's last refusal to install, until the next attempt. */
  installError: string | null;
  now: number;
  /** The warning, while it is showing for this offer (`interrupted.logic.ts` `warningWords`). */
  warning?: WarningWords | null;
};

/** `JUST NOW`, `2 MIN AGO`, `3 H AGO`, `2 D AGO`. */
export function checkedAgo(at: number, now: number): string {
  const s = Math.max(0, Math.floor((now - at) / 1000));
  if (s < 60) return "JUST NOW";
  if (s < 3_600) return `${Math.floor(s / 60)} MIN AGO`;
  if (s < 86_400) return `${Math.floor(s / 3_600)} H AGO`;
  return `${Math.floor(s / 86_400)} D AGO`;
}

/** Whole percent of a download, or null when the size is not known. */
export function percentOf(received: number, total: number | null): number | null {
  if (!total || total <= 0) return null;
  return Math.max(0, Math.min(100, Math.floor((received / total) * 100)));
}

/** `18.4 MB` (one decimal), for a download whose size is not known. */
export function megabytes(bytes: number): string {
  return `${(Math.max(0, bytes) / 1_000_000).toFixed(1)} MB`;
}

const check = (disabled = false): ActionButton => ({ id: "check", label: "Check for updates", disabled });
const later = (offer: Offer, dismissed: string | null): ActionButton[] => (dismissed === offer.version ? [] : [{ id: "later", label: "Later", disabled: false }]);

export function display({ view, running, dismissed, installError, now, warning = null }: DisplayInput): UpdateDisplay {
  const base = { mono: null, progress: null, buttons: [], blocked: null, offer: null, tone: "quiet", warning: null } as const;
  if (!view) return { ...base, line: "Checking", buttons: [] };
  const waiting = running > 0 ? runningSentence(running) : null;
  // The warning replaces the step's buttons (never while something runs: that still blocks).
  const warn = waiting === null && warning && (view.state === "available" || view.state === "ready") ? warning : null;
  switch (view.state) {
    case "notInstalled":
      return { ...base, line: "Updates are for the installed app" };
    case "idle":
      return { ...base, line: "Not checked yet", buttons: [check()] };
    case "checking":
      return { ...base, line: "Checking", buttons: [check(true)] };
    case "upToDate":
      return { ...base, line: "Up to date", mono: view.checkedAt === null ? null : `CHECKED ${checkedAgo(view.checkedAt, now)}`, buttons: [check()] };
    case "noInfo":
      return { ...base, line: "No update information yet", buttons: [check()] };
    case "available":
      return {
        ...base,
        tone: "offer",
        line: `${view.offer.version} is available`,
        buttons: warn ? [ANYWAY, NOT_NOW] : [{ id: "download", label: "Download and install", disabled: waiting !== null }, ...later(view.offer, dismissed)],
        blocked: waiting,
        offer: view.offer,
        warning: warn,
      };
    case "downloading": {
      const pct = percentOf(view.received, view.total);
      return {
        ...base,
        tone: "offer",
        line: pct === null ? "Downloading" : `Downloading ${pct}%`,
        // Before the first bytes the size is not known yet: just `Downloading`.
        mono: pct === null && view.received > 0 ? megabytes(view.received) : null,
        progress: pct === null ? null : pct / 100,
        buttons: [CANCEL],
        offer: view.offer,
      };
    }
    case "ready":
      return {
        ...base,
        tone: "offer",
        line: `${view.offer.version} is ready`,
        mono: "RESTART TO UPDATE",
        buttons: warn ? [ANYWAY, NOT_NOW] : [{ id: "install", label: "Restart to update", disabled: waiting !== null }, ...later(view.offer, dismissed)],
        blocked: warn ? null : (waiting ?? installError),
        offer: view.offer,
        warning: warn,
      };
    case "installing":
      return { ...base, tone: "offer", line: `Installing ${view.offer.version}`, mono: "NOSTAVIO OPENS AGAIN WHEN IT IS DONE", offer: view.offer };
    case "failed":
      return { ...base, tone: "fail", line: view.sentence, buttons: [{ id: "retry", label: "Try again", disabled: false }], offer: view.offer };
  }
}

/** The offer the top bar and the rail point at (available, downloading or ready), unless `Later`. */
export function offerToShow(view: UpdateView | null, dismissed: string | null): Offer | null {
  if (!view) return null;
  if (view.state !== "available" && view.state !== "downloading" && view.state !== "ready") return null;
  return view.offer.version === dismissed ? null : view.offer;
}

/** The top bar's one quiet chip: `UPDATE 0.3.2`. */
export function chipLabel(view: UpdateView | null, dismissed: string | null): string | null {
  const offer = offerToShow(view, dismissed);
  return offer ? `UPDATE ${offer.version}` : null;
}

/** The About item's attention dot: an update is available or ready (and not put aside). */
export function aboutNeedsAttention(view: UpdateView | null, dismissed: string | null): boolean {
  return (view?.state === "available" || view?.state === "ready") && offerToShow(view, dismissed) !== null;
}

/* ------------------------------------------------------------------ */
/* Release notes                                                       */
/* ------------------------------------------------------------------ */

export type NotePart = { kind: "text"; text: string } | { kind: "link"; text: string; url: string };

/**
 * Notes as plain text in parts: an `https://` address is a link (opened through the shell's
 * opener on the user's click); everything else, `http:` addresses and markup included, is text.
 * Capped at `NOTES_MAX` characters. Trailing punctuation stays outside a link.
 */
export function noteParts(notes: string): NotePart[] {
  const text = notes.length > NOTES_MAX ? `${notes.slice(0, NOTES_MAX - 1)}…` : notes;
  const out: NotePart[] = [];
  const re = /https:\/\/[^\s<>"'`]+/g;
  let at = 0;
  for (const m of text.matchAll(re)) {
    let url = m[0];
    while (/[.,;:!?)\]]$/.test(url)) url = url.slice(0, -1);
    const start = m.index ?? 0;
    if (!isHttps(url)) continue;
    if (start > at) out.push({ kind: "text", text: text.slice(at, start) });
    out.push({ kind: "link", text: url, url });
    at = start + url.length;
  }
  if (at < text.length) out.push({ kind: "text", text: text.slice(at) });
  return out;
}

function isHttps(url: string): boolean {
  try {
    const u = new URL(url);
    return u.protocol === "https:" && u.hostname !== "";
  } catch {
    return false;
  }
}

/* ------------------------------------------------------------------ */
/* Automatic updates (this PC's window storage)                        */
/* ------------------------------------------------------------------ */

export const AUTO_KEY = "nostavio.updates.automatic";

type StorageLike = Pick<Storage, "getItem" | "setItem">;

/** Off unless this window stored `on` (off when storage cannot be read). */
export function readAutomatic(storage: () => StorageLike | null | undefined): boolean {
  try {
    return storage()?.getItem(AUTO_KEY) === "on";
  } catch {
    return false;
  }
}

/** Keep the choice; false when storage throws (it then lasts for this page only). */
export function writeAutomatic(storage: () => StorageLike | null | undefined, on: boolean): boolean {
  try {
    const s = storage();
    if (!s) return false;
    s.setItem(AUTO_KEY, on ? "on" : "off");
    return true;
  } catch {
    return false;
  }
}

/* ------------------------------------------------------------------ */
/* The update card (bottom right of the main window)                   */
/* ------------------------------------------------------------------ */

/**
 * This app start's card: the version it came up for, and the versions closed with `×` (or put
 * aside with `Later`). Kept in memory only: the next start shows the card again.
 */
export type CardSession = { shownFor: string | null; closed: readonly string[] };

export const NO_CARD: CardSession = { shownFor: null, closed: [] };

/** The offer a view carries, whatever its state. */
export function offerOf(view: UpdateView | null): Offer | null {
  if (!view) return null;
  switch (view.state) {
    case "available":
    case "downloading":
    case "ready":
    case "installing":
      return view.offer;
    case "failed":
      return view.offer;
    default:
      return null;
  }
}

/**
 * A new view arrived: does the card come up? It comes up once per version per app start: for an
 * offer the user has to act on (`available`), or, with `Automatic updates` on, when the download
 * is through (`ready`, or a download that failed). A version closed this session never comes up
 * again until the next start; a newer version does.
 */
export function nextCard(session: CardSession, view: UpdateView | null, automatic: boolean): CardSession {
  const offer = offerOf(view);
  if (!offer || !view || session.shownFor === offer.version || session.closed.includes(offer.version)) return session;
  const trigger = automatic ? view.state === "ready" || view.state === "failed" : view.state !== "installing";
  return trigger ? { ...session, shownFor: offer.version } : session;
}

/** `×`, `Esc` or `Later`: the card goes for this version, for the rest of this app start. */
export function closeCard(session: CardSession, version: string): CardSession {
  return session.closed.includes(version) ? session : { ...session, closed: [...session.closed, version] };
}

/** The offer the card shows now, or null (closed, nothing to show, boarding, not allowed). */
export function cardOffer(session: CardSession, view: UpdateView | null, where: { allowed: boolean; boarding: boolean }): Offer | null {
  if (!where.allowed || where.boarding) return null;
  const offer = offerOf(view);
  if (!offer || offer.version !== session.shownFor || session.closed.includes(offer.version)) return null;
  return offer;
}

export type CardDisplay = {
  /** Serif: `Nostavio 0.3.2 is available`. */
  title: string;
  /** Quiet: `You have 0.3.1.` */
  line: string | null;
  /** `Downloading 42%`, `Ready`, the failure sentence. */
  status: string | null;
  progress: number | null;
  primary: ActionButton | null;
  /** Beside the primary button while the warning shows: `Later`. While downloading: `Cancel`. */
  secondary: ActionButton | null;
  blocked: string | null;
  tone: "quiet" | "offer" | "fail";
  /** Applications waiting on the user whose tabs the install closes. */
  warning: WarningWords | null;
};

/** The card's words for a view that carries `offer` (`cardOffer`). */
export function cardDisplay(view: UpdateView, offer: Offer, running: number, installError: string | null, warning: WarningWords | null = null): CardDisplay {
  const waiting = running > 0 ? runningSentence(running) : null;
  const available = `Nostavio ${offer.version} is available`;
  const have = `You have ${view.current}.`;
  const base = { line: have, status: null, progress: null, primary: null, secondary: null, blocked: null, tone: "offer", warning: null } as const;
  const warn = waiting === null && warning && (view.state === "available" || view.state === "ready") ? warning : null;
  const asking = warn ? { primary: ANYWAY, secondary: NOT_NOW, blocked: null, warning: warn } : null;
  switch (view.state) {
    case "downloading": {
      const pct = percentOf(view.received, view.total);
      return { ...base, title: available, status: pct === null ? "Downloading" : `Downloading ${pct}%`, progress: pct === null ? null : pct / 100, secondary: CANCEL };
    }
    case "ready":
      return {
        ...base,
        title: `Nostavio ${offer.version} is ready`,
        status: "Ready",
        primary: { id: "install", label: "Restart to update", disabled: waiting !== null },
        blocked: waiting ?? installError,
        ...asking,
      };
    case "installing":
      return { ...base, title: `Installing Nostavio ${offer.version}`, line: null, status: "Nostavio opens again when it is done." };
    case "failed":
      return { ...base, title: available, status: view.sentence, primary: { id: "retry", label: "Try again", disabled: false }, tone: "fail" };
    default:
      return { ...base, title: available, primary: { id: "download", label: "Update", disabled: waiting !== null }, blocked: waiting, ...asking };
  }
}

/** With `Automatic updates` on, an offer starts downloading by itself (once per version). */
export function shouldAutoDownload(view: UpdateView | null, automatic: boolean, started: string | null): boolean {
  return automatic && view?.state === "available" && view.offer.version !== started;
}
