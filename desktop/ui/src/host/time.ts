// Time as the person at this PC reads it. Every host timestamp is an RFC 3339 instant in UTC
// (`2026-11-20T09:00:00Z`); everything shown is this PC's local time, with the zone in mono
// where it matters (`UTC+01:00`). Replaces the website's format.ts, which sliced local ISO
// strings on a sample clock.
//
// The clock: the live window uses the wall clock. The browser demo starts at the fixture's
// fixed "now" and runs forward from there in real seconds (`setDemoClock`), so live mock events
// sit right after the fixture's own times (the playbook's "share a clock" trap).

import { useEffect, useState } from "react";

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const pad = (n: number) => String(n).padStart(2, "0");

let demoBase: { at: number; real: number } | null = null;

/** Run the clock from `iso` (the demo fixture's now); `null` goes back to the wall clock. */
export function setDemoClock(iso: string | null): void {
  demoBase = iso ? { at: Date.parse(iso), real: Date.now() } : null;
}

/** Milliseconds since the epoch on the window's clock. Call in effects and handlers. */
export function nowMs(): number {
  return demoBase ? demoBase.at + (Date.now() - demoBase.real) : Date.now();
}

/** RFC 3339 in UTC without milliseconds, like the host writes. */
export function toIso(ms: number): string {
  return new Date(ms).toISOString().replace(/\.\d{3}Z$/, "Z");
}

export function nowIso(): string {
  return toIso(nowMs());
}

function local(iso: string): Date | null {
  const t = Date.parse(iso);
  return Number.isNaN(t) ? null : new Date(t);
}

/** `09:41` local. */
export function clock(iso: string): string {
  const d = local(iso);
  return d ? `${pad(d.getHours())}:${pad(d.getMinutes())}` : "";
}

/** `09:41:07` local. */
export function clockSeconds(iso: string): string {
  const d = local(iso);
  return d ? `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}` : "";
}

/** `15 Nov` local. */
export function day(iso: string): string {
  const d = local(iso);
  return d ? `${d.getDate()} ${MONTHS[d.getMonth()]}` : "";
}

/** Local calendar parts, for the postmark. */
export function dateParts(iso: string): { year: number; date: number; month: string } {
  const d = local(iso) ?? new Date(0);
  return { year: d.getFullYear(), date: d.getDate(), month: MONTHS[d.getMonth()].toUpperCase() };
}

/** `UTC+01:00`, `UTC-05:30`; `UTC` at zero. Offset in minutes east of UTC. */
export function zoneOf(offsetMinutes: number): string {
  if (offsetMinutes === 0) return "UTC";
  const sign = offsetMinutes > 0 ? "+" : "-";
  const m = Math.abs(offsetMinutes);
  return `UTC${sign}${pad(Math.floor(m / 60))}:${pad(m % 60)}`;
}

/** This PC's zone at that instant. */
export function zone(iso: string): string {
  const d = local(iso);
  return d ? zoneOf(-d.getTimezoneOffset()) : "UTC";
}

/** 72 → `01:12`; 3725 → `62:05` (minutes keep counting). */
export function duration(sec: number): string {
  const s = Math.max(0, Math.floor(sec));
  return `${pad(Math.floor(s / 60))}:${pad(s % 60)}`;
}

/** Compact age for rows: `now`, `5m`, `2h`, `3d`, `6w`. */
export function ago(iso: string, now: number): string {
  const t = Date.parse(iso);
  if (Number.isNaN(t)) return "";
  const s = Math.max(0, Math.floor((now - t) / 1000));
  if (s < 60) return "now";
  if (s < 3_600) return `${Math.floor(s / 60)}m`;
  if (s < 86_400) return `${Math.floor(s / 3_600)}h`;
  if (s < 1_209_600) return `${Math.floor(s / 86_400)}d`;
  return `${Math.floor(s / 604_800)}w`;
}

/** Mono words for a past instant: `NOW`, `5M AGO`, `2H AGO` (`UPDATED NOW`, never `NOW AGO`). */
export function agoWords(iso: string, now: number): string {
  const a = ago(iso, now).toUpperCase();
  return a === "NOW" || a === "" ? a : `${a} AGO`;
}

/** Seconds between two host timestamps (or one and now). */
export function secondsBetween(from: string, to: number | string): number {
  const a = Date.parse(from);
  const b = typeof to === "number" ? to : Date.parse(to);
  return Number.isNaN(a) || Number.isNaN(b) ? 0 : Math.max(0, Math.floor((b - a) / 1000));
}

/** The window's clock, re-read every `everyMs` while `on` (paused while the tab is hidden). */
export function useNow(everyMs = 1000, on = true): number {
  const [now, setNow] = useState(nowMs);
  useEffect(() => {
    if (!on) return;
    let timer: number | undefined;
    const start = () => {
      if (timer !== undefined || document.visibilityState !== "visible") return;
      timer = window.setInterval(() => setNow(nowMs()), everyMs);
    };
    const stop = () => {
      window.clearInterval(timer);
      timer = undefined;
    };
    const onVisibility = () => {
      if (document.visibilityState === "visible") {
        setNow(nowMs());
        start();
      } else stop();
    };
    start();
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      stop();
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [everyMs, on]);
  return now;
}
