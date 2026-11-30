// Round 3 need cards' pure words (owner G): what a sign-in need asks for, which company site it
// is on, and the step a `StepHelp` need is about. No React; tested in asks.test.ts.

import type { AiUseKind, AiUseToday, Need, WizardProgress } from "../../host/gen";
import { automationAgentName } from "../../settings/automation.logic";

// The host still expects this exact answer on the wire.
export const AI_ASK_YES = "Yes, let Claude";

const AI_QUESTIONS: readonly [RegExp, AiUseKind][] = [
  [/^Read this résumé with /i, "importFallback"],
  [/^Draft bullets with /i, "draftBullets"],
  [/^Let .+? write up to two bullets /i, "gapFill"],
  [/^Polish this cover letter with /i, "coverPolish"],
  [/^Let .+? fill the fields the rules could not place/i, "unknownFields"],
  [/^Let .+? draft this written answer/i, "writtenAnswers"],
  [/^Rebuild this template with /i, "templateRebuild"],
];

export function automationQuestion(need: Pick<Need, "prompt" | "options">, rows: readonly AiUseToday[]) {
  if (!need.options.includes(AI_ASK_YES)) return null;
  const kind = AI_QUESTIONS.find(([pattern]) => pattern.test(need.prompt))?.[1];
  if (!kind) return null;
  const agent = automationAgentName(rows.find((row) => row.kind === kind)?.agent);
  const prompt = need.prompt
    .replace(/^(Read this résumé with |Draft bullets with |Let |Polish this cover letter with |Rebuild this template with )(?:Claude(?: Code)?|Codex(?: CLI)?|Gemini(?: CLI)?|OpenCode|the agent)\b/i, `$1${agent}`)
    .replace(/It is one Claude Code run\b/, `It is one ${agent === "the agent" ? "agent" : agent} run`);
  return { prompt, yes: `Yes, let ${agent}` };
}

/** The four things a company site's sign-in can ask the user to do (spec §5.1). */
export type SignInAsk = "Sign in" | "Create your account" | "Enter the code" | "Type your password, press Continue";

/**
 * The ask a sign-in need's prompt names. The host writes one of the four; older or looser
 * prompts are read by their words. Anything else is plain `Sign in`. A prompt that leads with
 * signing in (the host's `Sign in to <site>, or create your account there.`) is `Sign in`: the
 * account is only the fallback.
 */
export function signInAsk(prompt: string): SignInAsk {
  const p = prompt.trim().toLowerCase();
  if (/\bcode\b|verif|one[- ]time|2fa|two[- ]factor|otp/.test(p)) return "Enter the code";
  if (/^(?:please )?(?:sign|log) ?in\b/.test(p)) return "Sign in";
  if (/create (?:an |your )?account|register|sign ?up/.test(p)) return "Create your account";
  if (/password/.test(p)) return "Type your password, press Continue";
  return "Sign in";
}

/**
 * The company site the host's prompt names (`Sign in to pinecrest, ...`, `Create your account on
 * glasswing.`, `Enter the code kestrelpay sent you.`), or null.
 */
function promptSite(prompt: string): string | null {
  const m = /\b(?:to|on)\s+([a-z0-9][\w.-]*[a-z0-9])(?=[,.:;]|\s|$)/i.exec(prompt) ?? /^enter the code\s+([a-z0-9][\w.-]*[a-z0-9])\s+sent\b/i.exec(prompt.trim());
  if (!m) return null;
  const site = m[1];
  return /^(the|your|this|it|continue|apply)$/i.test(site) ? null : site;
}

/**
 * The company site, in mono: the wizard's tenant, else the site the sign-in prompt names (the
 * first sign-in comes before any step), else the form's host.
 */
export function siteOf(wizard: Pick<WizardProgress, "tenant"> | null, host: string, prompt = ""): string {
  const t = wizard?.tenant.trim();
  return (t || promptSite(prompt) || host || "THE COMPANY SITE").toUpperCase();
}

/**
 * `STEP 3 OF 7 · MY EXPERIENCE`. When the site gives no count (no progress bar), the step's
 * title alone (`MY EXPERIENCE`), else `STEP 3`. Null before any step.
 */
export function stepLine(wizard: Pick<WizardProgress, "step" | "of" | "label"> | null): string | null {
  if (!wizard) return null;
  const label = wizard.label.trim().toUpperCase();
  if (!wizard.of) return label || `STEP ${wizard.step}`;
  const at = `STEP ${wizard.step} OF ${wizard.of}`;
  return label ? `${at} · ${label}` : at;
}

/** What to press on the site, in its own words: `Press "Save and Continue" on the site`. */
export function pressLine(wizard: Pick<WizardProgress, "press"> | null): string | null {
  const press = wizard?.press?.replace(/\s+/g, " ").trim();
  return press ? `Press "${press}" on the site` : null;
}
