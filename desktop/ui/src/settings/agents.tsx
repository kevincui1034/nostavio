// Settings › AGENTS (round 5 addendum §9, area G): each agent CLI detected on the host PC with its
// version and sign-in state, its default model (chips; `Settings.chat.defaultModels`), the
// default agent a new chat starts on (`Settings.chat.defaultAgent`), `Check again`
// (`agents.refresh`), and each agent's capabilities for Nostavio tasks. No agent found: each
// one's instructions, and `Install Claude Code`, which on a Windows host runs Anthropic's
// installer in a host terminal (its line shown first; setup/agent-setup.ts).
// Saves at once (`SAVED`); a failure keeps the old value and says why. Mounted after the
// `CLAUDE CODE` block. Settings pages: the agents page; each agent's default model chips are
// Advanced (a model override), the rest is Basic.

import { useEffect, useRef, useState } from "react";
import { saveSettings } from "../host/actions";
import { openLink } from "../host/links";
import { refreshAgents, useAgents } from "../host/actions-chat";
import type { AgentInfo, Capability, ChatSettings } from "../host/gen";
import { useConn, useSettings } from "../host/store";
import { asHostError } from "../host/transport";
import { hrefOf, navigate } from "../shell/router";
import { FAILED_MS, SAVED_MS } from "../theme/marks";
import { Icon, SaveMark } from "../theme/parts";
import { AGENT_INSTALL, AGENT_KINDS, AGENT_NAME, SIGNED_IN_WORD, modelChips } from "../chat/agents.logic";
import { useClaudeInstall } from "../setup/agent-setup";
import { InstallNote } from "../setup/install-note";
import { defaultAgentOf, defaultModelOf, withDefaultAgent, withDefaultModel } from "./agents.logic";
import { AgentCheck } from "./agents-check";
import { agentRowId, needsConfinementCheck } from "./agents-check.logic";
import { CAPABILITY_WORD } from "./automation.logic";
import { Advanced } from "./level";
import { reasonOf } from "./model";
import styles from "./agents.module.css";

type Mark = { state: "saved" } | { state: "failed"; reason: string } | null;

export function AgentsSection() {
  const agentsState = useAgents();
  const settings = useSettings();
  const { host } = useConn();
  const remote = host.kind === "remote";
  const [mark, setMark] = useState<Mark>(null);
  const [checking, setChecking] = useState(false);
  const [checkError, setCheckError] = useState<string | null>(null);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const claude = useClaudeInstall({ view: "settings", page: "agents" });

  const s = settings.status === "ready" ? settings.value : null;
  const chat = s?.chat ?? null;
  const agents = agentsState.status === "ready" ? agentsState.value : null;

  const save = (next: ChatSettings) => {
    if (!s) return;
    saveSettings({ ...s, chat: next }).then(
      () => {
        setMark({ state: "saved" });
        window.clearTimeout(timer.current);
        timer.current = window.setTimeout(() => setMark(null), SAVED_MS);
      },
      (e: unknown) => {
        setMark({ state: "failed", reason: reasonOf(asHostError(e)) });
        window.clearTimeout(timer.current);
        timer.current = window.setTimeout(() => setMark(null), FAILED_MS);
      },
    );
  };

  const check = () => {
    setChecking(true);
    setCheckError(null);
    refreshAgents().then(
      () => setChecking(false),
      (e: unknown) => {
        setChecking(false);
        setCheckError(asHostError(e).message);
      },
    );
  };

  const def = chat && agents ? defaultAgentOf(chat, agents) : null;
  const startable = agents?.filter((a) => a.canStart) ?? [];

  return (
    <section className={styles.section} aria-labelledby="settings-agents">
      <div className={styles.head}>
        <h2 id="settings-agents" className={styles.heading}>
          AGENTS
        </h2>
        <span className={styles.markSlot} aria-live="polite">
          {mark && <SaveMark state={mark.state} />}
        </span>
        <span className={styles.headEnd} data-row="find-agents">
          {remote && <span className={styles.hint}>ON THAT PC</span>}
          <button type="button" className={styles.again} onClick={check} disabled={checking} aria-busy={checking || undefined} aria-label="Look for installed agents again">
            <Icon name="rotate" size={12} />
            {checking ? "Looking" : "Find agents"}
          </button>
        </span>
      </div>
      {mark?.state === "failed" && (
        <p className={styles.reason} role="alert">
          {mark.reason}. Old value restored.
        </p>
      )}
      {checkError && (
        <p className={styles.reason} role="alert">
          {checkError}
        </p>
      )}

      {agentsState.status === "loading" && <p className={styles.note}>LOOKING FOR AGENTS</p>}
      {agentsState.status === "failed" && <p className={styles.reason}>{agentsState.error}</p>}

      {agents && agents.length === 0 && (
        <div className={styles.none}>
          <p className={styles.note}>NO AGENT FOUND · INSTALL ONE, THEN CHECK AGAIN</p>
          <ul className={styles.installs}>
            {AGENT_KINDS.map((k) =>
              k === "claude" && (claude.note || claude.installing) ? (
                <li key={k} className={styles.installHere}>
                  <button type="button" className={styles.install} onClick={claude.press} disabled={claude.busy} aria-busy={claude.busy || undefined}>
                    {claude.installing ? "Watch the installer" : `Install ${AGENT_NAME[k]}`}
                    <Icon name="terminal" size={12} />
                  </button>
                  {claude.note && <InstallNote command={claude.note} />}
                  {claude.error && (
                    <p className={styles.reason} role="alert">
                      {claude.error}
                    </p>
                  )}
                </li>
              ) : (
                <li key={k}>
                  <button type="button" className={styles.install} onClick={() => void openLink(AGENT_INSTALL[k])}>
                    {AGENT_NAME[k]}
                    <Icon name="arrowUpRight" size={12} />
                  </button>
                </li>
              ),
            )}
          </ul>
        </div>
      )}

      {agents && agents.length > 0 && chat && (
        <>
          <ul className={styles.list} aria-label="Agents found">
            {agents.map((a) => (
              <AgentItem key={a.kind} agent={a} remote={remote} model={defaultModelOf(chat, a)} onModel={(m) => save(withDefaultModel(chat, a.kind, m))} />
            ))}
          </ul>
          {startable.length > 1 && (
            <div className={styles.row} role="group" aria-labelledby="settings-agents-default" data-row="chat-default">
              <span className={styles.name} id="settings-agents-default">
                New chats start on
              </span>
              <span className={styles.chips}>
                {startable.map((a) => (
                  <button key={a.kind} type="button" className={styles.chip} aria-pressed={def === a.kind} onClick={() => save(withDefaultAgent(chat, a.kind))}>
                    {def === a.kind && <Icon name="check" size={11} />}
                    {a.name}
                  </button>
                ))}
              </span>
              <span className={styles.hint}>EACH START CHANGES IT TOO</span>
            </div>
          )}
        </>
      )}

      <p className={styles.foot}>
        <a href={hrefOf({ view: "settings", page: "automation" })} onClick={(e) => {
          e.preventDefault();
          navigate({ view: "settings", page: "automation" }, "replace");
        }}>Automation runs on</a>
      </p>
    </section>
  );
}

function AgentItem({ agent: a, remote, model, onModel }: { agent: AgentInfo; remote: boolean; model: string; onModel: (m: string) => void }) {
  const chips = modelChips(a);
  const listed = chips.some((m) => m.id === model);
  const all = listed || !model ? chips : [...chips, { id: model, label: model }];
  return (
    <li id={agentRowId(a.kind)} className={styles.agent} tabIndex={-1} data-row={`agent-${a.kind}`}>
      <div className={styles.agentHead}>
        <span className={styles.agentName}>{a.name}</span>
        <span className={styles.version}>{a.version ?? "VERSION NOT READ"}</span>
        <span className={styles.signed} data-state={a.signedIn}>
          {a.signedIn === "yes" && <Icon name="check" size={11} />}
          {SIGNED_IN_WORD[a.signedIn]}
        </span>
      </div>
      {a.note && <p className={styles.agentNote}>{a.note}</p>}
      {!a.canStart && <p className={styles.agentNote}>Cannot start a chat in this version.</p>}
      <div className={styles.capabilities}>
        <TaskLine label="TEXT TASKS" cap={a.tasks.text} />
        <TaskLine label="FORM FIELDS" cap={a.tasks.formFill} showReason={!needsConfinementCheck(a)} />
        {a.check && <AgentCheck key={String(remote)} agent={a} check={a.check} remote={remote} />}
      </div>
      {a.canStart && chips.length > 0 && (
        <Advanced row="agent-models">
          <div className={styles.models} role="group" aria-label={`${a.name} default model`} data-row="agent-models">
            <span className={styles.modelsLabel}>DEFAULT MODEL</span>
            <span className={styles.chips}>
              {all.map((m) => (
                <button key={m.id || "default"} type="button" className={`${styles.chip} ${styles.mono}`} aria-pressed={m.id === model} onClick={() => onModel(m.id)}>
                  {m.id === model && <Icon name="check" size={11} />}
                  {m.label || m.id || "Default"}
                </button>
              ))}
            </span>
          </div>
        </Advanced>
      )}
    </li>
  );
}

function TaskLine({ label, cap, showReason = true }: { label: string; cap: Capability; showReason?: boolean }) {
  return (
    <p className={styles.capability} title={cap.reason ?? undefined}>
      {label} · {CAPABILITY_WORD[cap.state]}
      {showReason && cap.state !== "ready" && cap.reason && <span className={styles.capabilityReason}>{cap.reason}</span>}
    </p>
  );
}
