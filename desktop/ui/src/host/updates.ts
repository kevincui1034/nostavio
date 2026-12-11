// In-app updates as the page sees them: this window's own installation, whatever host it shows.
// The shell owns the state (nv-shell `updates.rs`: five commands and `update://state`); this
// module holds the latest view for the page, runs the timed checks (about 10 s after start,
// then every 6 hours), starts the background download when `Automatic updates` is on, and keeps
// `Later` for the session, and the bottom-right card's session (which version it came up for,
// which were closed; `shell/update-card.tsx`), so the card and Settings › About read one state.
// In the browser demo, and in `nostavio --demo` unless `--update live`, a mock answers instead
// (`mock-updates.ts`, flag `update`), nothing is checked by itself, and the card shows only when
// the flag asks for it. The main window only: a takeover window never starts it.
//
// Applications waiting on the user (`settings/interrupted.logic.ts`): pressing `Download and
// install`, `Update` or `Restart to update` while some wait shows the warning first (`warning`),
// unless `Update anyway` already covered every one of them for this version. `Update anyway`
// records them for this PC's host (`host/interrupted.ts`) and tells the shell the user agreed
// (`acknowledged_waiting`); the shell refuses an install without it while one waits, naming them,
// and that refusal brings the warning up too (a paired PC's view, or one that started waiting
// since). With nothing waiting there is no extra step.

import { useSyncExternalStore } from "react";
import { boot, flag } from "./boot";
import { recordInterrupted } from "./interrupted";
import { getState } from "./store";
import { asHostError } from "./transport";
import {
  CHECK_EVERY_MS,
  FIRST_CHECK_MS,
  NO_CARD,
  closeCard,
  nextCard,
  offerOf,
  readAutomatic,
  shouldAutoDownload,
  writeAutomatic,
  type CardSession,
  type UpdateView,
} from "../settings/updates.logic";
import { fromRefusal, localHostKey, needsWarning, waitingHere, type Acked, type WaitingApp } from "../settings/interrupted.logic";

/** The demo shows the card only when the `update` flag asks for one of these states. */
export const CARD_FLAGS = ["available", "downloading", "ready", "blocked", "failed", "dismissed", "waiting", "waitingready", "live"];

/** What drives the updates: the shell's commands, or the mock. */
export interface UpdateDriver {
  state(): Promise<UpdateView>;
  check(): Promise<UpdateView>;
  /**
   * Starts the download and resolves at once; `install` installs when it is through.
   * `acknowledgedWaiting`: the user pressed `Update anyway` (covers those waiting now).
   */
  download(install: boolean, acknowledgedWaiting?: boolean): Promise<UpdateView>;
  /** Stops a running download: the update is offered again and nothing is installed. */
  cancel(): Promise<UpdateView>;
  /**
   * Rejects (a `HostError`) while an application runs on this PC's host, or while one waits on
   * the user there and `acknowledgedWaiting` is not true (`data.waiting` names them).
   */
  install(acknowledgedWaiting?: boolean): Promise<UpdateView>;
  onState(fn: (view: UpdateView) => void): () => void;
  /** Whether the window checks by itself (never in the demo). */
  readonly timed: boolean;
}

export type UpdatesState = {
  view: UpdateView | null;
  /** The version `Later` put aside this session. */
  dismissed: string | null;
  /** The shell's last refusal to install (or failure to ask), until the next attempt. */
  installError: string | null;
  automatic: boolean;
  /** The bottom-right card this app start (`updates.logic.ts` `nextCard`, `cardOffer`). */
  card: CardSession;
  /** Whether this page may show the card at all (never in the demo unless a flag asks). */
  cardAllowed: boolean;
  /** The warning about applications waiting on the user, while it shows. */
  warning: UpdateWarning | null;
  /** The applications `Update anyway` covered, and for which version. */
  acked: Acked | null;
};

/** Where the warning was asked for (that place takes focus to its `Later`). */
export type WarnOrigin = "card" | "about";

export type UpdateWarning = {
  version: string;
  /** What `Update anyway` goes on with: the download-and-install, or the install. */
  step: "download" | "install";
  origin: WarnOrigin;
  /** The applications the shell named in its refusal; null: the page's own list, live. */
  listed: WaitingApp[] | null;
};

const storage = () => (typeof window !== "undefined" ? window.localStorage : null);

let state: UpdatesState = {
  view: null,
  dismissed: null,
  installError: null,
  automatic: readAutomatic(storage),
  card: NO_CARD,
  cardAllowed: false,
  warning: null,
  acked: null,
};
const listeners = new Set<() => void>();
let driver: UpdateDriver | null = null;
/** The version a background download was started for (once per version). */
let autoStarted: string | null = null;
/** What the last download was for (`Try again` repeats it). */
let lastInstall = false;
let lastAck = false;

/** The warning still applies: the same offer, at the step it was asked at. */
function warningHolds(w: UpdateWarning, view: UpdateView | null): boolean {
  if (!view || offerOf(view)?.version !== w.version) return false;
  return w.step === "download" ? view.state === "available" : view.state === "ready";
}

function set(patch: Partial<UpdatesState>) {
  state = { ...state, ...patch };
  const card = nextCard(state.card, state.view, state.automatic);
  if (card !== state.card) state = { ...state, card };
  if (state.warning && !warningHolds(state.warning, state.view)) state = { ...state, warning: null };
  listeners.forEach((fn) => fn());
  maybeAutoDownload();
}

function put(view: UpdateView) {
  set({ view });
}

function maybeAutoDownload() {
  if (!driver || !shouldAutoDownload(state.view, state.automatic, autoStarted)) return;
  if (state.view?.state !== "available") return;
  autoStarted = state.view.offer.version;
  lastInstall = false;
  void driver.download(false).then(put, () => {});
}

export function getUpdates(): UpdatesState {
  return state;
}

export function useUpdates(): UpdatesState {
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

/** Whether this page drives the shell's real updater (else the mock). */
export function liveUpdates(): boolean {
  return boot.tauri && (!boot.demo || flag("update") === "live");
}

let started = false;

/** Start once, in the main window. */
export async function startUpdates(): Promise<void> {
  if (started || boot.label !== "main") return;
  started = true;
  driver = liveUpdates() ? (await import("./updates-tauri")).tauriUpdates() : (await import("./mock-updates")).mockUpdates();
  set({ cardAllowed: liveUpdates() || CARD_FLAGS.includes(flag("update") ?? "") });
  driver.onState(put);
  try {
    put(await driver.state());
  } catch {
    // The view stays empty (`Checking`) until an event or a check answers.
  }
  // The demo's `update=dismissed`: the card was closed this session; the chip and the dot stay.
  const offered = state.view && "offer" in state.view ? state.view.offer : null;
  if (flag("update") === "dismissed" && offered) set({ card: closeCard(state.card, offered.version) });
  if (driver.timed) {
    window.setTimeout(() => void checkForUpdates(), FIRST_CHECK_MS);
    window.setInterval(() => void checkForUpdates(), CHECK_EVERY_MS);
  }
}

/** `Check for updates` (and the timed checks). Never during a download or an install. */
export async function checkForUpdates(): Promise<void> {
  const s = state.view?.state;
  if (!driver || s === "checking" || s === "downloading" || s === "installing" || s === "notInstalled") return;
  try {
    put(await driver.check());
  } catch {
    // The shell answers every check with a view; a failed call leaves the last one.
  }
}

/** The applications waiting on this PC's host, as the page sees them (none on a paired PC's view). */
function waitingNow(): WaitingApp[] {
  const s = getState();
  return waitingHere(s.apps.status === "ready" ? s.apps.value : null, s.host);
}

/**
 * Just before the shell is asked to install: keep, for this PC's host, the applications whose
 * tabs the install closes (the shell's list when it named them, else the page's), the version
 * and the time. Nothing waiting clears an older record.
 */
function recordWaiting(version: string, listed: WaitingApp[] | null): void {
  const s = getState();
  const key = localHostKey(s.conn, s.host, { sandbox: s.sandbox, demo: s.demo });
  if (key) recordInterrupted(key, version, listed ?? waitingNow());
}

/** Go on with the step: record what waits, then ask the shell (`ack`: the user agreed). */
async function proceed(step: UpdateWarning["step"], version: string, ack: boolean, origin: WarnOrigin, listed: WaitingApp[] | null): Promise<void> {
  if (!driver) return;
  recordWaiting(version, listed);
  set({ installError: null });
  if (step === "download") {
    lastInstall = true;
    lastAck = ack;
    put(await driver.download(true, ack));
    return;
  }
  try {
    put(await driver.install(ack));
  } catch (e) {
    const err = asHostError(e);
    const named = fromRefusal(err.data);
    // The shell found applications waiting the page did not know of: warn about them.
    if (named) set({ warning: { version, step: "install", origin, listed: named } });
    else set({ installError: err.message });
  }
}

/** The step's button: the warning first when applications wait that `Update anyway` has not covered. */
async function ask(step: UpdateWarning["step"], origin: WarnOrigin): Promise<void> {
  const v = state.view;
  const version = offerOf(v)?.version;
  if (!driver || !version) return;
  const waiting = waitingNow();
  if (needsWarning(waiting, state.acked, version)) {
    set({ warning: { version, step, origin, listed: null }, installError: null });
    return;
  }
  await proceed(step, version, waiting.length > 0, origin, null);
}

/** `Download and install` (About) and `Update` (the card). */
export async function downloadAndInstall(origin: WarnOrigin = "about"): Promise<void> {
  await ask("download", origin);
}

/** `Restart to update`. */
export async function installUpdate(origin: WarnOrigin = "about"): Promise<void> {
  await ask("install", origin);
}

/** The warning's `Update anyway`: the shell is told the user agreed, for these applications. */
export async function updateAnyway(): Promise<void> {
  const w = state.warning;
  if (!driver || !w) return;
  const ids = (w.listed ?? waitingNow()).map((a) => a.id);
  set({ warning: null, acked: { version: w.version, ids } });
  await proceed(w.step, w.version, true, w.origin, w.listed);
}

/** `Try again`: the step that failed. */
export async function retryUpdate(): Promise<void> {
  const v = state.view;
  if (!driver || v?.state !== "failed") return;
  if (v.retry === "download" && v.offer) {
    put(await driver.download(lastInstall, lastInstall && lastAck));
  } else {
    await checkForUpdates();
  }
}

/**
 * `Cancel` while downloading: the shell stops the download and offers the update again. With
 * `Automatic updates` on it does not start again by itself for this version.
 */
export async function cancelUpdate(): Promise<void> {
  if (!driver || state.view?.state !== "downloading") return;
  try {
    put(await driver.cancel());
  } catch {
    // The shell's next event says where the download is.
  }
}

/** `Later` (the warning's too): the chip, the dot and the card leave for this version, this session. */
export function updateLater(): void {
  const v = state.view;
  if (v && (v.state === "available" || v.state === "ready" || v.state === "downloading")) set({ dismissed: v.offer.version, card: closeCard(state.card, v.offer.version), warning: null });
  else if (state.warning) set({ warning: null });
}

/** The card's `×` (or Esc): the card goes for this version until the next start; the chip and the dot stay. */
export function closeUpdateCard(version: string): void {
  set({ card: closeCard(state.card, version) });
}

/** `Automatic updates`, kept per PC in this window's storage. */
export function setAutomaticUpdates(on: boolean): void {
  writeAutomatic(storage, on);
  if (!on) autoStarted = null;
  set({ automatic: on });
}

/** Tests: put a driver and a state in place without starting the timers. */
export function __setUpdatesForTest(d: UpdateDriver | null, patch: Partial<UpdatesState> = {}): void {
  driver = d;
  autoStarted = null;
  lastInstall = false;
  lastAck = false;
  state = { view: null, dismissed: null, installError: null, automatic: false, card: NO_CARD, cardAllowed: true, warning: null, acked: null, ...patch };
  listeners.forEach((fn) => fn());
}
