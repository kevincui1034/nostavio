import { describe, expect, it } from "vitest";
import { asPlatform, frameKindFor, platformFrom, shortcutLabel } from "./platform";

describe("platform", () => {
  it("the window's word wins, then the browser demo's flag, else Windows", () => {
    expect(platformFrom("macos", undefined)).toBe("macos");
    expect(platformFrom("windows", "macos")).toBe("windows");
    expect(platformFrom(undefined, "macos")).toBe("macos");
    expect(platformFrom(undefined, "linux")).toBe("linux");
    // An older window says nothing; a stray value is ignored.
    expect(platformFrom(undefined, undefined)).toBe("windows");
    expect(platformFrom("darwin", "beos")).toBe("windows");
    expect(platformFrom(7, "macos")).toBe("macos");
    expect(asPlatform("MACOS")).toBeNull();
  });

  it("the frame: drawn on Windows and Linux, the native traffic lights on macOS, none in a plain browser", () => {
    expect(frameKindFor(true, "windows", false)).toBe("drawn");
    expect(frameKindFor(true, "linux", false)).toBe("drawn");
    expect(frameKindFor(true, "macos", false)).toBe("native");
    expect(frameKindFor(false, "windows", false)).toBe("none");
    // The browser demo's ?platform= lays the bars out as the window would.
    expect(frameKindFor(false, "macos", true)).toBe("native");
    expect(frameKindFor(false, "windows", true)).toBe("drawn");
  });

  it("shortcut labels: ⌘ on macOS, CTRL elsewhere", () => {
    expect(shortcutLabel("windows", "f")).toBe("CTRL F");
    expect(shortcutLabel("linux", "f")).toBe("CTRL F");
    expect(shortcutLabel("macos", "f")).toBe("⌘ F");
  });
});
