// Round 5: how the store keeps a chat's items. `chat.item` sends items added or grown (a
// streamed reply arrives many times under one id) and `chat.permission` a card raised or settled;
// both replace by id. Order is the host's `seq`. Pure (tested in chat-items.test.ts and, for the
// window's cases, chat/items.test.ts).
//
// Area G: a copy of an item never goes backwards. Events and a `chat.get` answer can cross (the
// answer was taken before the events that followed it), so of two copies of one item the store
// keeps the one further along: a finished reply over a streaming one and a longer text over a
// shorter one, a finished tool over a running one, a settled card over a waiting one. Otherwise
// the newer copy wins.

import type { ChatItem, ChatItemBody } from "./gen";

/** How far along a copy of an item is (higher: later). Equal ranks: the incoming copy wins. */
function progress(body: ChatItemBody): number {
  switch (body.kind) {
    case "assistant":
      return (body.done ? 1e9 : 0) + body.text.length;
    case "tool":
      return body.status === "running" ? 0 + body.output.length : 1e9;
    case "permission":
      return body.decision === null ? 0 : 1;
    default:
      return 0;
  }
}

/** Of a held and an incoming copy of the same item, the one to keep. */
export function furtherAlong(held: ChatItem | undefined, incoming: ChatItem): ChatItem {
  if (!held || held.body.kind !== incoming.body.kind) return incoming;
  const a = progress(held.body);
  const b = progress(incoming.body);
  if (a !== b) return a > b ? held : incoming;
  // The same copy again (a repeated event): keep the one held, so nothing redraws.
  return held.seq === incoming.seq && held.turn === incoming.turn && JSON.stringify(held.body) === JSON.stringify(incoming.body) ? held : incoming;
}

/** `held` with each of `incoming` put in (replacing the item with the same id), ordered by `seq`. */
export function mergeChatItems(held: readonly ChatItem[], incoming: readonly ChatItem[]): ChatItem[] {
  if (incoming.length === 0) return held as ChatItem[];
  const byId = new Map(held.map((i) => [i.id, i] as const));
  let changed = false;
  let added = false;
  for (const item of incoming) {
    const was = byId.get(item.id);
    const keep = furtherAlong(was, item);
    if (keep !== was) {
      byId.set(item.id, keep);
      changed = true;
      if (!was || was.seq !== keep.seq) added = true;
    }
  }
  // Nothing new: the same list (no redraw). Only grown in place (a streamed reply): same order.
  if (!changed) return held as ChatItem[];
  if (!added) return held.map((i) => byId.get(i.id) ?? i);
  return [...byId.values()].sort((a, b) => a.seq - b.seq || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
}

/** The permission card still waiting in a chat, if any. */
export function waitingCard(items: readonly ChatItem[]): ChatItem | undefined {
  return items.find((i) => i.body.kind === "permission" && i.body.decision === null);
}
