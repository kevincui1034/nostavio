// `Open the page again`: which need card offers it and when, the answer each kind sends (the
// host's own), the takeover's no-tab refusal, and the message the takeover window sends.

import { describe, expect, it } from "vitest";
import type { NeedKind } from "../../host/gen";
import { HostError } from "../../host/transport";
import { REOPEN_LABEL, REOPEN_VALUE, isNoTabRefusal, offersReopen, parseNoTab, reopenNeeds, reopenValue } from "./reopen.logic";

const ALL: NeedKind[] = ["question", "approveVersion", "approveSubmit", "captcha", "signIn", "systemDialog", "budget", "consent", "submitYourself", "stepHelp"];
const TAB_STEPS: NeedKind[] = ["signIn", "captcha", "systemDialog"];

describe("Open the page again", () => {
  it("is offered on a sign-in, a CAPTCHA or a page dialog of an application the update interrupted", () => {
    for (const kind of TAB_STEPS) {
      expect(offersReopen({ id: "n", kind }, { interrupted: true, noTab: [] })).toBe(true);
    }
  });

  it("is offered once the takeover was refused for that need's missing tab", () => {
    expect(offersReopen({ id: "n-1", kind: "signIn" }, { interrupted: false, noTab: ["n-1"] })).toBe(true);
    // Another need (raised again, with a live tab): Take over tab again.
    expect(offersReopen({ id: "n-2", kind: "signIn" }, { interrupted: false, noTab: ["n-1"] })).toBe(false);
  });

  it("is never offered while the tab may be there (Take over tab stays)", () => {
    for (const kind of TAB_STEPS) {
      expect(offersReopen({ id: "n", kind }, { interrupted: false, noTab: [] })).toBe(false);
    }
  });

  it("is only for the steps done in the tab, whatever else holds", () => {
    for (const kind of ALL.filter((k) => !TAB_STEPS.includes(k))) {
      expect(offersReopen({ id: "n", kind }, { interrupted: true, noTab: ["n"] })).toBe(false);
      expect(reopenValue(kind)).toBeNull();
    }
    expect(REOPEN_LABEL).toBe("Open the page again");
  });

  it("sends the answers the host's own tests send: done, and Cancel for a dialog", () => {
    expect(REOPEN_VALUE).toEqual({ signIn: "done", captcha: "done", systemDialog: "Cancel" });
    expect(reopenValue("signIn")).toBe("done");
    expect(reopenValue("systemDialog")).toBe("Cancel");
  });

  it("answers every step done in the tab from the takeover window, and nothing else", () => {
    const needs = [
      { id: "q", kind: "question" as const },
      { id: "s", kind: "signIn" as const },
      { id: "d", kind: "systemDialog" as const },
      { id: "a", kind: "approveSubmit" as const },
    ];
    expect(reopenNeeds(needs)).toEqual([
      { id: "s", value: "done" },
      { id: "d", value: "Cancel" },
    ]);
    expect(reopenNeeds([])).toEqual([]);
  });

  it("knows the takeover's no-tab refusal from any other", () => {
    expect(isNoTabRefusal(new HostError("conflict", "this application has no open tab to take over"))).toBe(true);
    expect(isNoTabRefusal({ code: "conflict", message: "this application has no open tab to take over" })).toBe(true);
    expect(isNoTabRefusal(new HostError("in_use", "The tab is in use on Juno's iPhone"))).toBe(false);
    expect(isNoTabRefusal(new HostError("unavailable", "Chrome is not running"))).toBe(false);
    expect(isNoTabRefusal(new Error("no open tab"))).toBe(false);
  });

  it("reads the takeover window's message field by field", () => {
    expect(parseNoTab({ kind: "noTab", appId: "app-fernway", needIds: ["n-1", 4, ""] })).toEqual({ kind: "noTab", appId: "app-fernway", needIds: ["n-1"] });
    for (const bad of [null, "noTab", { kind: "other", appId: "a", needIds: [] }, { kind: "noTab", appId: "", needIds: [] }, { kind: "noTab", appId: "a" }]) {
      expect(parseNoTab(bad)).toBeNull();
    }
  });
});
