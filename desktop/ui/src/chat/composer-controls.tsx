// The controls in the composer's bottom row (the chat's second layout pass). Left: `+` (files
// from this folder, this PC only) and the permission preset in force (a shield: a popover saying
// what it means for this chat's agent, and `Change in Settings`; a display with a link, since the
// preset is set in Settings on the host PC). Right: the agent and its model as one control
// (`Claude Code · Sonnet ⌄`: a menu of the agent's models, `FROM THE NEXT MESSAGE`, `Switch
// agent…`). This chat's token total is on the status line (status-line.tsx).

import { useRef, useState } from "react";
import { setChatModel, useAgentPerms } from "../host/actions-chat";
import type { AgentInfo, Chat, PermPreset } from "../host/gen";
import { asHostError } from "../host/transport";
import { navigate } from "../shell/router";
import { Icon } from "../theme/parts";
import { PRESETS, PRESET_WORD } from "../settings/agent-perms.logic";
import { SIGNED_IN_WORD, modelChips, modelLabel } from "./agents.logic";
import { MenuAction, MenuChoice, Popover } from "./popover";
import popStyles from "./popover.module.css";
import styles from "./composer-controls.module.css";

function Chevron() {
  return <Icon name="chevron" size={11} className={styles.chev} />;
}

/* ------------------------------------------------------------------ */
/* `+`                                                                */
/* ------------------------------------------------------------------ */

export function AddFiles({ onPick, disabled }: { onPick: () => void; disabled: boolean }) {
  return (
    <button type="button" className={styles.round} aria-label="Add files from this folder" title="Add files from this folder" disabled={disabled} onClick={onPick}>
      <Icon name="plus" size={16} />
    </button>
  );
}

/* ------------------------------------------------------------------ */
/* The preset in force                                                */
/* ------------------------------------------------------------------ */

/** What the preset means for this chat's agent, in plain words. */
export function presetMeaning(agent: Chat["agent"], preset: PermPreset, info: AgentInfo | undefined, agentNote: string | null): string {
  if (agent === "claude") return `${PRESETS.find((p) => p.value === preset)?.line ?? ""} ${preset === "everything" ? "No cards." : "Anything else asks here first."}`.trim();
  return agentNote || info?.presetNotes[preset] || "The agent's own setting applies.";
}

export function PresetMenu({ chat, info, name }: { chat: Chat; info: AgentInfo | undefined; name: string }) {
  const perms = useAgentPerms();
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLButtonElement>(null);
  if (perms.status !== "ready") return null;
  const preset = perms.value.perms.preset;
  const note = perms.value.agents.find((a) => a.agent === chat.agent)?.note ?? null;

  const toSettings = () => {
    setOpen(false);
    // Settings opens its Permissions page and brings the preset into view.
    navigate({ view: "settings", page: "permissions", row: "preset" });
  };

  return (
    <span className={styles.anchor}>
      <button
        ref={ref}
        type="button"
        className={styles.preset}
        data-preset={preset}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={`What ${name} may do: ${PRESET_WORD[preset].toLowerCase()}`}
        title={`What ${name} may do: ${PRESET_WORD[preset].toLowerCase()}`}
        onClick={() => setOpen((o) => !o)}
      >
        <Shield preset={preset} />
        <Chevron />
      </button>
      <Popover open={open} onClose={() => setOpen(false)} triggerRef={ref} label={`${PRESET_WORD[preset]} for ${name}`} side="above">
        <p className={popStyles.head}>
          {PRESET_WORD[preset]} · FOR {name.toUpperCase()}
        </p>
        <p className={popStyles.text}>{presetMeaning(chat.agent, preset, info, note)}</p>
        <p className={styles.popNote}>SET IN SETTINGS ON THE HOST PC</p>
        <button type="button" className={popStyles.link} onClick={toSettings}>
          Change in Settings
          <Icon name="arrow" size={12} />
        </button>
      </Popover>
    </span>
  );
}

/** A shield per preset: outline (`ASK`), with a tick (`USUAL`), citron with a mark (`EVERYTHING`). */
function Shield({ preset }: { preset: PermPreset }) {
  return (
    <svg className={styles.shield} data-preset={preset} width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path className={styles.shieldBody} d="M8 1.75 13 3.6v4c0 3.1-2.1 5.4-5 6.65C5.1 13 3 10.7 3 7.6v-4z" />
      {preset === "usual" && <path d="M5.6 7.9 7.3 9.5l3.1-3.4" />}
      {preset === "everything" && <path d="M8 4.9v3.6M8 10.9v.05" />}
    </svg>
  );
}

/* ------------------------------------------------------------------ */
/* The agent and its model                                            */
/* ------------------------------------------------------------------ */

export function AgentModelMenu({
  chat,
  info,
  name,
  running,
  offline,
  readOnly,
  onSwitch,
  onError,
  onChanged,
}: {
  chat: Chat;
  info: AgentInfo | undefined;
  name: string;
  running: boolean;
  offline: boolean;
  readOnly: boolean;
  onSwitch: () => void;
  onError: (m: string) => void;
  /** The model changed (it applies from the next message). */
  onChanged: (c: Chat) => void;
}) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const ref = useRef<HTMLButtonElement>(null);
  const chips = info ? modelChips(info) : [];
  const listedHere = chips.some((m) => m.id === chat.model);
  const choices = listedHere || !chat.model ? chips : [...chips, { id: chat.model, label: chat.model }];
  const label = modelLabel(info, chat.model);
  const modelsOff = offline || readOnly || !info || busy;

  const pick = (id: string) => {
    setOpen(false);
    ref.current?.focus();
    if (id === chat.model) return;
    setBusy(true);
    setChatModel(chat.id, id).then(
      (c) => {
        setBusy(false);
        onChanged(c);
      },
      (e: unknown) => {
        setBusy(false);
        onError(asHostError(e).message);
      },
    );
  };

  return (
    <span className={styles.anchor}>
      <button
        ref={ref}
        type="button"
        className={styles.agent}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={`Agent: ${name}, model: ${label}. Change`}
        aria-busy={busy || undefined}
        onClick={() => setOpen((o) => !o)}
      >
        <span className={styles.agentDot} data-gone={!info || undefined} aria-hidden="true" />
        <span className={styles.agentName}>{name}</span>
        <span className={styles.agentSep} aria-hidden="true">
          ·
        </span>
        <span className={styles.agentModel}>{label}</span>
        <Chevron />
      </button>
      <Popover open={open} onClose={() => setOpen(false)} triggerRef={ref} label={`${name} and its model`} role="menu" side="above" align="end">
        <p className={popStyles.head}>{info ? `${name.toUpperCase()} · ${info.version ?? "VERSION NOT READ"} · ${SIGNED_IN_WORD[info.signedIn]}` : `${name.toUpperCase()} · NOT FOUND ON THIS PC`}</p>
        {choices.map((m) => (
          <MenuChoice key={m.id || "default"} checked={m.id === chat.model} disabled={modelsOff} onPick={() => pick(m.id)} note={info && m.id === info.defaultModel && m.id !== "" ? "DEFAULT" : undefined}>
            {m.label || m.id || "Default"}
          </MenuChoice>
        ))}
        {choices.length > 0 && <p className={styles.popNote}>FROM THE NEXT MESSAGE</p>}
        <div className={popStyles.rule} />
        <MenuAction
          disabled={running || offline}
          onPick={() => {
            setOpen(false);
            onSwitch();
          }}
        >
          Switch agent…
        </MenuAction>
        {running && <p className={popStyles.head}>STOP THE TURN FIRST</p>}
      </Popover>
    </span>
  );
}
