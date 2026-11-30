// Settings › WHAT AGENTS MAY DO HERE (round 5, area G; `plans/nostavio-chat-permissions.md` §5,
// addendum §9.3): the three presets as a segmented control, each with one line saying what is
// allowed without asking (`Everything` asks once: `AGENTS RUN ANY COMMAND WITHOUT ASKING`); under
// them one compact row per detected agent saying how the preset in force applies to it, with the
// exact flags (and, for Claude Code, the settings document) the host passes, collapsed. Then,
// only when Claude Code is detected, its own controls under a heading that says so: the allowed
// commands as an editable chip list with `Reset`, and the list denied to its file tools,
// read-only, with what that does not cover (a command the preset allows). Usual and Everything
// carry a one-line caution under their line, always shown (security round, H6).
// `MANAGED BY YOUR ORGANISATION` when the host found a managed Claude Code policy. Host PC only:
// on another PC the block is read-only with `ON THAT PC ONLY`. Every change saves at once
// (`SAVED`); a failure keeps the old value and says why. Actions: host/actions-chat.ts
// `useAgentPerms`, `setAgentPerms`, `useAgents`.

import { useEffect, useId, useRef, useState } from "react";
import { loadAgentPerms, setAgentPerms, useAgentPerms, useAgents } from "../host/actions-chat";
import type { AgentPerms, JsonValue, PermPreset } from "../host/gen";
import { useConn } from "../host/store";
import { asHostError } from "../host/transport";
import { useConfirmOnce } from "../theme/confirm";
import { FAILED_MS, SAVED_MS } from "../theme/marks";
import { Icon, SaveMark, Tag, ThatPcOnly } from "../theme/parts";
import { DENIED_WORDS, PRESETS, addCommand, agentRows, asksFirst, claudeDetected, deniedLabel, documentText, flagsLine, isShipped, removeCommand, withPreset, type AgentRow } from "./agent-perms.logic";
import { Segmented } from "./controls";
import { Advanced } from "./level";
import { reasonOf } from "./model";
import styles from "./agent-perms.module.css";

type Mark = { state: "saved" } | { state: "failed"; reason: string } | null;

export function AgentPermsSection() {
  const perms = useAgentPerms();
  const agentsState = useAgents();
  const { host } = useConn();
  const remote = host.kind === "remote";
  const hostKey = remote ? host.id : "local";
  const [mark, setMark] = useState<Mark>(null);
  const [saving, setSaving] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  const confirm = useConfirmOnce<"everything">();

  useEffect(() => {
    void loadAgentPerms();
  }, [hostKey]);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  const save = (next: AgentPerms) => {
    setSaving(true);
    setAgentPerms(next).then(
      () => {
        setSaving(false);
        setMark({ state: "saved" });
        window.clearTimeout(timer.current);
        timer.current = window.setTimeout(() => setMark(null), SAVED_MS);
      },
      (e: unknown) => {
        setSaving(false);
        setMark({ state: "failed", reason: reasonOf(asHostError(e)) });
        window.clearTimeout(timer.current);
        timer.current = window.setTimeout(() => setMark(null), FAILED_MS);
      },
    );
  };

  const view = perms.status === "ready" ? perms.value : null;
  const p = view?.perms ?? null;
  const readOnly = remote || saving;
  const agents = agentsState.status === "ready" ? agentsState.value : null;
  const rows = agents && view ? agentRows(agents, view) : [];
  const claude = claudeDetected(agents);

  const pick = (preset: PermPreset) => {
    if (!p || readOnly) return;
    if (asksFirst(p.preset, preset)) confirm.ask("everything");
    else save(withPreset(p, preset));
  };

  return (
    <section className={styles.section} aria-labelledby="settings-agent-perms">
      <div className={styles.head}>
        <h2 id="settings-agent-perms" className={styles.heading}>
          WHAT AGENTS MAY DO HERE
        </h2>
        <span className={styles.markSlot} aria-live="polite">
          {mark && <SaveMark state={mark.state} />}
        </span>
        <span className={styles.headEnd}>
          {view?.managedPolicy && claude && <Tag tone="ink">MANAGED BY YOUR ORGANISATION</Tag>}
          {remote && <ThatPcOnly />}
        </span>
      </div>
      {mark?.state === "failed" && (
        <p className={styles.reason} role="alert">
          {mark.reason}. Old value restored.
        </p>
      )}

      {perms.status === "loading" && <p className={styles.note}>LOADING</p>}
      {perms.status === "failed" && (
        <p className={styles.reason} role="alert">
          {perms.error}
        </p>
      )}

      {view && p && (
        <>
          <div className={styles.row} data-row="preset">
            <div className={styles.line}>
              <span className={styles.name}>For each chat</span>
              <Segmented label="What agents may do" value={p.preset} disabled={readOnly} options={PRESETS.map((x) => ({ value: x.value, label: x.label }))} onChange={pick} />
            </div>
            <ul className={styles.presets} aria-label="What each allows without asking">
              {PRESETS.map((x) => (
                <li key={x.value} className={styles.preset} data-on={x.value === p.preset || undefined}>
                  <span className={styles.presetName}>{x.label.toUpperCase()}</span>
                  <span className={styles.presetLine}>{x.line}</span>
                  {x.value === p.preset && <Icon name="check" size={12} className={styles.presetCheck} />}
                  {x.caution && <span className={styles.presetCaution}>{x.caution}</span>}
                </li>
              ))}
            </ul>
            {confirm.asking === "everything" && (
              <div className={styles.warn} aria-label="Turn on Everything?" {...confirm.group}>
                <p className={styles.warnWord}>
                  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                    <circle cx="8" cy="8" r="7" className={styles.warnDisc} />
                    <path d="M8 4.4v4.2M8 11.4v.05" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
                  </svg>
                  AGENTS RUN ANY COMMAND WITHOUT ASKING
                </p>
                <p className={styles.warnLine}>Text in a page or file can steer them.</p>
                <span className={styles.warnButtons}>
                  <button
                    type="button"
                    className={styles.warnYes}
                    onClick={() => {
                      confirm.cancel();
                      save(withPreset(p, "everything"));
                    }}
                  >
                    Turn on Everything
                  </button>
                  <button type="button" className={styles.warnNo} {...confirm.safe("everything")} onClick={confirm.cancel}>
                    Keep {PRESETS.find((x) => x.value === p.preset)?.label}
                  </button>
                </span>
              </div>
            )}
          </div>

          <div className={styles.wide} data-row="per-agent">
            <div className={styles.wideHead}>
              <span>Per agent</span>
              <span className={styles.hint}>{PRESETS.find((x) => x.value === p.preset)?.label.toUpperCase()} · AS EACH AGENT READS IT</span>
            </div>
            {agentsState.status === "loading" && <p className={styles.note}>LOOKING FOR AGENTS</p>}
            {agentsState.status === "failed" && <p className={styles.reason}>{agentsState.error}</p>}
            {agents && rows.length === 0 && <p className={styles.note}>NO AGENT FOUND ON {remote ? "THAT" : "THIS"} PC</p>}
            {rows.length > 0 && (
              <ul className={styles.agents} aria-label="How the preset applies to each agent">
                {rows.map((r) => (
                  <AgentLine key={r.kind} row={r} document={r.kind === "claude" ? view.document : null} />
                ))}
              </ul>
            )}
          </div>

          {/* Settings pages: the detailed allow and deny lists and the managed-policy note are Advanced. */}
          {claude && (
            <Advanced rows={["allowed-commands", "always-denied"]}>
              <div className={styles.group} aria-labelledby="settings-claude-only">
                <p className={styles.groupHead} id="settings-claude-only">
                  FOR CLAUDE CODE
                  <span className={styles.groupHint}>ITS CARDS ASK; THESE APPLY TO IT ALONE</span>
                </p>
                {view.managedPolicy && <p className={styles.managed}>Your company&apos;s Claude Code policy wins over these.</p>}
                <Commands perms={p} shippedList={view.defaultAllowedCommands} readOnly={readOnly} onSave={save} />
                <div className={styles.wide} data-row="always-denied">
                  <div className={styles.wideHead}>
                    <span>{DENIED_WORDS.title}</span>
                    <span className={styles.hint}>{DENIED_WORDS.hint}</span>
                  </div>
                  <ul className={styles.chips} aria-label={DENIED_WORDS.label} aria-describedby="settings-denied-sentence">
                    <li className={styles.denied}>
                      <Icon name="lock" size={11} />
                      Nostavio&apos;s data folder
                    </li>
                    {p.alwaysDenied.map((d) => (
                      <li key={d} className={styles.denied}>
                        <Icon name="lock" size={11} />
                        {deniedLabel(d)}
                      </li>
                    ))}
                  </ul>
                  <p className={styles.deniedSentence} id="settings-denied-sentence">
                    {DENIED_WORDS.sentence}
                  </p>
                </div>
              </div>
            </Advanced>
          )}
        </>
      )}
    </section>
  );
}

/* ------------------------------------------------------------------ */
/* One agent's row                                                    */
/* ------------------------------------------------------------------ */

function AgentLine({ row, document }: { row: AgentRow; document: JsonValue | null }) {
  const flags = flagsLine(row.flags);
  return (
    <li className={styles.agent}>
      <details className={styles.agentDetails}>
        <summary className={styles.agentSummary}>
          <span className={styles.agentName}>{row.name}</span>
          <span className={styles.agentLine}>{row.line || (row.cards ? "Asks in the chat." : "Its own default applies.")}</span>
          <span className={styles.agentMore}>
            {document ? "PASSED" : "FLAGS"}
            <Icon name="chevron" size={12} className={styles.docChev} />
          </span>
        </summary>
        <div className={styles.agentBody}>
          <p className={styles.docLine}>{flags ? "On each turn's command line. No file is written." : "No flags: its own default policy applies."}</p>
          {flags && (
            <pre className={styles.flags} tabIndex={0} aria-label={`${row.name} flags`}>
              {flags}
            </pre>
          )}
          {document && (
            <pre className={styles.docText} tabIndex={0} aria-label="The settings document">
              {documentText(document)}
            </pre>
          )}
        </div>
      </details>
    </li>
  );
}

/* ------------------------------------------------------------------ */
/* Allowed commands                                                   */
/* ------------------------------------------------------------------ */

function Commands({ perms: p, shippedList, readOnly, onSave }: { perms: AgentPerms; shippedList: readonly string[]; readOnly: boolean; onSave: (next: AgentPerms) => void }) {
  const id = useId();
  const [adding, setAdding] = useState(false);
  const [draft, setDraft] = useState("");
  // The host's shipped list (`AgentPermsView.defaultAllowedCommands`): no copy in the window.
  const shipped = shippedList.length === 0 || isShipped(p.allowedCommands, shippedList);
  const commit = () => {
    const next = addCommand(p.allowedCommands, draft);
    setDraft("");
    setAdding(false);
    if (next.length !== p.allowedCommands.length) onSave({ ...p, allowedCommands: next });
  };
  return (
    <div className={styles.wide} data-dim={p.preset !== "usual" || undefined} data-row="allowed-commands">
      <div className={styles.wideHead}>
        <span id={`${id}-name`}>Allowed commands</span>
        <span className={styles.hint}>
          {p.allowedCommands.length} {p.preset === "usual" ? "· RUN WITHOUT ASKING" : "· USED UNDER USUAL"}
        </span>
        <span className={styles.spacer} />
        {!shipped && (
          <button type="button" className={styles.reset} disabled={readOnly} onClick={() => onSave({ ...p, allowedCommands: [...shippedList] })}>
            <Icon name="rotate" size={12} />
            Reset
          </button>
        )}
      </div>
      <ul className={styles.chips} aria-labelledby={`${id}-name`}>
        {p.allowedCommands.map((c) => (
          <li key={c} className={styles.command}>
            <span>{c}</span>
            {!readOnly && (
              <button type="button" className={styles.commandX} aria-label={`Remove ${c}`} onClick={() => onSave({ ...p, allowedCommands: removeCommand(p.allowedCommands, c) })}>
                <Icon name="cross" size={10} />
              </button>
            )}
          </li>
        ))}
        {!readOnly && (
          <li>
            {adding ? (
              <input
                className={styles.commandInput}
                autoFocus
                maxLength={120}
                value={draft}
                placeholder="make test"
                aria-label="Add an allowed command"
                spellCheck={false}
                onChange={(e) => setDraft(e.target.value)}
                onBlur={commit}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    commit();
                  } else if (e.key === "Escape") {
                    e.preventDefault();
                    e.stopPropagation();
                    setDraft("");
                    setAdding(false);
                  }
                }}
              />
            ) : (
              <button type="button" className={styles.add} onClick={() => setAdding(true)}>
                <Icon name="plus" size={11} />
                Add
              </button>
            )}
          </li>
        )}
      </ul>
      <p className={styles.quiet}>{p.preset === "usual" ? "A CARD'S ALWAYS ALLOW ADDS ONE HERE · THE REST ASKS IN THE CHAT" : "A CARD'S ALWAYS ALLOW ADDS ONE HERE"}</p>
    </div>
  );
}
