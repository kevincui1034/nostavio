import { describe, expect, it } from "vitest";
import {
  EMPTY_DRAFT,
  MAX_LINES,
  NEW_CHAT,
  PASTE_CHIP_AT,
  addFiles,
  boxHeight,
  canSend,
  draftKeys,
  draftOf,
  filesLine,
  keepDraft,
  keyAction,
  messageOf,
  offersFiles,
  pasteInto,
  pasteLabel,
  relativeTo,
  removeFile,
  removePaste,
} from "./composer.logic";

const key = (k: string, mods: Partial<{ shiftKey: boolean; ctrlKey: boolean; altKey: boolean; metaKey: boolean; isComposing: boolean }> = {}) => ({
  key: k,
  shiftKey: false,
  ctrlKey: false,
  altKey: false,
  metaKey: false,
  ...mods,
});

describe("keys", () => {
  it("Enter sends, Shift+Enter breaks the line, an IME composition is left alone", () => {
    expect(keyAction(key("Enter"))).toBe("send");
    expect(keyAction(key("Enter", { ctrlKey: true }))).toBe("send");
    expect(keyAction(key("Enter", { shiftKey: true }))).toBe("newline");
    expect(keyAction(key("Enter", { isComposing: true }))).toBeNull();
    expect(keyAction(key("Enter", { altKey: true }))).toBeNull();
    expect(keyAction(key("a"))).toBeNull();
  });
});

describe("paste chips", () => {
  it("text up to the limit goes in the box; longer collapses to a chip", () => {
    expect(pasteInto(EMPTY_DRAFT, "x".repeat(PASTE_CHIP_AT))).toBeNull();
    const d = pasteInto({ text: "Explain this:", pastes: [] }, "y".repeat(3412));
    expect(d?.pastes).toHaveLength(1);
    expect(pasteLabel(d!.pastes[0].text)).toBe("PASTED · 3,412 CHARACTERS");
  });

  it("the message is the typed text, then each paste, a blank line between", () => {
    let d = pasteInto({ text: "  Explain this:  ", pastes: [] }, "A".repeat(2500))!;
    d = pasteInto(d, "B".repeat(2600))!;
    expect(messageOf(d)).toBe(`Explain this:\n\n${"A".repeat(2500)}\n\n${"B".repeat(2600)}`);
    const less = removePaste(d, d.pastes[0].id);
    expect(messageOf(less)).toBe(`Explain this:\n\n${"B".repeat(2600)}`);
  });

  it("a draft with only a paste can be sent; an empty or blank one cannot", () => {
    expect(canSend(EMPTY_DRAFT)).toBe(false);
    expect(canSend({ text: "   \n ", pastes: [] })).toBe(false);
    expect(canSend(pasteInto(EMPTY_DRAFT, "z".repeat(2001))!)).toBe(true);
  });
});

describe("drafts", () => {
  it("are kept per chat and dropped when emptied", () => {
    keepDraft("chat-a", { text: "half a thought", pastes: [] });
    keepDraft(NEW_CHAT, { text: "new one", pastes: [] });
    expect(draftOf("chat-a").text).toBe("half a thought");
    expect(draftOf("chat-b")).toBe(EMPTY_DRAFT);
    expect(draftOf(NEW_CHAT).text).toBe("new one");
    keepDraft("chat-a", EMPTY_DRAFT);
    expect(draftKeys()).not.toContain("chat-a");
  });
});

describe("the growing box", () => {
  it("grows line by line up to eight, then scrolls", () => {
    expect(boxHeight(22 + 16, 22, 16)).toEqual({ height: 38, scrolls: false });
    expect(boxHeight(22 * 3 + 16, 22, 16)).toEqual({ height: 22 * 3 + 16, scrolls: false });
    expect(boxHeight(22 * 20 + 16, 22, 16)).toEqual({ height: 22 * MAX_LINES + 16, scrolls: true });
  });
});

describe("files added with +", () => {
  const cwd = "C:\\Users\\demo\\code\\tidewatch";

  it("each becomes a path relative to the chat's folder, once", () => {
    expect(relativeTo(cwd, `${cwd}\\src\\parse.ts`)).toBe("src/parse.ts");
    expect(relativeTo(cwd, "c:\\users\\demo\\code\\tidewatch\\notes\\b.md")).toBe("notes/b.md");
    expect(relativeTo(cwd, "C:\\Users\\demo\\code\\tidewatch-old\\a.ts")).toBe("C:\\Users\\demo\\code\\tidewatch-old\\a.ts");
    expect(relativeTo("/home/demo/x", "/home/demo/x/a.ts")).toBe("a.ts");
    let d = addFiles(EMPTY_DRAFT, cwd, [`${cwd}\\a.ts`, `${cwd}\\notes\\b.md`]);
    expect(d.files).toEqual(["a.ts", "notes/b.md"]);
    // The same file again changes nothing.
    expect(addFiles(d, cwd, [`${cwd}\\a.ts`])).toBe(d);
    d = removeFile(d, "a.ts");
    expect(d.files).toEqual(["notes/b.md"]);
  });

  it("go out as one line appended to the message", () => {
    const d = addFiles({ text: "Look at these", pastes: [] }, cwd, [`${cwd}\\a.ts`, `${cwd}\\notes\\b.md`]);
    expect(messageOf(d)).toBe("Look at these\n\nFiles: a.ts, notes/b.md");
    expect(filesLine([])).toBe("");
    expect(messageOf({ text: "Just text", pastes: [], files: [] })).toBe("Just text");
    // Files alone can be sent; removing the last leaves nothing to send.
    const only = addFiles(EMPTY_DRAFT, cwd, [`${cwd}\\a.ts`]);
    expect(canSend(only)).toBe(true);
    expect(canSend(removeFile(only, "a.ts"))).toBe(false);
  });

  it("a draft with only files is kept per chat", () => {
    keepDraft("chat-files", addFiles(EMPTY_DRAFT, cwd, [`${cwd}\\a.ts`]));
    expect(draftOf("chat-files").files).toEqual(["a.ts"]);
    keepDraft("chat-files", EMPTY_DRAFT);
    expect(draftKeys()).not.toContain("chat-files");
  });

  it("are offered on this PC only, where the shell has the dialog", () => {
    expect(offersFiles("local", true)).toBe(true);
    expect(offersFiles("remote", true)).toBe(false);
    expect(offersFiles("local", false)).toBe(false);
  });
});
