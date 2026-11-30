// Round 7 (`plans/nostavio-direct-answers.md`): the direct answers' pure words. A question the
// rules could not answer is asked here directly, with the app's suggestion pre-filled and
// `Remember this` saying where the answer is kept; the submit review lists what Automatic mode
// answered for the user (`ANSWERED FOR YOU`), each editable. No React; tested in
// direct.logic.test.ts.

import type { Answer, AnswerScope, Need } from "../../host/gen";
import { asHostError } from "../../host/transport";
import { failLine } from "./drafts";

/** `Remember this` and where: `for every application`, `for Halden`, `for the United States`. */
export function rememberWords(scope: AnswerScope | null | undefined): string {
  if (!scope || scope.kind === "global") return "for every application";
  const v = scope.value.trim();
  if (!v) return "for every application";
  if (scope.kind === "country") return /^(united|netherlands|philippines|czech)/i.test(v) ? `for the ${v}` : `for ${v}`;
  return `for ${v}`;
}

/** The option the app suggests, only when it is one of the need's options (by its exact text). */
export function suggestedOption(need: Pick<Need, "options" | "suggestion">): string | null {
  const s = need.suggestion ?? null;
  return s !== null && need.options.includes(s) ? s : null;
}

/** What a free-text answer box starts with: the suggestion, else nothing. */
export function initialText(need: Pick<Need, "options" | "suggestion">): string {
  return need.options.length === 0 ? (need.suggestion ?? "").trim() : "";
}

/** The answers Automatic mode chose that still stand, in form order. */
export function answeredForYou(answers: readonly Answer[]): Answer[] {
  return answers.filter((a) => a.source === "answeredForYou" && a.answer.trim() !== "");
}

/** The rule in plain words: the host's own sentence, else one made from the rule's id. */
export function ruleWords(a: Pick<Answer, "rule" | "ruleNote">): string {
  const note = a.ruleNote?.trim();
  if (note) return note;
  const rule = a.rule ?? "";
  if (rule.startsWith("willingness.")) return "Willingness question: the favourable answer.";
  if (rule === "selfId.decline") return "Self-identification: the form's own decline option.";
  if (rule === "preference.start") return "Your start date rule.";
  if (rule === "preference.relocate") return "Your relocation preference.";
  if (rule === "preference.workMode") return "Your work-mode preference.";
  if (rule === "similar") return "Your saved answer to a nearly identical question.";
  return "Automatic mode's own rule.";
}

/** What an edit can change it to: the field's other options (none: a text box). */
export function otherOptions(a: Pick<Answer, "answer" | "options">): string[] {
  return (a.options ?? []).filter((o) => o !== a.answer);
}

/** A refused edit: the host's own sentence when it says why (a multi-step site), else one mono line. */
export function editFailLine(e: unknown): string {
  const err = asHostError(e);
  if ((err.code === "conflict" || err.code === "bad_request") && err.message.trim()) return err.message.trim();
  return failLine(e);
}
