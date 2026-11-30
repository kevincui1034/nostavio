import { describe, expect, it } from "vitest";
import { boardCount, isOlder, webViewMoved } from "./store";

describe("an application snapshot that arrives late", () => {
  it("is older by the host's updated time (with the host's 7 fractional digits)", () => {
    const reply = { updated: "2026-11-21T13:11:42.7012345Z" };
    const event = { updated: "2026-11-21T13:11:42.7966659Z" };
    expect(isOlder(reply, event)).toBe(true);
    expect(isOlder(event, reply)).toBe(false);
  });

  it("the same instant, or an unreadable time, is not older (the newest arrival wins)", () => {
    expect(isOlder({ updated: "2026-11-21T13:11:42Z" }, { updated: "2026-11-21T13:11:42Z" })).toBe(false);
    expect(isOlder({ updated: "" }, { updated: "2026-11-21T13:11:42Z" })).toBe(false);
  });
});

describe("the launch pad's board count", () => {
  it("follows boards.updated, so a removed board drops out at once", () => {
    const ten = Array.from({ length: 10 }, (_, i) => i);
    expect(boardCount(10, { status: "ready", value: ten })).toBe(10);
    expect(boardCount(10, { status: "ready", value: ten.slice(1) })).toBe(9);
  });

  it("keeps the roles page's count until the boards are known, or when the table is empty", () => {
    expect(boardCount(24, { status: "loading" })).toBe(24);
    expect(boardCount(24, { status: "failed", error: "x" })).toBe(24);
    expect(boardCount(24, { status: "ready", value: [] })).toBe(24);
  });
});

describe("Web view moving", () => {
  const w = (state: "off" | "linking" | "on" | "failing", account: string | null = null) => ({ state, userCode: null, verifyUrl: null, expiresAt: null, account, pcName: null, lastSentAt: null, problem: null, githubOffer: null });
  it("re-reads the settings when the link's state or account changes, not on every status", () => {
    expect(webViewMoved(w("linking"), w("on", "juno@example.com"))).toBe(true);
    expect(webViewMoved(w("on", "juno@example.com"), w("off"))).toBe(true);
    expect(webViewMoved(w("on", "juno@example.com"), w("on", "robin@example.com"))).toBe(true);
    expect(webViewMoved(w("on", "juno@example.com"), w("on", "juno@example.com"))).toBe(false);
    expect(webViewMoved(null, w("on"))).toBe(false);
  });
});
