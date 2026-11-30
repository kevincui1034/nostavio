import { describe, expect, it } from "vitest";
import { controlsFor, followMaximised } from "./window-controls.logic";

/** A window whose `isMaximized` answers are released by hand, in any order. */
function fakeWindow() {
  const pending: ((m: boolean) => void)[] = [];
  let changed: (() => void) | null = null;
  let stopped = false;
  return {
    win: {
      isMaximized: () => new Promise<boolean>((resolve) => pending.push(resolve)),
      onChange(fn: () => void) {
        changed = fn;
        return () => {
          stopped = true;
          changed = null;
        };
      },
    },
    answer: (i: number, m: boolean) => pending[i](m),
    asked: () => pending.length,
    change: () => changed?.(),
    stopped: () => stopped,
  };
}

const flush = () => new Promise((r) => setTimeout(r, 0));

describe("window controls", () => {
  it("minimise, then maximise or restore by the window's state, then close", () => {
    expect(controlsFor(false).map((c) => c.id)).toEqual(["minimise", "maximise", "close"]);
    expect(controlsFor(true).map((c) => c.id)).toEqual(["minimise", "restore", "close"]);
    expect(controlsFor(true).map((c) => c.label)).toEqual(["Minimise", "Restore", "Close"]);
    expect(controlsFor(false)[1].label).toBe("Maximise");
  });

  it("asks once at the start and again after each resize or focus change", async () => {
    const f = fakeWindow();
    const seen: boolean[] = [];
    followMaximised(f.win, (m) => seen.push(m));
    expect(f.asked()).toBe(1);
    f.answer(0, false);
    await flush();
    f.change();
    expect(f.asked()).toBe(2);
    f.answer(1, true);
    await flush();
    expect(seen).toEqual([false, true]);
  });

  it("drops an answer older than the newest question", async () => {
    const f = fakeWindow();
    const seen: boolean[] = [];
    followMaximised(f.win, (m) => seen.push(m));
    f.change(); // maximised, say, while the first answer is still on its way
    f.answer(1, true);
    await flush();
    f.answer(0, false); // the stale one arrives late
    await flush();
    expect(seen).toEqual([true]);
  });

  it("stops listening and ignores answers after stop", async () => {
    const f = fakeWindow();
    const seen: boolean[] = [];
    const stop = followMaximised(f.win, (m) => seen.push(m));
    stop();
    expect(f.stopped()).toBe(true);
    f.answer(0, true);
    await flush();
    expect(seen).toEqual([]);
  });
});
