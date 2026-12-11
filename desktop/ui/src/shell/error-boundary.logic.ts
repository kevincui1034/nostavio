// What the error boundary shows (error-boundary.tsx). Two scopes: `view` (one page of the window
// failed to draw; the top bar and the other pages still work) and `window` (the window's own
// frame failed; only a reload helps).

export type BoundaryScope = "view" | "window";

export type BoundaryAction = "retry" | "home" | "reload";

export type BoundaryWords = {
  title: string;
  line: string;
  actions: readonly { id: BoundaryAction; label: string }[];
};

/** The boundary's state after a child threw while rendering. */
export function caught(error: unknown): { failed: true; detail: string } {
  return { failed: true, detail: detailOf(error) };
}

/** One line for the log and the fallback's small print; never empty, capped. */
export function detailOf(error: unknown): string {
  const text = error instanceof Error ? `${error.name}: ${error.message}` : typeof error === "string" ? error : "Unknown error";
  const line = text.split("\n")[0].trim() || "Unknown error";
  return line.length > 200 ? `${line.slice(0, 199)}…` : line;
}

/** `onHome`: the page that failed is Home itself, so `Back to Home` would lead nowhere. */
export function boundaryWords(scope: BoundaryScope, onHome = false): BoundaryWords {
  if (scope === "window") {
    return {
      title: "Nostavio could not draw this window",
      line: "Your applications and your data are not affected. Reload the window to go on.",
      actions: [{ id: "reload", label: "Reload" }],
    };
  }
  return {
    title: "This page could not be shown",
    line: "Your applications and your data are not affected. The rest of the window still works.",
    actions: onHome
      ? [
          { id: "retry", label: "Try again" },
          { id: "reload", label: "Reload" },
        ]
      : [
          { id: "retry", label: "Try again" },
          { id: "home", label: "Back to Home" },
        ],
  };
}
