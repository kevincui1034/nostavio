import { describe, expect, it } from "vitest";
import { boundaryWords, caught, detailOf } from "./error-boundary.logic";

describe("the error boundary", () => {
  it("turns whatever was thrown into one capped line", () => {
    expect(detailOf(new TypeError("x is not a function\n    at Row"))).toBe("TypeError: x is not a function");
    expect(detailOf("plain words")).toBe("plain words");
    expect(detailOf(undefined)).toBe("Unknown error");
    expect(detailOf("")).toBe("Unknown error");
    const long = detailOf(new Error("y".repeat(400)));
    expect(long.length).toBe(200);
    expect(long.endsWith("…")).toBe(true);
  });

  it("fails on any thrown value", () => {
    expect(caught(new Error("no"))).toEqual({ failed: true, detail: "Error: no" });
    expect(caught(null)).toEqual({ failed: true, detail: "Unknown error" });
  });

  it("offers a way on that leads somewhere", () => {
    expect(boundaryWords("view").actions.map((a) => a.id)).toEqual(["retry", "home"]);
    // Home itself failed: `Back to Home` would bring the same page up again.
    expect(boundaryWords("view", true).actions.map((a) => a.id)).toEqual(["retry", "reload"]);
    // The window's own frame failed: nothing to go back to.
    expect(boundaryWords("window").actions.map((a) => a.id)).toEqual(["reload"]);
  });
});
