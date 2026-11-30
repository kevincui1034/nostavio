// The screen's xterm.js theme, read from the tokens in theme/terminal.css (no colour lives here).

import type { ITheme } from "@xterm/xterm";
import "../theme/terminal.css";

const ANSI = [
  "black",
  "red",
  "green",
  "yellow",
  "blue",
  "magenta",
  "cyan",
  "white",
  "brightBlack",
  "brightRed",
  "brightGreen",
  "brightYellow",
  "brightBlue",
  "brightMagenta",
  "brightCyan",
  "brightWhite",
] as const satisfies readonly (keyof ITheme)[];

/** The theme from a token reader (`getComputedStyle(...).getPropertyValue`). */
export function themeFrom(read: (token: string) => string): ITheme {
  const v = (token: string) => read(token).trim() || undefined;
  const theme: ITheme = {
    background: v("--term-ground"),
    foreground: v("--term-text"),
    cursor: v("--term-cursor"),
    cursorAccent: v("--term-cursor-text"),
    selectionBackground: v("--term-selection"),
    selectionInactiveBackground: v("--term-selection-idle"),
    scrollbarSliderBackground: v("--term-scrollbar"),
    scrollbarSliderHoverBackground: v("--term-scrollbar-hover"),
    scrollbarSliderActiveBackground: v("--term-scrollbar-hover"),
  };
  ANSI.forEach((name, i) => {
    theme[name] = v(`--term-ansi-${i}`);
  });
  return theme;
}

/** The theme from the page's tokens. */
export function readTheme(): ITheme {
  const style = getComputedStyle(document.documentElement);
  return themeFrom((token) => style.getPropertyValue(token));
}
