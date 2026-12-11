// Boarding's state (replaces the website's useBoarding): the host's status, bank and settings
// from the store, plus the little the window keeps itself (which step is in front, and each
// step's entries). The step in front is the first unsatisfied one unless the person opened a
// ticked step from the track; `Find my roles` clears the flight and lands on the deck.
//
// Round 4 (D9): every step's entries live in the flow (drafts.ts), held outside the view
// (draft-store.ts), so back, forward and leaving first run lose nothing.
// Round 5: four steps (flow.ts). YOUR WORK's `Skip for now` and an applied review are
// remembered for the window's life (draft-store.ts `remember`), as is TOOLS having been shown.
// After an applied review the step stays in front (showing what was added) until `Next`.

import { useEffect, useMemo, useState } from "react";
import { refreshRoles, saveSettings } from "../host/actions";
import { useAgents } from "../host/actions-chat";
import type { BankSnapshot, HostStatus, Preferences, Settings } from "../host/gen";
import { noticeFailure } from "../host/notice";
import { useBank, useConn, useSettings, useStatus } from "../host/store";
import { navigate } from "../shell/router";
import { clearDrafts, remember, setDraft, useDrafts, useFlowMemory } from "./draft-store";
import type { DraftStep, Drafts } from "./drafts";
import { firstOpen, satisfied, shownSteps, toolsReady, type FlowInput, type Step, type StepId } from "./flow";

/** `cleared` → the deck (the scene's take-off). */
export const TAKEOFF_MS = 2200;
export const TAKEOFF_REDUCED_MS = 200;

export type Boarding = {
  /** Status, bank and settings have been read (until then the pass lies flat). */
  ready: boolean;
  step: Step;
  done: Record<StepId, boolean>;
  /** The steps on the track (TOOLS only when needed). */
  shown: StepId[];
  input: FlowInput;
  status: HostStatus | null;
  bank: BankSnapshot | null;
  settings: Settings | null;
  remote: boolean;
  /** Something could not be read (the reason). */
  error: string | null;
  /** Open a ticked step from the track. */
  open: (step: StepId) => void;
  /** Back to the flow: the first unsatisfied step. */
  resume: () => void;
  /** YOUR WORK's `Skip for now`: counts as done for this window's life, and goes on. */
  skipWork: () => void;
  /** YOUR WORK's review was applied: done, but the step stays in front until `Next`. */
  workApplied: () => void;
  /** WHAT YOU WANT's `Next`: write `settings.preferences`, then go on. */
  savePrefs: (prefs: Preferences) => Promise<void>;
  /** GO's `Find my roles`: save, ask the feed, take off. */
  findRoles: (prefs: Preferences) => Promise<void>;
  /** Each step's entries, kept for the window's life until the flow ends (draft-store.ts). */
  drafts: Drafts;
  setDraft: <K extends DraftStep>(step: K, value: NonNullable<Drafts[K]>) => void;
};

export function useBoarding(): Boarding {
  const status = useStatus();
  const detected = useAgents();
  const bank = useBank();
  const settings = useSettings();
  const { host } = useConn();
  const [opened, setOpened] = useState<StepId | null>(null);
  const [cleared, setCleared] = useState(false);
  const drafts = useDrafts();
  const memory = useFlowMemory();

  const st = status.status === "ready" ? status.value : null;
  const snap = bank.status === "ready" ? bank.value : null;
  const set = settings.status === "ready" ? settings.value : null;
  const agents = detected.status === "ready" ? detected.value : null;
  const ready = status.status !== "loading" && bank.status !== "loading" && settings.status !== "loading" && detected.status !== "loading";
  const error =
    status.status === "failed" ? status.error : bank.status === "failed" ? bank.error : settings.status === "failed" ? settings.error : null;

  const input = useMemo<FlowInput>(
    () => ({
      status: st,
      agents,
      bank: snap,
      prefs: set?.preferences ?? null,
      workDone: memory.workDone,
      toolsShown: memory.toolsShown,
    }),
    [st, agents, snap, set, memory],
  );
  const done = useMemo(() => satisfied(input), [input]);
  const shown = useMemo(() => shownSteps(input), [input]);

  // TOOLS, once on the track with the host's status read, stays there for the window's life.
  const toolsNeeded = ready && st !== null && !toolsReady(st, agents);
  useEffect(() => {
    if (toolsNeeded) remember({ toolsShown: true });
  }, [toolsNeeded]);
  const step: Step = cleared ? "cleared" : (opened ?? firstOpen(input));

  // Cleared: the take-off plays, then the deck (where the first-run launch pad takes over).
  useEffect(() => {
    if (!cleared) return;
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const timer = window.setTimeout(() => navigate({ view: "deck", appId: null }), reduced ? TAKEOFF_REDUCED_MS : TAKEOFF_MS);
    return () => window.clearTimeout(timer);
  }, [cleared]);

  const savePrefs = async (prefs: Preferences) => {
    if (!set) return;
    await saveSettings({ ...set, preferences: prefs });
    setOpened(null);
  };

  return {
    ready,
    step,
    done,
    shown,
    input,
    status: st,
    bank: snap,
    settings: set,
    remote: host.kind === "remote",
    error,
    open: (s) => setOpened(s),
    resume: () => setOpened(null),
    skipWork: () => {
      remember({ workDone: true });
      setOpened(null);
    },
    workApplied: () => {
      remember({ workDone: true });
      setOpened("work");
    },
    savePrefs,
    findRoles: async (prefs) => {
      if (!set) return;
      await saveSettings({ ...set, preferences: prefs });
      // The feed refreshes in the background; the deck shows it when it lands.
      void refreshRoles().catch(noticeFailure("The roles were not refreshed"));
      setOpened(null);
      setCleared(true);
      // The flow ends here: its entries are all saved.
      clearDrafts();
    },
    drafts,
    setDraft,
  };
}
