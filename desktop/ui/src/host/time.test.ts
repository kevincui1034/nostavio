import { afterEach, describe, expect, it } from "vitest";
import { parseJobUrl } from "../deck/model";
import { parseHash, hrefOf, type Route } from "../shell/router";
import { ago, agoWords, clock, clockSeconds, duration, nowMs, setDemoClock, toIso, zoneOf } from "./time";

describe("agoWords", () => {
  it("never says NOW AGO", () => {
    const now = Date.parse("2026-11-20T09:00:00Z");
    expect(agoWords("2026-11-20T08:59:30Z", now)).toBe("NOW");
    expect(agoWords("2026-11-20T07:00:00Z", now)).toBe("2H AGO");
  });
});

describe("time", () => {
  afterEach(() => setDemoClock(null));

  it("formats local clock times from UTC instants", () => {
    const iso = "2026-11-20T09:05:07Z";
    const d = new Date(iso);
    const pad = (n: number) => String(n).padStart(2, "0");
    expect(clock(iso)).toBe(`${pad(d.getHours())}:${pad(d.getMinutes())}`);
    expect(clockSeconds(iso)).toBe(`${pad(d.getHours())}:${pad(d.getMinutes())}:07`);
    expect(clock("not a time")).toBe("");
  });

  it("names zones", () => {
    expect(zoneOf(0)).toBe("UTC");
    expect(zoneOf(60)).toBe("UTC+01:00");
    expect(zoneOf(-330)).toBe("UTC-05:30");
  });

  it("durations and ages", () => {
    expect(duration(72)).toBe("01:12");
    expect(duration(3725)).toBe("62:05");
    const now = Date.parse("2026-11-20T09:00:00Z");
    expect(ago("2026-11-20T08:58:00Z", now)).toBe("2m");
    expect(ago("2026-11-20T07:00:00Z", now)).toBe("2h");
    expect(ago("2026-11-17T09:00:00Z", now)).toBe("3d");
  });

  it("the demo clock starts at the fixture's now", () => {
    setDemoClock("2026-11-20T09:00:00Z");
    expect(Math.abs(nowMs() - Date.parse("2026-11-20T09:00:00Z"))).toBeLessThan(1000);
    expect(toIso(Date.parse("2026-11-20T09:00:00.123Z"))).toBe("2026-11-20T09:00:00Z");
  });
});

describe("router", () => {
  it("round-trips every route", () => {
    const routes: Route[] = [
      { view: "home" },
      { view: "deck", appId: null },
      { view: "deck", appId: "app-fernway" },
      { view: "bank", sheet: null },
      { view: "bank", sheet: "skills" },
      { view: "bank", sheet: "you" },
      { view: "bank", sheet: "work" },
      { view: "jobs", key: null },
      { view: "jobs", key: "workday:tallowind.wd5.careers:R-10422" },
      { view: "terminals", sessionId: "term 1" },
      { view: "devices" },
      { view: "settings" },
      { view: "boarding" },
      { view: "takeover", appId: "app-kestrel" },
    ];
    for (const r of routes) expect(parseHash(hrefOf(r))).toEqual(r);
    // The landing: an empty hash is Home (the shell sends a first run on to boarding).
    expect(parseHash("")).toEqual({ view: "home" });
    expect(parseHash("#/bank/nope")).toEqual({ view: "bank", sheet: null });
    expect(parseHash("#/jobs/x/y")).toEqual({ view: "jobs", key: null });
  });
});

describe("parseJobUrl", () => {
  it("accepts links and bare domains, refuses junk", () => {
    expect(parseJobUrl("https://boards.greenhouse.io/fernway/jobs/1")).toMatchObject({ ok: true, company: "Fernway" });
    expect(parseJobUrl("careers.halden.example/jobs/2")).toMatchObject({ ok: true, company: "Halden" });
    expect(parseJobUrl("http://127.0.0.1:5173/greenhouse?posting=1").ok).toBe(true);
    expect(parseJobUrl("not a link").ok).toBe(false);
    expect(parseJobUrl("ftp://x.example").ok).toBe(false);
  });
});
