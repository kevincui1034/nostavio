// Settings › Applying › ANSWERED FOR YOU, pure (round 7, `plans/nostavio-direct-answers.md` §2):
// what Automatic mode answers for you, read from `Settings.answersForYou` (absent: the defaults,
// say yes and decline, every topic on), and the willingness topics as the rules hold them. A fact
// about you is never answered for you, whatever these say. Tested in answers-for-you.logic.test.ts.

import type { AnswersForYou, Settings, WillingnessTopic } from "../host/gen";

export const AFY_DEFAULTS: AnswersForYou = { willingness: "sayYes", selfIdentify: "decline", topics: {} };

/** The settings' block, or its defaults when the host is older. */
export function afyOf(s: Pick<Settings, "answersForYou">): AnswersForYou {
  const a = s.answersForYou;
  return { willingness: a?.willingness ?? "sayYes", selfIdentify: a?.selfIdentify ?? "decline", topics: { ...(a?.topics ?? {}) } };
}

/** The block is shown only while Answers is Automatic. */
export const afyShown = (s: Pick<Settings, "answers">): boolean => s.answers === "automatic";

/** A topic not listed is on. */
export const topicOn = (a: AnswersForYou, id: string): boolean => a.topics[id] !== false;

/** The settings with one topic switched (on drops the entry: the default). */
export function withTopic(s: Settings, id: string, on: boolean): Settings {
  const a = afyOf(s);
  const topics = { ...a.topics };
  if (on) delete topics[id];
  else topics[id] = false;
  return { ...s, answersForYou: { ...a, topics } };
}

export function withAfy(s: Settings, patch: Partial<AnswersForYou>): Settings {
  return { ...s, answersForYou: { ...afyOf(s), ...patch } };
}

/** One topic as the table shows it: its name and the favourable answer (`On-call rotation`, `YES`). */
export function topicLine(t: Pick<WillingnessTopic, "name" | "favourable">): { name: string; answer: string } {
  return { name: t.name.trim() || "Topic", answer: (t.favourable.trim() || "Yes").toUpperCase() };
}

/** The topics in force, once per id (a changed topic may stand beside its built-in one). */
export function topicsOf(list: readonly WillingnessTopic[] | undefined): WillingnessTopic[] {
  const seen = new Set<string>();
  return (list ?? []).filter((t) => {
    if (!t.id.trim() || seen.has(t.id)) return false;
    seen.add(t.id);
    return true;
  });
}

/** Rows a block knows the default of, that differ from it (for `· 1 CHANGED` in Basic). */
export function changedRows(a: AnswersForYou): string[] {
  const out: string[] = [];
  if (a.selfIdentify !== "decline") out.push("afy-self-id");
  if (Object.values(a.topics).some((v) => v === false)) out.push("afy-topics");
  return out;
}
