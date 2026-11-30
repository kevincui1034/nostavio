import { afterEach, describe, expect, it } from "vitest";
import { clearDrafts, forgetFlow, getDrafts, getFlowMemory, remember, setDraft } from "./draft-store";
import { NO_DRAFTS, nextDraft, termsDraft, whereDraft } from "./drafts";
import { EMPTY_PREFERENCES } from "./prefs";

afterEach(() => {
  clearDrafts();
  forgetFlow();
});

describe("first run's drafts outlive the view (round 4 correction)", () => {
  it("what was typed is there when the view mounts again (Look around first, then back)", () => {
    // First visit: the person picks roles, a level and types a place, then looks around.
    const first = nextDraft(getDrafts(), EMPTY_PREFERENCES, ["mid"]);
    setDraft("next", { ...first, roles: ["Platform Engineer"], levels: ["senior"], text: "Site Reli" });
    setDraft("where", { ...whereDraft(getDrafts(), EMPTY_PREFERENCES), locations: ["Lisbon"], text: "Por" });

    // The view is gone; a new one reads the same drafts.
    const again = getDrafts();
    expect(nextDraft(again, EMPTY_PREFERENCES, ["mid"])).toEqual({ direction: "same", roles: ["Platform Engineer"], levels: ["senior"], text: "Site Reli" });
    expect(whereDraft(again, EMPTY_PREFERENCES).locations).toEqual(["Lisbon"]);
    expect(whereDraft(again, EMPTY_PREFERENCES).text).toBe("Por");
  });

  it("one step's entry never touches another's", () => {
    setDraft("terms", { ...termsDraft(getDrafts(), null), salaryMin: 95000 });
    setDraft("next", { direction: "step-up", roles: [], levels: [], text: "" });
    expect(getDrafts().terms?.salaryMin).toBe(95000);
    expect(getDrafts().next?.direction).toBe("step-up");
  });

  it("an empty level choice is kept as chosen, not refilled from experience", () => {
    setDraft("next", { direction: "same", roles: ["Data Engineer"], levels: [], text: "" });
    expect(nextDraft(getDrafts(), EMPTY_PREFERENCES, ["entry", "mid", "senior"]).levels).toEqual([]);
  });

  it("the flow's end clears them", () => {
    setDraft("next", { direction: "same", roles: ["Data Engineer"], levels: [], text: "" });
    clearDrafts();
    expect(getDrafts()).toBe(NO_DRAFTS);
  });
});

describe("first run's own memory (round 5)", () => {
  it("YOUR WORK skipped and TOOLS shown are kept for the window's life, apart from the drafts", () => {
    expect(getFlowMemory()).toEqual({ workDone: false, toolsShown: false });
    remember({ workDone: true });
    remember({ toolsShown: true });
    // The flow's end clears the drafts, not this.
    clearDrafts();
    expect(getFlowMemory()).toEqual({ workDone: true, toolsShown: true });
  });

  it("a remember that changes nothing keeps the same object", () => {
    remember({ workDone: true });
    const before = getFlowMemory();
    remember({ workDone: true });
    expect(getFlowMemory()).toBe(before);
  });
});
