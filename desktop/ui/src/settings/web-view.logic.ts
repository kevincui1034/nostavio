// Settings › Web view, pure (plans/nostavio-web-view-link.md §4): which of the page's states the
// host's `webView` status is, the countdown and `LAST SENT` words, and the website's own pages.
// Tested in web-view.logic.test.ts.

import type { PendingLink, WebViewStatus } from "../host/gen";

export type WebViewView =
  /** Off and no website address yet: the page asks for it. */
  | { kind: "noAddress" }
  /** Off; `problem`: why the last link ended by itself (expired, Not mine, disconnected). */
  | { kind: "off"; problem: string | null }
  /** `code` and `verifyUrl`: null until the window has them (`website.link_view`), and always
   *  on another PC (the host gives them to the window on the host PC only). */
  | { kind: "linking"; code: string | null; verifyUrl: string | null; expiresAt: string | null; problem: string | null }
  | { kind: "on"; account: string | null; lastSentAt: string | null }
  /** `connected`: the PC is linked but the website does not take the updates; else the link
   *  itself could not be made (`Try again`). */
  | { kind: "failing"; connected: boolean; account: string | null; lastSentAt: string | null; problem: string };

export function viewOf(w: WebViewStatus, siteUrl: string, link: PendingLink | null = null): WebViewView {
  switch (w.state) {
    case "linking":
      return { kind: "linking", code: link?.userCode ?? null, verifyUrl: link?.verifyUrl ?? null, expiresAt: link?.expiresAt ?? w.expiresAt, problem: w.problem };
    case "on":
      return { kind: "on", account: w.account, lastSentAt: w.lastSentAt };
    case "failing":
      return {
        kind: "failing",
        connected: w.account !== null,
        account: w.account,
        lastSentAt: w.lastSentAt,
        problem: w.problem ?? "Web view could not connect this PC.",
      };
    case "off":
      return siteUrl.trim() === "" && w.problem === null ? { kind: "noAddress" } : { kind: "off", problem: w.problem };
  }
}

/** The switch reads ON in every state but off. */
export const switchOn = (v: WebViewView): boolean => v.kind !== "off" && v.kind !== "noAddress";

/** Turning the switch off asks first only when the PC is connected (it disconnects it there). */
export const offAsksFirst = (v: WebViewView): boolean => v.kind === "on" || (v.kind === "failing" && v.connected);

/** `9:41`: minutes and seconds left until `expiresAt` (never below `0:00`). */
export function countdown(expiresAt: string | null, now: number): string {
  const t = expiresAt ? Date.parse(expiresAt) : NaN;
  const left = Number.isNaN(t) ? 0 : Math.max(0, Math.floor((t - now) / 1000));
  return `${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`;
}

/** `LAST SENT 4 MIN AGO`, `LAST SENT JUST NOW`, `NOTHING SENT YET`. */
export function lastSentWords(iso: string | null, now: number): string {
  const t = iso ? Date.parse(iso) : NaN;
  if (Number.isNaN(t)) return "NOTHING SENT YET";
  const s = Math.max(0, Math.floor((now - t) / 1000));
  if (s < 60) return "LAST SENT JUST NOW";
  if (s < 3_600) return `LAST SENT ${Math.floor(s / 60)} MIN AGO`;
  if (s < 86_400) {
    const h = Math.floor(s / 3_600);
    return `LAST SENT ${h} ${h === 1 ? "HOUR" : "HOURS"} AGO`;
  }
  const d = Math.floor(s / 86_400);
  return `LAST SENT ${d} ${d === 1 ? "DAY" : "DAYS"} AGO`;
}

/** `ON · CONNECTED AS juno@example.com` (the account as the website has it; no account known: `ON · CONNECTED`). */
export const connectedWords = (account: string | null): string => (account ? `ON · CONNECTED AS ${account}` : "ON · CONNECTED");

/** The website's origin from the address set, or null when it is not a web address. */
export function siteOrigin(siteUrl: string | null | undefined): string | null {
  const s = (siteUrl ?? "").trim();
  if (!s) return null;
  try {
    const u = new URL(s);
    return u.protocol === "https:" || u.protocol === "http:" ? u.origin : null;
  } catch {
    return null;
  }
}

/**
 * Security round (H7): the GitHub name a re-check of the website account showed, when there is
 * one to ask about (a name as GitHub allows it; anything else is not offered).
 */
export function githubOfferOf(w: Pick<WebViewStatus, "githubOffer"> | null | undefined): string | null {
  const name = (w?.githubOffer ?? "").trim();
  return name && name.length <= 39 && /^[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?$/.test(name) && !name.includes("--") ? name : null;
}

/** The one quiet line Settings › Web view shows for it, split around the name (drawn in mono). */
export function githubOfferWords(name: string): { before: string; name: string; after: string } {
  return { before: "Your account now shows the GitHub name ", name, after: ". Look up its projects?" };
}

/** `What is sent`: the website's privacy page. */
export const privacyUrl = (origin: string): string => `${origin}/privacy`;
/** `Open my status page`. */
export const statusPageUrl = (origin: string): string => `${origin}/app`;
