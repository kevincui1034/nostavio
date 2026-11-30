// The question's answer box, pure: what a key press does and how tall the box grows. Tested in
// answer-box.logic.test.ts.

/** Lines the box grows to before it scrolls. */
export const MAX_LINES = 8;

/** Enter sends; Shift+Enter breaks the line; Enter while an IME composes does neither. */
export function sendsOnEnter(e: { key: string; shiftKey: boolean; isComposing?: boolean }): boolean {
  return e.key === "Enter" && !e.shiftKey && !e.isComposing;
}

/**
 * The box's height for its content (`scrollHeight`), between one line and `MAX_LINES`, and
 * whether it holds more than one line (the field then drops its pill ends).
 */
export function boxHeight(scrollHeight: number, lineHeight: number, minHeight: number): { height: number; multi: boolean } {
  const line = lineHeight > 0 ? lineHeight : 20;
  const max = Math.max(minHeight, line * MAX_LINES);
  const height = Math.min(max, Math.max(minHeight, scrollHeight));
  return { height, multi: scrollHeight > minHeight + line * 0.5 };
}
