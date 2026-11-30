import { afterEach, describe, expect, it } from "vitest";
import { EMPTY_MEMORY, hostKeyOf, memoryKey, parseMemory, placeOf, readMemory, samePlace, writeMemory, type StorageRef } from "./memory";
import { beginSession, markHere, notePlace, placeFor, resetRemember, sessionFor } from "./remember";

/** A storage in memory, like the browser's. */
function memoryStorage(): { ref: StorageRef; data: Map<string, string> } {
  const data = new Map<string, string>();
  return {
    data,
    ref: () => ({
      getItem: (k: string) => data.get(k) ?? null,
      setItem: (k: string, v: string) => void data.set(k, v),
    }),
  };
}

/** A storage that throws on every call (a private window, blocked site data). */
const throwing: StorageRef = () => ({
  getItem: () => {
    throw new Error("blocked");
  },
  setItem: () => {
    throw new Error("blocked");
  },
});

/** Reaching the storage itself throws. */
const unreachable: StorageRef = () => {
  throw new Error("SecurityError");
};

describe("whose memory: one entry per host", () => {
  it("names this PC, its sandbox, the demo and each paired PC apart", () => {
    expect(hostKeyOf({ state: "connected", hostName: "x", demo: false, sandbox: false }, { kind: "local" }, { sandbox: false, demo: false })).toBe("local");
    expect(hostKeyOf({ state: "connected", hostName: "x", demo: false, sandbox: true }, { kind: "local" }, { sandbox: true, demo: false })).toBe("local:sandbox");
    expect(hostKeyOf({ state: "demo" }, { kind: "local" }, { sandbox: false, demo: true })).toBe("local:demo");
    const studio = { kind: "remote" as const, id: "dev-studio", name: "Studio PC", addr: "100.64.0.7:7420" };
    expect(hostKeyOf({ state: "connected", hostName: "Studio PC", demo: false, sandbox: false }, studio, { sandbox: false, demo: false })).toBe("remote:dev-studio");
  });

  it("knows no host before the first connection, and keeps it while reconnecting", () => {
    expect(hostKeyOf({ state: "connecting" }, { kind: "local" }, { sandbox: false, demo: false })).toBeNull();
    expect(hostKeyOf({ state: "reconnecting", attempt: 1, error: "x" }, { kind: "local" }, { sandbox: true, demo: false })).toBe("local:sandbox");
    expect(hostKeyOf({ state: "offline", error: "x", code: null }, { kind: "local" }, { sandbox: false, demo: false })).toBe("local");
  });

  it("a paired PC's place is never this PC's, and the reverse", () => {
    const s = memoryStorage();
    writeMemory(s.ref, "local", { place: { kind: "app", id: "app-fernway", sheet: null, at: 1 } });
    writeMemory(s.ref, "remote:dev-studio", { place: { kind: "chat", id: "chat-tidewatch", at: 2 } });
    expect(readMemory(s.ref, "local").place).toEqual({ kind: "app", id: "app-fernway", sheet: null, at: 1 });
    expect(readMemory(s.ref, "remote:dev-studio").place).toEqual({ kind: "chat", id: "chat-tidewatch", at: 2 });
    expect(readMemory(s.ref, "remote:dev-attic")).toEqual(EMPTY_MEMORY);
    expect([...s.data.keys()].sort()).toEqual([memoryKey("local"), memoryKey("remote:dev-studio")]);
  });
});

describe("storage that fails", () => {
  it("reads as nothing remembered and drops the write", () => {
    expect(readMemory(throwing, "local")).toEqual(EMPTY_MEMORY);
    expect(writeMemory(throwing, "local", { lastHere: 5 })).toBe(false);
    expect(readMemory(unreachable, "local")).toEqual(EMPTY_MEMORY);
    expect(writeMemory(unreachable, "local", { lastHere: 5 })).toBe(false);
    expect(readMemory(() => null, "local")).toEqual(EMPTY_MEMORY);
    expect(writeMemory(() => null, "local", { lastHere: 5 })).toBe(false);
  });

  it("reads garbage as nothing, field by field", () => {
    expect(parseMemory("{not json")).toEqual(EMPTY_MEMORY);
    expect(parseMemory("[]")).toEqual(EMPTY_MEMORY);
    expect(parseMemory(JSON.stringify({ lastHere: "yesterday", place: { kind: "app", at: 3 } }))).toEqual(EMPTY_MEMORY);
    expect(parseMemory(JSON.stringify({ lastHere: 7, place: { kind: "bank", sheet: "profile", at: 3 } }))).toEqual({ lastHere: 7, place: { kind: "bank", sheet: "you", at: 3 } });
    expect(parseMemory(JSON.stringify({ place: { kind: "app", id: "a", sheet: "nope", at: 3 } })).place).toEqual({ kind: "app", id: "a", sheet: null, at: 3 });
    expect(parseMemory(JSON.stringify({ place: { kind: "settings", at: 3 } })).place).toBeNull();
  });
});

describe("which routes are a place worth returning to", () => {
  const ctx = { importReview: false };
  it("a route with an object", () => {
    expect(placeOf({ view: "deck", appId: "app-fernway" }, { importReview: false, appSheet: () => "resume" })).toEqual({ kind: "app", id: "app-fernway", sheet: "resume" });
    expect(placeOf({ view: "deck", appId: "app-fernway", sheet: "track" }, ctx)).toEqual({ kind: "app", id: "app-fernway", sheet: "track" });
    expect(placeOf({ view: "jobs", key: "greenhouse:fernway:1" }, ctx)).toEqual({ kind: "job", key: "greenhouse:fernway:1" });
    expect(placeOf({ view: "chat", chatId: "chat-tidewatch" }, ctx)).toEqual({ kind: "chat", id: "chat-tidewatch" });
    expect(placeOf({ view: "bank", sheet: "skills" }, ctx)).toEqual({ kind: "bank", sheet: "skills" });
    expect(placeOf({ view: "import" }, { importReview: true })).toEqual({ kind: "import" });
  });

  it("records the sheet the user had in front (the route carries it) over the one it opened on", () => {
    expect(placeOf({ view: "deck", appId: "app-fernway", sheet: "posting" }, { importReview: false, appSheet: () => "answers" })).toEqual({
      kind: "app",
      id: "app-fernway",
      sheet: "posting",
    });
    expect(placeOf({ view: "deck", appId: "app-fernway" }, { importReview: false, appSheet: () => "answers" })).toEqual({ kind: "app", id: "app-fernway", sheet: "answers" });
  });

  it("never Home itself, nor a place with no object", () => {
    for (const route of [
      { view: "home" as const },
      { view: "deck" as const, appId: null },
      { view: "jobs" as const, key: null },
      { view: "chat" as const, chatId: null },
      { view: "bank" as const, sheet: null },
      { view: "settings" as const, page: "agents" as const },
      { view: "devices" as const },
      { view: "terminals" as const, sessionId: "t1" },
      { view: "boarding" as const },
      { view: "takeover" as const, appId: "app-fernway" },
      { view: "import" as const },
    ]) {
      expect(placeOf(route, ctx)).toBeNull();
    }
  });

  it("compares places by their object", () => {
    expect(samePlace({ kind: "app", id: "a", sheet: null }, { kind: "app", id: "a", sheet: "resume" })).toBe(true);
    expect(samePlace({ kind: "app", id: "a", sheet: null }, { kind: "app", id: "b", sheet: null })).toBe(false);
    expect(samePlace({ kind: "chat", id: "a" }, { kind: "app", id: "a", sheet: null })).toBe(false);
  });
});

describe("the window's memory for this page's life", () => {
  afterEach(() => resetRemember());

  it("takes the last-here time once per host, then keeps it current", () => {
    const s = memoryStorage();
    resetRemember(s.ref);
    writeMemory(s.ref, "local", { lastHere: 1_000 });
    const first = beginSession("local", 5_000);
    expect(first).toEqual({ previous: 1_000, start: 5_000 });
    // A second start (StrictMode, a re-render) keeps the session.
    expect(beginSession("local", 9_000)).toBe(first);
    expect(readMemory(s.ref, "local").lastHere).toBe(5_000);
    markHere("local", 6_000);
    expect(readMemory(s.ref, "local").lastHere).toBe(6_000);
    expect(sessionFor("local")?.previous).toBe(1_000);
    // The first visit on a host has no previous time.
    expect(beginSession("remote:dev-studio", 5_000).previous).toBeNull();
  });

  it("keeps a place for this page even when storage throws", () => {
    resetRemember(throwing);
    expect(beginSession("local", 5_000)).toEqual({ previous: null, start: 5_000 });
    notePlace("local", { kind: "app", id: "app-fernway", sheet: "answers" }, 6_000);
    expect(placeFor("local")).toEqual({ kind: "app", id: "app-fernway", sheet: "answers", at: 6_000 });
    expect(placeFor("remote:dev-studio")).toBeNull();
    expect(placeFor(null)).toBeNull();
  });

  it("notes places per host", () => {
    const s = memoryStorage();
    resetRemember(s.ref);
    beginSession("local", 1);
    beginSession("remote:dev-studio", 1);
    notePlace("local", { kind: "job", key: "k1" }, 2);
    notePlace("remote:dev-studio", { kind: "bank", sheet: "skills" }, 3);
    expect(placeFor("local")).toEqual({ kind: "job", key: "k1", at: 2 });
    expect(placeFor("remote:dev-studio")).toEqual({ kind: "bank", sheet: "skills", at: 3 });
    expect(readMemory(s.ref, "local").place).toEqual({ kind: "job", key: "k1", at: 2 });
  });
});
