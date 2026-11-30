// The index cannot drift from what is drawn: every page is rendered on the demo data (the mock
// transport, as `?demo` runs it), in Advanced every indexed row is on its page and every rendered
// row (`Row`, `WideRow` and the blocks' own rows, all carrying `data-row`) is in the index; in
// Basic exactly the Basic rows are drawn. One page at a time: no page draws another's rows.

import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeAll, describe, expect, it, vi } from "vitest";
import type { SettingsPageId } from "../shell/router";

// The mock and the boot module read `window` (timers, the query string) when they load.
vi.hoisted(() => {
  const g = globalThis as unknown as Record<string, unknown>;
  g.window = globalThis;
  g.location = { search: "?demo", hash: "#/settings", pathname: "/" };
});

type Mods = {
  pages: typeof import("./pages");
  page: typeof import("./page");
  level: typeof import("./level");
  logic: typeof import("./level.logic");
  store: typeof import("../host/store");
};
let m: Mods;

async function until(ready: () => boolean, ms = 4000) {
  const end = Date.now() + ms;
  while (!ready()) {
    if (Date.now() > end) throw new Error("the mock did not load in time");
    await new Promise((r) => setTimeout(r, 20));
  }
}

beforeAll(async () => {
  const [{ mockTransport }, store, chat, rules, pages, page, level, logic] = await Promise.all([
    import("../host/mock"),
    import("../host/store"),
    import("../host/actions-chat"),
    import("../host/actions-rules"),
    import("./pages"),
    import("./page"),
    import("./level"),
    import("./level.logic"),
  ]);
  void store.startStore(mockTransport());
  const slices = ["status", "settings", "usage", "agents", "aiUse", "boards", "sessions", "portalNotes"] as const;
  await until(() => slices.every((k) => store.getState()[k].status === "ready"));
  // Loaded by their blocks on mount (effects do not run in a static render): load them first.
  await chat.loadAgentPerms();
  await rules.getRules();
  m = { pages, page, level, logic, store };
}, 20_000);

type Over = { remote?: boolean; webView?: Partial<import("../host/gen").WebViewStatus> };

/** `answers`: render with Answers set so (round 7's rows drawn only in Automatic). `over`: as a
 *  paired PC, or with Web view's status patched (the security round's states). */
function render(id: SettingsPageId, advanced: boolean, answers?: "semiManual" | "automatic", over: Over = {}): string {
  const s = m.store.getState();
  if (s.settings.status !== "ready") throw new Error("settings not loaded");
  const st = s.status.status === "ready" ? s.status.value : null;
  const kit = {
    s: answers ? { ...s.settings.value, answers } : s.settings.value,
    st: st && over.webView ? { ...st, webView: { ...st.webView, ...over.webView } } : st,
    usage: s.usage.status === "ready" ? s.usage.value : null,
    remote: over.remote ?? false,
    marks: {},
    run: () => {},
    save: () => {},
    prefs: () => {},
    chrome: { seconds: null, failed: null },
  };
  const body = createElement(m.page.PageBody, { page: id, kit });
  return renderToStaticMarkup(createElement(m.level.LevelProvider, { advanced, hidden: m.logic.createHidden(), children: body }));
}

const rowIds = (html: string) => new Set([...html.matchAll(/data-row="([^"]*)"/g)].map((x) => x[1]));
const text = (html: string) =>
  html
    .replace(/<[^>]+>/g, " ")
    .replace(/&amp;/g, "&")
    .replace(/&#x27;|&#39;/g, "'")
    .replace(/&quot;/g, '"')
    .replace(/\s+/g, " ")
    .toLowerCase();
const attrs = (html: string) => [...html.matchAll(/aria-label="([^"]*)"/g)].map((x) => x[1].toLowerCase()).join(" | ");

// Round 7: rows drawn only in Automatic (`when: "automatic"`) are checked with Answers set to
// Automatic, and checked absent with Answers set to Ask me; every other row as before.
describe("every page on the demo data", () => {
  it("draws every indexed row in Advanced, and every drawn row is indexed", () => {
    for (const p of m.pages.PAGES) {
      const html = render(p.id, true, "automatic");
      const drawn = rowIds(html);
      const indexed = new Set(p.rows.map((r) => r.id));
      expect([...drawn].filter((id) => !indexed.has(id)), `${p.id}: drawn but not in the index`).toEqual([]);
      expect([...indexed].filter((id) => !drawn.has(id)), `${p.id}: indexed but not drawn`).toEqual([]);
      expect(drawn.has(""), `${p.id}: a row without an id`).toBe(false);
      const words = `${text(html)} | ${attrs(html)}`;
      for (const r of p.rows) expect(words, `${p.id}/${r.id} shows its name`).toContain(r.name.toLowerCase());
    }
  });

  it("draws exactly the Basic rows in Basic, and no row of an Advanced page", () => {
    for (const p of m.pages.PAGES) {
      const drawn = rowIds(render(p.id, false, "automatic"));
      const basic = m.pages.rowsAt(p.id, "basic").map((r) => r.id);
      if (p.level === "advanced") continue; // absent from the rail in Basic; a link switches to Advanced first
      expect([...drawn].sort(), p.id).toEqual([...basic].sort());
    }
  });

  it("draws ANSWERED FOR YOU only while Answers is Automatic, and every other row either way", () => {
    for (const p of m.pages.PAGES) {
      const drawn = rowIds(render(p.id, true, "semiManual"));
      for (const r of p.rows) expect(drawn.has(r.id), `${p.id}/${r.id}`).toBe(r.when !== "automatic");
    }
    const html = render("applying", true, "automatic");
    expect(html).toContain("ANSWERED FOR YOU");
    // The topic table from the rules in force: every built-in topic with its favourable answer.
    const t = text(html);
    for (const name of ["on-call rotation", "travel for work", "a background check", "a drug test"]) expect(t).toContain(name);
    expect(render("applying", false, "automatic")).not.toContain("On-call rotation");
    expect(render("applying", true, "semiManual")).not.toContain("ANSWERED FOR YOU");
  });

  it("draws one page at a time", () => {
    const all = new Map(m.pages.PAGES.map((p) => [p.id, new Set(p.rows.map((r) => r.id))]));
    const html = render("matching", true);
    const drawn = rowIds(html);
    expect(drawn.has("bullets")).toBe(false);
    expect(drawn.has("roles")).toBe(false);
    expect([...drawn].every((id) => all.get("matching")?.has(id))).toBe(true);
  });

  it("leaves a block with every row hidden out of Basic entirely (its heading too)", () => {
    expect(render("applying", false)).not.toContain("PACING");
    expect(render("applying", true)).toContain("PACING");
    expect(render("agents", false)).not.toContain("CLAUDE CODE");
    expect(render("agents", true)).toContain("CLAUDE CODE");
  });

  it("removes the CLAUDE CODE rows the agents list repeats, and keeps their facts on the agent's row", () => {
    const html = render("agents", true);
    const t = text(html);
    // The agent's row names it, with its version and its sign-in word.
    expect(t).toContain("claude code");
    expect(t).toMatch(/signed in|signed out|sign-in not known/);
    // The version on the row is the one the host status reports (the mock keeps the two in step).
    const s = m.store.getState();
    const version = s.status.status === "ready" ? s.status.value.claude.version : null;
    expect(version && t.includes(version.toLowerCase())).toBe(true);
    expect(rowIds(html).has("signed-in")).toBe(false);
    expect(rowIds(html).has("claude-code")).toBe(false);
  });

  it("says what the denied list protects, with the Usual and Everything cautions always shown (H6)", () => {
    const html = render("permissions", true);
    const t = text(html);
    expect(t).toContain("denied to file tools");
    expect(t).toContain("file tools can never read these. a command the preset allows can still read any file your account can, so the usual preset should be used only in folders you trust.");
    expect(t).toContain("an allowed command can read any file your account can. use usual only in folders you trust.");
    expect(t).toContain("any command runs without asking and can read or change any file your account can.");
    expect(`${t} | ${attrs(html)}`).not.toMatch(/always denied|in every preset|sign-in files/);
    // The cautions show whichever preset is in force (Basic too).
    expect(text(render("permissions", false))).toContain("use usual only in folders you trust");
  });

  it("shows the browser agent read-only on a paired PC, ON THAT PC ONLY (H2)", () => {
    const here = render("chrome", true);
    const there = render("chrome", true, undefined, { remote: true });
    const row = (html: string) => html.slice(html.indexOf('data-row="browser-agent"'));
    expect(row(here)).not.toContain("ON THAT PC ONLY");
    expect(row(there)).toContain("ON THAT PC ONLY");
    expect(row(here)).not.toContain('disabled=""');
    expect(row(there)).toContain('disabled=""');
    // Its current value is still shown (the pressed option).
    expect(row(there)).toMatch(/aria-pressed="true"/);
  });

  it("offers a GitHub name the account shows now in one line; buttons on the host PC only (H7)", () => {
    const words = "your account now shows the github name juno-dev. look up its projects?";
    const here = render("web-view", false, undefined, { webView: { state: "on", account: "juno@example.com", githubOffer: "juno-dev" } });
    // The name is its own (mono) span: the helper's text puts a space at each tag.
    const said = (html: string) => text(html).replace(/ \./g, ".");
    expect(said(here)).toContain(words);
    expect(here).toContain(">Look up</button>");
    expect(here).toContain(">Not now</button>");
    const there = render("web-view", false, undefined, { remote: true, webView: { state: "on", account: "juno@example.com", githubOffer: "juno-dev" } });
    expect(said(there)).toContain(words);
    expect(there).toContain("ON THAT PC ONLY");
    expect(there).not.toContain(">Look up</button>");
    expect(there).not.toContain(">Not now</button>");
    expect(text(render("web-view", false))).not.toContain("look up its projects");
  });

  it("shows the version the host reported on About, and nothing invented", () => {
    const s = m.store.getState();
    const version = s.status.status === "ready" ? s.status.value.hostVersion : "";
    expect(render("about", false)).toContain(version);
  });
});
