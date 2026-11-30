// The chat mock's addendum behaviour (§9): which agents are detected, per-agent turns that differ
// as the real ones do, `chat.set_model`, `chat.set_agent` with its divider, read-only chats, and
// the per-agent flags in `agent_perms.get`.

import { describe, expect, it, vi } from "vitest";
import demo from "./fixtures/demo.json";
import type { DemoFixture, Event } from "./gen";
import { detectedAgents, handlers as chatHandlers } from "./mock-chat";
import { handlers as rulesHandlers } from "./mock-rules";
import { clone, type MockCtx } from "./mock-types";

function makeCtx(flags: Record<string, string> = {}) {
  const events: Event[] = [];
  let id = 0;
  const db = clone(demo as unknown as DemoFixture);
  const ctx: MockCtx = {
    db,
    emit: (e) => events.push(e),
    status: () => db.status,
    host: () => ({ kind: "local" }),
    flag: (n) => flags[n],
    flagList: (n) => (flags[n] ?? "").split(",").filter(Boolean),
    nowMs: () => Date.parse(db.now),
    nowIso: () => db.now,
    newId: (p) => `${p}-${++id}`,
  };
  return { ctx, events, db };
}

async function waitFor(check: () => boolean, ms = 15_000) {
  const end = Date.now() + ms;
  while (!check()) {
    if (Date.now() > end) throw new Error("timed out");
    await new Promise((r) => setTimeout(r, 25));
  }
}

describe("the detected agents", () => {
  it("four by default; none, one, a list, and a signed-out one", async () => {
    expect(detectedAgents([]).map((a) => a.kind)).toEqual(["claude", "codex", "opencode", "gemini"]);
    expect(detectedAgents(["none"])).toEqual([]);
    expect(detectedAgents(["one"]).map((a) => a.kind)).toEqual(["claude"]);
    expect(detectedAgents(["claude", "codex"]).map((a) => a.kind)).toEqual(["claude", "codex"]);
    expect(detectedAgents(["signedout"]).find((a) => a.kind === "codex")?.signedIn).toBe("no");
    const gemini = detectedAgents([]).find((a) => a.kind === "gemini")!;
    expect(gemini.signedIn).toBe("unknown");
    expect(gemini.note).toMatch(/terms/);
    expect(detectedAgents([]).filter((a) => a.caps.permissionCards).map((a) => a.kind)).toEqual(["claude"]);
    // Claude Code's version agrees with the host status (Settings shows it on the agent's row).
    expect(detectedAgents([]).find((a) => a.kind === "claude")?.version).toBe((demo as unknown as DemoFixture).status.claude.version);
    const { ctx, events } = makeCtx({ agents: "codex" });
    const h = chatHandlers(ctx);
    expect((await h["agents.list"]({})).map((a) => a.kind)).toEqual(["codex"]);
    await h["agents.refresh"]({});
    expect(events.some((e) => e.type === "agents.updated")).toBe(true);
  });

  it("each detected agent's flags for the preset in force", async () => {
    const { ctx } = makeCtx({ perms: "ask" });
    const h = chatHandlers(ctx);
    const view = await h["agent_perms.get"]({});
    expect(view.perms.preset).toBe("ask");
    expect(view.agents.find((a) => a.agent === "codex")?.flags).toEqual(["--sandbox", "read-only"]);
    const next = await h["agent_perms.set"]({ perms: { ...view.perms, preset: "everything" } });
    expect(next.agents.find((a) => a.agent === "opencode")?.flags).toEqual(["--auto"]);
    expect(next.agents.find((a) => a.agent === "gemini")?.flags).toEqual(["--approval-mode", "yolo"]);
  });
});

describe("the simulated confinement check", () => {
  it.each(["pass", "fail"] as const)("emits thirteen start/finish pairs, then handles a %s", async (mode) => {
    vi.useFakeTimers();
    try {
      const { ctx, events, db } = makeCtx({ agents: "codex,claude", check: mode === "pass" ? "stale" : "fail" });
      const h = chatHandlers(ctx);
      const rules = rulesHandlers(ctx);
      const before = (await h["agents.list"]({})).find((a) => a.kind === "codex")!;
      expect(before.tasks.formFill.state).toBe("notVerified");
      if (mode === "pass") expect(before.check?.lastVersion).not.toBe(before.version);
      const next = clone(db.settings.automation);
      next.perUse.unknownFields = "codex";
      expect(() => rules["automation.set"]({ automation: next })).toThrow();
      const pending = h["automation.check_confinement"]({ agent: "codex" });
      await vi.advanceTimersByTimeAsync(13 * 400);
      const summary = await pending;
      const progress = events.filter((e) => e.type === "automation.check_progress").map((e) => e.data);
      expect(progress).toHaveLength(26);
      expect(progress[0]).toMatchObject({ probe: "offered-tools", index: 1, count: 13, passed: null });
      expect(progress[7]).toMatchObject({ probe: "injection", index: 4, passed: mode === "pass" });
      expect(events[26]).toEqual({ type: "automation.check_finished", data: summary });
      const after = (await h["agents.list"]({})).find((a) => a.kind === "codex")!;
      if (mode === "pass") {
        expect(summary).toMatchObject({ outcome: "passed", recorded: true, turns: 12 });
        expect(events[27]).toMatchObject({ type: "agents.updated" });
        expect(after.tasks.formFill.state).toBe("ready");
        expect(after.check).toMatchObject({ lastVersion: after.version, lastPassedAt: db.now });
        expect(() => rules["automation.set"]({ automation: next })).not.toThrow();
      } else {
        expect(summary).toMatchObject({ outcome: "failed", recorded: false });
        expect(events).toHaveLength(27);
        expect(after).toEqual(before);
      }
    } finally {
      vi.useRealTimers();
    }
  });

  it("stops a slow run and keeps it from changing readiness", async () => {
    vi.useFakeTimers();
    try {
      const { ctx, events } = makeCtx({ agents: "codex", check: "slow" });
      const h = chatHandlers(ctx);
      const run = h["automation.check_confinement"]({ agent: "codex" });
      await vi.advanceTimersByTimeAsync(400);
      expect(events).toHaveLength(1);
      await expect(h["automation.check_confinement"]({ agent: "codex" })).rejects.toThrow("already running");
      await h["automation.cancel_check"]({});
      expect(await run).toMatchObject({ outcome: "cancelled", recorded: false });
      expect(events.map((e) => e.type)).toEqual(["automation.check_progress", "automation.check_finished"]);
      expect((await h["agents.list"]({}))[0].check?.lastPassedAt).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("refuses to start or stop from a paired device", async () => {
    const { ctx } = makeCtx();
    ctx.host = () => ({ kind: "remote", id: "studio", name: "Studio PC", addr: "studio.example" });
    const h = chatHandlers(ctx);
    await expect(h["automation.check_confinement"]({ agent: "codex" })).rejects.toThrow("on that PC only");
    expect(() => h["automation.cancel_check"]({})).toThrow("on that PC only");
  });
});

describe("turns per agent", () => {
  it("Codex CLI: whole messages, no card, and under Ask its sandbox declines the test run", async () => {
    const { ctx, db, events } = makeCtx({ perms: "ask" });
    const h = chatHandlers(ctx);
    await h["chat.send"]({ id: "chat-harbor", text: "Run the tests" });
    const view = () => db.chats.find((c) => c.chat.id === "chat-harbor")!;
    await waitFor(() => view().chat.state.kind === "idle");
    const mine = view().items.filter((i) => i.turn === 2);
    expect(mine.some((i) => i.body.kind === "permission")).toBe(false);
    expect(mine.find((i) => i.body.kind === "tool" && i.body.status === "denied")?.body).toMatchObject({ summary: "npm test", output: expect.stringMatching(/declined/) });
    // Every reply arrived finished, in one event each.
    const replies = events.filter((e) => e.type === "chat.item" && e.data.items.some((i) => i.chatId === "chat-harbor" && i.body.kind === "assistant"));
    expect(replies.every((e) => e.type === "chat.item" && e.data.items.every((i) => i.body.kind !== "assistant" || i.body.done))).toBe(true);
  }, 20_000);

  it("OpenCode: its tool cards arrive finished", async () => {
    const { ctx, db, events } = makeCtx();
    const h = chatHandlers(ctx);
    await h["chat.send"]({ id: "chat-quarry", text: "What is left?" });
    await waitFor(() => db.chats.find((c) => c.chat.id === "chat-quarry")!.chat.state.kind === "idle");
    const tools = events.flatMap((e) => (e.type === "chat.item" ? e.data.items : [])).filter((i) => i.chatId === "chat-quarry" && i.body.kind === "tool");
    expect(tools.length).toBeGreaterThan(0);
    expect(tools.every((i) => i.body.kind === "tool" && i.body.status !== "running")).toBe(true);
  }, 20_000);
});

describe("changing model and agent", () => {
  it("set_model applies from the next turn; a bad name is refused", async () => {
    const { ctx } = makeCtx();
    const h = chatHandlers(ctx);
    expect((await h["chat.set_model"]({ id: "chat-tidewatch", model: "opus" })).model).toBe("opus");
    expect(() => h["chat.set_model"]({ id: "chat-tidewatch", model: "a; rm" })).toThrow();
  });

  it("set_agent adds the divider and starts a new session", async () => {
    const { ctx, db } = makeCtx();
    const h = chatHandlers(ctx);
    const chat = await h["chat.set_agent"]({ id: "chat-tidewatch", agent: "codex", model: "" });
    expect(chat).toMatchObject({ agent: "codex", model: "", sessionId: "" });
    const last = db.chats.find((c) => c.chat.id === "chat-tidewatch")!.items.at(-1)!;
    expect(last.body).toEqual({ kind: "divider", text: "CONTINUED WITH CODEX CLI · STARTS FRESH" });
    expect(() => h["chat.set_agent"]({ id: "chat-tidewatch", agent: "gemini", model: "" })).not.toThrow();
  });

  it("a chat whose agent is gone is read-only until it switches", async () => {
    const { ctx } = makeCtx({ chat: "agentgone" });
    const h = chatHandlers(ctx);
    const view = await h["chat.get"]({ id: "chat-tidewatch" });
    expect(view.readOnly).toMatch(/Gemini CLI/);
    expect(() => h["chat.send"]({ id: "chat-tidewatch", text: "hi" })).toThrow();
    expect(() => h["chat.set_agent"]({ id: "chat-tidewatch", agent: "gemini", model: "" })).toThrow();
    await h["chat.set_agent"]({ id: "chat-tidewatch", agent: "claude", model: "" });
    expect((await h["chat.get"]({ id: "chat-tidewatch" })).readOnly).toBeNull();
  });

  it("a new chat names its agent; an undetected one is refused", async () => {
    const { ctx } = makeCtx({ agents: "claude,gemini" });
    const h = chatHandlers(ctx);
    expect((await h["chat.new"]({ cwd: "D:\\x", agent: "gemini", model: "" })).model).toBe("");
    expect(() => h["chat.new"]({ cwd: "D:\\x", agent: "codex", model: "" })).toThrow();
  });
});
