import { describe, expect, it } from "vitest";
import { MAX_LINES, boxHeight, sendsOnEnter } from "./answer-box.logic";

describe("the answer box", () => {
  it("sends on Enter and breaks the line on Shift+Enter", () => {
    expect(sendsOnEnter({ key: "Enter", shiftKey: false })).toBe(true);
    expect(sendsOnEnter({ key: "Enter", shiftKey: true })).toBe(false);
    expect(sendsOnEnter({ key: "Enter", shiftKey: false, isComposing: true })).toBe(false);
    expect(sendsOnEnter({ key: "a", shiftKey: false })).toBe(false);
  });

  it("grows with an essay answer, one line at the least, then scrolls", () => {
    expect(boxHeight(35, 22, 35)).toEqual({ height: 35, multi: false });
    expect(boxHeight(79, 22, 35)).toEqual({ height: 79, multi: true });
    expect(boxHeight(2000, 22, 35)).toEqual({ height: 22 * MAX_LINES, multi: true });
  });
});
