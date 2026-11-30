// Frames for the takeover canvas: the channel message layout (the Rust side's
// `takeover::frame_message`: a 16-byte little-endian header `width: u32, height: u32,
// seq: u64`, then the JPEG), and a newest-only scheduler so the canvas never falls behind:
// while one frame decodes, only the latest waiting frame is kept. Pure: tested in
// takeover.test.ts.

import type { TabFrame } from "../host/transport";

export const FRAME_HEADER = 16;

/** One channel message to a frame; `null` when it is too short to hold a header. */
export function parseFrameMessage(bytes: Uint8Array): TabFrame | null {
  if (bytes.length < FRAME_HEADER) return null;
  const view = new DataView(bytes.buffer, bytes.byteOffset, FRAME_HEADER);
  return {
    width: view.getUint32(0, true),
    height: view.getUint32(4, true),
    seq: Number(view.getBigUint64(8, true)),
    jpeg: bytes.subarray(FRAME_HEADER),
  };
}

/** Build a channel message (for tests and the mock): the inverse of `parseFrameMessage`. */
export function frameMessage(width: number, height: number, seq: number, jpeg: Uint8Array): Uint8Array {
  const out = new Uint8Array(FRAME_HEADER + jpeg.length);
  const view = new DataView(out.buffer);
  view.setUint32(0, width, true);
  view.setUint32(4, height, true);
  view.setBigUint64(8, BigInt(seq), true);
  out.set(jpeg, FRAME_HEADER);
  return out;
}

/**
 * Runs `work` on the newest item only: an item arriving while one is worked on replaces any
 * item already waiting (never more than one queued); older sequence numbers are ignored.
 */
export class LatestOnly<T extends { seq: number }> {
  private busy = false;
  private waiting: T | null = null;
  private last = -1;
  private stopped = false;

  constructor(private readonly work: (item: T) => Promise<void>) {}

  push(item: T): void {
    if (this.stopped) return;
    // A screencast that restarts counts from 1 again.
    if (item.seq !== 0 && item.seq <= this.last && item.seq !== 1) return;
    this.last = item.seq;
    if (this.busy) {
      this.waiting = item;
      return;
    }
    void this.run(item);
  }

  /** Nothing more is worked on. */
  stop(): void {
    this.stopped = true;
    this.waiting = null;
  }

  private async run(first: T) {
    this.busy = true;
    let item: T | null = first;
    try {
      while (item && !this.stopped) {
        try {
          await this.work(item);
        } catch {
          // A frame that does not decode is skipped.
        }
        item = this.waiting;
        this.waiting = null;
      }
    } finally {
      this.busy = false;
    }
  }
}
