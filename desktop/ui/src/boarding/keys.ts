// Enter on the boarding pass (round 4, D9). In a field that adds what is typed (a role, a place,
// a country), Enter adds it when there is something typed, and does nothing when it is empty.
// In any other text field Enter does nothing. Enter never advances the step: only the step's own
// button does (a browser would submit the form on Enter in a text field; the faces stop that).
// Pure; tested in keys.test.ts.

/** Input types a browser submits the form from on Enter. */
const TEXT_TYPES = new Set(["", "text", "search", "email", "tel", "url", "number", "password", "date", "month", "week", "time", "datetime-local"]);

/** What Enter does in a field: `add` its value (an add field with text), else `nothing`. */
export function enterAction(field: { adds: boolean; text: string }): "add" | "nothing" {
  return field.adds && field.text.trim() !== "" ? "add" : "nothing";
}

/** Would this key press submit the form by itself (Enter in a text input)? */
export function submitsOnEnter(key: string, target: { tagName: string; type?: string } | null): boolean {
  if (key !== "Enter" || !target) return false;
  return target.tagName === "INPUT" && TEXT_TYPES.has((target.type ?? "").toLowerCase());
}
