// Round 7: Settings › Applying › ANSWERED FOR YOU, pure.

import { describe, expect, it } from "vitest";
import type { Settings, WillingnessTopic } from "../host/gen";
import { afyOf, afyShown, changedRows, topicLine, topicOn, topicsOf, withAfy, withTopic } from "./answers-for-you.logic";

const base = { answers: "automatic" } as Settings;
const topic = (id: string, name: string): WillingnessTopic => ({ id, name, positive: [], negative: [], favourable: "Yes", favourableNegative: "No", optionSets: [["Yes", "No"]] });

describe("ANSWERED FOR YOU", () => {
  it("reads an older host's settings as the defaults: say yes, decline, every topic on", () => {
    expect(afyOf({})).toEqual({ willingness: "sayYes", selfIdentify: "decline", topics: {} });
    expect(topicOn(afyOf({}), "onCall")).toBe(true);
    expect(changedRows(afyOf({}))).toEqual([]);
  });

  it("is shown only while Answers is Automatic", () => {
    expect(afyShown({ answers: "automatic" })).toBe(true);
    expect(afyShown({ answers: "semiManual" })).toBe(false);
  });

  it("switches one topic off and back on (on is the default: no entry)", () => {
    const off = withTopic(base, "travel", false);
    expect(off.answersForYou?.topics).toEqual({ travel: false });
    expect(topicOn(afyOf(off), "travel")).toBe(false);
    expect(topicOn(afyOf(off), "onCall")).toBe(true);
    expect(changedRows(afyOf(off))).toEqual(["afy-topics"]);
    expect(withTopic(off, "travel", true).answersForYou?.topics).toEqual({});
  });

  it("keeps the rest of the block when one choice changes", () => {
    const s = withAfy(withTopic(base, "office", false), { willingness: "ask" });
    expect(s.answersForYou).toEqual({ willingness: "ask", selfIdentify: "decline", topics: { office: false } });
    expect(changedRows(afyOf(withAfy(base, { selfIdentify: "ask" })))).toEqual(["afy-self-id"]);
  });

  it("lists each topic once, with its favourable answer", () => {
    expect(topicsOf([topic("onCall", "On-call rotation"), topic("onCall", "On call (mine)"), topic(" ", "x"), topic("travel", "Travel for work")]).map((t) => t.name)).toEqual(["On-call rotation", "Travel for work"]);
    expect(topicLine(topic("onCall", "On-call rotation"))).toEqual({ name: "On-call rotation", answer: "YES" });
    expect(topicsOf(undefined)).toEqual([]);
  });
});
