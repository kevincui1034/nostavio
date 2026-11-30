// Settings › AI USE, pure (round 5, area E; `plans/nostavio-round5-build.md` §2.4): the seven
// uses in `AiUseKind` order with their words, what `Follow` means under the answer mode (the
// host's `resolve`: `Ask` under "Ask me", `Automatic` under "Automatic"), and the day's totals.
// Tested in ai-use.logic.test.ts.

import type { AiGate, AiPosition, AiUse, AiUseKind, AiUseToday, AnswerMode, GapFill } from "../host/gen";

export type UseSpec = { kind: AiUseKind; name: string; never: string };

/** The seven uses, in `AiUseKind::ALL` order: the row's name and what the app does on `Never`. */
export const USES: readonly UseSpec[] = [
  { kind: "importFallback", name: "Read a résumé the rules cannot", never: "You fill in what the rules missed." },
  { kind: "draftBullets", name: "Draft project bullets", never: "You type bullets, or keep skills only." },
  { kind: "gapFill", name: "Fill gaps in a résumé", never: "Résumés use only your confirmed bullets." },
  { kind: "coverPolish", name: "Polish a cover letter", never: "Letters stay as assembled from your points." },
  { kind: "unknownFields", name: "Fields the rules cannot place", never: "Those fields come to you as questions." },
  { kind: "writtenAnswers", name: "Written answers", never: "Saved answers only; new questions ask you." },
  { kind: "templateRebuild", name: "Rebuild a template", never: "Only the built-in layout is offered." },
];

export const POSITIONS: readonly { value: AiPosition; label: string }[] = [
  { value: "follow", label: "Follow" },
  { value: "ask", label: "Ask" },
  { value: "automatic", label: "Automatic" },
  { value: "never", label: "Never" },
];

/** What `Follow` resolves to under the answer mode. */
export function followMeans(answers: AnswerMode): "ask" | "automatic" {
  return answers === "automatic" ? "automatic" : "ask";
}

/** `FOLLOWS ANSWERS · ASK`. */
export function followWord(answers: AnswerMode): string {
  return `FOLLOWS ANSWERS · ${followMeans(answers).toUpperCase()}`;
}

/**
 * What the host's one gate answers for a use (`Settings::ai_gate`): `never` skips; `ask` asks;
 * `automatic` runs; `follow` asks under "Ask me" and runs under "Automatic". Gap filling also
 * skips while MATCHING's older `Gap filling` is off.
 */
export function gateOf(kind: AiUseKind, position: AiPosition, answers: AnswerMode, gapFill: GapFill | null = null): AiGate {
  if (kind === "gapFill" && gapFill === "off") return "skip";
  switch (position) {
    case "never":
      return "skip";
    case "ask":
      return "ask";
    case "automatic":
      return "run";
    case "follow":
      return followMeans(answers) === "ask" ? "ask" : "run";
  }
}

/**
 * The uses whose calls predate the switches (`AiCall::round4_follow` on the host): under
 * `Follow` they do what round 4 did (run; gap filling as MATCHING's `Gap filling` says), not
 * the answer mode. Set to `Ask`, they ask (template rebuild sends `confirm`).
 */
export const ROUND4_FOLLOW: ReadonlySet<AiUseKind> = new Set<AiUseKind>(["gapFill", "unknownFields", "templateRebuild"]);

/** What the host's gate answers at the call for a use (`ai_use::gate`): [`gateOf`], except that
 * `Follow` keeps round 4 for [`ROUND4_FOLLOW`]. */
export function gateAt(kind: AiUseKind, position: AiPosition, answers: AnswerMode, gapFill: GapFill | null = null): AiGate {
  if (position === "follow" && ROUND4_FOLLOW.has(kind)) return kind === "gapFill" && gapFill === "off" ? "skip" : "run";
  return gateOf(kind, position, answers, gapFill);
}

/** The `Follow` tag for a use: `FOLLOWS ANSWERS · ASK`, or `FOLLOW · RUNS AS BEFORE` for a use
 * that keeps round 4. */
export function followWordFor(kind: AiUseKind, answers: AnswerMode): string {
  return ROUND4_FOLLOW.has(kind) ? "FOLLOW · RUNS AS BEFORE" : followWord(answers);
}

/** A use set to one position (the others untouched). */
export function withPosition(ai: AiUse, kind: AiUseKind, position: AiPosition): AiUse {
  return { ...ai, [kind]: position };
}

/** `13,550` → `13.5K`, `950` → `950`, `2,400,000` → `2.4M`. */
export function tokensWord(n: number): string {
  const v = Math.max(0, Math.round(n));
  const short = (x: number) => (x >= 100 ? String(Math.round(x)) : String(Math.floor(x * 10) / 10).replace(/\.0$/, ""));
  if (v >= 1_000_000) return `${short(v / 1_000_000)}M`;
  if (v >= 1_000) return `${short(v / 1_000)}K`;
  return String(v);
}

/** One use's day: `TODAY · 2 RUNS · 3.8K TOKENS`, or `NONE TODAY`. */
export function todayWord(t: Pick<AiUseToday, "runs" | "tokens" | "cached"> | undefined): string {
  if (!t || t.runs === 0) return "NONE TODAY";
  const cached = t.cached && t.cached > 0 ? ` · ${tokensWord(t.cached)} CACHED` : "";
  return `TODAY · ${t.runs} ${t.runs === 1 ? "RUN" : "RUNS"} · ${tokensWord(t.tokens)} TOKENS${cached}`;
}

/** The block's header line: `0 AI CALLS TODAY · RULES DID THE REST`, else the calls and tokens. */
export function totalLine(today: readonly AiUseToday[]): string {
  const runs = today.reduce((n, t) => n + t.runs, 0);
  const tokens = today.reduce((n, t) => n + t.tokens, 0);
  if (runs === 0) return "0 AI CALLS TODAY · RULES DID THE REST";
  return `${runs} AI ${runs === 1 ? "CALL" : "CALLS"} TODAY · ${tokensWord(tokens)} TOKENS`;
}
