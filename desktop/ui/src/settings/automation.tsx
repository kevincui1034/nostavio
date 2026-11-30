import { useEffect, useId, useRef, useState } from "react";
import { useAgents } from "../host/actions-chat";
import { setAutomation } from "../host/actions-rules";
import type { AgentInfo, AutomationSettings, ModelPair, UseAgent } from "../host/gen";
import { useSettings, useStore } from "../host/store";
import { asHostError } from "../host/transport";
import { hrefOf, navigate } from "../shell/router";
import { FAILED_MS, SAVED_MS } from "../theme/marks";
import { USES } from "./ai-use.logic";
import { needsConfinementCheck } from "./agents-check.logic";
import { automationAgentName, capabilityFor, capabilityProblem, validAutomationModel } from "./automation.logic";
import { Segmented } from "./controls";
import { Row, Section, WideRow } from "./frame";
import { Advanced } from "./level";
import type { Mark } from "./model";
import styles from "./automation.module.css";

export function AutomationSection() {
  const settings = useSettings();
  const detected = useAgents();
  const usage = useStore((s) => s.aiUse);
  const [mark, setMark] = useState<Mark>();
  const saving = useRef(false);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  const automation = settings.status === "ready" ? settings.value.automation : null;
  const agents = detected.status === "ready" ? detected.value : [];
  const unchecked = agents.filter(needsConfinementCheck);
  const busy = mark?.state === "saving";

  const flash = (m: Mark) => {
    setMark(m);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setMark(undefined), m.state === "failed" ? FAILED_MS : SAVED_MS);
  };

  const save = async (next: AutomationSettings) => {
    if (saving.current) return;
    saving.current = true;
    window.clearTimeout(timer.current);
    setMark({ state: "saving", seq: 0 });
    try {
      await setAutomation(next);
      flash({ state: "saved", seq: 0 });
    } catch (error) {
      flash({ state: "failed", seq: 0, reason: asHostError(error).message.trim().replace(/\.$/, "") });
    } finally {
      saving.current = false;
    }
  };

  const defaults: { value: UseAgent; label: string; unavailable?: string }[] = [
    { value: "default", label: "Automatic" },
    ...agents.map((a) => ({ value: a.kind, label: automationAgentName(a.kind), unavailable: capabilityProblem(a.tasks.text) })),
  ];
  const missingDefault = automation?.defaultAgent && !agents.some((a) => a.kind === automation.defaultAgent) ? automation.defaultAgent : null;
  if (missingDefault && detected.status === "ready") {
    defaults.push({ value: missingDefault, label: automationAgentName(missingDefault), unavailable: "Not detected on this PC" });
  }

  return (
    <Section id="automation" title="AUTOMATION RUNS ON" mark={mark} foot="EVERY ANSWER IS CHECKED BY NOSTAVIO BEFORE IT IS USED, WHICHEVER AGENT WROTE IT">
      {detected.status === "failed" && <p className={styles.problem}>{detected.error}</p>}
      {detected.status === "ready" && agents.length === 0 && <p className={styles.quiet}>NO AGENT FOUND</p>}
      {automation && (
        <>
          <WideRow name="Default agent" row="default-agent" note={detected.status === "loading" && <span className={styles.quiet}>LOOKING FOR AGENTS</span>}>
            <Segmented
              label="Default automation agent"
              value={automation.defaultAgent ?? "default"}
              options={defaults}
              wrap
              disabled={busy}
              onChange={(value) => void save({ ...automation, defaultAgent: value === "default" ? null : value })}
            />
          </WideRow>
          {USES.map(({ kind, name }) => {
            const row = usage.status === "ready" ? usage.value.today.find((r) => r.kind === kind) : undefined;
            const value = automation.perUse[kind];
            const missing = value !== "default" && !agents.some((a) => a.kind === value);
            const offersCheck = kind === "unknownFields" && unchecked.length > 0;
            // Settings pages: a per-use choice is an agent override (Advanced).
            return (
              <Advanced key={kind} row={`auto-${kind}`}>
                <Row
                  row={`auto-${kind}`}
                  name={
                    <span className={styles.useName}>
                      {name}
                      {row && <span className={styles.quiet}>{row.agent ? `RUNS ON ${automationAgentName(row.agent).toUpperCase()}` : "NO AGENT AVAILABLE"}</span>}
                    </span>
                  }
                  wrap
                  note={
                    (row?.problem || offersCheck) && <>
                      {row?.problem && <p className={styles.problem}>{row.problem}</p>}
                      {offersCheck && unchecked.map((agent) => (
                        <p key={agent.kind} className={styles.checkReason}>
                          {automationAgentName(agent.kind)} · {capabilityProblem(agent.tasks.formFill)}{" "}
                          <a href={hrefOf({ view: "settings", page: "agents", row: `agent-${agent.kind}` })} onClick={(event) => {
                            event.preventDefault();
                            navigate({ view: "settings", page: "agents", row: `agent-${agent.kind}` }, "replace");
                          }}>Check it in Agents</a>
                        </p>
                      ))}
                    </>
                  }
                >
                  <select
                    className={styles.menu}
                    aria-label={`Agent for ${name.toLowerCase()}`}
                    value={value}
                    disabled={busy}
                    onChange={(e) => void save({ ...automation, perUse: { ...automation.perUse, [kind]: e.target.value as UseAgent } })}
                  >
                    <option value="default">Default</option>
                    {agents.map((a) => {
                      const why = capabilityProblem(capabilityFor(a, kind));
                      return <option key={a.kind} value={a.kind} disabled={Boolean(why)}>{automationAgentName(a.kind)}{why && ` · ${why}`}</option>;
                    })}
                    {missing && <option value={value} disabled>{automationAgentName(value)} · Not detected</option>}
                  </select>
                </Row>
              </Advanced>
            );
          })}
          {agents.length > 0 && (
            <Advanced row="models">
              <details className={styles.models} data-row="models">
                <summary>MODELS</summary>
                {agents.map((agent) => (
                  <div key={agent.kind} className={styles.modelRow} role="group" aria-label={`${automationAgentName(agent.kind)} automation models`}>
                    <span>{automationAgentName(agent.kind)}</span>
                    {(["small", "large"] as const).map((size) => (
                      <ModelInput key={size} agent={agent} size={size} value={automation.models[agent.kind][size]} busy={busy}
                        commit={(value) => void save({
                          ...automation,
                          models: { ...automation.models, [agent.kind]: { ...automation.models[agent.kind], [size]: value } },
                        })}
                      />
                    ))}
                    {agent.kind === "claude" && <p className={styles.quiet}>CLAUDE CODE USES ITS EXISTING TASK MODELS</p>}
                  </div>
                ))}
              </details>
            </Advanced>
          )}
        </>
      )}
    </Section>
  );
}

function ModelInput({ agent, size, value, busy, commit }: {
  agent: AgentInfo;
  size: keyof ModelPair;
  value: string;
  busy: boolean;
  commit: (value: string) => void;
}) {
  const listId = useId();
  const [draft, setDraft] = useState<string | null>(null);
  const [invalid, setInvalid] = useState(false);
  const label = size === "small" ? "Small" : "Large";
  return (
    <label className={styles.model}>
      {label}
      <input
        aria-label={`${automationAgentName(agent.kind)} ${label} model`}
        aria-invalid={invalid || undefined}
        aria-describedby={invalid ? `${listId}-error` : undefined}
        autoComplete="off"
        spellCheck={false}
        list={listId}
        placeholder="Agent default"
        value={draft ?? value}
        disabled={busy}
        onChange={(e) => { setDraft(e.target.value); setInvalid(false); }}
        onBlur={() => {
          if (draft === null) return;
          const ok = validAutomationModel(draft);
          setInvalid(!ok);
          setDraft(null);
          if (ok && draft !== value) commit(draft);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            e.currentTarget.blur();
          } else if (e.key === "Escape") {
            e.stopPropagation();
            setDraft(null);
            setInvalid(false);
          }
        }}
      />
      <datalist id={listId}>
        {agent.models.filter((m) => m.id && validAutomationModel(m.id)).map((m) => <option key={m.id} value={m.id} />)}
      </datalist>
      {invalid && <span id={`${listId}-error`} role="alert">Use up to 120 letters, digits or . _ - / : @ #</span>}
    </label>
  );
}
