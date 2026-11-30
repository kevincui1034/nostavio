// The system the window runs on (the macOS port, phase A2), pure: tested in platform.test.ts.
// The Tauri window says it in its boot script (`nv-shell` `main.rs` `PLATFORM`); the browser
// demo takes `?platform=windows|macos|linux` to lay the page out as the window would on that
// system, and is otherwise `windows` with no window frame at all.
//
// What follows from it: the frame (Windows and Linux: the page draws minimise, maximise and
// close; macOS: the system draws the traffic lights and the bars leave room for them), the
// terminal's copy and paste keys, and the shortcut labels (`CTRL F`, `⌘ F`).

export type Platform = "windows" | "macos" | "linux";

const PLATFORMS: readonly Platform[] = ["windows", "macos", "linux"];

export function asPlatform(value: unknown): Platform | null {
  return PLATFORMS.includes(value as Platform) ? (value as Platform) : null;
}

/** The window's own word wins; then the browser demo's flag; else Windows (as before the port). */
export function platformFrom(injected: unknown, flag: string | undefined): Platform {
  return asPlatform(injected) ?? asPlatform(flag) ?? "windows";
}

/**
 * `drawn`: the page draws the window controls at the right of its bars (Windows, Linux).
 * `native`: the system draws the traffic lights at the left; the page leaves them room (macOS).
 * `none`: no window (a plain browser without `?platform=`).
 */
export type FrameKind = "drawn" | "native" | "none";

export function frameKindFor(tauri: boolean, platform: Platform, flagged: boolean): FrameKind {
  if (!tauri && !flagged) return "none";
  return platform === "macos" ? "native" : "drawn";
}

/** A shortcut as the UI shows it: `CTRL F` on Windows and Linux, `⌘ F` on macOS. */
export function shortcutLabel(platform: Platform, key: string): string {
  return `${platform === "macos" ? "⌘" : "CTRL"} ${key.toUpperCase()}`;
}
