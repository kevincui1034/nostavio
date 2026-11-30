// Settings pages, pure: the index's shape, the levels, the rail in Basic and Advanced, where the
// switch lands, and search matching.

import { describe, expect, it } from "vitest";
import { SETTINGS_PAGE_IDS } from "../shell/router";
import { FIRST_PAGE, GROUPS, PAGES, fold, hitLevel, needsAdvanced, pageAfterSwitch, pageDef, railGroups, rowDef, rowsAt, searchSettings } from "./pages";

const hitIds = (q: string) => searchSettings(q).flatMap((g) => g.hits.map((h) => `${h.page.id}/${h.row.id}`));

describe("the index", () => {
  it("has every page the route knows, once, in the rail's order", () => {
    expect(PAGES.map((p) => p.id)).toEqual([...SETTINGS_PAGE_IDS]);
    expect(GROUPS.map((g) => g.heading)).toEqual(["YOUR SEARCH", "RÉSUMÉ AND APPLYING", "AI", "THIS PC"]);
    expect(FIRST_PAGE).toBe("looking");
  });

  it("gives each row an id unique on its page, a name, a block and a level", () => {
    for (const p of PAGES) {
      const ids = p.rows.map((r) => r.id);
      expect(new Set(ids).size, p.id).toBe(ids.length);
      for (const r of p.rows) {
        expect(r.name.trim(), `${p.id}/${r.id}`).not.toBe("");
        expect(r.block.trim(), `${p.id}/${r.id}`).not.toBe("");
        expect(["basic", "advanced"]).toContain(r.level);
      }
      // An Advanced page holds only Advanced rows.
      if (p.level === "advanced") expect(p.rows.every((r) => r.level === "advanced"), p.id).toBe(true);
    }
  });

  it("keeps titles and sentences plain: no em dash, no single agent named where any applies", () => {
    for (const p of PAGES) {
      for (const text of [p.title, p.sentence]) {
        expect(text).not.toMatch(/—/);
        expect(text).not.toMatch(/\b(Claude|Codex|Gemini|OpenCode)\b/);
      }
    }
  });

  it("classifies the rows the spec names", () => {
    const level = (page: Parameters<typeof rowDef>[0], row: string) => rowDef(page, row)?.level;
    expect(PAGES.filter((p) => p.level === "advanced").map((p) => p.id)).toEqual(["importing"]);
    for (const r of ["roles", "places", "level", "work-mode", "salary", "relocate", "sponsorship"]) expect(level("looking", r)).toBe("basic");
    for (const r of ["skill-matching", "gap-filling", "rule-experience", "rule-level", "rule-countries"]) expect(level("matching", r)).toBe("basic");
    for (const r of ["weight-title", "weight-base", "experience-margin", "extra-keywords", "ignored-keywords"]) expect(level("matching", r)).toBe("advanced");
    expect(level("resume", "fill-page")).toBe("basic");
    expect(level("resume", "bullets")).toBe("advanced");
    expect(level("applying", "submission")).toBe("basic");
    expect(level("applying", "min-gap")).toBe("advanced");
    expect(level("sites", "sites")).toBe("basic");
    expect(level("sites", "notes")).toBe("advanced");
    expect(level("agents", "find-agents")).toBe("basic");
    expect(level("agents", "sign-in-method")).toBe("advanced");
    expect(level("agents", "small-model")).toBe("advanced");
    expect(level("automation", "default-agent")).toBe("basic");
    expect(level("automation", "auto-writtenAnswers")).toBe("advanced");
    expect(level("automation", "models")).toBe("advanced");
    expect(level("permissions", "preset")).toBe("basic");
    expect(level("permissions", "allowed-commands")).toBe("advanced");
    expect(level("chrome", "profile")).toBe("basic");
    expect(level("chrome", "browser-agent")).toBe("advanced");
    expect(level("about", "version")).toBe("basic");
    // Round 7: ANSWERED FOR YOU (its first row Basic, the rest Advanced), drawn only in Automatic.
    expect(level("applying", "afy-willingness")).toBe("basic");
    expect(level("applying", "afy-self-id")).toBe("advanced");
    expect(level("applying", "afy-topics")).toBe("advanced");
    for (const r of ["afy-willingness", "afy-self-id", "afy-topics"]) expect(rowDef("applying", r)?.when).toBe("automatic");
    expect(rowDef("applying", "answers")?.when).toBeUndefined();
    // Web view (the Website page renamed) is a Basic page: the switch and the GitHub look-up
    // Basic; the website's address and Connect by hand (address and token) Advanced.
    expect(pageDef("web-view").level).toBe("basic");
    expect(pageDef("web-view").title).toBe("Web view");
    expect(level("web-view", "web-view")).toBe("basic");
    expect(level("web-view", "github-on-connect")).toBe("basic");
    expect(level("web-view", "site-address")).toBe("advanced");
    expect(level("web-view", "address")).toBe("advanced");
    expect(level("web-view", "token")).toBe("advanced");
    // The CLAUDE CODE rows the agents list repeats are gone.
    expect(rowDef("agents", "claude-code")).toBeUndefined();
    expect(rowDef("agents", "signed-in")).toBeUndefined();
  });
});

describe("levels", () => {
  it("leaves the Advanced pages out of the rail in Basic, and keeps every group that still has one", () => {
    const basic = railGroups("basic").flatMap((g) => g.pages.map((p) => p.id));
    expect(basic).not.toContain("importing");
    expect(basic).toContain("web-view");
    expect(basic).toHaveLength(PAGES.length - 1);
    expect(railGroups("advanced").flatMap((g) => g.pages.map((p) => p.id))).toEqual([...SETTINGS_PAGE_IDS]);
    expect(railGroups("basic").map((g) => g.heading)).toEqual(GROUPS.map((g) => g.heading));
  });

  it("filters a page's rows by level", () => {
    expect(rowsAt("applying", "basic").map((r) => r.id)).toEqual(["submission", "answers", "afy-willingness"]);
    expect(rowsAt("applying", "advanced").map((r) => r.id)).toEqual(["submission", "answers", "afy-willingness", "afy-self-id", "afy-topics", "per-employer", "per-day", "min-gap"]);
    expect(rowsAt("web-view", "basic").map((r) => r.id)).toEqual(["web-view", "github-on-connect"]);
    expect(rowsAt("web-view", "advanced").map((r) => r.id)).toEqual(["web-view", "github-on-connect", "site-address", "address", "token"]);
  });

  it("says when opening a page or row needs Advanced", () => {
    expect(needsAdvanced("looking")).toBe(false);
    expect(needsAdvanced("matching", "rule-level")).toBe(false);
    expect(needsAdvanced("matching", "weight-title")).toBe(true);
    expect(needsAdvanced("web-view")).toBe(false);
    expect(needsAdvanced("web-view", "token")).toBe(true);
    expect(needsAdvanced("web-view", "site-address")).toBe(true);
    expect(needsAdvanced("applying", "afy-topics")).toBe(true);
    expect(needsAdvanced("applying", "afy-willingness")).toBe(false);
    expect(needsAdvanced("permissions", "preset")).toBe(false);
    expect(needsAdvanced("matching", "no-such-row")).toBe(false);
  });

  it("moves to the first page when Basic is chosen on an Advanced page, and stays otherwise", () => {
    expect(pageAfterSwitch("web-view", "basic")).toBe("web-view");
    expect(pageAfterSwitch("importing", "basic")).toBe(FIRST_PAGE);
    expect(pageAfterSwitch("matching", "basic")).toBe("matching");
    expect(pageAfterSwitch("web-view", "advanced")).toBe("web-view");
    expect(pageDef("about").title).toBe("About");
  });
});

describe("search", () => {
  it("finds nothing for an empty query", () => {
    expect(searchSettings("")).toEqual([]);
    expect(searchSettings("   ")).toEqual([]);
  });

  it("matches the row name, case and accents ignored", () => {
    expect(hitIds("minimum SALARY")).toEqual(["looking/salary"]);
    expect(hitIds("resume").length).toBeGreaterThan(0);
    expect(searchSettings("résumé")[0].page.id).toBe("resume");
    expect(fold("  Résumé  AND ")).toBe("resume and");
  });

  it("matches the listed synonyms", () => {
    expect(hitIds("salary")).toEqual(["looking/salary"]);
    expect(hitIds("visa")).toEqual(["looking/sponsorship"]);
    expect(hitIds("token")).toEqual(expect.arrayContaining(["ai-use/budget", "web-view/token"]));
    expect(hitIds("website")).toEqual(expect.arrayContaining(["web-view/web-view", "web-view/site-address"]));
    expect(hitIds("github")).toEqual(expect.arrayContaining(["web-view/github-on-connect"]));
    expect(hitIds("codex")).toEqual(expect.arrayContaining(["agents/agent-codex", "automation/default-agent"]));
    expect(hitIds("claude")).toEqual(expect.arrayContaining(["agents/agent-claude", "agents/sign-in-method", "agents/small-model"]));
  });

  it("finds the file tools' denied list by its new name and by the words people used before (H6)", () => {
    for (const q of ["denied to file tools", "always denied", "deny list", "sign-in files", "data folder", "file tools"]) {
      expect(hitIds(q), q).toEqual(expect.arrayContaining(["permissions/always-denied"]));
    }
    expect(rowDef("permissions", "always-denied")?.name).toBe("Denied to file tools");
  });

  it("finds ANSWERED FOR YOU by its words", () => {
    expect(hitIds("answered for you")).toEqual(["applying/afy-willingness", "applying/afy-self-id", "applying/afy-topics"]);
    expect(hitIds("on call")).toEqual(expect.arrayContaining(["applying/afy-willingness", "applying/afy-topics"]));
    expect(hitIds("say yes")).toEqual(["applying/afy-willingness"]);
  });

  it("matches the page title and the block heading", () => {
    expect(hitIds("pacing")).toEqual(["applying/per-employer", "applying/per-day", "applying/min-gap"]);
    const chrome = hitIds("chrome");
    expect(chrome).toEqual(expect.arrayContaining(["chrome/chrome", "chrome/profile", "chrome/browser-agent"]));
  });

  it("needs every word of the query, in any order", () => {
    expect(hitIds("gap minimum")).toEqual(["applying/min-gap"]);
    expect(hitIds("minimum nothing-like-this")).toEqual([]);
  });

  it("groups by page in the rail's order and finds Advanced rows, saying so", () => {
    const groups = searchSettings("level");
    const order = groups.map((g) => g.page.id);
    expect(order).toEqual([...order].sort((a, b) => SETTINGS_PAGE_IDS.indexOf(a) - SETTINGS_PAGE_IDS.indexOf(b)));
    expect(order).toEqual(expect.arrayContaining(["looking", "matching"]));
    const weight = groups.flatMap((g) => g.hits).find((h) => h.row.id === "weight-level");
    expect(weight && hitLevel(weight)).toBe("advanced");
    const tokenHits = searchSettings("website token").flatMap((g) => g.hits);
    expect(tokenHits.map((h) => hitLevel(h))).toEqual(["advanced"]);
  });

  it("answers nothing when nothing matches", () => {
    expect(searchSettings("zzzz qqqq")).toEqual([]);
  });
});
