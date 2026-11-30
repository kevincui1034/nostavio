// Takeover input to the host: one `tab.input` in flight, in order; moves (and wheel steps)
// still waiting are merged; a failed request drops what waited. `pause` (connection lost)
// drops and refuses input until `resume`; `close` (hand back) is final: after it nothing is
// ever sent, not even a request that was waiting for the one in flight. Pure (the send is
// injected): tested in takeover.test.ts.

import type { TabInput } from "../host/gen";

export type SendInput = (input: TabInput) => Promise<void>;

const BACKLOG = 512;

function sameMods(a: TabInput, b: TabInput): boolean {
  return (
    "shift" in a &&
    "shift" in b &&
    a.shift === b.shift &&
    a.ctrl === b.ctrl &&
    a.alt === b.alt &&
    a.meta === b.meta
  );
}

export class InputSender {
  private queue: TabInput[] = [];
  private busy = false;
  private paused = false;
  private closed = false;

  constructor(private readonly send: SendInput) {}

  get isClosed(): boolean {
    return this.closed;
  }

  get accepting(): boolean {
    return !this.closed && !this.paused;
  }

  push(input: TabInput): void {
    if (!this.accepting) return;
    const last = this.queue[this.queue.length - 1];
    if (last && last.kind === "mouseMove" && input.kind === "mouseMove" && sameMods(last, input)) {
      last.x = input.x;
      last.y = input.y;
      return;
    }
    if (last && last.kind === "wheel" && input.kind === "wheel" && sameMods(last, input)) {
      last.x = input.x;
      last.y = input.y;
      last.dx += input.dx;
      last.dy += input.dy;
      return;
    }
    if (this.queue.length >= BACKLOG) return;
    this.queue.push({ ...input });
    if (!this.busy) void this.pump();
  }

  /** Connection lost: drop what waits and refuse input until `resume`. */
  pause(): void {
    this.paused = true;
    this.queue = [];
  }

  resume(): void {
    if (!this.closed) this.paused = false;
  }

  /** Hand back: final. */
  close(): void {
    this.closed = true;
    this.queue = [];
  }

  private async pump() {
    this.busy = true;
    try {
      while (this.queue.length > 0 && this.accepting) {
        const next = this.queue.shift();
        if (!next) break;
        // Checked right before each send: nothing leaves after `close` or `pause`.
        if (!this.accepting) break;
        try {
          await this.send(next);
        } catch {
          this.queue = [];
        }
      }
    } finally {
      this.busy = false;
    }
  }
}
