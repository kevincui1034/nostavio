import { describe, expect, it } from "vitest";
import { AMBIENT_FPS, AMBIENT_FRAME_MS, ambientDelay, ambientDue } from "./ambient";

describe("ambient clock throttle", () => {
  it("runs at 30 frames a second whatever the display rate", () => {
    expect(AMBIENT_FPS).toBe(30);
    expect(AMBIENT_FRAME_MS).toBeCloseTo(33.33, 2);
  });

  it("asks for a frame a little before the next tick is due, never negative or past one period", () => {
    expect(ambientDelay(0, -Infinity)).toBe(0);
    expect(ambientDelay(1000, 1000)).toBeCloseTo(AMBIENT_FRAME_MS - 4, 5);
    expect(ambientDelay(1010, 1000)).toBeCloseTo(AMBIENT_FRAME_MS - 14, 5);
    expect(ambientDelay(1100, 1000)).toBe(0);
    expect(ambientDelay(900, 1000)).toBe(AMBIENT_FRAME_MS);
  });

  it("a frame carries a tick once half a period has passed, so 240 Hz frames tick 30 times a second", () => {
    expect(ambientDue(0, -Infinity)).toBe(true);
    expect(ambientDue(1004, 1000)).toBe(false);
    expect(ambientDue(1017, 1000)).toBe(true);
    // Simulate a 240 Hz display: the clock asks for a frame after ambientDelay, the next vsync
    // carries the tick. Over one second that is 30 ticks (give or take one at the edges).
    const vsync = 1000 / 240;
    let last = -Infinity;
    let t = 0;
    let ticks = 0;
    while (t < 1000) {
      const ask = t + ambientDelay(t, last);
      const frame = Math.ceil(ask / vsync) * vsync;
      if (ambientDue(frame, last)) {
        last = frame;
        ticks++;
      }
      t = frame + 0.5;
    }
    expect(ticks).toBeGreaterThanOrEqual(29);
    expect(ticks).toBeLessThanOrEqual(31);
  });
});
