// Only match a launcher in executable position. Leave the command itself verbatim.
const executable = /^(?:"([^"]+)"|'([^']+)'|([^\s"']+))(?=\s|$)/;
const powershell = /^(?:(?:-(?:noprofile|noninteractive)|-executionpolicy\s+(?:"[^"]+"|'[^']+'|[^\s"'-]+))\s+)*-(?:command|c)(?=\s|$)/i;
const cmd = /^(?:\/(?:d|s)\s+)*\/c(?=\s|$)/i;
const posix = /^-l?c(?=\s|$)/i;

/** Remove one pair of quotes only when it encloses the entire payload. */
function payload(text: string): string | null {
  let quote = "";
  let firstClose = -1;
  for (let i = 0; i < text.length; i++) {
    const char = text[i];
    if (char === "\\" && quote !== "'" && /["'\\]/.test(text[i + 1] ?? "")) {
      i++;
    } else if (quote && char === quote) {
      if (firstClose < 0) firstClose = i;
      quote = "";
    } else if (!quote && (char === '"' || char === "'")) {
      quote = char;
    }
  }
  if (quote) return null;
  if ((text.startsWith('"') || text.startsWith("'")) && firstClose === text.length - 1) {
    const inner = text.slice(1, -1).trim();
    return text.startsWith('"') ? inner.replace(/\\"/g, '"') : inner;
  }
  return text;
}

/** Strip nested shell launchers from a display string. Never change the tool input. */
export function displayCommand(original: string): string {
  let current = original.trim();
  let unwrapped = false;
  while (current) {
    const head = executable.exec(current);
    if (!head) return original;
    const name = (head[1] ?? head[2] ?? head[3]).split(/[\\/]/).pop()?.toLowerCase();
    let flags: RegExp;
    switch (name) {
      case "powershell":
      case "powershell.exe":
      case "pwsh":
      case "pwsh.exe":
        flags = powershell;
        break;
      case "cmd":
      case "cmd.exe":
        flags = cmd;
        break;
      case "bash":
      case "sh":
      case "zsh":
        flags = posix;
        break;
      default:
        return unwrapped && payload(current) !== null ? current : original;
    }
    const args = current.slice(head[0].length).trimStart();
    const prefix = flags.exec(args);
    if (!prefix) return original;
    const inner = payload(args.slice(prefix[0].length).trim());
    if (!inner) return original;
    current = inner;
    unwrapped = true;
  }
  return original;
}
