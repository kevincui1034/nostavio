// The window's Tauri transport passes every host method and every host event through, unchanged.
// The method list is the generated `METHOD_NAMES` (nv-proto's table); the event list is a record
// keyed by the generated `Event["type"]`, which does not typecheck when nv-proto adds an event.

import { beforeEach, describe, expect, it, vi } from "vitest";
import { METHOD_NAMES, type Event, type EventEnvelope, type MethodName } from "./gen";
import { tauriTransport } from "./tauri";

type Listener = (e: { payload: unknown }) => void;
type EventType = Event["type"];

// The Tauri side, recorded (vi.mock factories are hoisted above the imports).
const bridge = vi.hoisted(() => ({
  calls: [] as { name: string; args: unknown }[],
  listeners: new Map<string, Set<(e: { payload: unknown }) => void>>(),
  answer: (() => null) as (name: string, args: unknown) => unknown,
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (name: string, args: unknown) => {
    bridge.calls.push({ name, args });
    return bridge.answer(name, args);
  },
  Channel: class {
    onmessage: (m: unknown) => void = () => {};
  },
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: async (event: string, fn: Listener) => {
    const set = bridge.listeners.get(event) ?? new Set<Listener>();
    set.add(fn);
    bridge.listeners.set(event, set);
    return () => set.delete(fn);
  },
}));

vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }),
}));

const { calls, listeners } = bridge;
const answerWith = (fn: (name: string, args: unknown) => unknown) => {
  bridge.answer = fn;
};

/** Every host event, by its wire name. A missing or unknown name is a type error. */
const EVENTS: Record<EventType, true> = {
  "app.updated": true,
  "need.raised": true,
  "need.cleared": true,
  "roles.updated": true,
  "bank.updated": true,
  "usage.updated": true,
  "term.output": true,
  "term.closed": true,
  "tab.frame": true,
  "device.updated": true,
  "pair.requested": true,
  "sys.updated": true,
  "jobs.updated": true,
  "jobs.marked": true,
  "boards.updated": true,
  "tracking.updated": true,
  "portal_notes.updated": true,
  "sessions.updated": true,
  "companies.icon_ready": true,
  // Round 5.
  "chat.updated": true,
  "chat.item": true,
  "chat.permission": true,
  "agents.updated": true,
  "automation.check_progress": true,
  "automation.check_finished": true,
  // Web view.
  "import.found": true,
};

const ROUND3_METHODS: MethodName[] = [
  "jobs.search",
  "jobs.points",
  "jobs.get",
  "jobs.mark",
  "jobs.seen",
  "boards.list",
  "boards.resolve",
  "boards.add",
  "boards.remove",
  "companies.icons",
  "companies.set_domain",
  "tracking.list",
  "tracking.set",
  "apps.snapshot",
  "apps.export",
  "portal_notes.list",
  "portal_notes.decide",
  "portal_notes.add",
  "portal_notes.remove",
  "sessions.list",
  "sessions.set_trust",
];

const flush = () => new Promise<void>((r) => setTimeout(r, 0));

beforeEach(() => {
  calls.length = 0;
  listeners.clear();
  answerWith(() => null);
});

describe("the Tauri transport", () => {
  it("sends every host method through host_call, by its wire name, with its params", async () => {
    const t = tauriTransport();
    answerWith((_name, args) => ({ echoed: (args as { method: string }).method }));
    for (const method of METHOD_NAMES) {
      const params = { probe: method } as never;
      const result = await t.call(method, params);
      expect(result).toEqual({ echoed: method });
    }
    expect(calls).toHaveLength(METHOD_NAMES.length);
    for (const [i, method] of METHOD_NAMES.entries()) {
      expect(calls[i]).toEqual({ name: "host_call", args: { method, params: { probe: method } } });
    }
    for (const m of ROUND3_METHODS) expect(METHOD_NAMES).toContain(m);
  });

  it("hands byte payloads (icons, the export) back as the host's base64, untouched", async () => {
    const t = tauriTransport();
    const png = "iVBORw0KGgo=".repeat(20_000);
    const csv = "ZGF0ZSxjb21wYW55".repeat(50_000);
    answerWith((_name, args) => {
      const m = (args as { method: string }).method;
      if (m === "companies.icons") return [{ companyId: "fernway", etag: "e1", png }];
      if (m === "apps.export") return { fileName: "nostavio-applications-2026-11-20.csv", mime: "text/csv", data: csv };
      return null;
    });
    const icons = await t.call("companies.icons", { ids: ["fernway"] });
    expect(icons[0].png).toBe(png);
    const file = await t.call("apps.export", { format: "csv" });
    expect(file.data).toBe(csv);
  });

  it("delivers every host event to onEvent unchanged", async () => {
    const t = tauriTransport();
    const got: EventEnvelope[] = [];
    const off = t.onEvent((env) => got.push(env));
    await flush();
    const sent = (Object.keys(EVENTS) as EventType[]).map(
      (type, i) => ({ seq: i + 1, at: "2026-11-20T09:00:00Z", event: { type, data: { probe: type } } }) as unknown as EventEnvelope,
    );
    const page = listeners.get("host://event");
    expect(page?.size).toBe(1);
    for (const env of sent) page?.forEach((fn) => fn({ payload: env }));
    expect(got).toEqual(sent);
    off();
    expect(listeners.get("host://event")?.size).toBe(0);
  });

  it("asks the shell's Save dialog for the export, and passes a cancel through as null", async () => {
    const t = tauriTransport();
    answerWith((name) => (name === "save_file" ? "C:\\Users\\demo\\Documents\\x.csv" : null));
    const file = { fileName: "nostavio-applications-2026-11-20.csv", mime: "text/csv", data: "ZGF0ZQ==" };
    await expect(t.saveFile(file)).resolves.toBe("C:\\Users\\demo\\Documents\\x.csv");
    expect(calls.at(-1)).toEqual({ name: "save_file", args: { file_name: file.fileName, mime: "text/csv", data: "ZGF0ZQ==" } });
    answerWith(() => null);
    await expect(t.saveFile(file)).resolves.toBeNull();
  });

  it("rejects a refused save with the shell's reason", async () => {
    const t = tauriTransport();
    answerWith(() => {
      throw { code: "bad_request", message: "Only a .csv file can be saved" };
    });
    await expect(t.saveFile({ fileName: "x.exe", mime: "text/csv", data: "" })).rejects.toMatchObject({
      name: "HostError",
      code: "bad_request",
      message: "Only a .csv file can be saved",
    });
  });
});
