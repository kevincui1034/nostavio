// The demo's Web view keeps the host's rules: another PC never changes where status is sent, and
// a GitHub name a re-check shows is looked up only when the host PC's window says so (H7).

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import demo from "./fixtures/demo.json";
import type { DemoFixture, Event } from "./gen";
import { WEBVIEW_WORDS, applyWebViewFlags, githubLoginOk, handlers, refuseSiteChange } from "./mock-webview";
import { clone, type MockCtx } from "./mock-types";
import type { HostView } from "./transport";

// The handlers time the "website" with `window.setTimeout`.
vi.hoisted(() => {
  const g = globalThis as unknown as Record<string, unknown>;
  g.window ??= globalThis;
});

describe("where status is sent, from another PC", () => {
  const before = { siteUrl: "https://nostavio.example", statusUploadUrl: null };
  it("refuses a change to the website's address or the status address", () => {
    expect(() => refuseSiteChange(before, { ...before, siteUrl: "https://elsewhere.example" })).toThrow(/set on that PC only/);
    expect(() => refuseSiteChange(before, { ...before, statusUploadUrl: "https://elsewhere.example/api/status" })).toThrow(/set on that PC only/);
  });
  it("lets a save that leaves both as they are through", () => {
    expect(() => refuseSiteChange(before, { ...before })).not.toThrow();
    expect(() => refuseSiteChange(before, { siteUrl: " https://nostavio.example ", statusUploadUrl: null })).not.toThrow();
  });
});

function setup(flags: Record<string, string>, host: HostView = { kind: "local" }) {
  const db = clone(demo as unknown as DemoFixture);
  const events: Event[] = [];
  const flag = (n: string) => flags[n];
  applyWebViewFlags(db, flag, Date.parse(db.now));
  const ctx: MockCtx = {
    db,
    emit: (e) => events.push(e),
    status: () => db.status,
    host: () => host,
    flag,
    flagList: (n) => (flags[n] ?? "").split(",").filter(Boolean),
    nowMs: () => Date.parse(db.now),
    nowIso: () => db.now,
    newId: (p) => `${p}-1`,
  };
  return { db, events, h: handlers(ctx) };
}

describe("a GitHub name a re-check showed (H7)", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("the githuboffer flag connects the PC and offers the name; no flag, no offer", () => {
    const { db } = setup({ githuboffer: "juno-dev" });
    expect(db.status.webView).toMatchObject({ state: "on", account: "juno@example.com", githubOffer: "juno-dev" });
    expect(setup({ githubOffer: "juno-dev" }).db.status.webView.githubOffer).toBe("juno-dev");
    expect(setup({}).db.status.webView.githubOffer).toBeNull();
    expect(setup({ webview: "on" }).db.status.webView.githubOffer).toBeNull();
    // Not a name GitHub allows: never offered.
    expect(setup({ githuboffer: "juno--dev" }).db.status.webView.githubOffer).toBeNull();
    expect(githubLoginOk("juno-dev")).toBe(true);
    expect(githubLoginOk("-juno")).toBe(false);
  });

  it("Look up clears the offer and raises the found batch, saying where the name came from", async () => {
    const { h, events } = setup({ githuboffer: "juno-dev" });
    const after = await h["website.github_offer"]({ lookUp: true });
    expect(after.githubOffer).toBeNull();
    expect(after.state).toBe("on");
    expect(await h["import.take_found"]({})).toEqual([]);
    await vi.advanceTimersByTimeAsync(1600);
    expect(events.some((e) => e.type === "import.found" && e.data.user === "juno-dev")).toBe(true);
    const found = await h["import.take_found"]({});
    expect(found).toHaveLength(1);
    expect(found[0]).toMatchObject({ user: "juno-dev", title: "Projects found on GitHub for juno-dev", from: WEBVIEW_WORDS.fromLaterCheck });
    expect(found[0].from).toBe("A GitHub name your website account showed later. You chose to look it up in Settings.");
  });

  it("Not now clears the offer and looks nothing up", async () => {
    const { h, events } = setup({ githuboffer: "juno-dev" });
    expect((await h["website.github_offer"]({ lookUp: false })).githubOffer).toBeNull();
    await vi.advanceTimersByTimeAsync(5000);
    expect(events.some((e) => e.type === "import.found")).toBe(false);
    // Nothing waits any more: a second answer is refused with the host's sentence.
    await expect(Promise.resolve().then(() => h["website.github_offer"]({ lookUp: true }))).rejects.toThrow(WEBVIEW_WORDS.noOffer);
  });

  it("is refused from another PC, and the offer stays", async () => {
    const { h, db } = setup({ githuboffer: "juno-dev" }, { kind: "remote", id: "dev-studio", name: "Studio PC", addr: "100.64.0.7:7420" });
    await expect(Promise.resolve().then(() => h["website.github_offer"]({ lookUp: true }))).rejects.toMatchObject({ code: "forbidden" });
    expect(db.status.webView.githubOffer).toBe("juno-dev");
  });

  it("the link's first approval names where its GitHub name came from", async () => {
    const { h } = setup({});
    await h["website.link_start"]({});
    await vi.advanceTimersByTimeAsync(8000 + 1600);
    const found = await h["import.take_found"]({});
    expect(found[0]).toMatchObject({ user: "juno-marsh", from: "The GitHub name your website account gave when this PC was connected." });
  });
});
