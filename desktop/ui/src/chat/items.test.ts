import { describe, expect, it } from "vitest";
import type { ChatItem, ChatItemBody } from "../host/gen";
import { decisionLine, footerLine, isRunning, lastEnd, mergeChatItems, messageOfTurn, seconds, streaming, toolLine, waitingCard } from "./items";

const at = "2026-11-20T09:00:00Z";
const item = (id: string, seq: number, body: ChatItemBody, turn = 1): ChatItem => ({ id, chatId: "chat-1", seq, turn, at, body });
const reply = (text: string, done = false) => item("a", 1, { kind: "assistant", text, done });
const tool = (status: "running" | "done" | "failed" | "denied", output = "", ms: number | null = null) =>
  item("t", 2, { kind: "tool", tool: "Bash", verb: "ran", status, summary: "npm test", input: "npm test", output, ms });
const card = (decision: "allow" | "deny" | "always" | null) =>
  item("p", 3, { kind: "permission", requestId: "r-1", tool: "Bash", summary: "Run the tests", detail: "npm run build", prefix: "npm run", decision });
const end = (status: "done" | "stopped" | "failed", ms = 12_000, tokens = 6_480, message: string | null = null) => item("e", 4, { kind: "turnEnd", status, ms, tokens, message });
const user = item("u", 0, { kind: "user", text: "Run the tests" });

/** Apply events one at a time, as the store does. */
const apply = (...events: ChatItem[][]) => events.reduce<ChatItem[]>((held, ev) => mergeChatItems(held, ev), []);

describe("the item reducer", () => {
  it("grows a streamed reply by its deltas", () => {
    const held = apply([user], [reply("Hel")], [reply("Hello")], [reply("Hello.", true)]);
    expect(held.map((i) => i.id)).toEqual(["u", "a"]);
    expect(held[1].body).toEqual({ kind: "assistant", text: "Hello.", done: true });
  });

  it("opens and closes a tool card", () => {
    const open = apply([user], [tool("running")]);
    expect(open[1].body).toMatchObject({ status: "running" });
    const closed = mergeChatItems(open, [tool("done", "12 passed", 1200)]);
    expect(closed[1].body).toMatchObject({ status: "done", output: "12 passed", ms: 1200 });
  });

  it("raises and settles a permission card", () => {
    const raised = apply([user], [card(null)]);
    expect(waitingCard(raised)?.id).toBe("p");
    const settled = mergeChatItems(raised, [card("always")]);
    expect(waitingCard(settled)).toBeUndefined();
    expect(settled.find((i) => i.id === "p")?.body).toMatchObject({ decision: "always" });
  });

  it("a stop: the reply ends where it was, the running tool fails, the footer says STOPPED", () => {
    const held = apply([user], [reply("Half a")], [tool("running")], [reply("Half a", true), tool("failed"), end("stopped", 0, 0)]);
    expect(held.map((i) => i.body.kind)).toEqual(["user", "assistant", "tool", "turnEnd"]);
    expect(held[1].body).toEqual({ kind: "assistant", text: "Half a", done: true });
    expect(held[2].body).toMatchObject({ status: "failed" });
    expect(footerLine(held[3].body as Extract<ChatItemBody, { kind: "turnEnd" }>)).toBe("STOPPED");
    expect(lastEnd(held)?.id).toBe("e");
  });

  it("a failure keeps the CLI's message", () => {
    const held = apply([user], [end("failed", 900, 410, "Claude Code stopped: the service is busy.")]);
    expect(held[1].body).toMatchObject({ status: "failed", message: "Claude Code stopped: the service is busy." });
    expect(messageOfTurn(held, 1)).toBe("Run the tests");
  });

  it("puts items arriving out of order back in the host's order", () => {
    const held = apply([end("done")], [tool("done")], [user], [reply("Hi", true)]);
    expect(held.map((i) => i.id)).toEqual(["u", "a", "t", "e"]);
  });

  it("never goes backwards: a stale delta, a stale tool or a stale card loses", () => {
    expect(mergeChatItems([reply("Hello there")], [reply("Hello")])[0].body).toMatchObject({ text: "Hello there" });
    expect(mergeChatItems([reply("Hi.", true)], [reply("Hi. And more")])[0].body).toMatchObject({ text: "Hi.", done: true });
    expect(mergeChatItems([tool("done", "ok", 900)], [tool("running")])[0].body).toMatchObject({ status: "done" });
    expect(mergeChatItems([card("deny")], [card(null)])[0].body).toMatchObject({ decision: "deny" });
    // A chat.get answer taken before the last events: merged, the newer copies stay.
    const live = apply([user], [reply("Hello, world", true)], [card("allow")]);
    const answer = [user, reply("Hello"), card(null)];
    const merged = mergeChatItems(live, answer);
    expect(merged.find((i) => i.id === "a")?.body).toMatchObject({ text: "Hello, world", done: true });
    expect(merged.find((i) => i.id === "p")?.body).toMatchObject({ decision: "allow" });
  });

  it("a duplicate event changes nothing (the same list, so nothing redraws)", () => {
    const held = apply([user], [reply("Hi", true)]);
    expect(mergeChatItems(held, [reply("Hi", true)])).toBe(held);
    expect(mergeChatItems(held, [])).toBe(held);
  });

  it("a reply grown in place keeps the order without a sort", () => {
    const held = apply([user], [reply("A")], [tool("running")]);
    const grown = mergeChatItems(held, [reply("AB")]);
    expect(grown.map((i) => i.id)).toEqual(["u", "a", "t"]);
    expect(grown[0]).toBe(held[0]);
  });

  it("knows a reply is still arriving", () => {
    expect(streaming(apply([user], [reply("x")]))).toBe(true);
    expect(streaming(apply([user], [reply("x", true)]))).toBe(false);
  });
});

describe("words", () => {
  it("tool lines", () => {
    expect(toolLine({ kind: "tool", tool: "Read", verb: "read", status: "done", summary: "src/app.ts", input: "C:\\x\\src\\app.ts", output: "", ms: 30 })).toEqual({ verb: "READ", object: "src/app.ts" });
    expect(toolLine({ kind: "tool", tool: "Bash", verb: "ran", status: "done", summary: "npm test", input: "npm test", output: "", ms: 12_000 })).toEqual({ verb: "RAN", object: "npm test · 12s" });
    expect(toolLine({ kind: "tool", tool: "Edit", verb: "edited", status: "done", summary: "3 files", input: "", output: "", ms: null }).verb).toBe("EDITED");
    expect(toolLine({ kind: "tool", tool: "WebSearch", verb: "searchedWeb", status: "running", summary: '"tide tables"', input: "", output: "", ms: 4000 })).toEqual({ verb: "SEARCHED THE WEB", object: '"tide tables"' });
    expect(toolLine({ kind: "tool", tool: "mcp__x__y", verb: "other", status: "done", summary: "", input: "", output: "", ms: null })).toEqual({ verb: "USED", object: "mcp__x__y" });
  });

  it("decision lines and footers", () => {
    expect(decisionLine(card("allow").body as Extract<ChatItemBody, { kind: "permission" }>)).toBe("ALLOWED · npm run build");
    expect(decisionLine(card("deny").body as Extract<ChatItemBody, { kind: "permission" }>)).toBe("DENIED · npm run build");
    expect(decisionLine(card("always").body as Extract<ChatItemBody, { kind: "permission" }>)).toBe("ALWAYS ALLOWED · npm run build");
    expect(footerLine(end("done").body as Extract<ChatItemBody, { kind: "turnEnd" }>)).toBe("12S · 6,480 TOKENS");
    expect(footerLine(end("failed", 900, 410).body as Extract<ChatItemBody, { kind: "turnEnd" }>)).toBe("FAILED · 0.9S · 410 TOKENS");
    expect(seconds(185_000)).toBe("3m 05s");
  });

  it("a chat runs while a turn runs or waits on a card", () => {
    expect(isRunning({ state: { kind: "running" } })).toBe(true);
    expect(isRunning({ state: { kind: "needsYou" } })).toBe(true);
    expect(isRunning({ state: { kind: "inTerminal", sessionId: "t" } })).toBe(false);
  });
});
