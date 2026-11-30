import { describe, expect, it } from "vitest";
import type { Preferences } from "../host/gen";
import {
  NO_DRAFTS,
  nextDraft,
  savedNext,
  savedTerms,
  savedWant,
  savedWhere,
  termsDraft,
  wantMissing,
  whereDraft,
  withDraft,
  type DraftStep,
  type Drafts,
} from "./drafts";
import { STEPS, type StepId } from "./flow";
import { enterAction, submitsOnEnter } from "./keys";
import { EMPTY_PREFERENCES } from "./prefs";

const saved = (patch: Partial<Preferences> = {}): Preferences => ({ ...EMPTY_PREFERENCES, ...patch });

/**
 * The flow as use-boarding.ts runs it (round 5): one drafts object for the whole flow. WHAT YOU
 * WANT's card holds three parts (`next`, `where`, `terms`) and reads all three when it mounts;
 * TOOLS, YOUR WORK and GO have no entries of their own. Each step "visited" reads what its face
 * reads.
 */
function flow(prefs: Preferences) {
  let drafts: Drafts = NO_DRAFTS;
  const read = (step: StepId) => {
    switch (step) {
      case "want":
        return { next: nextDraft(drafts, prefs, ["mid", "senior", "staff"]), where: whereDraft(drafts, prefs), terms: termsDraft(drafts, prefs) };
      default:
        // TOOLS, YOUR WORK, GO: the host (and the import screen's session) hold their state.
        return undefined;
    }
  };
  return {
    read,
    edit(part: DraftStep) {
      if (part === "next")
        drafts = withDraft(drafts, "next", { ...nextDraft(drafts, prefs, []), direction: "different", roles: ["Data Engineer"], levels: ["senior"], text: "Analytics En" });
      if (part === "where") drafts = withDraft(drafts, "where", { ...whereDraft(drafts, prefs), locations: ["Lisbon"], workModes: ["hybrid"], relocate: true, text: "Por" });
      if (part === "terms")
        drafts = withDraft(drafts, "terms", { ...termsDraft(drafts, prefs), salaryMin: 90000, currency: "EUR", authorizedIn: ["Portugal"], text: "Spa" });
    },
    get drafts() {
      return drafts;
    },
  };
}

const PARTS: DraftStep[] = ["next", "where", "terms"];

describe("the flow keeps WHAT YOU WANT's entries, both directions", () => {
  for (const part of PARTS) {
    it(`${part}: edited, back to every earlier step, forward to GO, back again: nothing lost`, () => {
      const f = flow(saved({ roles: ["Platform Engineer"], workModes: ["remote"] }));
      const before = f.read("want");
      f.edit(part);
      const edited = f.read("want");
      expect(edited).not.toEqual(before);
      const at = STEPS.indexOf("want");
      for (let i = at - 1; i >= 0; i--) f.read(STEPS[i]);
      expect(f.read("want")).toEqual(edited);
      for (let i = at + 1; i < STEPS.length; i++) f.read(STEPS[i]);
      for (let i = STEPS.length - 1; i > at; i--) f.read(STEPS[i]);
      expect(f.read("want")).toEqual(edited);
    });
  }

  it("the steps without entries read none, wherever the flow has been", () => {
    const f = flow(saved());
    for (const part of PARTS) f.edit(part);
    for (const step of STEPS) if (step !== "want") expect(f.read(step)).toBeUndefined();
  });

  it("one part's unsaved entries survive editing another part", () => {
    const f = flow(saved());
    f.edit("where");
    const where = f.read("want")?.where;
    f.edit("next");
    f.edit("terms");
    expect(f.read("want")?.where).toEqual(where);
    expect(f.drafts.next?.roles).toEqual(["Data Engineer"]);
  });

  it("an untouched part starts from what is saved", () => {
    const p = saved({ roles: ["Backend Engineer"], levels: ["senior"], locations: ["Tacoma, WA"], workModes: ["hybrid"], salaryMin: 100000 });
    expect(nextDraft(NO_DRAFTS, p, ["mid"])).toMatchObject({ roles: ["Backend Engineer"], levels: ["senior"], text: "" });
    expect(whereDraft(NO_DRAFTS, p)).toMatchObject({ locations: ["Tacoma, WA"], workModes: ["hybrid"] });
    expect(termsDraft(NO_DRAFTS, p)).toMatchObject({ salaryMin: 100000 });
  });
});

describe("levels start from the experience only until the step is saved", () => {
  it("fresh preferences take the suggested levels", () => {
    expect(nextDraft(NO_DRAFTS, saved(), ["entry", "mid"]).levels).toEqual(["entry", "mid"]);
  });
  it("once saved, the saved list stands, even empty (= from my experience)", () => {
    expect(nextDraft(NO_DRAFTS, saved({ roles: ["x"], levels: [] }), ["entry", "mid"]).levels).toEqual([]);
    expect(nextDraft(NO_DRAFTS, saved({ roles: ["x"], levels: ["staff"] }), ["entry"]).levels).toEqual(["staff"]);
  });
});

describe("saving writes the entries (a value still in the field counts)", () => {
  it("roles and level, places and modes, pay and countries", () => {
    const p = saved({ roles: ["A"], locations: ["B"], authorizedIn: ["C"] });
    expect(savedNext(p, { direction: "step-up", roles: ["A"], levels: ["senior"], text: " Staff Engineer " })).toMatchObject({
      direction: "step-up",
      roles: ["A", "Staff Engineer"],
      levels: ["senior"],
      locations: ["B"],
    });
    expect(savedWhere(p, { locations: ["B"], workModes: ["onsite"], relocate: true, text: "Porto" })).toMatchObject({
      locations: ["B", "Porto"],
      workModes: ["onsite"],
      relocate: true,
      roles: ["A"],
    });
    expect(savedTerms(p, { salaryMin: 1, currency: "GBP", authorizedIn: ["C"], needsSponsorship: true, text: "" })).toMatchObject({
      authorizedIn: ["C"],
      currency: "GBP",
      needsSponsorship: true,
    });
  });
});

describe("WHAT YOU WANT as one card", () => {
  const next = { direction: "same" as const, roles: [], levels: [], text: "" };
  const where = { locations: [], workModes: [], relocate: false, text: "" };
  const terms = { salaryMin: null, currency: "USD" as const, authorizedIn: [], needsSponsorship: false, text: "" };

  it("saves all three parts at once, each field's pending value included", () => {
    const p = savedWant(
      saved({ roles: ["Old"] }),
      { ...next, roles: ["A"], text: "B", levels: ["mid"] },
      { ...where, locations: ["Tacoma, WA"], workModes: ["hybrid"], text: "Lisbon" },
      { ...terms, salaryMin: 120000, authorizedIn: ["United States"], text: "Portugal", needsSponsorship: true },
    );
    expect(p).toMatchObject({
      roles: ["A", "B"],
      levels: ["mid"],
      locations: ["Tacoma, WA", "Lisbon"],
      workModes: ["hybrid"],
      salaryMin: 120000,
      authorizedIn: ["United States", "Portugal"],
      needsSponsorship: true,
    });
  });

  it("Next waits for a role, then a mode, then a place unless remote only", () => {
    expect(wantMissing(next, where)).toBe("role");
    expect(wantMissing({ ...next, text: "Typed role" }, where)).toBe("mode");
    expect(wantMissing({ ...next, roles: ["A"] }, { ...where, workModes: ["onsite"] })).toBe("place");
    expect(wantMissing({ ...next, roles: ["A"] }, { ...where, workModes: ["onsite"], text: "Lisbon" })).toBeNull();
    expect(wantMissing({ ...next, roles: ["A"] }, { ...where, workModes: ["remote"] })).toBeNull();
    expect(wantMissing({ ...next, roles: ["A"] }, { ...where, workModes: ["remote", "hybrid"] })).toBe("place");
  });
});

describe("Enter", () => {
  it("in an add field adds what is typed, and with nothing typed does nothing", () => {
    expect(enterAction({ adds: true, text: "Lisbon" })).toBe("add");
    expect(enterAction({ adds: true, text: "   " })).toBe("nothing");
    expect(enterAction({ adds: true, text: "" })).toBe("nothing");
  });

  it("in any other field does nothing", () => {
    expect(enterAction({ adds: false, text: "Juno Marsh" })).toBe("nothing");
  });

  it("never submits the step from a text field; a button keeps its own Enter", () => {
    for (const type of ["text", "", "email", "tel", "search"]) expect(submitsOnEnter("Enter", { tagName: "INPUT", type })).toBe(true);
    expect(submitsOnEnter("Enter", { tagName: "BUTTON", type: "submit" })).toBe(false);
    expect(submitsOnEnter("Enter", { tagName: "INPUT", type: "checkbox" })).toBe(false);
    expect(submitsOnEnter("a", { tagName: "INPUT", type: "text" })).toBe(false);
    expect(submitsOnEnter("Enter", null)).toBe(false);
  });
});
