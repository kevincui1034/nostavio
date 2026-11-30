// Settings › a rule block's copy while it is being changed (round 4), without React: each change
// waits `pauseMs` before it is saved (one save for a run of clicks); a change that does not check
// out is never saved; and `flush` sends a save still waiting at once. The block calls `flush`
// when it unmounts, so leaving its page, leaving Settings or a Basic switch right after an edit
// still sends it. Tested in draft.test.ts.

export type Timers = { set: (fn: () => void, ms: number) => number; clear: (id: number | undefined) => void };

export function createDraft<T>({ save, check, pauseMs, timers, settled }: {
  /** Sends one value (the latest save function is read each time). */
  save: () => (v: T) => void;
  check: (v: T) => string | null;
  pauseMs: number;
  timers: Timers;
  /** The waiting save went out on its own (the block shows the stored value again). */
  settled?: () => void;
}) {
  let timer: number | undefined;
  let pending: { value: T } | null = null;
  return {
    change(next: T): void {
      timers.clear(timer);
      timer = undefined;
      if (check(next) !== null) {
        pending = null;
        return;
      }
      pending = { value: next };
      timer = timers.set(() => {
        timer = undefined;
        const p = pending;
        pending = null;
        if (p) save()(p.value);
        settled?.();
      }, pauseMs);
    },
    /** Send what is waiting now (no-op when nothing waits). */
    flush(): void {
      timers.clear(timer);
      timer = undefined;
      const p = pending;
      pending = null;
      if (p) save()(p.value);
    },
    waiting: (): boolean => pending !== null,
  };
}

export type Draft<T> = ReturnType<typeof createDraft<T>>;
