import { describe, expect, it } from "vitest";
import { NARROW_PX, TEXT_SIZES, railCollapsed, stepSize, textSizeOf } from "./view-state";

describe("the text size", () => {
  it("three steps, medium by default", () => {
    expect(TEXT_SIZES).toEqual(["s", "m", "l"]);
    expect(textSizeOf(null, null)).toBe("m");
  });

  it("the host's setting wins; this browser's copy until the host holds one", () => {
    expect(textSizeOf({ textSize: "l" }, "s")).toBe("l");
    expect(textSizeOf(null, "s")).toBe("s");
    expect(textSizeOf(undefined, "huge")).toBe("m");
    // An older host without `chat` in its settings: the stored copy.
    expect(textSizeOf({ textSize: undefined as unknown as "m" }, "l")).toBe("l");
  });

  it("steps are clamped", () => {
    expect(stepSize("m", 1)).toBe("l");
    expect(stepSize("l", 1)).toBe("l");
    expect(stepSize("s", -1)).toBe("s");
  });
});

describe("the rail", () => {
  it("starts collapsed on a narrow window while a chat is open, else open", () => {
    expect(railCollapsed(null, true, 1100)).toBe(true);
    expect(railCollapsed(null, false, 1100)).toBe(false);
    expect(railCollapsed(null, true, 1440)).toBe(false);
    expect(railCollapsed(null, true, NARROW_PX)).toBe(false);
  });

  it("the user's choice is kept for the window's life, whatever the width", () => {
    expect(railCollapsed(false, true, 1100)).toBe(false);
    expect(railCollapsed(true, false, 2560)).toBe(true);
  });
});
