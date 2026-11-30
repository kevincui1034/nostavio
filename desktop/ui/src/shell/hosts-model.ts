// The host switcher, pure: the address check (as the window's bridge checks it) and pairing
// failures in plain words, and the host chip's label.

import type { ConnView, HostView } from "../host/transport";

export type HostLabel = { name: string; mode: string | null; live: boolean; revoked?: boolean };

/**
 * The host chip: `THIS PC · SANDBOX`, `THIS PC · DEMO`, `STUDIO PC`, `RECONNECTING`... A PC that
 * revoked this device reads `STUDIO PC · REVOKED` with the citron dot (the window is back on this
 * PC) until the next switch; the switcher says the rest.
 */
export function hostLabel(s: {
  conn: ConnView;
  host: HostView;
  sandbox: boolean;
  demo: boolean;
  revokedBy: string | null;
}): HostLabel {
  const { conn, host, sandbox, demo, revokedBy } = s;
  const name = host.kind === "remote" ? host.name.toUpperCase() : "THIS PC";
  if (conn.state === "offline" && conn.code === "revoked") return { name, mode: "REVOKED", live: false, revoked: true };
  if (revokedBy && host.kind === "local") return { name: revokedBy.toUpperCase(), mode: "REVOKED", live: false, revoked: true };
  if (conn.state === "connecting") return { name, mode: "CONNECTING", live: false };
  if (conn.state === "reconnecting") return { name, mode: "RECONNECTING", live: false };
  if (conn.state === "offline") return { name, mode: "OFFLINE", live: false };
  if (sandbox) return { name, mode: "SANDBOX", live: true };
  if (demo || conn.state === "demo" || (conn.state === "connected" && conn.demo)) return { name, mode: "DEMO", live: true };
  return { name, mode: null, live: true };
}

/** `100.64.0.7:7420`, with or without `ws://`. Mirrors `nv-shell` `hosts::check_addr`. */
export function checkAddr(input: string): { ok: true; addr: string } | { ok: false; reason: string } {
  const s = input.trim().replace(/^ws:\/\//i, "").replace(/\/+$/, "");
  if (!s) return { ok: false, reason: "Type the address shown on that PC" };
  if (/\s/.test(s)) return { ok: false, reason: "The address has a space in it" };
  const at = s.lastIndexOf(":");
  const host = at > 0 ? s.slice(0, at) : "";
  const port = at > 0 ? Number(s.slice(at + 1)) : NaN;
  if (!host || !Number.isInteger(port) || port <= 0 || port > 65535) return { ok: false, reason: "Add the port, as in 100.64.0.7:7420" };
  return { ok: true, addr: s };
}

/** The one-time code as typed: digits only (spaces and dashes dropped). */
export function cleanCode(input: string): string {
  return input.replace(/[\s-]+/g, "");
}

/**
 * Why pairing with another PC failed, in plain words. The bridge wraps the host's own words
 * (`wrong code`, `the code expired; …`, `the host declined the pairing`, `cannot reach …`) in
 * a `pair_rejected` error; a bad address comes back as `bad_request` with its own line.
 */
export function pairFailure(e: { code: string; message: string }): string {
  const m = e.message.toLowerCase();
  if (e.code === "bad_request") return e.message;
  if (e.code === "proto_mismatch") return "That PC runs another version";
  if (m.includes("wrong")) return "Wrong code";
  if (m.includes("expired") || m.includes("no pairing code")) return "Code expired";
  if (m.includes("declined") || m.includes("did not confirm") || m.includes("cancelled") || m.includes("revoked")) return "That PC declined";
  if (
    e.code === "unavailable" ||
    e.code === "timeout" ||
    m.includes("reach") ||
    m.includes("refused") ||
    m.includes("timed out") ||
    m.includes("connect")
  ) {
    return "Could not reach it";
  }
  return "Pairing failed";
}

/** ↑/↓ (and Home/End) over the host rows: the next index, or null for other keys. */
export function nextRow(key: string, index: number, count: number): number | null {
  if (count <= 0) return null;
  if (key === "ArrowDown") return (index + 1) % count;
  if (key === "ArrowUp") return (index - 1 + count) % count;
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  return null;
}
