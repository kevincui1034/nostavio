import { describe, expect, it } from "vitest";
import demo from "../host/fixtures/demo.json";
import type { Chat, DemoFixture } from "../host/gen";
import { filterChats, folderName, isPlainKey, modelChoices, modelWord, moveRow, newestFirst, recentFolders, rowState, titleLine } from "./rail.logic";

const chats = (demo as unknown as DemoFixture).chats.map((c) => c.chat);
const chat = (id: string, title: string, cwd: string, updated: string): Chat => ({ ...chats[0], id, title, cwd, updated });

describe("the list filter", () => {
  it("matches every typed word in the title or the folder, any case", () => {
    expect(filterChats(chats, "").map((c) => c.id)).toEqual(["chat-ledgerline", "chat-tidewatch"]);
    expect(filterChats(chats, "TIDEWATCH").map((c) => c.id)).toEqual(["chat-tidewatch"]);
    expect(filterChats(chats, "bullet ledger").map((c) => c.id)).toEqual(["chat-ledgerline"]);
    expect(filterChats(chats, "code changed").map((c) => c.id)).toEqual(["chat-tidewatch"]);
    expect(filterChats(chats, "nothing-like-this")).toEqual([]);
  });

  it("keeps newest first", () => {
    const list = [chat("a", "A", "C:\\a", "2026-11-19T00:00:00Z"), chat("b", "B", "C:\\b", "2026-11-20T00:00:00Z")];
    expect(newestFirst(list).map((c) => c.id)).toEqual(["b", "a"]);
  });
});

describe("row words", () => {
  it("folder names and one-line titles", () => {
    expect(folderName("C:\\Users\\demo\\code\\tidewatch")).toBe("tidewatch");
    expect(folderName("C:\\Users\\demo\\code\\tidewatch\\")).toBe("tidewatch");
    expect(folderName("/home/demo/notes")).toBe("notes");
    expect(titleLine({ title: "\nFirst line\nsecond" })).toBe("First line");
    expect(titleLine({ title: "" })).toBe("New chat");
  });

  it("states", () => {
    expect(rowState({ state: { kind: "running" } })).toBe("running");
    expect(rowState({ state: { kind: "needsYou" } })).toBe("needs");
    expect(rowState({ state: { kind: "inTerminal", sessionId: "t" } })).toBe("locked");
    expect(rowState({ state: { kind: "idle" } })).toBe("idle");
  });
});

describe("recent folders and models", () => {
  it("each folder once, most recent first", () => {
    const list = [
      chat("a", "A", "C:\\code\\one", "2026-11-18T00:00:00Z"),
      chat("b", "B", "C:\\code\\two", "2026-11-20T00:00:00Z"),
      chat("c", "C", "c:/code/one/", "2026-11-19T00:00:00Z"),
    ];
    expect(recentFolders(list)).toEqual(["C:\\code\\two", "c:/code/one/"]);
  });

  it("model chips: default, the three families, and Settings' small model when it is another", () => {
    expect(modelChoices("haiku").map((m) => m.label)).toEqual(["DEFAULT", "SONNET", "OPUS", "HAIKU"]);
    expect(modelChoices("claude-sonnet-4-5").map((m) => m.value)).toEqual(["", "sonnet", "opus", "haiku", "claude-sonnet-4-5"]);
    expect(modelWord("")).toBe("DEFAULT");
    expect(modelWord("opus")).toBe("OPUS");
  });
});

describe("keys", () => {
  it("↑/↓ move and clamp", () => {
    expect(moveRow(-1, "ArrowDown", 3)).toBe(0);
    expect(moveRow(-1, "ArrowUp", 3)).toBe(2);
    expect(moveRow(2, "ArrowDown", 3)).toBe(2);
    expect(moveRow(0, "ArrowUp", 3)).toBe(0);
    expect(moveRow(1, "End", 3)).toBe(2);
    expect(moveRow(0, "ArrowDown", 0)).toBe(-1);
  });

  it("`/` is the search's only from outside a field", () => {
    const base = { defaultPrevented: false, altKey: false, ctrlKey: false, metaKey: false };
    expect(isPlainKey({ ...base, target: null })).toBe(true);
    const inField = { closest: (s: string) => (s.includes("textarea") ? {} : null), isContentEditable: false } as unknown as EventTarget;
    expect(isPlainKey({ ...base, target: inField })).toBe(false);
    expect(isPlainKey({ ...base, ctrlKey: true, target: null })).toBe(false);
  });
});
