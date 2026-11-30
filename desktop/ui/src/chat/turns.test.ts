// The chat's second layout pass: turns grouped into blocks, a turn split into its summary, steps,
// reply and end, the steps in words, the work strip's rows, copy and retry.

import { describe, expect, it } from "vitest";
import type { ChatItem, ChatItemBody, ToolVerb } from "../host/gen";
import { footerLine, mergeChatItems, modeRefusal } from "./items";
import {
  canRetry,
  chatTokens,
  clockTime,
  elapsedWord,
  estimateBlock,
  groupTurns,
  hasSummary,
  lastTurnId,
  latestStep,
  openWork,
  replyText,
  splitTurn,
  stepsSentence,
  stripLine,
  summaryLine,
  turnState,
  type TurnBlock,
} from "./turns";

const at = "2026-11-25T10:11:00Z";
let seq = 0;
const item = (id: string, body: ChatItemBody, turn = 1, when = at): ChatItem => ({ id, chatId: "c", seq: seq++, turn, at: when, body });
const user = (id: string, text: string, turn = 1) => item(id, { kind: "user", text }, turn);
const reply = (id: string, text: string, turn = 1, done = true) => item(id, { kind: "assistant", text, done }, turn);
const tool = (id: string, verb: ToolVerb, status: "running" | "done" | "failed" | "denied" = "done", turn = 1, summary = "x", output = "") =>
  item(id, { kind: "tool", tool: "T", verb, status, summary, input: summary, output, ms: status === "running" ? null : 40 }, turn);
const card = (id: string, decision: "allow" | "deny" | "always" | null, turn = 1) =>
  item(id, { kind: "permission", requestId: `r-${id}`, tool: "Bash", summary: "Run the tests", detail: "npm test", prefix: "npm test", decision }, turn);
const end = (id: string, status: "done" | "stopped" | "failed", ms = 15_000, tokens = 4_120, turn = 1, message: string | null = null) =>
  item(id, { kind: "turnEnd", status, ms, tokens, message }, turn);

const turnOf = (blocks: ReturnType<typeof groupTurns>, i: number) => blocks[i] as TurnBlock;

describe("grouping items into turns", () => {
  it("a user message, then the agent's part of that turn as one block; a divider on its own", () => {
    const items = [
      user("u1", "What changed?"),
      tool("t1", "ran"),
      reply("a1", "Three commits."),
      end("e1", "done"),
      item("d", { kind: "divider", text: "CONTINUED WITH CODEX CLI · STARTS FRESH" }, 1),
      user("u2", "Run the tests", 2),
      reply("a2", "All pass.", 2),
      end("e2", "done", 6000, 3412, 2),
    ];
    const blocks = groupTurns(items);
    expect(blocks.map((b) => b.kind)).toEqual(["user", "turn", "divider", "user", "turn"]);
    expect(turnOf(blocks, 1).items.map((i) => i.id)).toEqual(["t1", "a1", "e1"]);
    expect(turnOf(blocks, 4).turn).toBe(2);
    expect(lastTurnId(blocks)).toBe(blocks[4].id);
  });

  it("keeps an unchanged block's identity when another turn streams", () => {
    const first = [user("u1", "Hi"), reply("a1", "Hello."), end("e1", "done"), user("u2", "More", 2), reply("a2", "Wo", 2, false)];
    const before = groupTurns(first);
    const grown = mergeChatItems(first, [{ ...first[4], body: { kind: "assistant", text: "Working on it", done: false } }]);
    const after = groupTurns(grown, before);
    expect(after[1]).toBe(before[1]);
    expect(after[0]).toBe(before[0]);
    expect(after[3]).not.toBe(before[3]);
  });

  it("splits a turn: steps folded, the reply after the last step, the end apart", () => {
    const items = [tool("t1", "read"), reply("mid", "I read the README."), card("p", "allow"), tool("t2", "ran"), reply("a", "All 12 tests pass."), end("e", "done")];
    const parts = splitTurn(items, true);
    expect(parts.steps.map((i) => i.id)).toEqual(["t1", "mid", "p", "t2"]);
    expect(parts.reply.map((i) => i.id)).toEqual(["a"]);
    expect(parts.waiting).toBeNull();
    expect(parts.end?.id).toBe("e");
    expect(turnState(parts, false)).toBe("done");
    expect(summaryLine("done", parts.end!.body.ms, 0)).toBe("Worked for 15s");
    expect(hasSummary(parts, "done")).toBe(true);
  });

  it("a plain reply with nothing done shows no summary", () => {
    const parts = splitTurn([reply("a", "Hello."), end("e", "done", 900)], true);
    expect(parts.steps).toEqual([]);
    expect(hasSummary(parts, turnState(parts, false))).toBe(false);
  });

  it("a turn with only tools has steps and no reply", () => {
    const parts = splitTurn([tool("t1", "read"), tool("t2", "read"), end("e", "done")], true);
    expect(parts.steps).toHaveLength(2);
    expect(parts.reply).toEqual([]);
    expect(replyText(parts)).toBe("");
  });

  it("a waiting card stays out of the fold, under the text written just before it, and the turn waits", () => {
    const parts = splitTurn([tool("t1", "read"), reply("lead", "I read the README."), card("p", null)], true);
    expect(parts.waiting?.id).toBe("p");
    expect(parts.steps.map((i) => i.id)).toEqual(["t1"]);
    expect(parts.tail.map((i) => i.id)).toEqual(["lead", "p"]);
    expect(turnState(parts, true)).toBe("waiting");
    expect(summaryLine("waiting", 0, 0)).toBe("Waiting for you");
  });

  it("an agent without cards: its prompt is a declined step, never a waiting card", () => {
    const parts = splitTurn([card("p", null), reply("a", "I could not run it.")], false);
    expect(parts.waiting).toBeNull();
    expect(parts.steps.map((i) => i.id)).toEqual(["p"]);
  });

  it("a running turn: live, `Working · 12s`, its latest step", () => {
    const parts = splitTurn([tool("t1", "read"), tool("t2", "ran", "running")], true);
    expect(turnState(parts, true)).toBe("running");
    expect(summaryLine("running", 0, 12_400)).toBe("Working · 12s");
    expect(latestStep(parts)?.id).toBe("t2");
    expect(turnState(splitTurn([reply("a", "Half")], true), false)).toBe("open");
  });

  it("a stopped turn and a failed turn", () => {
    const stopped = splitTurn([reply("a", "Half a", 1), tool("t", "ran", "failed"), end("e", "stopped", 0, 0)], true);
    expect(turnState(stopped, false)).toBe("stopped");
    expect(summaryLine("stopped", 0, 0)).toBe("Stopped");
    expect(summaryLine("stopped", 3100, 0)).toBe("Stopped after 3.1s");
    expect(hasSummary(stopped, "stopped")).toBe(true);
    const failed = splitTurn([reply("a", "Let me look."), end("e", "failed", 900, 410, 1, "The service is busy.")], true);
    expect(turnState(failed, false)).toBe("failed");
    expect(summaryLine("failed", 900, 0)).toBe("Failed after 0.9s");
    // No steps: the text written before it failed is the reply.
    expect(failed.reply.map((i) => i.id)).toEqual(["a"]);
    expect(hasSummary(failed, "failed")).toBe(true);
  });

  it("estimates a folded turn smaller than the same turn unfolded", () => {
    const block = groupTurns([user("u", "x"), tool("t1", "read"), tool("t2", "ran"), reply("a", "Done."), end("e", "done")])[1];
    expect(estimateBlock(block, 680, false, true)).toBeLessThan(estimateBlock(block, 680, true, true));
  });
});

describe("the steps in words", () => {
  it("counts by verb in the order they first appear, with plurals", () => {
    const s = stepsSentence([tool("a", "ran"), tool("b", "read"), tool("c", "read"), tool("d", "read")], true);
    expect(s).toEqual({ text: "Ran 1 command and read 3 files", clean: true });
    expect(stepsSentence([tool("a", "read")], true).text).toBe("Read 1 file");
    expect(stepsSentence([tool("a", "edited"), tool("b", "edited"), tool("c", "searched"), tool("d", "read")], true).text).toBe("Edited 2 files, searched once and read 1 file");
    expect(stepsSentence([tool("a", "searched"), tool("b", "searched")], true).text).toBe("Searched twice");
    expect(stepsSentence([tool("a", "searched"), tool("b", "searched"), tool("c", "searched")], true).text).toBe("Searched 3 times");
  });

  it("says what was declined, failed or still running, and drops the tick", () => {
    expect(stepsSentence([tool("a", "ran"), tool("b", "ran", "denied")], true)).toEqual({ text: "Ran 1 command · 1 declined", clean: false });
    expect(stepsSentence([tool("a", "read"), tool("b", "ran", "running")], true)).toEqual({ text: "Read 1 file · 1 running", clean: false });
    expect(stepsSentence([tool("a", "ran", "failed")], true)).toEqual({ text: "1 failed", clean: false });
    // An agent without cards: its prompt counts as declined.
    expect(stepsSentence([card("p", null)], false).text).toBe("1 declined");
    // A settled card is followed by the tool itself: counted once, there.
    expect(stepsSentence([card("p", "deny"), tool("t", "ran", "denied")], true).text).toBe("1 declined");
    expect(stepsSentence([card("p", "allow"), tool("t", "ran")], true).text).toBe("Ran 1 command");
    // Text between steps is not a step.
    expect(stepsSentence([reply("m", "Looking."), tool("t", "read")], true).text).toBe("Read 1 file");
  });
});

describe("the work strip", () => {
  it("lists running tools and waiting cards with their kind", () => {
    const items = [user("u", "Run the tests"), tool("t1", "read", "done"), tool("t2", "ran", "running", 1, "npm test"), card("p", null)];
    const rows = openWork(items, { kind: "needsYou" }, true);
    expect(rows.map((r) => [r.kind, r.line, r.status])).toEqual([
      ["COMMAND", "npm test", "running"],
      ["PERMISSION", "Run the tests", "waiting"],
    ]);
    expect(stripLine(rows)).toBe("2 steps · 1 running · 1 waiting for you");
  });

  it("while the agent thinks or writes, the turn itself is the one open step", () => {
    const rows = openWork([user("u", "Explain this project\nplease"), reply("a", "It", 1, false)], { kind: "running" }, true);
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ kind: "TURN", line: "Explain this project", status: "running" });
    expect(stripLine(rows)).toBe("1 step · 1 running");
  });

  it("is empty when nothing runs (the strip is absent)", () => {
    expect(openWork([user("u", "x"), tool("t", "ran", "running")], { kind: "idle" }, true)).toEqual([]);
    // An agent without cards never waits on the user.
    expect(openWork([card("p", null)], { kind: "running" }, false).map((r) => r.kind)).toEqual([]);
  });

  it("each kind of tool", () => {
    const rows = openWork([tool("a", "edited", "running"), tool("b", "wrote", "running"), tool("c", "searchedWeb", "running"), tool("d", "other", "running")], { kind: "running" }, true);
    expect(rows.map((r) => r.kind)).toEqual(["EDIT", "EDIT", "SEARCH", "TOOL"]);
  });

  it("elapsed words", () => {
    expect(elapsedWord(12_400)).toBe("12s");
    expect(elapsedWord(4 * 60_000 + 5000)).toBe("4m");
    expect(elapsedWord(2 * 3_600_000)).toBe("2h");
    expect(elapsedWord(3 * 86_400_000)).toBe("3d");
  });
});

describe("copy, retry, the time and the tokens", () => {
  it("copy takes the reply as Markdown, every reply item after the last step", () => {
    const parts = splitTurn([tool("t", "read"), reply("a", "All **12 tests** pass.\n"), reply("b", "- `parse.test.ts`"), end("e", "done")], true);
    expect(replyText(parts)).toBe("All **12 tests** pass.\n\n- `parse.test.ts`");
  });

  it("retry only on the last turn, and not while a turn runs", () => {
    const blocks = groupTurns([user("u1", "a"), reply("a1", "A"), end("e1", "done"), user("u2", "b", 2), reply("a2", "B", 2), end("e2", "failed", 900, 0, 2)]);
    const [first, last] = [blocks[1].id, blocks[3].id];
    expect(canRetry(first, blocks, false)).toBe(false);
    expect(canRetry(last, blocks, false)).toBe(true);
    expect(canRetry(last, blocks, true)).toBe(false);
  });

  it("the time in the user's locale form", () => {
    expect(clockTime("2026-11-25T10:11:00Z", "en-US")).toMatch(/^\d{1,2}:11\s?(AM|PM)$/);
    expect(clockTime("not a time")).toBe("");
  });

  it("the chat's tokens so far, and the ring's share", () => {
    expect(chatTokens([end("e1", "done", 1, 4120), end("e2", "done", 1, 3412, 2), reply("a", "x")])).toBe(7532);
    expect(chatTokens(undefined)).toBe(0);
  });
});

it("includes cached tokens in the turn detail without adding them to the chat total", () => {
  const body = { kind: "turnEnd", status: "done", ms: 22000, tokens: 4120, cached: 3000, message: null } as const;
  expect(footerLine(body)).toBe("22S · 4,120 TOKENS · 3,000 CACHED");
  expect(chatTokens([item("one", body), end("two", "done", 100, 80)])).toBe(4200);
});

it("separates a mode refusal from its output and counts ordinary failures separately", () => {
  const note = "CODEX COULD NOT DO THIS IN THIS MODE";
  const refused = tool("restricted", "ran", "failed", 1, "build", note + "\r\nWrite access required.");
  const failed = tool("failed", "ran", "failed", 1, "build", "Tests failed.");
  expect(refused.body.kind === "tool" && modeRefusal(refused.body)).toEqual({ note, output: "Write access required." });
  expect(failed.body.kind === "tool" && modeRefusal(failed.body)).toBeNull();
  expect(stepsSentence([refused, failed], true)).toEqual({ text: "1 not allowed · 1 failed", clean: false });
});
