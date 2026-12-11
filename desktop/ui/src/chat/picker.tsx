// The agent picker (round 5 addendum §9.1.3, area G): a centred sheet over a scrim, opened by
// `New chat` (and by `Switch agent…` in a chat's header). The agents detected on the host PC as
// rows (name, version in mono, sign-in state with the fix, one line on what it can do here, its
// note: Gemini's terms caution with a link), then the chosen agent's models as chips (`Other…`, a
// typed name, when the list is short), then the folder (recent folders as chips, `Choose a
// folder` on this PC; on another PC the recent folders only), then `Start`. The last agent, model
// and folder are preselected (picker rules: agents.logic.ts). With one agent it still opens, that
// agent chosen and the focus on the folder; with none it says what to install and `Check again`
// (`Install Claude Code` runs Anthropic's installer in a host terminal on a Windows host, its
// line shown first: setup/agent-setup.ts).
// Esc or a click outside closes it; focus stays inside while open and returns to what opened it.

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { pickFile, saveSettings } from "../host/actions";
import { openLink } from "../host/links";
import { newChat, refreshAgents, setChatAgent, useAgentPerms, useAgents } from "../host/actions-chat";
import type { AgentInfo, AgentKind, Chat } from "../host/gen";
import { noticeFailure } from "../host/notice";
import { getState, useConn, useSettings } from "../host/store";
import { asHostError } from "../host/transport";
import { startSignIn, useClaudeInstall } from "../setup/agent-setup";
import { InstallNote } from "../setup/install-note";
import { navigate, type Route } from "../shell/router";
import { Icon, InkPill, cx } from "../theme/parts";
import {
  AGENT_INSTALL,
  AGENT_KINDS,
  AGENT_NAME,
  GEMINI_TERMS,
  SIGNED_IN_WORD,
  capsLine,
  firstFocus,
  infoOf,
  initialPick,
  listed,
  modelChips,
  modelFor,
  modelProblem,
  offersOther,
  rememberPick,
  settingsAfterStart,
  startProblem,
  type Pick,
  type PickerMode,
  type Remembered,
} from "./agents.logic";
import { folderName, recentFolders } from "./rail.logic";
import { markFresh } from "./view-state";
import styles from "./picker.module.css";

const FOCUSABLE = 'button:not(:disabled), [href], input:not(:disabled), [tabindex]:not([tabindex="-1"])';

/** The last start, for the life of the window. */
let remembered: Remembered = { agent: null, models: {}, cwd: null };

/** For tests and the demo's screenshots: forget the last start. */
export function forgetPicks(): void {
  remembered = { agent: null, models: {}, cwd: null };
}

export function Picker({ mode, chats, onClose }: { mode: PickerMode; chats: readonly Chat[]; onClose: (restoreFocus: boolean) => void }) {
  const uid = useId();
  const agentsState = useAgents();
  const settings = useSettings();
  const perms = useAgentPerms();
  const { host } = useConn();
  const remote = host.kind === "remote";
  const preset = perms.status === "ready" ? perms.value.perms.preset : null;
  const agents = agentsState.status === "ready" ? agentsState.value : null;
  const rows = agents ? listed(agents, mode) : [];
  const recent = recentFolders(chats);
  const chatSettings = settings.status === "ready" ? settings.value.chat : null;
  // A new chat's default folder is the host's (its user's Documents); from another PC only a
  // recent folder can be chosen (the host refuses others).
  const docs = !remote && perms.status === "ready" ? perms.value.defaultFolder : "";
  const defaultFolder = docs || null;

  const [pick, setPick] = useState<Pick | null>(() =>
    agents ? initialPick({ agents, mode, remembered, settings: chatSettings, recent, defaultFolder }) : null,
  );
  const [other, setOther] = useState<string | null>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [checking, setChecking] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const sheetRef = useRef<HTMLElement>(null);
  // Where a set-up terminal opened from here leads back to: the chat tab (the chat being switched).
  const back: Route = { view: "chat", chatId: mode.kind === "switch" ? mode.chatId : null };
  const claude = useClaudeInstall(back, () => onClose(false));

  // The agents arrived after the sheet opened: preselect then.
  if (agents && pick === null) {
    setPick(initialPick({ agents, mode, remembered, settings: chatSettings, recent, defaultFolder }));
  }
  // The host's default folder arrived after the sheet opened, and none is chosen yet.
  if (pick && pick.cwd === null && defaultFolder && mode.kind === "new") {
    setPick({ ...pick, cwd: defaultFolder });
  }

  // Focus: the checked agent, or (one agent) the folder, or (a switch to the only other) Start.
  const focused = useRef<"none" | "loading" | "done">("none");
  useEffect(() => {
    if (focused.current === "done" || !sheetRef.current) return;
    const sheet = sheetRef.current;
    if (!agents) {
      if (focused.current === "none") sheet.querySelector<HTMLElement>(FOCUSABLE)?.focus();
      focused.current = "loading";
      return;
    }
    focused.current = "done";
    const where = rows.length === 0 ? "none" : firstFocus(agents, mode);
    const target =
      where === "folder"
        ? (sheet.querySelector<HTMLElement>('[data-folder][aria-pressed="true"]') ?? sheet.querySelector<HTMLElement>("[data-folder]"))
        : where === "start"
          ? sheet.querySelector<HTMLElement>("[data-start]")
          : where === "agents"
            ? (sheet.querySelector<HTMLElement>('input[name$="-agent"]:checked') ?? sheet.querySelector<HTMLElement>('input[name$="-agent"]'))
            : sheet.querySelector<HTMLElement>("[data-check]");
    (target ?? sheet.querySelector<HTMLElement>(FOCUSABLE))?.focus();
  });

  const info = pick?.agent ? infoOf(agents, pick.agent) : undefined;
  const chips = info ? modelChips(info) : [];
  const offered = defaultFolder && !recent.includes(defaultFolder) ? [...recent, defaultFolder] : recent;
  const folders = picked && !offered.includes(picked) ? [picked, ...offered] : offered;
  const problem = pick && agents ? startProblem(pick, agents, other) : null;

  const close = (restore = true) => {
    if (busy) return;
    onClose(restore);
  };

  const chooseAgent = (a: AgentInfo) => {
    if (!pick) return;
    const models = { ...(chatSettings?.defaultModels ?? {}), ...remembered.models };
    setPick({ ...pick, agent: a.kind, model: modelFor(a, models[a.kind]) });
    setOther(null);
    setNote(null);
  };

  const browse = () => {
    pickFile("folder").then(
      (path) => {
        if (!path || !pick) return;
        setPicked(path);
        setPick({ ...pick, cwd: path });
      },
      (e: unknown) => setNote(asHostError(e).message),
    );
  };

  const check = () => {
    setChecking(true);
    setNote(null);
    refreshAgents().then(
      () => setChecking(false),
      (e: unknown) => {
        setChecking(false);
        setNote(asHostError(e).message);
      },
    );
  };

  const signIn = (kind: AgentKind) => {
    startSignIn(kind, remote, back, () => onClose(false)).catch((e: unknown) => setNote(asHostError(e).message));
  };

  const start = async () => {
    if (!pick || !agents || problem || busy || !pick.agent) return;
    const final: Pick = { ...pick, model: other !== null ? other.trim() : pick.model };
    setBusy(true);
    setNote(null);
    try {
      if (mode.kind === "switch") {
        await setChatAgent(mode.chatId, final.agent!, final.model);
        markFresh(mode.chatId);
      } else {
        const chat = await newChat(final.cwd!, final.agent!, final.model);
        remembered = rememberPick(remembered, final);
        const s = getState().settings;
        if (s.status === "ready") void saveSettings({ ...s.value, chat: settingsAfterStart(s.value.chat, final) }).catch(noticeFailure("This choice was not remembered for the next chat"));
        navigate({ view: "chat", chatId: chat.id });
        requestAnimationFrame(() => document.querySelector<HTMLTextAreaElement>(`[data-chat-composer="${CSS.escape(chat.id)}"]`)?.focus());
      }
    } catch (e) {
      setBusy(false);
      setNote(asHostError(e).message);
      return;
    }
    setBusy(false);
    onClose(mode.kind === "switch");
  };

  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
      return;
    }
    if (e.key !== "Tab") return;
    const nodes = [...e.currentTarget.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((n) => n.offsetParent !== null || n === document.activeElement);
    // Radios: only the checked one of the group takes Tab (as the browser does).
    const stops = nodes.filter((n) => !(n instanceof HTMLInputElement && n.type === "radio" && !n.checked));
    if (stops.length === 0) return;
    const first = stops[0];
    const last = stops[stops.length - 1];
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  };

  const title = mode.kind === "switch" ? "Continue with another agent" : "Start a chat";
  const otherProblem = other !== null ? modelProblem(other) : null;

  return (
    <div
      className={styles.scrim}
      onPointerDown={(e) => {
        if (e.target === e.currentTarget) close();
      }}
    >
      <section ref={sheetRef} className={styles.sheet} role="dialog" aria-modal="true" aria-labelledby={`${uid}-title`} onKeyDown={onKeyDown}>
        <header className={styles.head}>
          <p className={styles.eyebrow}>{mode.kind === "switch" ? "SWITCH AGENT" : "NEW CHAT"}</p>
          <h2 id={`${uid}-title`} className={styles.title}>
            {title}
          </h2>
          <button type="button" className={styles.close} aria-label="Close" onClick={() => close()}>
            <Icon name="cross" size={14} />
          </button>
        </header>

        {agentsState.status === "loading" && <p className={styles.state}>LOOKING FOR AGENTS</p>}
        {agentsState.status === "failed" && (
          <div className={styles.none}>
            <p className={styles.state}>COULD NOT LIST THE AGENTS</p>
            <p className={styles.line}>{agentsState.error}</p>
            <button type="button" className={styles.again} data-check onClick={check} disabled={checking} aria-busy={checking || undefined}>
              {checking ? "Checking" : "Check again"}
            </button>
          </div>
        )}

        {agents && rows.length === 0 && (
          <div className={styles.none}>
            <p className={styles.state}>{mode.kind === "switch" ? "NO OTHER AGENT FOUND" : "NO AGENT FOUND"}</p>
            <p className={styles.line}>{remote ? "Install one on that PC, then check again." : "Install one of these, then check again."}</p>
            <ul className={styles.installs}>
              {AGENT_KINDS.filter((k) => mode.kind !== "switch" || k !== mode.current).map((k) =>
                k === "claude" && (claude.note || claude.installing) ? (
                  <li key={k} className={styles.installHere}>
                    <button type="button" className={styles.install} onClick={claude.press} disabled={claude.busy} aria-busy={claude.busy || undefined}>
                      {claude.installing ? "Watch the installer" : `Install ${AGENT_NAME[k]}`}
                      <Icon name="terminal" size={12} />
                    </button>
                    {claude.note && <InstallNote command={claude.note} />}
                    {claude.error && <p className={styles.line}>{claude.error}</p>}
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
            <button type="button" className={styles.again} data-check onClick={check} disabled={checking} aria-busy={checking || undefined}>
              {checking ? "Checking" : "Check again"}
            </button>
          </div>
        )}

        {agents && pick && rows.length > 0 && (
          <div className={styles.body}>
            <fieldset className={styles.group}>
              <legend className={styles.label}>{remote ? "AGENT · ON THAT PC" : "AGENT"}</legend>
              <div className={styles.agents}>
                {rows.map((a) => (
                  <AgentRow key={a.kind} uid={uid} agent={a} checked={pick.agent === a.kind} preset={preset} onPick={() => chooseAgent(a)} onSignIn={() => signIn(a.kind)} />
                ))}
              </div>
            </fieldset>

            {info && (
              <div className={styles.group} role="group" aria-labelledby={`${uid}-model`}>
                <span className={styles.label} id={`${uid}-model`}>
                  MODEL
                </span>
                <div className={styles.chips}>
                  {chips.map((m) => {
                    const on = other === null && pick.model === m.id;
                    return (
                      <button key={m.id || "default"} type="button" className={styles.chip} aria-pressed={on} onClick={() => {
                        setPick({ ...pick, model: m.id });
                        setOther(null);
                      }}>
                        {on && <Icon name="check" size={12} />}
                        {m.label || m.id || "Default"}
                      </button>
                    );
                  })}
                  {offersOther(info) &&
                    (other === null ? (
                      <button type="button" className={cx(styles.chip, styles.dashed)} aria-pressed={false} onClick={() => setOther("")}>
                        Other…
                      </button>
                    ) : (
                      <input
                        className={styles.other}
                        autoFocus
                        value={other}
                        maxLength={80}
                        spellCheck={false}
                        placeholder="model name"
                        aria-label="Another model"
                        aria-invalid={other.trim() !== "" && otherProblem !== null ? true : undefined}
                        aria-describedby={`${uid}-other`}
                        onChange={(e) => setOther(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Escape") {
                            e.preventDefault();
                            e.stopPropagation();
                            setOther(null);
                          } else if (e.key === "Enter") {
                            e.preventDefault();
                            void start();
                          }
                        }}
                      />
                    ))}
                </div>
                {other !== null && (
                  <p className={styles.hint} id={`${uid}-other`}>
                    {other.trim() === "" ? `AS ${info.name.toUpperCase()} NAMES IT` : (otherProblem ?? "FROM THE FIRST MESSAGE")}
                  </p>
                )}
              </div>
            )}

            {mode.kind === "new" ? (
              <div className={styles.group} role="group" aria-labelledby={`${uid}-folder`}>
                <span className={styles.label} id={`${uid}-folder`}>
                  FOLDER
                </span>
                <div className={styles.chips}>
                  {folders.map((f) => (
                    <button key={f} type="button" data-folder className={styles.chip} aria-pressed={f === pick.cwd} title={f} onClick={() => setPick({ ...pick, cwd: f })}>
                      {f === pick.cwd && <Icon name="check" size={12} />}
                      {folderName(f)}
                    </button>
                  ))}
                  {remote ? (
                    <span className={styles.remote}>FOLDERS · ON THAT PC ONLY</span>
                  ) : (
                    <button type="button" data-folder className={cx(styles.chip, styles.dashed, styles.sans)} onClick={browse}>
                      <Icon name="plus" size={12} />
                      Choose a folder
                    </button>
                  )}
                </div>
                <p className={styles.path}>{pick.cwd ?? (remote ? "Start a chat on that PC first." : "No folder chosen.")}</p>
              </div>
            ) : (
              <p className={styles.fresh}>
                <span className={styles.freshWord}>STARTS FRESH</span>
                The new agent does not see the earlier messages.
              </p>
            )}
          </div>
        )}

        {agents && rows.length > 0 && (
          <footer className={styles.foot}>
            <p className={styles.problem} role={note ? "alert" : undefined}>
              {note ?? problem ?? ""}
            </p>
            <InkPill icon="arrow" data-start onClick={() => void start()} disabled={problem !== null || busy} aria-busy={busy || undefined}>
              {mode.kind === "switch" ? "Switch" : "Start"}
            </InkPill>
          </footer>
        )}
        {(!agents || rows.length === 0) && note && (
          <p className={styles.problem} role="alert">
            {note}
          </p>
        )}
      </section>
    </div>
  );
}

function AgentRow({ uid, agent: a, checked, preset, onPick, onSignIn }: { uid: string; agent: AgentInfo; checked: boolean; preset: Parameters<typeof capsLine>[1]; onPick: () => void; onSignIn: () => void }) {
  const signedOut = a.signedIn === "no";
  const id = `${uid}-${a.kind}`;
  return (
    <div className={styles.agent} data-checked={checked || undefined} data-off={!a.canStart || undefined}>
      <label className={styles.agentMain} htmlFor={id}>
        <input id={id} className={styles.radio} type="radio" name={`${uid}-agent`} value={a.kind} checked={checked} disabled={!a.canStart} onChange={onPick} aria-describedby={`${id}-line`} />
        <span className={styles.dot} aria-hidden="true" />
        <span className={styles.agentName}>{a.name}</span>
        <span className={styles.version}>{a.version ?? "VERSION NOT READ"}</span>
        <span className={styles.signed} data-state={a.signedIn}>
          {a.signedIn === "yes" ? <Icon name="check" size={11} /> : null}
          {SIGNED_IN_WORD[a.signedIn]}
        </span>
      </label>
      <p className={styles.agentLine} id={`${id}-line`}>
        {a.canStart ? capsLine(a, preset) : "CANNOT START A CHAT HERE"}
      </p>
      {(a.note || signedOut) && (
        <p className={styles.agentNote}>
          {a.note}
          {a.kind === "gemini" && a.note && (
            <button type="button" className={styles.noteLink} onClick={() => void openLink(GEMINI_TERMS)}>
              Read the terms
              <Icon name="arrowUpRight" size={11} />
            </button>
          )}
          {signedOut && (
            <button type="button" className={styles.noteLink} onClick={onSignIn}>
              Sign in
              <Icon name="terminal" size={12} />
            </button>
          )}
        </p>
      )}
    </div>
  );
}
