import { describe, expect, it } from "vitest";
import type { AgentInfo, ChatSettings } from "../host/gen";
import { detectedAgents } from "../host/mock-chat";
import {
  agentWord,
  capsLine,
  firstFocus,
  goneReason,
  initialPick,
  listed,
  modelChips,
  modelFor,
  modelLabel,
  modelProblem,
  nameOf,
  offersOther,
  placeholderFor,
  rememberPick,
  settingsAfterStart,
  startProblem,
  type PickerMode,
  type Remembered,
} from "./agents.logic";

const FOUR = detectedAgents([]);
const NEW: PickerMode = { kind: "new" };
const NOTHING: Remembered = { agent: null, models: {}, cwd: null };
const SETTINGS: ChatSettings = { defaultAgent: null, defaultModels: {}, textSize: "m" };
const RECENT = ["C:\\Users\\demo\\code\\tidewatch", "C:\\Users\\demo\\code\\ledgerline"];
const pickOf = (agents: readonly AgentInfo[], over: Partial<Parameters<typeof initialPick>[0]> = {}) =>
  initialPick({ agents, mode: NEW, remembered: NOTHING, settings: SETTINGS, recent: RECENT, ...over });

describe("the picker's first choice", () => {
  it("with nothing remembered: the first agent, its default model, the newest folder", () => {
    // The host lists every agent with `Default` (an empty id: the agent's own default) first.
    expect(pickOf(FOUR)).toEqual({ agent: "claude", model: "", cwd: RECENT[0] });
    // The host's default folder (its user's Documents) before the newest one.
    expect(pickOf(FOUR, { defaultFolder: "C:\\Users\\demo\\Documents" }).cwd).toBe("C:\\Users\\demo\\Documents");
  });

  it("preselects the last agent, model and folder (this window first, then Settings)", () => {
    const settings: ChatSettings = { defaultAgent: "gemini", defaultModels: { gemini: "flash", codex: "gpt-5.1" }, textSize: "m" };
    expect(pickOf(FOUR, { settings })).toEqual({ agent: "gemini", model: "flash", cwd: RECENT[0] });
    const remembered: Remembered = { agent: "codex", models: { codex: "gpt-5.1-codex-mini" }, cwd: RECENT[1] };
    expect(pickOf(FOUR, { settings, remembered })).toEqual({ agent: "codex", model: "gpt-5.1-codex-mini", cwd: RECENT[1] });
  });

  it("a remembered agent no longer detected falls back to the first that can start", () => {
    const settings: ChatSettings = { defaultAgent: "opencode", defaultModels: {}, textSize: "m" };
    expect(pickOf(detectedAgents(["codex", "gemini"]), { settings }).agent).toBe("codex");
  });

  it("a remembered model the agent no longer lists: its default (a typed one stays when the list is short)", () => {
    const codex = FOUR.find((a) => a.kind === "codex")!;
    expect(modelFor(codex, "gpt-4-old")).toBe("gpt-4-old");
    expect(modelFor(codex, "bad name!")).toBe("");
    expect(modelFor(codex, undefined)).toBe("");
    const long: AgentInfo = { ...codex, models: Array.from({ length: 8 }, (_, i) => ({ id: `m${i}`, label: `m${i}` })), defaultModel: "m0" };
    expect(modelFor(long, "gpt-4-old")).toBe("m0");
  });

  it("one agent: chosen, and the focus goes to the folder (a switch to the only other: to Start)", () => {
    const one = detectedAgents(["one"]);
    expect(one.map((a) => a.kind)).toEqual(["claude"]);
    expect(pickOf(one).agent).toBe("claude");
    expect(firstFocus(one, NEW)).toBe("folder");
    expect(firstFocus(FOUR, NEW)).toBe("agents");
    const sw: PickerMode = { kind: "switch", chatId: "c", current: "claude", cwd: "D:\\x" };
    expect(firstFocus(detectedAgents(["claude", "codex"]), sw)).toBe("start");
  });

  it("none: nothing chosen, and Start says why", () => {
    const none = detectedAgents(["none"]);
    const pick = pickOf(none);
    expect(pick.agent).toBeNull();
    expect(startProblem(pick, none, null)).toBe("CHOOSE AN AGENT");
  });

  it("a switch lists the other agents only and keeps the chat's folder", () => {
    const sw: PickerMode = { kind: "switch", chatId: "c", current: "claude", cwd: "D:\\x" };
    expect(listed(FOUR, sw).map((a) => a.kind)).toEqual(["codex", "opencode", "gemini"]);
    expect(initialPick({ agents: FOUR, mode: sw, remembered: { agent: "claude", models: {}, cwd: "E:\\y" }, settings: SETTINGS, recent: RECENT })).toEqual({ agent: "codex", model: "", cwd: "D:\\x" });
  });

  it("a signed-out agent can be chosen but not started; an agent that cannot start is skipped", () => {
    const out = detectedAgents(["signedout"]);
    expect(out.find((a) => a.kind === "codex")?.signedIn).toBe("no");
    expect(startProblem({ agent: "codex", model: "", cwd: "D:\\x" }, out, null)).toBe("CODEX CLI IS SIGNED OUT");
    expect(startProblem({ agent: "claude", model: "sonnet", cwd: "D:\\x" }, out, null)).toBeNull();
    const old = FOUR.map((a) => (a.kind === "claude" ? { ...a, canStart: false } : a));
    expect(pickOf(old).agent).toBe("codex");
  });

  it("Start needs a folder and a well-formed typed model", () => {
    expect(startProblem({ agent: "claude", model: "sonnet", cwd: null }, FOUR, null)).toBe("CHOOSE A FOLDER");
    expect(startProblem({ agent: "claude", model: "", cwd: "D:\\x" }, FOUR, "")).toBe("TYPE A MODEL NAME");
    expect(startProblem({ agent: "claude", model: "", cwd: "D:\\x" }, FOUR, "rm -rf /")).toBe("LETTERS, DIGITS AND . _ - / : @ ONLY");
    expect(startProblem({ agent: "claude", model: "", cwd: "D:\\x" }, FOUR, "custom-x-1")).toBeNull();
  });

  it("after a start: the choice is remembered, in the window and in Settings", () => {
    const pick = { agent: "codex" as const, model: "gpt-5.1", cwd: "D:\\x" };
    expect(rememberPick(NOTHING, pick)).toEqual({ agent: "codex", models: { codex: "gpt-5.1" }, cwd: "D:\\x" });
    expect(settingsAfterStart({ ...SETTINGS, defaultModels: { claude: "opus" } }, pick)).toEqual({ defaultAgent: "codex", defaultModels: { claude: "opus", codex: "gpt-5.1" }, textSize: "m" });
  });
});

describe("model names", () => {
  it("only the characters the host passes on a command line", () => {
    for (const ok of ["sonnet", "gpt-5.1-codex", "openai/gpt-5.1", "flash-lite", "vertex:model@2"]) expect(modelProblem(ok)).toBeNull();
    for (const bad of ["a b", "x;y", "-flag", "a&b", '"q"', "a|b", "é"]) expect(modelProblem(bad)).not.toBeNull();
    expect(modelProblem("x".repeat(81))).toBe("TOO LONG");
  });

  it("chips: the agent's list, with Default first when its default is its own; Other… when short", () => {
    const claude = FOUR[0];
    expect(modelChips(claude).map((m) => m.id)).toEqual(["", "sonnet", "opus", "haiku"]);
    const listedWithout = { ...claude, models: claude.models.filter((m) => m.id !== "") };
    expect(modelChips(listedWithout).map((m) => m.id)).toEqual(["", "sonnet", "opus", "haiku"]);
    expect(modelChips({ ...listedWithout, defaultModel: "sonnet" }).map((m) => m.id)).toEqual(["sonnet", "opus", "haiku"]);
    expect(offersOther(claude)).toBe(true);
    expect(modelLabel(claude, "opus")).toBe("Opus");
    expect(modelLabel(claude, "my-model")).toBe("my-model");
    expect(modelLabel(undefined, "")).toBe("Default");
  });
});

describe("an agent's words", () => {
  it("names, caps lines and placeholders stay neutral unless the agent is known", () => {
    expect(nameOf(FOUR, "codex")).toBe("Codex CLI");
    expect(nameOf([], "gemini")).toBe("Gemini CLI");
    expect(agentWord(FOUR, "claude")).toBe("CLAUDE CODE");
    expect(capsLine(FOUR[0], "usual")).toBe("ASKS BEFORE RUNNING COMMANDS");
    expect(capsLine(FOUR[1], "ask")).toBe("RUNS IN ITS OWN SANDBOX, READ-ONLY");
    expect(placeholderFor(null, false)).toBe("Message the agent");
    expect(placeholderFor("codex", false)).toBe("Message Codex");
    expect(placeholderFor(null, true)).toBe("The agent is working. Write the next one.");
    expect(goneReason(detectedAgents(["codex"]), "gemini")).toMatch(/Gemini CLI/);
    expect(goneReason(null, "gemini")).toBeNull();
  });
});
