import { describe, expect, it } from "vitest";
import type { PortalNote } from "../host/gen";
import { asksFirst, cleanNote, noteSite, requestWords, requestsOf, seenWords, signedWords, sortNotes, switchLocked, trustLock, withTrust } from "./portals.logic";

const OFF = { autoAdvance: false, autoSubmit: false };

describe("the trust switches", () => {
  it("are locked on a shared endpoint, everywhere, and on another PC", () => {
    expect(trustLock({ sharedEndpoint: true, watchedRun: true }, false)).toBe("shared");
    expect(trustLock({ sharedEndpoint: true, watchedRun: true }, true)).toBe("shared");
    expect(trustLock({ sharedEndpoint: false, watchedRun: true }, true)).toBe("remote");
    expect(trustLock({ sharedEndpoint: false, watchedRun: true }, false)).toBeNull();
  });

  it("wait for one watched run before they can be switched on, but can always be switched off", () => {
    const site = { sharedEndpoint: false, watchedRun: false, trust: OFF };
    expect(trustLock(site, false)).toBe("watch");
    expect(switchLocked(site, "autoAdvance", false)).toBe(true);
    expect(switchLocked(site, "autoSubmit", false)).toBe(true);
    // A switch left on from before the rule: it can be switched off, the other not on.
    const legacy = { ...site, trust: { autoAdvance: true, autoSubmit: false } };
    expect(switchLocked(legacy, "autoAdvance", false)).toBe(false);
    expect(switchLocked(legacy, "autoSubmit", false)).toBe(true);
    // After a watched run, both are free; a shared endpoint or another PC still win.
    const watched = { ...site, watchedRun: true };
    expect(trustLock(watched, false)).toBeNull();
    expect(switchLocked(watched, "autoAdvance", false)).toBe(false);
    expect(switchLocked({ ...watched, sharedEndpoint: true }, "autoSubmit", false)).toBe(true);
    expect(switchLocked(watched, "autoSubmit", true)).toBe(true);
    expect(trustLock({ ...site, sharedEndpoint: true }, false)).toBe("shared");
  });

  it("ask once when switched on, never when switched off", () => {
    expect(asksFirst(OFF, "autoAdvance", true)).toBe(true);
    expect(asksFirst(OFF, "autoSubmit", true)).toBe(true);
    expect(asksFirst({ autoAdvance: true, autoSubmit: false }, "autoAdvance", false)).toBe(false);
    expect(asksFirst({ autoAdvance: true, autoSubmit: false }, "autoAdvance", true)).toBe(false);
  });

  it("change one switch and keep the other", () => {
    expect(withTrust({ autoAdvance: true, autoSubmit: false }, "autoSubmit", true)).toEqual({ autoAdvance: true, autoSubmit: true });
    expect(withTrust({ autoAdvance: true, autoSubmit: true }, "autoAdvance", false)).toEqual({ autoAdvance: false, autoSubmit: true });
  });
});

describe("sessions and notes", () => {
  it("say when the site was last signed in", () => {
    const now = Date.parse("2026-11-20T09:00:00Z");
    expect(signedWords("2026-11-20T07:00:00Z", now)).toBe("SIGNED IN 2H AGO");
    expect(signedWords(null, now)).toBe("NEVER SIGNED IN");
  });

  const note = (id: string, state: PortalNote["state"], seen: number, created: string): PortalNote => ({
    id,
    portal: "workday",
    tenant: "tallowind.wd5",
    kind: "widget",
    state,
    source: "agent",
    applicationId: null,
    field: "",
    text: id,
    seen,
    created,
    decided: null,
  });

  it("list proposed notes first, most seen first, and leave rejected ones out", () => {
    const { proposed, accepted } = sortNotes([
      note("a", "proposed", 1, "2026-11-20T08:00:00Z"),
      note("b", "proposed", 3, "2026-11-19T08:00:00Z"),
      note("c", "accepted", 1, "2026-11-18T08:00:00Z"),
      note("d", "rejected", 5, "2026-11-20T08:30:00Z"),
      note("e", "accepted", 1, "2026-11-20T08:00:00Z"),
    ]);
    expect(proposed.map((n) => n.id)).toEqual(["b", "a"]);
    expect(accepted.map((n) => n.id)).toEqual(["e", "c"]);
  });

  it("name a note's site and how often it was seen", () => {
    expect(noteSite({ portal: "workday", tenant: "tallowind.wd5" }, [{ portal: "workday", tenant: "tallowind.wd5", company: "Tallowind" }])).toBe("Tallowind");
    expect(noteSite({ portal: "icims", tenant: "" }, [])).toBe("icims");
    expect(seenWords(1)).toBeNull();
    expect(seenWords(3)).toBe("SEEN 3×");
  });

  it("keep the requests the host saw out of the notes to judge", () => {
    const req = (id: string, text: string, seen: number): PortalNote => ({ ...note(id, "proposed", seen, "2026-11-20T08:00:00Z"), kind: "endpoint", source: "host", field: text.includes("PUT") ? "PUT" : "POST", text });
    const all = [note("a", "proposed", 1, "2026-11-20T08:00:00Z"), req("r1", "Step save · PUT /wd/x/step/{id}", 4), req("r2", "Sign-in · POST /wd/x/login", 0), req("r3", "POST /av/x/careers/ApplicationForm", 1)];
    const { proposed, accepted } = sortNotes(all);
    expect(proposed.map((n) => n.id)).toEqual(["a"]);
    expect(accepted).toEqual([]);
    // Under their own site, most seen first; another site's are not.
    expect(requestsOf(all, { portal: "workday", tenant: "tallowind.wd5" }).map((n) => n.id)).toEqual(["r1", "r3", "r2"]);
    expect(requestsOf(all, { portal: "workday", tenant: "other.wd1" })).toEqual([]);
  });

  it("word each request by what was seen, the method and shape, and how often", () => {
    expect(requestWords({ text: "Step save · PUT /wd/x/step/{id}", field: "PUT", seen: 4 })).toEqual({ kind: "STEP SAVE", request: "PUT /wd/x/step/{id}", seen: "SEEN 5×" });
    expect(requestWords({ text: "Sign-in · POST /wd/x/login", field: "POST", seen: 0 })).toEqual({ kind: "SIGN-IN", request: "POST /wd/x/login", seen: "SEEN 1×" });
    expect(requestWords({ text: "POST /ic/g/jobs/{id}/candidate", field: "POST", seen: 2 })).toEqual({ kind: null, request: "POST /ic/g/jobs/{id}/candidate", seen: "SEEN 3×" });
    // An older note says nothing it did not see.
    expect(requestWords({ text: "Step saves go to PUT /x/{id}", field: "PUT", seen: 1 })).toEqual({ kind: null, request: "PUT /x/{id}", seen: "SEEN 2×" });
  });

  it("clean a note of links and extra space, at most 160 characters", () => {
    expect(cleanNote("  Use the   date box https://acme.example/x  first ")).toBe("Use the date box first");
    expect(cleanNote("x".repeat(200))).toHaveLength(160);
  });
});
