import { describe, expect, it } from "vitest";
import { mergeChatItems, waitingCard } from "./chat-items";
import type { ChatItem, ChatItemBody } from "./gen";

const item = (id: string, seq: number, body: ChatItemBody): ChatItem => ({ id, chatId: "chat-1", seq, turn: 1, at: "2026-11-20T09:00:00Z", body });

describe("mergeChatItems", () => {
  it("replaces a grown item by id and keeps the host's order", () => {
    const user = item("i-0", 0, { kind: "user", text: "Hi" });
    const part = item("i-1", 1, { kind: "assistant", text: "Hel", done: false });
    const full = item("i-1", 1, { kind: "assistant", text: "Hello.", done: true });
    const footer = item("i-2", 2, { kind: "turnEnd", status: "done", ms: 900, tokens: 120, message: null });
    const held = mergeChatItems([], [part, user]);
    expect(held.map((i) => i.id)).toEqual(["i-0", "i-1"]);
    const next = mergeChatItems(held, [footer, full]);
    expect(next.map((i) => i.id)).toEqual(["i-0", "i-1", "i-2"]);
    expect(next[1].body).toEqual({ kind: "assistant", text: "Hello.", done: true });
    expect(held[1].body).toEqual({ kind: "assistant", text: "Hel", done: false });
  });

  it("finds the card that waits, and none once it is settled", () => {
    const card = item("i-3", 3, { kind: "permission", requestId: "p-1", tool: "Bash", summary: "Run the tests", detail: "npm test", prefix: "npm test", decision: null });
    expect(waitingCard([card])?.id).toBe("i-3");
    const settled = mergeChatItems([card], [{ ...card, body: { ...card.body, decision: "allow" } as ChatItemBody }]);
    expect(waitingCard(settled)).toBeUndefined();
  });
});
