// Round 5 actions: the import's rules and the AI switches (`plans/nostavio-round5-build.md` §2.2,
// §2.4). One function per host call. Owner after the foundation: area E.

import { fromBase64, toBase64 } from "./bytes";
import type { AgentKind, AiUse, AiUseKind, AutomationSettings, ExportFile, RuleSet, RuleTable, RulesView } from "./gen";
import { automationAgentName } from "../settings/automation.logic";
import { RULES_FILE_VERSION } from "../settings/import-rules.logic";
import { finishConfinementCheck, getState, getTransport, reloadAiUse, setState, useStore } from "./store";

const t = () => getTransport();

/**
 * The rules as the host last answered them, per PC: Settings' Importing page shows them at once
 * when it opens again (one page is mounted at a time), then takes the host's fresh answer.
 */
let held: { host: string; view: RulesView } | null = null;
const hostKey = () => {
  const h = getState().host;
  return h.kind === "remote" ? `remote:${h.id}` : "local";
};
const hold = (view: RulesView): RulesView => {
  held = { host: hostKey(), view };
  return view;
};

/** The rules last read on the PC the window is attached to, or null. */
export function heldRules(): RulesView | null {
  return held && held.host === hostKey() ? held.view : null;
}

export function getRules(): Promise<RulesView> {
  return t().call("rules.get", {}).then(hold);
}

/**
 * Replace the stored differences. `scan: null` leaves the scan rules as they are; from another
 * PC send `null` (the host refuses a scan change from a paired device): `keepScan` does that.
 */
export function setRules(rules: RuleSet, keepScan = false): Promise<RulesView> {
  return t().call("rules.set", { rules: keepScan ? { ...rules, scan: null } : rules }).then(hold);
}

/** These tables back to the built-in ones (empty: every table, scan included; host PC only). */
export function resetRules(tables: RuleTable[]): Promise<RulesView> {
  return t().call("rules.reset", { tables }).then(hold);
}

/** The whole set as one JSON file (save it with `saveExport` from actions.ts). */
export function exportRules(): Promise<ExportFile> {
  return t().call("rules.export", {});
}

/**
 * Import a set (checked by `checkRulesFile`): sent as the host's rules document,
 * `{ "nostavio": "rules", "version": 1, "rules": <set> }`, the shape `rules.export` writes.
 */
export function importRules(set: RuleSet): Promise<RulesView> {
  const doc = { nostavio: "rules", version: RULES_FILE_VERSION, rules: set };
  return t().call("rules.import", { data: toBase64(JSON.stringify(doc)) }).then(hold);
}

/** The text of an exported rules file. */
export function rulesFileText(file: ExportFile): string {
  return new TextDecoder().decode(fromBase64(file.data));
}

export function useAutomationAgent(kind: AiUseKind): string {
  const view = useStore((s) => s.aiUse);
  return automationAgentName(view.status === "ready" ? view.value.today.find((row) => row.kind === kind)?.agent : null);
}

/** The host owns validation and resolution. Merge the saved slice, then refresh its rows. */
export async function setAutomation(automation: AutomationSettings): Promise<void> {
  const saved = await t().call("automation.set", { automation });
  const settings = getState().settings;
  setState({ settings: { status: "ready", value: settings.status === "ready" ? { ...settings.value, automation: saved.automation } : saved } });
  await reloadAiUse();
}

export async function checkConfinement(agent: AgentKind): Promise<void> {
  const before = getState();
  const summary = await t().call("automation.check_confinement", { agent });
  const after = getState();
  // The event normally arrives first. Use the reply if this window missed the event.
  if (after.host.kind === "local" && after.confinement.summaries[agent] === before.confinement.summaries[agent]) {
    finishConfinementCheck(summary);
  }
}

export async function cancelConfinementCheck(): Promise<void> {
  await t().call("automation.cancel_check", {});
}

/** Save the switches; the store's settings follow (they live in `Settings.aiUse`). */
export async function setAiUse(aiUse: AiUse): Promise<void> {
  const view = await t().call("ai_use.set", { aiUse });
  const s = getState().settings;
  if (s.status === "ready") setState({ settings: { status: "ready", value: { ...s.value, aiUse: view.aiUse } } });
  await reloadAiUse();
}

/**
 * `Export rules`: the set from the host, saved where the user chooses (the shell's Save dialog;
 * the browser demo downloads it). Where it went, or null when cancelled.
 */
export async function exportRulesFile(save: (file: ExportFile) => Promise<string | null>): Promise<string | null> {
  const file = await exportRules();
  return save(file);
}
