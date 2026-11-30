// Round 7: the direct answers' words in the question card and the submit review.

import { describe, expect, it } from "vitest";
import type { Answer } from "../../host/gen";
import { HostError } from "../../host/transport";
import { answeredForYou, editFailLine, initialText, otherOptions, rememberWords, ruleWords, suggestedOption } from "./direct.logic";

const answer = (over: Partial<Answer>): Answer => ({
  question: "Q",
  answer: "Yes",
  words: 1,
  confidence: "ok",
  submitted: false,
  fieldRef: null,
  libraryId: null,
  source: "profile",
  section: "questions",
  ...over,
});

describe("the question asked directly", () => {
  it("says where Remember this keeps the answer", () => {
    expect(rememberWords(undefined)).toBe("for every application");
    expect(rememberWords({ kind: "global" })).toBe("for every application");
    expect(rememberWords({ kind: "employer", value: "Halden Freight" })).toBe("for Halden Freight");
    expect(rememberWords({ kind: "country", value: "Canada" })).toBe("for Canada");
    expect(rememberWords({ kind: "country", value: "United States" })).toBe("for the United States");
    expect(rememberWords({ kind: "employer", value: "  " })).toBe("for every application");
  });

  it("offers a suggestion only as one of the options, and pre-fills a text box with it", () => {
    expect(suggestedOption({ options: ["Yes", "No"], suggestion: "No" })).toBe("No");
    expect(suggestedOption({ options: ["Yes", "No"], suggestion: "no" })).toBeNull();
    expect(suggestedOption({ options: ["Yes", "No"] })).toBeNull();
    expect(initialText({ options: [], suggestion: " Two weeks after an offer " })).toBe("Two weeks after an offer");
    expect(initialText({ options: ["Yes", "No"], suggestion: "Yes" })).toBe("");
    expect(initialText({ options: [] })).toBe("");
  });
});

describe("ANSWERED FOR YOU", () => {
  it("lists only the answers Automatic mode chose that still stand", () => {
    const list = [
      answer({ question: "A", source: "answeredForYou", rule: "willingness.onCall" }),
      answer({ question: "B", source: "user" }),
      answer({ question: "C", source: "answeredForYou", answer: "  " }),
      answer({ question: "D", source: "library" }),
    ];
    expect(answeredForYou(list).map((a) => a.question)).toEqual(["A"]);
  });

  it("says the rule in plain words, the host's own first", () => {
    expect(ruleWords({ rule: "willingness.onCall", ruleNote: "Willingness (On-call rotation): the favourable answer." })).toBe("Willingness (On-call rotation): the favourable answer.");
    expect(ruleWords({ rule: "selfId.decline" })).toBe("Self-identification: the form's own decline option.");
    expect(ruleWords({ rule: "preference.start" })).toBe("Your start date rule.");
    expect(ruleWords({ rule: "willingness.travel", ruleNote: "  " })).toBe("Willingness question: the favourable answer.");
    expect(ruleWords({ rule: "similar" })).toContain("nearly identical");
    expect(ruleWords({})).toBe("Automatic mode's own rule.");
  });

  it("offers the field's other options, none for a text answer", () => {
    expect(otherOptions({ answer: "Yes", options: ["Yes", "No"] })).toEqual(["No"]);
    expect(otherOptions({ answer: "Two weeks" })).toEqual([]);
  });

  it("shows the host's sentence when it refuses a change, else one mono line", () => {
    expect(editFailLine(new HostError("conflict", "On this site the answer sits on an earlier step. Take over the tab to change it there."))).toContain("earlier step");
    expect(editFailLine(new HostError("unavailable", "x"))).toBe("THE HOST DID NOT ANSWER");
  });
});
