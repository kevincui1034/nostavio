// The conversation's model (round 5, area G): what the log shows for a chat's items, and the
// words of each line. The merge itself (a copy of an item never goes backwards) is the store's,
// host/chat-items.ts; this file reads its result. Pure; tested in items.test.ts.

import type { Chat, ChatItem, ChatItemBody, ToolVerb } from "../host/gen";
import { displayCommand } from "./display-command";
import { hasHidden } from "./hidden-chars";

export { furtherAlong, mergeChatItems, waitingCard } from "../host/chat-items";

type ToolBody = Extract<ChatItemBody, { kind: "tool" }>;
type PermissionBody = Extract<ChatItemBody, { kind: "permission" }>;
type EndBody = Extract<ChatItemBody, { kind: "turnEnd" }>;

export const VERB_WORD: Record<ToolVerb, string> = {
  read: "READ",
  ran: "RAN",
  edited: "EDITED",
  wrote: "WROTE",
  searched: "SEARCHED",
  searchedWeb: "SEARCHED THE WEB",
  fetched: "FETCHED",
  other: "USED",
};

/** `12s`, `1.2s`, `3m 05s`. */
export function seconds(ms: number): string {
  const s = Math.max(0, ms) / 1000;
  if (s < 10) return `${s.toFixed(1).replace(/\.0$/, "")}s`;
  if (s < 60) return `${Math.round(s)}s`;
  const m = Math.floor(s / 60);
  return `${m}m ${String(Math.round(s - m * 60)).padStart(2, "0")}s`;
}

/**
 * What a tool row names: its summary, else its input. A command's shell launcher is folded away
 * for reading, except when the text holds a hidden character (H9g): then it is shown verbatim,
 * every hidden character marked, so trimming can never drop one from view.
 */
export function toolObject(body: ToolBody): string {
  const object = body.verb === "other" && !body.summary ? body.tool : body.summary || body.input;
  return body.verb === "ran" && !hasHidden(object) ? displayCommand(object) : object;
}

/** A collapsed tool card's words: `RAN` · `npm test · 12s`. */
export function toolLine(body: ToolBody): { verb: string; object: string } {
  const object = toolObject(body);
  const time = body.ms !== null && body.ms >= 1000 && body.status !== "running" ? ` · ${seconds(body.ms)}` : "";
  return { verb: VERB_WORD[body.verb], object: `${object}${time}` };
}

export const TOOL_STATUS_WORD: Record<ToolBody["status"], string> = {
  running: "RUNNING",
  done: "DONE",
  failed: "FAILED",
  denied: "DENIED",
};

/**
 * How a permission item shows: the waiting card, the settled line, or (an agent whose prompts do
 * not reach Nostavio: `caps.permissionCards` false) the declined tool it is. Only an agent with
 * cards can leave a card waiting on the user.
 */
export function permissionView(body: PermissionBody, cards: boolean): "card" | "settled" | "declined" {
  if (body.decision !== null) return "settled";
  return cards ? "card" : "declined";
}

/** A settled permission card's one line: `ALLOWED · npm run build`. */
export function decisionLine(body: PermissionBody): string {
  const word = body.decision === "deny" ? "DENIED" : body.decision === "always" ? "ALWAYS ALLOWED" : "ALLOWED";
  return `${word} · ${body.detail || body.summary}`;
}

/** Split the host's refusal note from the output of a failed tool. */
export function modeRefusal(body: ToolBody): { note: string; output: string } | null {
  if (body.status !== "failed") return null;
  const line = /^([^\r\n]*\bIN THIS MODE)(?:\r?\n|$)/.exec(body.output);
  if (!line || line[1] !== line[1].toUpperCase()) return null;
  return { note: line[1], output: body.output.slice(line[0].length) };
}

/** The turn footer: `14S · 6,480 TOKENS`, `STOPPED · 3.1S`, `FAILED · 0.9S`. */
export function footerLine(body: EndBody): string {
  const parts: string[] = [];
  if (body.status === "stopped") parts.push("STOPPED");
  if (body.status === "failed") parts.push("FAILED");
  if (body.ms > 0) parts.push(seconds(body.ms).toUpperCase());
  if (body.tokens > 0) parts.push(`${body.tokens.toLocaleString("en-US")} TOKENS`);
  if (body.cached && body.cached > 0) parts.push(`${body.cached.toLocaleString("en-US")} CACHED`);
  return parts.join(" · ") || "DONE";
}

/** A chat runs a turn (or waits on a card in one). */
export function isRunning(chat: Pick<Chat, "state">): boolean {
  return chat.state.kind === "running" || chat.state.kind === "needsYou";
}

/** The message that started turn `turn` (for `Try again`). */
export function messageOfTurn(items: readonly ChatItem[], turn: number): string | null {
  for (const i of items) if (i.turn === turn && i.body.kind === "user") return i.body.text;
  return null;
}

/** The last footer, when it ends the chat's latest turn. */
export function lastEnd(items: readonly ChatItem[]): ChatItem | undefined {
  const last = items[items.length - 1];
  return last?.body.kind === "turnEnd" ? last : undefined;
}

/** The last footer when that turn failed (its `Try again`), or null. */
export function failedEndId(items: readonly ChatItem[] | undefined): string | null {
  const end = items ? lastEnd(items) : undefined;
  return end && end.body.kind === "turnEnd" && end.body.status === "failed" ? end.id : null;
}

/** When the latest message was sent (the running turn's clock). */
export function lastUserAt(items: readonly ChatItem[] | undefined): string | null {
  if (!items) return null;
  for (let i = items.length - 1; i >= 0; i--) if (items[i].body.kind === "user") return items[i].at;
  return null;
}

/** An assistant reply still arriving (the log is busy while it streams). */
export function streaming(items: readonly ChatItem[]): boolean {
  const last = items[items.length - 1];
  return last?.body.kind === "assistant" && !last.body.done;
}

/** Rough heights (px) for items not measured yet (the log's window starts from these). */
export function estimateHeight(item: ChatItem, width = 680): number {
  const b = item.body;
  const perLine = Math.max(40, Math.floor(width / 8.5));
  switch (b.kind) {
    case "user":
      return 76 + 27 * Math.min(40, Math.ceil(b.text.length / perLine) + (b.text.match(/\n/g)?.length ?? 0));
    case "assistant":
      return 30 + 27 * Math.min(400, Math.ceil(b.text.length / perLine) + (b.text.match(/\n/g)?.length ?? 0));
    case "tool":
      return b.status === "denied" && b.output.trim() ? 66 : 40;
    case "permission":
      return b.decision === null ? 190 : 40;
    case "turnEnd":
      return b.status === "failed" ? 84 : 40;
    case "divider":
      return 58;
  }
}
