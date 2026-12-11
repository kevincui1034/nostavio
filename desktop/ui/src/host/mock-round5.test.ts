// Round 5 foundation: the import, rules and chat mocks behave as the contracts say, so the window
// areas can build against them.

import { describe, expect, it } from "vitest";
import demo from "./fixtures/demo.json";
import type { DemoFixture, Event, ImportBatch, ImportReview } from "./gen";
import { handlers as chatHandlers, rulePath, settingsDocument } from "./mock-chat";
import { handlers as importHandlers, reviewOf } from "./mock-import";
import { BUILTIN, EMPTY_SET, effective, handlers as rulesHandlers, resetTables } from "./mock-rules";
import { clone, type MockCtx } from "./mock-types";
import type { HostView } from "./transport";

function makeCtx(flags: Record<string, string> = {}, host: HostView = { kind: "local" }) {
  const events: Event[] = [];
  let id = 0;
  const db = clone(demo as unknown as DemoFixture);
  const ctx: MockCtx = {
    db,
    emit: (e) => events.push(e),
    status: () => db.status,
    host: () => host,
    flag: (n) => flags[n],
    flagList: (n) => (flags[n] ?? "").split(",").filter(Boolean),
    nowMs: () => Date.parse(db.now),
    nowIso: () => db.now,
    newId: (p) => `${p}-${++id}`,
  };
  return { ctx, events, db };
}

describe("the round 5 fixture", () => {
  it("carries history, two chats, the permission defaults and one applied-before job", () => {
    const f = demo as unknown as DemoFixture;
    expect(f.history.length).toBe(4);
    expect(f.chats.map((c) => c.chat.id)).toEqual(["chat-ledgerline", "chat-tidewatch"]);
    expect(f.agentPerms.perms.preset).toBe("usual");
    const marked = f.jobs.filter((j) => j.card.appliedBefore !== null);
    expect(marked).toHaveLength(1);
    expect(marked[0].card.appliedBefore?.role).toBe(marked[0].card.role);
    expect(f.history[0].company).toBe(marked[0].card.company);
    expect(f.settings.aiUse.importFallback).toBe("follow");
  });

  it("recomputes the settings document exactly as the host built the fixture's", () => {
    const f = demo as unknown as DemoFixture;
    const doc = settingsDocument(f.agentPerms.perms, "<the chat's folder>", "C:\\Users\\demo\\AppData\\Local\\Nostavio", f.agentPerms.perms.alwaysDenied);
    expect(doc).toEqual(f.agentPerms.document);
    expect(rulePath("C:\\Users\\demo\\x\\")).toBe("//c/Users/demo/x");
  });
});

describe("the import mock", () => {
  const resume = (b: Promise<ImportBatch> | ImportBatch) => Promise.resolve(b);

  it("reviews a résumé against the bank with every row state, and applies only selected rows", async () => {
    const { ctx, events, db } = makeCtx();
    const h = importHandlers(ctx);
    const batch = await resume(h["import.read"]({ source: { kind: "resume", file: "cv.pdf" }, path: "C:\\x\\cv.pdf", upload: null, columns: null }));
    const review: ImportReview = reviewOf(ctx, [batch]);
    const states = new Set(review.rows.map((r) => r.state));
    expect(states).toEqual(new Set(["new", "same", "adds", "conflict"]));
    for (const r of review.rows) expect(r.selected).toBe(r.state === "new" || r.state === "adds");
    const notes = db.bank.view.notes.length;
    const skills = db.bank.view.skills.length;
    const phone = db.bank.view.identity.phone;
    await h["import.apply"]({ review });
    expect(db.bank.view.notes.length).toBe(notes + 1); // Brindle Labs
    expect(db.bank.view.skills.length).toBeGreaterThan(skills);
    expect(db.bank.view.identity.phone).toBe(phone); // a conflict not taken
    expect(events.some((e) => e.type === "bank.updated")).toBe(true);
    // Read again, the same résumé is all held now (but the unchanged conflicts).
    const again = reviewOf(ctx, [batch]);
    expect(again.rows.filter((r) => r.state === "new")).toHaveLength(0);
  }, 10_000);

  it("folds what two sources found into one row naming both", async () => {
    const { ctx } = makeCtx();
    const h = importHandlers(ctx);
    const a = await resume(h["import.read"]({ source: { kind: "resume", file: "cv.pdf" }, path: "C:\\cv.pdf", upload: null, columns: null }));
    const b = await resume(h["import.read"]({ source: { kind: "linkedin", file: "export.zip" }, path: "C:\\export.zip", upload: null, columns: null }));
    const review = reviewOf(ctx, [a, b]);
    const brindle = review.rows.filter((r) => r.item.kind === "entry" && r.item.entry.name === "Brindle Labs");
    expect(brindle).toHaveLength(1);
    expect(brindle[0].sources).toEqual(["cv.pdf", "LinkedIn"]);
    expect(review.readers.map((r) => r.reader)).toEqual(["resume", "linkedin"]);
  }, 10_000);

  it("takes only uploads from another PC, and never scans it", async () => {
    const { ctx } = makeCtx({}, { kind: "remote", id: "dev-studio", name: "Studio PC", addr: "100.64.0.7:7420" });
    const h = importHandlers(ctx);
    await expect(Promise.resolve().then(() => h["import.read"]({ source: { kind: "resume", file: "cv.pdf" }, path: "C:\\cv.pdf", upload: null, columns: null }))).rejects.toMatchObject({ code: "forbidden" });
    await expect(Promise.resolve().then(() => h["import.find_projects"]({}))).rejects.toMatchObject({ code: "forbidden" });
  });

  it("stops the scan of this PC with what it found so far, and says what it left out", async () => {
    const { ctx } = makeCtx();
    const h = importHandlers(ctx);
    const whole = await h["import.find_projects"]({});
    // Nothing running: stopping is nothing at all.
    expect(h["import.stop_find"]({})).toEqual({});

    const running = h["import.find_projects"]({});
    await Promise.resolve();
    h["import.stop_find"]({});
    const part = await running;
    expect(part.entries.length).toBeLessThan(whole.entries.length);
    expect(part.notImported.map((s) => s.what)).toContain("the rest of the scan");
    expect(part.notImported.some((s) => s.why === "not read: the scan stopped when you pressed Stop")).toBe(true);
    expect(part.reader.score).toBeLessThanOrEqual(70);

    // The next scan is whole again.
    expect((await h["import.find_projects"]({})).entries.length).toBe(whole.entries.length);
  }, 15_000);

  it("adds application rows to the history", async () => {
    const { ctx, db } = makeCtx();
    const h = importHandlers(ctx);
    const batch = await resume(h["import.read"]({ source: { kind: "applications", file: "t.csv" }, path: "C:\\t.csv", upload: null, columns: null }));
    expect(batch.columns?.map.company).toBe("Company");
    const review = reviewOf(ctx, [batch]);
    expect(review.rows.filter((r) => r.state === "same")).toHaveLength(1);
    const before = db.history.length;
    await h["import.apply"]({ review });
    expect(db.history.length).toBe(before + 3);
  }, 10_000);
});

describe("the rules mock", () => {
  it("applies differences to the built-in tables and resets them", () => {
    const set = { ...EMPTY_SET(), skillWords: { add: ["Phlebotomy"], remove: ["Kafka"] } };
    const eff = effective(set);
    expect(eff.skillWords).toContain("Phlebotomy");
    expect(eff.skillWords).not.toContain("Kafka");
    expect(eff.scan).toEqual(BUILTIN.scan);
    expect(resetTables(set, ["skillWords"]).skillWords).toEqual({ add: [], remove: [] });
    expect(resetTables({ ...set, scan: { ...BUILTIN.scan, depth: 3 } }, []).scan).toBeNull();
  });

  it("round-trips the set, keeps the scan rules on a null scan, and refuses a scan change from another PC", async () => {
    const { ctx } = makeCtx();
    const h = rulesHandlers(ctx);
    const scan = { ...BUILTIN.scan, mode: "pickedFolders" as const, folders: ["D:\\work"] };
    await h["rules.set"]({ rules: { ...EMPTY_SET(), scan } });
    const v = await h["rules.set"]({ rules: { ...EMPTY_SET(), topics: { add: ["Tides"], remove: [] } } });
    expect(v.set.scan).toEqual(scan);
    expect(v.effective.topics).toContain("Tides");
    const file = await h["rules.export"]({});
    const back = await h["rules.import"]({ data: file.data });
    expect(back.set).toEqual(v.set);
    const remote = rulesHandlers(makeCtx({}, { kind: "remote", id: "d", name: "Studio PC", addr: "100.64.0.7:7420" }).ctx);
    expect(() => remote["rules.set"]({ rules: { ...EMPTY_SET(), scan } })).toThrow();
    expect(() => remote["rules.reset"]({ tables: [] })).toThrow();
  });

  it("saves the AI switches into the settings", async () => {
    const { ctx, db } = makeCtx();
    const h = rulesHandlers(ctx);
    const view = await h["ai_use.set"]({ aiUse: { ...db.settings.aiUse, draftBullets: "never" } });
    expect(view.today).toHaveLength(7);
    expect(db.settings.aiUse.draftBullets).toBe("never");
  });

  it("saves an automation default from a paired device and resolves each capability", async () => {
    const { ctx, db } = makeCtx({}, { kind: "remote", id: "d", name: "Studio PC", addr: "100.64.0.7:7420" });
    const h = rulesHandlers(ctx);
    const automation = { ...db.settings.automation, defaultAgent: "codex" as const };
    const saved = await h["automation.set"]({ automation });
    expect(saved.automation).toEqual(automation);
    const { today } = await h["ai_use.get"]({});
    expect(today.find((row) => row.kind === "importFallback")?.agent).toBe("codex");
    expect(today.find((row) => row.kind === "unknownFields")?.agent).toBe("claude");
    for (const row of today) {
      expect(row.byAgent.reduce((n, agent) => n + agent.runs, 0)).toBe(row.runs);
      expect(row.byAgent.reduce((n, agent) => n + agent.tokens, 0)).toBe(row.tokens);
    }
  });

  it("refuses an unavailable choice with a reason and keeps all previous settings", async () => {
    const { ctx, db } = makeCtx({ agents: "claude,codex" });
    const h = rulesHandlers(ctx);
    const automation = structuredClone(db.settings.automation);
    const propose = (choice: typeof automation.perUse.unknownFields) => h["automation.set"]({
      automation: { ...automation, perUse: { ...automation.perUse, unknownFields: choice } },
    });
    await expect(Promise.resolve().then(() => propose("codex"))).rejects.toMatchObject({
      code: "conflict", message: expect.stringContaining("Needs the confinement check on this PC"),
    });
    await expect(Promise.resolve().then(() => propose("gemini"))).rejects.toMatchObject({
      code: "conflict", message: expect.stringContaining("not on this PC"),
    });
    expect(db.settings.automation).toEqual(automation);
  });
});

describe("the chat mock", () => {
  it("plays a turn that waits on a permission card, then finishes", async () => {
    const { ctx, db } = makeCtx();
    const h = chatHandlers(ctx);
    const chat = await h["chat.new"]({ cwd: "C:\\Users\\demo\\code\\harbor-map", agent: "claude", model: "" });
    await h["chat.send"]({ id: chat.id, text: "Explain this project to me" });
    const view = () => db.chats.find((c) => c.chat.id === chat.id)!;
    await waitFor(() => view().items.some((i) => i.body.kind === "permission"));
    expect(view().chat.state.kind).toBe("needsYou");
    const card = view().items.find((i) => i.body.kind === "permission")!;
    if (card.body.kind !== "permission") throw new Error("not a card");
    await h["chat.decide"]({ requestId: card.body.requestId, decision: "always" });
    await waitFor(() => view().items.some((i) => i.body.kind === "turnEnd"));
    const kinds = view().items.map((i) => i.body.kind);
    expect(kinds.filter((k) => k === "tool")).toHaveLength(2);
    expect(kinds[kinds.length - 1]).toBe("turnEnd");
    expect(view().chat.state.kind).toBe("idle");
    const perms = await h["agent_perms.get"]({});
    expect(perms.perms.allowedCommands).toContain("npm test");
  }, 20_000);

  it("stops a turn and fails one", async () => {
    const { ctx, db } = makeCtx();
    const h = chatHandlers(ctx);
    const view = (id: string) => db.chats.find((c) => c.chat.id === id)!;
    await h["chat.send"]({ id: "chat-tidewatch", text: "Run everything" });
    await h["chat.stop"]({ id: "chat-tidewatch" });
    const last = view("chat-tidewatch").items.at(-1)!;
    expect(last.body).toMatchObject({ kind: "turnEnd", status: "stopped" });
    await h["chat.send"]({ id: "chat-tidewatch", text: "This will fail" });
    await waitFor(() => view("chat-tidewatch").items.at(-1)?.body.kind === "turnEnd" && view("chat-tidewatch").items.at(-1)?.body !== last.body);
    expect(view("chat-tidewatch").items.at(-1)!.body).toMatchObject({ kind: "turnEnd", status: "failed" });
  }, 20_000);

  it("keeps the permissions on the host PC", () => {
    const { ctx } = makeCtx({}, { kind: "remote", id: "d", name: "Studio PC", addr: "100.64.0.7:7420" });
    const h = chatHandlers(ctx);
    expect(() => h["agent_perms.set"]({ perms: ctx.db.agentPerms.perms })).toThrow();
  });
});

async function waitFor(ok: () => boolean, ms = 15_000): Promise<void> {
  const start = Date.now();
  while (!ok()) {
    if (Date.now() - start > ms) throw new Error("timed out");
    await new Promise((r) => setTimeout(r, 20));
  }
}
