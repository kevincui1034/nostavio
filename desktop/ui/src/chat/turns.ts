// How the log groups a chat's items into turns (round 5, the chat's second layout pass). The
// log shows blocks, not items: the user's message, a divider, or the agent's part of one turn. A
// turn reads top to bottom as: a quiet work summary (`Worked for 15s ›`, and while folded a line
// of what it did, `Ran 1 command and read 3 files ✓`), the waiting permission card if one is
// raised, the reply text, then a small actions row (copy, retry, jump, the time). The steps (tool
// notes, settled cards, and any text the agent wrote between them) are folded under the summary.
// Also the work strip's rows above the composer (what is running or waiting now), the chat's
// token total, and the words of each. Pure; tested in turns.test.ts.

import type { ChatItem, ChatItemBody, ChatState, ToolVerb } from "../host/gen";
import { estimateHeight, modeRefusal, permissionView, seconds, toolObject } from "./items";

type EndBody = Extract<ChatItemBody, { kind: "turnEnd" }>;

/* ------------------------------------------------------------------ */
/* Blocks                                                             */
/* ------------------------------------------------------------------ */

export type UserBlock = { kind: "user"; id: string; item: ChatItem };
export type DividerBlock = { kind: "divider"; id: string; item: ChatItem };
/** The agent's part of one turn: every item after the user's message up to the next one. */
export type TurnBlock = { kind: "turn"; id: string; turn: number; items: readonly ChatItem[] };
export type Block = UserBlock | DividerBlock | TurnBlock;

/**
 * The blocks for a chat's items, in order. A block whose items are the very same objects as in
 * `prev` is that same block object (so a memoised view of it skips the frame while another turn
 * streams).
 */
export function groupTurns(items: readonly ChatItem[], prev: readonly Block[] = []): Block[] {
  const was = new Map(prev.map((b) => [b.id, b] as const));
  const out: Block[] = [];
  let run: ChatItem[] | null = null;
  const flush = () => {
    if (!run) return;
    const id = `turn-${run[0].id}`;
    const old = was.get(id);
    const same = old?.kind === "turn" && old.items.length === run.length && old.items.every((x, i) => x === run![i]);
    out.push(same ? old : { kind: "turn", id, turn: run[0].turn, items: run });
    run = null;
  };
  for (const item of items) {
    const k = item.body.kind;
    if (k === "user" || k === "divider") {
      flush();
      const id = `${k}-${item.id}`;
      const old = was.get(id);
      out.push(old && (old.kind === "user" || old.kind === "divider") && old.item === item ? old : k === "user" ? { kind: "user", id, item } : { kind: "divider", id, item });
    } else if (run && run[0].turn === item.turn) run.push(item);
    else {
      flush();
      run = [item];
    }
  }
  flush();
  return out;
}

/** The id of the chat's last turn block (the one `Retry` is offered on), or null. */
export function lastTurnId(blocks: readonly Block[]): string | null {
  for (let i = blocks.length - 1; i >= 0; i--) if (blocks[i].kind === "turn") return blocks[i].id;
  return null;
}

/* ------------------------------------------------------------------ */
/* One turn's parts                                                   */
/* ------------------------------------------------------------------ */

export type TurnParts = {
  /** Folded under the summary: tool notes, settled cards, text written between them. */
  steps: ChatItem[];
  /** A permission card waiting on the user (shown unfolded, where it was raised). */
  waiting: ChatItem | null;
  /** The reply: the text after the last step. */
  reply: ChatItem[];
  /** What shows under the summary, in order: the reply, with a waiting card where it was raised. */
  tail: ChatItem[];
  /** The turn's end (time, tokens, stopped or failed), once it ended. */
  end: (ChatItem & { body: EndBody }) | null;
};

/** Split a turn's items. `cards`: the chat's agent raises permission cards here. */
export function splitTurn(items: readonly ChatItem[], cards: boolean): TurnParts {
  let end: TurnParts["end"] = null;
  const body: ChatItem[] = [];
  for (const i of items) {
    if (i.body.kind === "turnEnd") end = i as ChatItem & { body: EndBody };
    else body.push(i);
  }
  // A card still waiting is not folded: it needs an answer, and the text written just before
  // it stays readable above it.
  const isWaiting = (i: ChatItem) => i.body.kind === "permission" && permissionView(i.body, cards) === "card";
  let last = -1;
  for (let i = body.length - 1; i >= 0; i--) {
    if ((body[i].body.kind === "tool" || body[i].body.kind === "permission") && !isWaiting(body[i])) {
      last = i;
      break;
    }
  }
  const steps = body.slice(0, last + 1).filter((i) => !isWaiting(i));
  // (A card left waiting before a later step cannot happen on a well-behaved host; shown first if it does.)
  const tail = [...body.slice(0, last + 1).filter(isWaiting), ...body.slice(last + 1).filter((i) => i.body.kind === "assistant" || isWaiting(i))];
  const waiting = body.find(isWaiting) ?? null;
  return { steps, waiting, reply: tail.filter((i) => i.body.kind === "assistant"), tail, end };
}

/** What a turn is doing: `live` is the chat's latest turn while the chat runs. */
export type TurnState = "running" | "waiting" | "done" | "stopped" | "failed" | "open";

export function turnState(parts: TurnParts, live: boolean): TurnState {
  if (parts.waiting) return "waiting";
  if (parts.end) return parts.end.body.status;
  return live ? "running" : "open";
}

/** The summary line: `Worked for 15s`, `Working · 12s`, `Waiting for you`, `Stopped after 3s`. */
export function summaryLine(state: TurnState, endMs: number, runningMs: number): string {
  switch (state) {
    case "running":
      return `Working · ${seconds(Math.floor(runningMs / 1000) * 1000)}`;
    case "waiting":
      return "Waiting for you";
    case "done":
      return endMs > 0 ? `Worked for ${seconds(endMs)}` : "Worked";
    case "stopped":
      return endMs > 0 ? `Stopped after ${seconds(endMs)}` : "Stopped";
    case "failed":
      return endMs > 0 ? `Failed after ${seconds(endMs)}` : "Failed";
    case "open":
      return "Worked";
  }
}

/** Whether the turn shows a summary at all (a plain reply with nothing done shows none). */
export function hasSummary(parts: TurnParts, state: TurnState): boolean {
  return parts.steps.length > 0 || (state !== "done" && state !== "open");
}

/** The reply as Markdown (what `Copy` puts on the clipboard). */
export function replyText(parts: Pick<TurnParts, "reply">): string {
  return parts.reply
    .map((i) => (i.body.kind === "assistant" ? i.body.text.trim() : ""))
    .filter(Boolean)
    .join("\n\n");
}

/** `Retry` resends the user's message of this turn: only on the chat's last turn, and not while one runs. */
export function canRetry(blockId: string, blocks: readonly Block[], chatRunning: boolean): boolean {
  return !chatRunning && lastTurnId(blocks) === blockId;
}

/* ------------------------------------------------------------------ */
/* The steps in words                                                 */
/* ------------------------------------------------------------------ */

export type StepCounts = {
  /** Finished steps per verb, in the order each verb first appears. */
  verbs: [ToolVerb, number][];
  declined: number;
  notAllowed: number;
  failed: number;
  running: number;
};

export function countSteps(steps: readonly ChatItem[], cards: boolean): StepCounts {
  const verbs = new Map<ToolVerb, number>();
  let declined = 0;
  let notAllowed = 0;
  let failed = 0;
  let running = 0;
  for (const s of steps) {
    const b = s.body;
    if (b.kind === "permission") {
      // An agent without cards: the prompt it raised reads as declined. A settled card is
      // followed by the tool itself (counted there).
      if (permissionView(b, cards) === "declined") declined++;
      continue;
    }
    if (b.kind !== "tool") continue;
    if (b.status === "denied") declined++;
    else if (modeRefusal(b)) notAllowed++;
    else if (b.status === "failed") failed++;
    else if (b.status === "running") running++;
    else verbs.set(b.verb, (verbs.get(b.verb) ?? 0) + 1);
  }
  return { verbs: [...verbs.entries()], declined, notAllowed, failed, running };
}

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
const times = (n: number) => (n === 1 ? "once" : n === 2 ? "twice" : `${n} times`);

function phrase(verb: ToolVerb, n: number): string {
  switch (verb) {
    case "read":
      return `read ${plural(n, "file")}`;
    case "ran":
      return `ran ${plural(n, "command")}`;
    case "edited":
      return `edited ${plural(n, "file")}`;
    case "wrote":
      return `wrote ${plural(n, "file")}`;
    case "searched":
      return `searched ${times(n)}`;
    case "searchedWeb":
      return `searched the web ${times(n)}`;
    case "fetched":
      return `fetched ${plural(n, "page")}`;
    case "other":
      return `used ${plural(n, "tool")}`;
  }
}

function joinWords(parts: string[]): string {
  if (parts.length <= 1) return parts.join("");
  return `${parts.slice(0, -1).join(", ")} and ${parts[parts.length - 1]}`;
}

/**
 * The folded steps in one line: `Ran 1 command and read 3 files`, `Read 1 file · 1 declined`,
 * `Read 2 files · 1 running`. `clean`: nothing declined, failed or still running (the tick).
 */
export function stepsSentence(steps: readonly ChatItem[], cards: boolean): { text: string; clean: boolean } {
  const c = countSteps(steps, cards);
  const main = joinWords(c.verbs.map(([v, n]) => phrase(v, n)));
  const extra = [c.running && `${c.running} running`, c.declined && `${c.declined} declined`, c.notAllowed && `${c.notAllowed} not allowed`, c.failed && `${c.failed} failed`].filter((x): x is string => !!x);
  const text = [main, ...extra].filter(Boolean).join(" · ");
  return { text: text ? text[0].toUpperCase() + text.slice(1) : "", clean: c.declined === 0 && c.notAllowed === 0 && c.failed === 0 && c.running === 0 };
}

/** The latest step's item (the live line under `Working`), or null. */
export function latestStep(parts: TurnParts): ChatItem | null {
  for (let i = parts.steps.length - 1; i >= 0; i--) if (parts.steps[i].body.kind === "tool") return parts.steps[i];
  return null;
}

/* ------------------------------------------------------------------ */
/* The work strip above the composer                                  */
/* ------------------------------------------------------------------ */

export type WorkKind = "COMMAND" | "READ" | "EDIT" | "SEARCH" | "FETCH" | "TOOL" | "PERMISSION" | "TURN";

export const KIND_OF_VERB: Record<ToolVerb, WorkKind> = {
  ran: "COMMAND",
  read: "READ",
  edited: "EDIT",
  wrote: "EDIT",
  searched: "SEARCH",
  searchedWeb: "SEARCH",
  fetched: "FETCH",
  other: "TOOL",
};

export type WorkRow = { id: string; kind: WorkKind; line: string; status: "running" | "waiting"; since: string };

/**
 * The open work in a chat: each running tool and each card waiting on the user; while the chat
 * runs with neither (the agent thinks or writes), the turn itself. Nothing when the chat is idle.
 */
export function openWork(items: readonly ChatItem[], state: ChatState, cards: boolean): WorkRow[] {
  if (state.kind !== "running" && state.kind !== "needsYou") return [];
  const rows: WorkRow[] = [];
  let lastUser: ChatItem | null = null;
  for (const i of items) {
    const b = i.body;
    if (b.kind === "user") lastUser = i;
    else if (b.kind === "tool" && b.status === "running") rows.push({ id: i.id, kind: KIND_OF_VERB[b.verb], line: toolObject(b).split("\n")[0], status: "running", since: i.at });
    else if (b.kind === "permission" && permissionView(b, cards) === "card") rows.push({ id: i.id, kind: "PERMISSION", line: b.summary || b.detail, status: "waiting", since: i.at });
  }
  if (rows.length === 0 && state.kind === "running" && lastUser && lastUser.body.kind === "user") {
    rows.push({ id: `turn-${lastUser.id}`, kind: "TURN", line: lastUser.body.text.split("\n")[0], status: "running", since: lastUser.at });
  }
  return rows;
}

/** The strip folded: `1 step · 1 running`, `2 steps · 1 running · 1 waiting for you`. */
export function stripLine(rows: readonly WorkRow[]): string {
  const running = rows.filter((r) => r.status === "running").length;
  const waiting = rows.length - running;
  return [plural(rows.length, "step"), running && `${running} running`, waiting && `${waiting} waiting for you`].filter(Boolean).join(" · ");
}

/** A row's elapsed time: `12s`, `4m`, `2h`, `3d`. */
export function elapsedWord(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86_400) return `${Math.floor(s / 3600)}h`;
  return `${Math.floor(s / 86_400)}d`;
}

/* ------------------------------------------------------------------ */
/* Tokens, time                                                       */
/* ------------------------------------------------------------------ */

/** The chat's tokens so far, as its turns reported them (0: the agent reports none). */
export function chatTokens(items: readonly ChatItem[] | undefined): number {
  let n = 0;
  if (items) for (const i of items) if (i.body.kind === "turnEnd") n += Math.max(0, i.body.tokens);
  return n;
}

/** `10:11 AM` (the user's locale), or empty for a bad timestamp. */
export function clockTime(iso: string, locale?: string): string {
  const t = Date.parse(iso);
  if (Number.isNaN(t)) return "";
  return new Intl.DateTimeFormat(locale, { hour: "numeric", minute: "2-digit" }).format(new Date(t));
}

/* ------------------------------------------------------------------ */
/* Heights before measuring                                           */
/* ------------------------------------------------------------------ */

export function estimateBlock(block: Block, width: number, expanded: boolean, cards: boolean): number {
  if (block.kind !== "turn") return estimateHeight(block.item, width);
  const parts = splitTurn(block.items, cards);
  let h = 44; // the actions row
  if (parts.steps.length > 0 || parts.waiting) h += 64;
  if (expanded) for (const s of parts.steps) h += estimateHeight(s, width);
  if (parts.waiting) h += estimateHeight(parts.waiting, width);
  for (const r of parts.reply) h += estimateHeight(r, width);
  if (parts.end?.body.status === "failed") h += 84;
  return h;
}
