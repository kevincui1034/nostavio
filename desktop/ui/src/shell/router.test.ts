// Round 5: the Bank's five sheets and the redirect from the seven sheet names before them.
// Settings pages: `#/settings/<page>/<row>`, and the bare route as before.

import { describe, expect, it } from "vitest";
import { BANK_REDIRECT, BANK_SHEETS, SETTINGS_PAGE_IDS, bankSheetOf, hrefOf, parseHash, settingsPageOf, type Route } from "./router";

describe("bank sheets", () => {
  it("has five sheets in order", () => {
    expect(BANK_SHEETS).toEqual(["you", "work", "skills", "answers", "template"]);
  });

  it("sends each old sheet name to its new home", () => {
    expect(BANK_REDIRECT).toEqual({ profile: "you", forms: "you", experience: "work", sources: "work" });
    expect(bankSheetOf("profile")).toBe("you");
    expect(bankSheetOf("forms")).toBe("you");
    expect(bankSheetOf("experience")).toBe("work");
    expect(bankSheetOf("sources")).toBe("work");
  });

  it("keeps the new names and the three that did not move", () => {
    for (const s of BANK_SHEETS) expect(bankSheetOf(s)).toBe(s);
  });

  it("refuses what is not a sheet", () => {
    expect(bankSheetOf("nope")).toBeNull();
    expect(bankSheetOf("")).toBeNull();
    expect(bankSheetOf(null)).toBeNull();
    expect(bankSheetOf(undefined)).toBeNull();
    expect(bankSheetOf("toString")).toBeNull();
    expect(bankSheetOf("constructor")).toBeNull();
  });

  it("redirects old deep links", () => {
    expect(parseHash("#/bank/profile")).toEqual({ view: "bank", sheet: "you" });
    expect(parseHash("#/bank/forms")).toEqual({ view: "bank", sheet: "you" });
    expect(parseHash("#/bank/experience")).toEqual({ view: "bank", sheet: "work" });
    expect(parseHash("#/bank/sources")).toEqual({ view: "bank", sheet: "work" });
    expect(parseHash("#/bank/skills")).toEqual({ view: "bank", sheet: "skills" });
  });

  it("writes the new name when an old one is asked for", () => {
    expect(hrefOf({ view: "bank", sheet: "experience" })).toBe("#/bank/work");
    expect(hrefOf({ view: "bank", sheet: "forms" })).toBe("#/bank/you");
    expect(hrefOf({ view: "bank", sheet: null })).toBe("#/bank");
  });
});

describe("settings pages", () => {
  it("still opens the bare route, with no page or row", () => {
    expect(parseHash("#/settings")).toEqual({ view: "settings" });
    expect(parseHash("#settings")).toEqual({ view: "settings" });
    expect(parseHash("#/settings/")).toEqual({ view: "settings" });
    expect(hrefOf({ view: "settings" })).toBe("#/settings");
  });

  it("reads a page and a row", () => {
    expect(parseHash("#/settings/agents")).toEqual({ view: "settings", page: "agents" });
    expect(parseHash("#/settings/permissions/preset")).toEqual({ view: "settings", page: "permissions", row: "preset" });
    expect(parseHash("#/settings/agents/agent-codex")).toEqual({ view: "settings", page: "agents", row: "agent-codex" });
    // Web view was the Website page: an old link lands on it.
    expect(parseHash("#/settings/web-view")).toEqual({ view: "settings", page: "web-view" });
    expect(parseHash("#/settings/website/token")).toEqual({ view: "settings", page: "web-view", row: "token" });
  });

  it("falls back to the bare route for a page it does not know", () => {
    expect(parseHash("#/settings/nope")).toEqual({ view: "settings" });
    expect(parseHash("#/settings/toString/x")).toEqual({ view: "settings" });
    expect(parseHash("#/settings/%E0%A4%A")).toEqual({ view: "settings" });
    expect(settingsPageOf("constructor")).toBeNull();
    expect(settingsPageOf(undefined)).toBeNull();
  });

  it("writes every page and row so it reads back the same", () => {
    for (const page of SETTINGS_PAGE_IDS) {
      const bare: Route = { view: "settings", page };
      expect(parseHash(hrefOf(bare))).toEqual(bare);
      const withRow: Route = { view: "settings", page, row: "a row/with space" };
      expect(hrefOf(withRow)).toBe(`#/settings/${page}/a%20row%2Fwith%20space`);
      expect(parseHash(hrefOf(withRow))).toEqual(withRow);
    }
  });

  it("ignores a row without a page", () => {
    expect(hrefOf({ view: "settings", row: "preset" })).toBe("#/settings");
  });
});
