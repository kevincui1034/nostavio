// The item reducer and the per-agent rules of the addendum (§9): a divider when the chat moves to
// another agent, agents whose text arrives as whole messages, tool cards that arrive finished,
// and permission cards only for an agent that raises them.

import { describe, expect, it } from "vitest";
import type { ChatItem, ChatItemBody } from "../host/gen";
import { estimateHeight, lastEnd, mergeChatItems, permissionView, streaming, waitingCard } from "./items";

const at = "2026-11-25T09:00:00Z";
const item = (id: string, seq: number, body: ChatItemBody, turn = 1): ChatItem => ({ id, chatId: "chat-1", seq, turn, at, body });
const apply = (...events: ChatItem[][]) => events.reduce<ChatItem[]>((held, ev) => mergeChatItems(held, ev), []);
type Permission = Extract<ChatItemBody, { kind: "permission" }>;
const card = (decision: Permission["decision"]): Permission => ({ kind: "permission", requestId: "r", tool: "Bash", summary: "Run the tests", detail: "npm test", prefix: "npm test", decision });

describe("a chat that changes agent", () => {
  it("keeps the divider in the host's order, between the turns", () => {
    const held = apply(
      [item("u1", 0, { kind: "user", text: "Hi" })],
      [item("a1", 1, { kind: "assistant", text: "Hello.", done: true })],
      [item("e1", 2, { kind: "turnEnd", status: "done", ms: 900, tokens: 100, message: null })],
      [item("d", 3, { kind: "divider", text: "CONTINUED WITH CODEX CLI · STARTS FRESH" })],
      [item("u2", 4, { kind: "user", text: "Again" }, 2)],
    );
    expect(held.map((i) => i.body.kind)).toEqual(["user", "assistant", "turnEnd", "divider", "user"]);
    // The same divider again changes nothing.
    expect(mergeChatItems(held, [item("d", 3, { kind: "divider", text: "CONTINUED WITH CODEX CLI · STARTS FRESH" })])).toBe(held);
    expect(estimateHeight(held[3])).toBeGreaterThan(0);
  });

  it("the footer after a divider is still the last turn's", () => {
    const held = apply([item("e1", 0, { kind: "turnEnd", status: "failed", ms: 1, tokens: 0, message: "x" })], [item("d", 1, { kind: "divider", text: "CONTINUED WITH OPENCODE · STARTS FRESH" })]);
    expect(lastEnd(held)).toBeUndefined();
  });
});

describe("agents whose text arrives whole", () => {
  it("a whole message is finished at once, and nothing streams", () => {
    const held = apply([item("u", 0, { kind: "user", text: "Run the tests" })], [item("a", 1, { kind: "assistant", text: "All **14 tests** pass.", done: true })]);
    expect(held[1].body).toEqual({ kind: "assistant", text: "All **14 tests** pass.", done: true });
    expect(streaming(held)).toBe(false);
  });

  it("tool cards that arrive finished (OpenCode) need no running copy", () => {
    const tool = (id: string, seq: number): ChatItem => item(id, seq, { kind: "tool", tool: "read", verb: "read", status: "done", summary: "budget.md", input: "", output: "", ms: 20 });
    const held = apply([item("u", 0, { kind: "user", text: "x" })], [tool("t1", 1), tool("t2", 2)], [item("a", 3, { kind: "assistant", text: "Done.", done: true })]);
    expect(held.map((i) => i.id)).toEqual(["u", "t1", "t2", "a"]);
    expect(held.every((i) => i.body.kind !== "tool" || i.body.status === "done")).toBe(true);
  });

  it("a tool the agent itself refused stays declined, with the host's line", () => {
    const refused = item("t", 1, { kind: "tool", tool: "command_execution", verb: "ran", status: "denied", summary: "npm test", input: "npm test", output: "Codex CLI declined it: its sandbox is read-only under Ask.", ms: null });
    const held = apply([refused], [{ ...refused, body: { ...refused.body, output: "" } as ChatItemBody }]);
    expect(held[0].body).toMatchObject({ status: "denied" });
    expect(estimateHeight(refused)).toBeGreaterThan(estimateHeight({ ...refused, body: { ...refused.body, output: "" } as ChatItemBody }));
  });
});

describe("permission cards per agent", () => {
  it("only an agent with cards can leave one waiting; the others show it as declined", () => {
    expect(permissionView(card(null), true)).toBe("card");
    expect(permissionView(card(null), false)).toBe("declined");
    expect(permissionView(card("allow"), false)).toBe("settled");
    expect(permissionView(card("deny"), true)).toBe("settled");
  });

  it("a waiting card is still found for the rail's NEEDS YOU", () => {
    expect(waitingCard(apply([item("p", 0, card(null))]))?.id).toBe("p");
  });
});
