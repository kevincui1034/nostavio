// Devices, pure: freshness, stable bearings on the orbit, labels, the pairing countdown and the
// ghost dart's phase. No React, no clock reads (callers pass `now`).

import { nextBearing } from "../deck/model";
import type { Device, DeviceKind } from "../host/gen";
import { ago, day } from "../host/time";

/** Seen within this long: cobalt keel and a slow pulse. */
export const FRESH_MS = 5 * 60_000;

export type Freshness = "fresh" | "older" | "never" | "revoked";

export function freshness(d: Pick<Device, "lastSeen" | "revoked">, now: number): Freshness {
  if (d.revoked) return "revoked";
  if (!d.lastSeen) return "never";
  const t = Date.parse(d.lastSeen);
  if (Number.isNaN(t)) return "never";
  return now - t <= FRESH_MS ? "fresh" : "older";
}

/** Seen on this PC's calendar day (local time). Revoked devices do not count. */
export function seenToday(d: Pick<Device, "lastSeen" | "revoked">, now: number): boolean {
  if (d.revoked || !d.lastSeen) return false;
  const t = Date.parse(d.lastSeen);
  if (Number.isNaN(t)) return false;
  const a = new Date(t);
  const b = new Date(now);
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
}

/** Paired first, placed first: by `pairedAt`, then id. */
function byPairing(a: Pick<Device, "id" | "pairedAt">, b: Pick<Device, "id" | "pairedAt">) {
  if (a.pairedAt !== b.pairedAt) return a.pairedAt < b.pairedAt ? -1 : 1;
  return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
}

/**
 * A stable bearing per device: each device, in pairing order, takes the middle of the widest
 * free arc. A newly paired device never moves the ones already parked (it pairs last).
 */
export function deviceBearings(devices: readonly Pick<Device, "id" | "pairedAt">[]): Record<string, number> {
  const out: Record<string, number> = {};
  const placed: number[] = [];
  for (const d of [...devices].sort(byPairing)) {
    const b = nextBearing(placed);
    out[d.id] = b;
    placed.push(b);
  }
  return out;
}

/** Where the next device will park (the ghost dart approaches here). */
export function ghostBearing(devices: readonly Pick<Device, "id" | "pairedAt">[]): number {
  return nextBearing(Object.values(deviceBearings(devices)));
}

export const KIND_LABEL: Record<DeviceKind, string> = { iphone: "IPHONE", windows: "WINDOWS", mac: "MAC", other: "DEVICE" };

/** The kind's word; `DEVICE` for a kind this window does not know (a newer host's or client's). */
export function kindLabel(kind: DeviceKind | string): string {
  return Object.prototype.hasOwnProperty.call(KIND_LABEL, kind) ? KIND_LABEL[kind as DeviceKind] : KIND_LABEL.other;
}

/** Right-aligned mono in the rail: `NOW`, `14M`, `3H`, `NEVER`, `REVOKED`. */
export function lastSeenLabel(d: Pick<Device, "lastSeen" | "revoked">, now: number): string {
  if (d.revoked) return "REVOKED";
  if (!d.lastSeen) return "NEVER";
  return ago(d.lastSeen, now).toUpperCase();
}

/** `IPHONE · PAIRED 11 NOV`. */
export function detailLabel(d: Pick<Device, "kind" | "pairedAt">): string {
  return `${kindLabel(d.kind)} · PAIRED ${day(d.pairedAt).toUpperCase()}`;
}

/** `26625510` → `2662 5510`; six digits read `731 284`. */
export function groupCode(code: string): string {
  const c = code.replace(/\s+/g, "");
  if (c.length === 6) return `${c.slice(0, 3)} ${c.slice(3)}`;
  return c.replace(/(.{4})(?=.)/g, "$1 ");
}

export type Countdown = {
  /** Whole seconds left (0 once expired). */
  left: number;
  /** `9:58`; `0:00` once expired. */
  label: string;
  /** Share of the code's life left, 1 → 0. */
  fraction: number;
  expired: boolean;
};

/** The pairing code's countdown. `issued` is when this window received it (ms). */
export function countdown(expires: string, issued: number, now: number): Countdown {
  const end = Date.parse(expires);
  if (Number.isNaN(end)) return { left: 0, label: "0:00", fraction: 0, expired: true };
  const ms = Math.max(0, end - now);
  const left = Math.ceil(ms / 1000);
  const life = Math.max(1, end - issued);
  return {
    left,
    label: `${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`,
    fraction: Math.max(0, Math.min(1, ms / life)),
    expired: ms <= 0,
  };
}

/** `pair.start` failed because the host has no Tailscale (the host says so in words). */
export function isTailscaleMissing(message: string): boolean {
  const m = message.toLowerCase();
  return m.includes("tailscale") && (m.includes("not installed") || m.includes("not found"));
}

/** The pass's `ADDRESS` row. */
export function addressLabel(tailscaleAddr: string | null, tailscaleMissing: boolean): { text: string; known: boolean } {
  if (tailscaleAddr) return { text: tailscaleAddr, known: true };
  return { text: tailscaleMissing ? "TAILSCALE NOT FOUND" : "NOT REACHABLE YET", known: false };
}

/* ------------------------------------------------------------------ */
/* The ghost dart                                                     */
/* ------------------------------------------------------------------ */

export type GhostPhase = "none" | "waiting" | "approaching" | "arriving" | "leaving";

/** How the last pairing ended, and when (ms). */
export type PairOutcome = { kind: "accepted" | "rejected" | "expired"; at: number };

/** How long the ghost takes to arrive (and solidify) or turn away (and fade). */
export const GHOST_EXIT_MS = 1700;

/**
 * The ghost dart: waits beyond the rim while a code is live, approaches on a dashed trail while
 * a device asks, then arrives (accepted) or turns away (rejected, expired) for a moment.
 */
export function ghostPhase(input: { codeLive: boolean; requested: boolean; outcome: PairOutcome | null; now: number }): GhostPhase {
  const { codeLive, requested, outcome, now } = input;
  if (requested) return "approaching";
  if (outcome && now - outcome.at < GHOST_EXIT_MS) return outcome.kind === "accepted" ? "arriving" : "leaving";
  if (codeLive) return "waiting";
  return "none";
}

/** Rail ↑/↓ (and Home/End): the next index to focus, or null for other keys. */
export function moveIndex(key: string, index: number, count: number): number | null {
  if (count <= 0) return null;
  switch (key) {
    case "ArrowDown":
      return Math.min(count - 1, index + 1);
    case "ArrowUp":
      return Math.max(0, index - 1);
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}
