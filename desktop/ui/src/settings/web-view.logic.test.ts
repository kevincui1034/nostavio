// Settings › Web view, pure: the host's state to the page's, the countdown, `LAST SENT`, the
// switch and when turning it off asks first, the website's own pages.

import { describe, expect, it } from "vitest";
import type { WebViewStatus } from "../host/gen";
import { connectedWords, countdown, githubOfferOf, githubOfferWords, lastSentWords, offAsksFirst, privacyUrl, siteOrigin, statusPageUrl, switchOn, viewOf } from "./web-view.logic";

const OFF: WebViewStatus = { state: "off", expiresAt: null, account: null, pcName: null, lastSentAt: null, problem: null, githubOffer: null };
const SITE = "https://nostavio.example";
const NOW = Date.parse("2026-11-27T10:00:00Z");

describe("the page's state", () => {
  it("asks for the address while off without one", () => {
    expect(viewOf(OFF, "")).toEqual({ kind: "noAddress" });
    expect(viewOf(OFF, "  ")).toEqual({ kind: "noAddress" });
    expect(viewOf(OFF, SITE)).toEqual({ kind: "off", problem: null });
    expect(viewOf({ ...OFF, problem: "The code expired." }, SITE)).toEqual({ kind: "off", problem: "The code expired." });
  });

  it("reads linking, on and both kinds of failing", () => {
    const waiting = { ...OFF, state: "linking" as const, expiresAt: "2026-11-27T10:09:41Z" };
    const link = { userCode: "KTQX-4MRN", verifyUrl: `${SITE}/app/connect?code=KTQX-4MRN`, expiresAt: "2026-11-27T10:09:41Z" };
    expect(viewOf(waiting, SITE, link)).toMatchObject({ kind: "linking", code: "KTQX-4MRN", verifyUrl: link.verifyUrl });
    // Another PC (or before `website.link_view` answered): linking, but no code or page.
    expect(viewOf(waiting, SITE)).toEqual({ kind: "linking", code: null, verifyUrl: null, expiresAt: "2026-11-27T10:09:41Z", problem: null });
    expect(viewOf({ ...OFF, state: "on", account: "juno@example.com" }, SITE)).toEqual({ kind: "on", account: "juno@example.com", lastSentAt: null });
    const sending = viewOf({ ...OFF, state: "failing", account: "juno@example.com", problem: "Not taken." }, SITE);
    expect(sending).toMatchObject({ kind: "failing", connected: true, problem: "Not taken." });
    const failedLink = viewOf({ ...OFF, state: "failing", problem: "Could not reach it." }, SITE);
    expect(failedLink).toMatchObject({ kind: "failing", connected: false });
  });

  it("shows the switch on in every state but off, and asks first only when connected", () => {
    expect(switchOn(viewOf(OFF, SITE))).toBe(false);
    expect(switchOn(viewOf(OFF, ""))).toBe(false);
    expect(switchOn(viewOf({ ...OFF, state: "linking" }, SITE))).toBe(true);
    expect(offAsksFirst(viewOf({ ...OFF, state: "on" }, SITE))).toBe(true);
    expect(offAsksFirst(viewOf({ ...OFF, state: "failing", account: "a@example.com", problem: "x" }, SITE))).toBe(true);
    expect(offAsksFirst(viewOf({ ...OFF, state: "failing", problem: "x" }, SITE))).toBe(false);
    expect(offAsksFirst(viewOf({ ...OFF, state: "linking" }, SITE))).toBe(false);
  });
});

describe("words", () => {
  it("counts down in minutes and seconds, never below zero", () => {
    expect(countdown("2026-11-27T10:09:41Z", NOW)).toBe("9:41");
    expect(countdown("2026-11-27T10:00:05Z", NOW)).toBe("0:05");
    expect(countdown("2026-11-27T09:59:00Z", NOW)).toBe("0:00");
    expect(countdown(null, NOW)).toBe("0:00");
  });

  it("says when the last update went through", () => {
    expect(lastSentWords(null, NOW)).toBe("NOTHING SENT YET");
    expect(lastSentWords("2026-11-27T09:59:40Z", NOW)).toBe("LAST SENT JUST NOW");
    expect(lastSentWords("2026-11-27T09:56:00Z", NOW)).toBe("LAST SENT 4 MIN AGO");
    expect(lastSentWords("2026-11-27T09:00:00Z", NOW)).toBe("LAST SENT 1 HOUR AGO");
    expect(lastSentWords("2026-11-27T07:00:00Z", NOW)).toBe("LAST SENT 3 HOURS AGO");
    expect(lastSentWords("2026-11-25T10:00:00Z", NOW)).toBe("LAST SENT 2 DAYS AGO");
    expect(connectedWords("juno@example.com")).toBe("ON · CONNECTED AS juno@example.com");
    expect(connectedWords(null)).toBe("ON · CONNECTED");
  });

  it("finds the website's own pages from its address", () => {
    expect(siteOrigin("https://nostavio.example/app?x=1")).toBe(SITE);
    expect(siteOrigin("")).toBeNull();
    expect(siteOrigin("not an address")).toBeNull();
    expect(siteOrigin("ftp://nostavio.example")).toBeNull();
    expect(privacyUrl(SITE)).toBe(`${SITE}/privacy`);
    expect(statusPageUrl(SITE)).toBe(`${SITE}/app`);
  });

  it("asks about a GitHub name the website account shows now, in one line (H7)", () => {
    const on: WebViewStatus = { ...OFF, state: "on", account: "juno@example.com" };
    expect(githubOfferOf({ ...on, githubOffer: "juno-dev" })).toBe("juno-dev");
    expect(githubOfferOf(on)).toBeNull();
    expect(githubOfferOf(null)).toBeNull();
    // Only a name GitHub allows is offered (nothing else is drawn as a name).
    for (const bad of ["", "  ", "-juno", "juno-", "ju--no", "juno marsh", "juno/marsh", "a".repeat(40), "juno\u202Edev"]) expect(githubOfferOf({ githubOffer: bad }), bad).toBeNull();
    expect(githubOfferOf({ githubOffer: "a".repeat(39) })).toBe("a".repeat(39));
    const w = githubOfferWords("juno-dev");
    expect(`${w.before}${w.name}${w.after}`).toBe("Your account now shows the GitHub name juno-dev. Look up its projects?");
  });

  it("keeps the words plain", () => {
    for (const w of [lastSentWords(null, NOW), connectedWords(null), countdown(null, NOW)]) expect(w).not.toMatch(/—/);
  });
});
