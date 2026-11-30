import { describe, expect, it } from "vitest";
import { detectedAgents } from "../host/mock-chat";
import { NAV, hrefOf, parseHash, type Route } from "../shell/router";
import { firstRouteRedirect, isLanding } from "./landing";
import { fixture, status } from "./test-fixtures";

const ready = detectedAgents(["claude"]);
const finished = () => status();
const firstRun = () => status({ resumeImported: false });
const noChrome = () => status({ chrome: { ...fixture.status.chrome, profileReady: false } });

describe("the first route", () => {
  it("lands on Home: an empty hash is Home, and Home is first in the top bar", () => {
    expect(parseHash("")).toEqual({ view: "home" });
    expect(parseHash("#")).toEqual({ view: "home" });
    expect(parseHash("#/")).toEqual({ view: "home" });
    expect(parseHash("#/home")).toEqual({ view: "home" });
    expect(hrefOf({ view: "home" })).toBe("#/home");
    expect(NAV[0]).toEqual({ view: "home", label: "HOME" });
  });

  it("keeps a user who finished first run on Home", () => {
    expect(firstRouteRedirect({ view: "home" }, finished(), ready)).toBeNull();
  });

  it("sends a new user to boarding first, from Home or the bare deck", () => {
    expect(firstRouteRedirect({ view: "home" }, firstRun(), ready)).toEqual({ view: "boarding" });
    expect(firstRouteRedirect({ view: "deck", appId: null }, firstRun(), ready)).toEqual({ view: "boarding" });
    expect(firstRouteRedirect({ view: "home" }, noChrome(), ready)).toEqual({ view: "boarding" });
    expect(firstRouteRedirect({ view: "home" }, finished(), detectedAgents(["none"]))).toEqual({ view: "boarding" });
  });

  it("does not take an unknown agent lookup for a first run", () => {
    expect(firstRouteRedirect({ view: "home" }, finished(), null)).toBeNull();
  });

  it("never redirects a link that names a place", () => {
    const kept: Route[] = [
      { view: "deck", appId: "app-fernway" },
      { view: "settings", page: "agents" },
      { view: "jobs", key: "greenhouse:fernway:1" },
      { view: "chat", chatId: "chat-tidewatch" },
      { view: "takeover", appId: "app-fernway" },
      { view: "import" },
      { view: "boarding" },
    ];
    for (const route of kept) {
      expect(isLanding(route)).toBe(false);
      expect(firstRouteRedirect(route, firstRun(), ready)).toBeNull();
    }
  });
});

describe("a dossier sheet in the route (`#/deck/a/<id>/<sheet>`)", () => {
  it("reads and writes a sheet with an application", () => {
    expect(parseHash("#/deck/a/app-fernway/track")).toEqual({ view: "deck", appId: "app-fernway", sheet: "track" });
    expect(hrefOf({ view: "deck", appId: "app-fernway", sheet: "track" })).toBe("#/deck/a/app-fernway/track");
    for (const sheet of ["proof", "resume", "answers", "log", "track", "posting"] as const) {
      const route: Route = { view: "deck", appId: "app x/1", sheet };
      expect(parseHash(hrefOf(route))).toEqual(route);
    }
  });

  it("keeps the old deep links exactly as they were", () => {
    expect(parseHash("#/deck")).toEqual({ view: "deck", appId: null });
    expect(parseHash("#/deck/a/app-fernway")).toEqual({ view: "deck", appId: "app-fernway" });
    expect(hrefOf({ view: "deck", appId: "app-fernway" })).toBe("#/deck/a/app-fernway");
    expect(parseHash("#/takeover/app-fernway")).toEqual({ view: "takeover", appId: "app-fernway" });
    expect(parseHash("#/nope")).toEqual({ view: "deck", appId: null });
  });

  it("ignores a sheet it does not know, and a sheet without an application", () => {
    expect(parseHash("#/deck/a/app-fernway/nope")).toEqual({ view: "deck", appId: "app-fernway" });
    expect(parseHash("#/deck/a/app-fernway/toString")).toEqual({ view: "deck", appId: "app-fernway" });
    expect(parseHash("#/deck/x/y/track")).toEqual({ view: "deck", appId: null });
    expect(hrefOf({ view: "deck", appId: null, sheet: "track" })).toBe("#/deck");
  });
});
