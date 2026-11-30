// A rule block's waiting save: one save for a run of changes, none for input that does not check
// out, and the save still waiting goes out when the block unmounts (`flush`), which is what a
// page switch, leaving Settings or a Basic switch right after an edit does to the block.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createDraft } from "./draft";

const timers = { set: (fn: () => void, ms: number) => setTimeout(fn, ms) as unknown as number, clear: (id: number | undefined) => clearTimeout(id) };

function make() {
  const sent: number[] = [];
  let settled = 0;
  const d = createDraft<number>({
    save: () => (v) => sent.push(v),
    check: (v) => (v < 0 ? "NOT BELOW ZERO" : null),
    pauseMs: 700,
    timers,
    settled: () => settled++,
  });
  return { d, sent, settled: () => settled };
}

describe("a waiting save", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("sends one save for a run of changes, after the pause", () => {
    const { d, sent, settled } = make();
    d.change(1);
    vi.advanceTimersByTime(300);
    d.change(2);
    vi.advanceTimersByTime(300);
    d.change(3);
    expect(sent).toEqual([]);
    vi.advanceTimersByTime(700);
    expect(sent).toEqual([3]);
    expect(settled()).toBe(1);
    expect(d.waiting()).toBe(false);
  });

  it("goes out at once when the block unmounts right after an edit (a page switch)", () => {
    const { d, sent } = make();
    d.change(5);
    expect(d.waiting()).toBe(true);
    d.flush();
    expect(sent).toEqual([5]);
    // The pause ending later sends nothing more.
    vi.advanceTimersByTime(2000);
    expect(sent).toEqual([5]);
  });

  it("sends nothing on unmount when nothing waits, or once it was sent", () => {
    const { d, sent } = make();
    d.flush();
    d.change(4);
    vi.advanceTimersByTime(700);
    d.flush();
    expect(sent).toEqual([4]);
  });

  it("never sends input that does not check out, and drops what waited before it", () => {
    const { d, sent } = make();
    d.change(2);
    d.change(-1);
    vi.advanceTimersByTime(2000);
    d.flush();
    expect(sent).toEqual([]);
  });

  it("uses the latest save function when it sends (the block re-rendered meanwhile)", () => {
    const first: number[] = [];
    const latest: number[] = [];
    let current = (v: number) => first.push(v);
    const d = createDraft<number>({ save: () => current, check: () => null, pauseMs: 700, timers });
    d.change(9);
    current = (v: number) => latest.push(v);
    d.flush();
    expect(first).toEqual([]);
    expect(latest).toEqual([9]);
  });
});
