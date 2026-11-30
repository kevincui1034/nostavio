import { describe, expect, it } from "vitest";
import { displayCommand } from "./display-command";
import { toolLine } from "./items";
import { openWork } from "./turns";
import type { ChatItem } from "../host/gen";

describe("displayCommand", () => {
  it("uses the short command in the note and work strip and preserves the expanded input", () => {
    const input = 'pwsh -c "cmd /c type notes.txt"';
    const body = { kind: "tool", tool: "Bash", verb: "ran", status: "running", summary: "", input, output: "", ms: null } as const;
    const item: ChatItem = { id: "cmd-step", chatId: "chat-1", seq: 1, turn: 1, at: "2026-11-21T12:00:00Z", body };
    expect(toolLine(body).object).toBe("type notes.txt");
    expect(openWork([item], { kind: "running" }, true)[0].line).toBe("type notes.txt");
    expect(body.input).toBe(input);
  });

  it.each([
    [String.raw`"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "cmd.exe /d /c type notes.txt"`, "type notes.txt"],
    ["'C:/Shell Tools/PWSH.EXE' -NonInteractive -ExecutionPolicy Bypass -c 'Get-Date'", "Get-Date"],
    ["pwsh -ExecutionPolicy 'RemoteSigned' -NoProfile -Command Get-Date", "Get-Date"],
    ["/usr/bin/zsh -lc 'bash -lc \"echo hello\"'", "echo hello"],
    [String.raw`bash -lc "sh -c \"echo hello\""`, "echo hello"],
    ["sh -c 'printf hello'", "printf hello"],
    // The macOS port: agents on a Mac wrap commands in the login shell.
    ["/bin/zsh -lc 'git status --short'", "git status --short"],
    ['/bin/bash -lc "ls -la ~/Projects/harbor-map"', "ls -la ~/Projects/harbor-map"],
    ["/bin/sh -c 'echo hi'", "echo hi"],
    ["zsh -c 'cat notes.md'", "cat notes.md"],
    ["CMD /S /D /C dir notes", "dir notes"],
    ['cmd /c "type notes.txt"', "type notes.txt"],
    ['bash -lc \'cat "two words.txt"\'', 'cat "two words.txt"'],
    ['cmd.exe /c "my tool.exe" "two words"', '"my tool.exe" "two words"'],
    ["echo powershell -Command hello", "echo powershell -Command hello"],
    ["custom-powershell -c hello", "custom-powershell -c hello"],
    ['sh -c "unterminated', 'sh -c "unterminated'],
    [`bash -lc "echo 'unterminated"`, `bash -lc "echo 'unterminated"`],
    ["cmd /d /c", "cmd /d /c"],
    ["powershell -c 'cmd /c'", "powershell -c 'cmd /c'"],
    ["pwsh -File sample.ps1", "pwsh -File sample.ps1"],
    ["bash -lc ''", "bash -lc ''"],
  ])("%s", (input, expected) => {
    expect(displayCommand(input)).toBe(expected);
  });
});
