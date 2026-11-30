import { describe, expect, it } from "vitest";
import { pageDef } from "./pages";
import { DECIDING_ROW, WHEN_AUTOMATIC, landing, setWhenHint, whenHint } from "./when-hint";

describe("a hit on a row shown only in Automatic", () => {
  it("lands on Answers with the hint while Answers is Ask me", () => {
    for (const row of ["afy-willingness", "afy-self-id", "afy-topics"]) {
      expect(landing("applying", row, "semiManual")).toEqual({ row: DECIDING_ROW, hint: true });
      expect(landing("applying", row, "automatic")).toEqual({ row, hint: false });
      // Settings not loaded yet: wait for the row itself.
      expect(landing("applying", row, null)).toEqual({ row, hint: false });
    }
    // Every other row lands on itself.
    expect(landing("applying", "submission", "semiManual")).toEqual({ row: "submission", hint: false });
    expect(landing("looking", "roles", "semiManual")).toEqual({ row: "roles", hint: false });
    // The deciding row is on the same page, and is Basic.
    expect(pageDef("applying").rows.find((r) => r.id === DECIDING_ROW)?.level).toBe("basic");
    expect(WHEN_AUTOMATIC).toBe("Shown when Answers is Automatic");
  });

  it("keeps one page's hint until it is cleared", () => {
    setWhenHint("applying");
    expect(whenHint()).toBe("applying");
    setWhenHint(null);
    expect(whenHint()).toBeNull();
  });
});
