// Boarding's pure logic (design spec section 13; round 5: four steps, `import-simplify` §6):
// which steps show, which the host already satisfies, where the flow resumes, how each is
// numbered, what the pass stub reads, and whether the window should open on boarding at all.
// No React, no store; tested in flow.test.ts.
//
// The four steps:
//   TOOLS          A text-capable agent and Chrome. Shown only while one of them is not ready; once shown in
//                  this window's life it stays on the track (ticked when ready) so the numbering
//                  never jumps under the person.
//   YOUR WORK      "Bring your work in" (import/bring-work-in.tsx) with its review. Done when the
//                  bank holds work (a résumé imported, or any job, project or experience), or when
//                  the person pressed `Skip for now` or applied a review in this window's life.
//   WHAT YOU WANT  roles, level, places, work modes, relocation, pay, countries, sponsorship on one
//                  card. Done once a role is chosen and the place rules hold (`whereReady`).
//   GO             `Find my roles`. Never "done" by itself: the flow rests here when all is done.

import type { AgentInfo, BankSnapshot, HostStatus, Preferences, WorkMode } from "../host/gen";
import { whereReady } from "./prefs";

export type StepId = "tools" | "work" | "want" | "go";
export type Step = StepId | "cleared";

/** Every step, in order (TOOLS may be hidden: `shownSteps`). */
export const STEPS: readonly StepId[] = ["tools", "work", "want", "go"];

export type FlowInput = {
  status: HostStatus | null;
  agents: readonly AgentInfo[] | null;
  bank: BankSnapshot | null;
  prefs: Preferences | null;
  /** `Skip for now` was pressed, or a review was applied, on YOUR WORK in this window's life. */
  workDone: boolean;
  /** TOOLS was on the track earlier in this window's life (it then stays, ticked). */
  toolsShown: boolean;
};

export function readyTaskAgent(agents: readonly AgentInfo[] | null): AgentInfo | undefined {
  return agents?.find((agent) => agent.tasks.text.state === "ready" && agent.signedIn !== "no");
}

/** A text agent is ready and the Chrome profile is set up. */
export function toolsReady(status: HostStatus | null, agents: FlowInput["agents"]): boolean {
  return Boolean(status?.chrome.profileReady && readyTaskAgent(agents));
}

/** The bank already holds the person's work: a résumé read, or any job, project or experience. */
export function hasWork(status: HostStatus | null, bank: BankSnapshot | null): boolean {
  const v = bank?.view;
  return Boolean(status?.resumeImported || (v && (v.resumeImports.length > 0 || v.notes.length > 0 || v.identity.experiences.length > 0)));
}

/** Each step, satisfied or not. */
export function satisfied({ status, agents, bank, prefs, workDone }: FlowInput): Record<StepId, boolean> {
  return {
    tools: toolsReady(status, agents),
    work: workDone || hasWork(status, bank),
    want: Boolean(prefs && prefs.roles.length > 0 && whereReady(prefs)),
    go: false,
  };
}

/** The steps on the track: TOOLS only while not ready (or once shown this session). */
export function shownSteps(input: Pick<FlowInput, "status" | "agents" | "toolsShown">): StepId[] {
  const tools = input.toolsShown || !toolsReady(input.status, input.agents);
  return STEPS.filter((s) => s !== "tools" || tools);
}

/** The flow resumes at the first unsatisfied step shown; with all done it rests on GO. */
export function firstOpen(input: FlowInput): StepId {
  const done = satisfied(input);
  return shownSteps(input).find((s) => !done[s]) ?? "go";
}

/** How many of the shown steps are done (the pass's barcode prints a part per step). */
export function doneCount(input: FlowInput): number {
  const done = satisfied(input);
  return shownSteps(input).filter((s) => done[s]).length;
}

/** `01`, `02`… by the step's place among the shown ones (`""` for a step not shown). */
export function numberOf(step: StepId, shown: readonly StepId[]): string {
  const i = shown.indexOf(step);
  return i < 0 ? "" : String(i + 1).padStart(2, "0");
}

/**
 * Open boarding when tools need setup or no résumé has been imported.
 * A failed agent lookup leaves tool availability unknown.
 */
export function needsBoarding(status: HostStatus, agents: FlowInput["agents"]): boolean {
  return (
    !status.resumeImported ||
    (agents !== null && !readyTaskAgent(agents)) ||
    !status.chrome.profileReady
  );
}

/** What the bank holds, for YOUR WORK's face and GO's summary. */
export function workCounts(bank: BankSnapshot | null): { jobs: number; projects: number; bullets: number; skills: number } {
  const notes = bank?.view.notes ?? [];
  return {
    jobs: notes.filter((n) => n.kind === "job").length,
    projects: notes.filter((n) => n.kind === "project").length,
    bullets: notes.reduce((n, note) => n + note.bullets.length, 0),
    skills: bank?.view.skills.length ?? 0,
  };
}

/**
 * What waits for the user after an import: proposed skills, and bullets that are proposed
 * (`confirmed: false`, whatever their `verified`: a repository's proposal is often checked
 * text) or kept but not checked (`(verify)`).
 */
export function toConfirm(bank: BankSnapshot | null): { skills: number; bullets: number } {
  if (!bank) return { skills: 0, bullets: 0 };
  return {
    skills: bank.view.skills.filter((s) => !s.confirmed).length,
    bullets: bank.view.notes.reduce((n, note) => n + note.bullets.filter((b) => !b.confirmed || !b.verified).length, 0),
  };
}

/** The title role suggestions start from: the newest job on the résumé. */
export function currentTitle(bank: BankSnapshot | null): string {
  return bank?.view.identity.experiences[0]?.title.trim() ?? "";
}

const MODE_CAPS: Record<WorkMode, string> = { remote: "REMOTE", hybrid: "HYBRID", onsite: "ON-SITE" };

/**
 * The pass stub, filling in as steps complete: PASSENGER and PACKET once YOUR WORK is done (the
 * newest résumé's name, else how many entries the bank holds, else `LATER` when skipped), ROUTE
 * (current title → first role) and its work modes once WHAT YOU WANT is done. `""` where nothing
 * is known yet (the stub shows a dash).
 */
export function stubOf(input: FlowInput): { passenger: string; packet: string; from: string; to: string; modes: string[] } {
  const done = satisfied(input);
  const v = input.bank?.view;
  const p = input.prefs;
  const modes = done.want && p ? (p.workModes.length >= 3 ? ["ANY"] : p.workModes.map((m) => MODE_CAPS[m])) : [];
  const entries = v?.notes.length ?? 0;
  const packet = !done.work ? "" : (v?.resumeImports[0]?.fileName ?? (entries > 0 ? `${entries} ${entries === 1 ? "ENTRY" : "ENTRIES"}` : "LATER"));
  return {
    passenger: done.work ? (v?.identity.name.trim() ?? "") : "",
    packet,
    from: done.want ? currentTitle(input.bank) : "",
    to: done.want && p ? (p.roles[0] ?? "") : "",
    modes,
  };
}

/** `READING 12s`. */
export function longLabel(word: string, seconds: number | null): string {
  return seconds === null ? "" : `${word} ${seconds}s`;
}
