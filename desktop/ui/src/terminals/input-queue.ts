// Keys and pastes to one session, in order: one `term.input` in flight at a time; whatever is
// typed meanwhile is joined into the next request (at most `max` bytes each, under the host's
// 64 KiB limit). Pure (the sender is injected): tested in input-queue.test.ts.

export type Send = (bytes: Uint8Array) => Promise<void>;

export class InputQueue {
  private parts: Uint8Array[] = [];
  private size = 0;
  private busy = false;
  private closed = false;

  constructor(
    private readonly send: Send,
    private readonly max = 32 * 1024,
    /** A request failed: what was waiting is dropped (never replayed out of order). */
    private readonly onError: (e: unknown) => void = () => {},
  ) {}

  /** Bytes waiting (not counting the request in flight). */
  get pending(): number {
    return this.size;
  }

  push(bytes: Uint8Array): void {
    if (this.closed || bytes.length === 0) return;
    this.parts.push(bytes);
    this.size += bytes.length;
    if (!this.busy) void this.pump();
  }

  /** Drop what waits (the connection went away). */
  clear(): void {
    this.parts = [];
    this.size = 0;
  }

  /** Nothing more is sent, ever. */
  close(): void {
    this.closed = true;
    this.clear();
  }

  private take(): Uint8Array {
    const n = Math.min(this.size, this.max);
    const out = new Uint8Array(n);
    let at = 0;
    while (at < n) {
      const head = this.parts[0];
      const room = n - at;
      if (head.length <= room) {
        out.set(head, at);
        at += head.length;
        this.parts.shift();
      } else {
        out.set(head.subarray(0, room), at);
        this.parts[0] = head.subarray(room);
        at += room;
      }
    }
    this.size -= n;
    return out;
  }

  private async pump(): Promise<void> {
    this.busy = true;
    try {
      while (this.size > 0 && !this.closed) {
        const chunk = this.take();
        try {
          await this.send(chunk);
        } catch (e) {
          this.clear();
          this.onError(e);
        }
      }
    } finally {
      this.busy = false;
    }
  }
}
