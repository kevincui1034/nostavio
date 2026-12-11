// TOOLS asks for a text-capable agent and a Chrome profile. No agent: `Install Claude Code`
// runs Anthropic's installer in a host terminal (on a Windows host, from its own window; the
// line it runs is shown first, with the instructions as the other way), `Install Codex` opens
// its instructions. Found but signed out: `Sign in` opens a host terminal on the agent. Both go
// to the Terminals tab, which leads back here (setup/agent-setup.ts).
// Chrome: found, the profile of its own; `Install`, or `Set up` (long: `SETTING UP 3s`; on another
// PC that PC's alone). `Check again` re-reads both. `Continue` once both are ready.

import { useState } from "react";
import { AGENT_INSTALL } from "../../chat/agents.logic";
import { LONG, refreshStatus, setupChrome } from "../../host/actions";
import { openLink } from "../../host/links";
import { refreshAgents } from "../../host/actions-chat";
import { useLong } from "../../host/store";
import { asHostError } from "../../host/transport";
import { automationAgentName } from "../../settings/automation.logic";
import { startSignIn, useClaudeInstall } from "../../setup/agent-setup";
import { InstallNote } from "../../setup/install-note";
import { Icon, cx, ThatPcOnly } from "../../theme/parts";
import type { Boarding } from "../use-boarding";
import { readyTaskAgent } from "../flow";
import { Disc, FaceHead, Message, Ready, Spinner, parts } from "./step-parts";
import styles from "./tools.module.css";

const CHROME = "https://www.google.com/chrome/";

/** One tool's state line: a check or a cross and the words, never colour alone. */
function State({ ok, children }: { ok: boolean; children: string }) {
  return (
    <span className={styles.state} data-ok={ok || undefined}>
      <Icon name={ok ? "check" : "cross"} size={12} />
      {children}
    </span>
  );
}

export function ToolsFace({ b }: { b: Boarding }) {
  const agents = b.input.agents;
  const runnable = readyTaskAgent(agents);
  const agent = runnable ?? agents?.find((a) => a.tasks.text.state === "ready");
  const agentReady = Boolean(runnable);
  const name = agent ? automationAgentName(agent.kind) : "Automation agent";
  const formAgent = agents?.find((a) => a.tasks.formFill.state === "ready" && a.signedIn !== "no");
  const chrome = b.status?.chrome ?? null;
  const run = useLong(LONG.chrome);
  const settingUp = run.seconds !== null;
  const [checking, setChecking] = useState(false);
  const [opening, setOpening] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const chromeFound = Boolean(chrome?.found);
  const chromeReady = Boolean(chrome?.profileReady);
  const ready = b.done.tools;
  const claude = useClaudeInstall({ view: "boarding" });

  const check = async () => {
    setChecking(true);
    setError(null);
    try {
      await Promise.all([refreshStatus(), refreshAgents()]);
    } catch (e) {
      setError(asHostError(e).message);
    } finally {
      setChecking(false);
    }
  };
  /** A host terminal for the agent's sign-in, and on to it; a refusal stays here as one line. */
  const signIn = async () => {
    if (!agent) return;
    setOpening(true);
    setError(null);
    try {
      await startSignIn(agent.kind, b.remote, { view: "boarding" });
    } catch (e) {
      setError(asHostError(e).message);
    } finally {
      setOpening(false);
    }
  };

  const agentLine = agent
    ? `${agent.version ?? "FOUND"} · ${agent.signedIn === "yes" ? "SIGNED IN" : agent.signedIn === "no" ? "SIGNED OUT" : "SIGN-IN NOT CHECKED"}`
    : claude.installing ? "INSTALLING CLAUDE CODE"
    : agents === null ? "COULD NOT CHECK AGENTS" : "NO TEXT-CAPABLE AGENT FOUND";
  const chromeLine = !chromeFound
    ? "NOT FOUND"
    : `${chrome?.version ? `CHROME ${chrome.version}` : "FOUND"} · ${chromeReady ? "PROFILE READY" : settingUp ? "SETTING UP" : "NO PROFILE YET"}`;

  // The first tool that is not ready takes the face's first focus.
  const firstAgent = !agentReady;
  // One line of trouble at a time, in the slot above the foot.
  const message = error ?? claude.error ?? (run.failed && !settingUp ? run.failed : null);
  // What `Install Claude Code` will run, under its button. The pass has no spare height, so
  // while it shows it takes the place of the agent's line and of the slot's note.
  const installNote = !agent && agents !== null && !message ? claude.note : null;

  return (
    <div className={cx(parts.face, styles.face)} data-install-note={installNote ? "" : undefined}>
      <FaceHead label="TOOLS" aside={ready ? <Ready /> : undefined} />

      <section className={styles.tool} aria-label={name}>
        <div className={styles.toolHead}>
          <p className={styles.name}>{name}</p>
          <State ok={agentReady}>{agentReady ? "READY" : agent ? "SIGN IN" : "MISSING"}</State>
        </div>
        {!installNote && <p className={styles.line}>{agentLine}</p>}
        {runnable && runnable.tasks.formFill.state !== "ready" && (
          <p className={styles.line}>
            {formAgent ? `FORM FIELDS NEED ${automationAgentName(formAgent.kind).toUpperCase()} FOR NOW` : `FORM FIELDS ARE UNAVAILABLE WITH ${name.toUpperCase()}`}
          </p>
        )}
        {!agentReady && (
          <div className={styles.acts}>
            {!agent ? (
              <>
                <button type="button" className={styles.act} data-first="" disabled={claude.busy} aria-busy={claude.busy || undefined} onClick={claude.press}>
                  {claude.installing ? "Watch the installer" : `Install ${automationAgentName("claude")}`}
                  <Icon name={claude.installing || claude.offer.kind === "run" ? "terminal" : "arrowUpRight"} size={14} />
                </button>
                <button type="button" className={styles.act} onClick={() => void openLink(AGENT_INSTALL.codex)}>
                  Install {automationAgentName("codex")}
                  <Icon name="arrowUpRight" size={14} />
                </button>
                {installNote && <InstallNote command={installNote} className={styles.installNote} />}
              </>
            ) : (
              <button
                type="button"
                className={styles.act}
                data-first=""
                disabled={opening}
                aria-busy={opening || undefined}
                onClick={() => void signIn()}
              >
                Sign in
                <Icon name="terminal" size={14} />
              </button>
            )}
          </div>
        )}
      </section>

      <section className={styles.tool} aria-label="Chrome">
        <div className={styles.toolHead}>
          <p className={styles.name}>Chrome</p>
          <State ok={chromeReady}>{chromeReady ? "READY" : !chromeFound ? "MISSING" : "SET UP"}</State>
        </div>
        <p className={styles.line}>{chromeLine}</p>
        {!chromeReady && (
          <div className={styles.acts}>
            {!chromeFound ? (
              <button type="button" className={styles.act} data-first={(!firstAgent) || undefined} onClick={() => void openLink(CHROME)}>
                Install
                <Icon name="arrowUpRight" size={14} />
              </button>
            ) : (
              <button
                type="button"
                className={styles.act}
                data-first={(!firstAgent) || undefined}
                disabled={settingUp || b.remote}
                aria-busy={settingUp || undefined}
                onClick={() => void setupChrome()}
              >
                Set up
                <Icon name="arrow" size={14} />
              </button>
            )}
            {settingUp && (
              <span className={styles.busy} role="status">
                <Spinner /> {run.seconds}s
              </span>
            )}
            {b.remote && <ThatPcOnly />}
          </div>
        )}
      </section>

      {!installNote && <div className={styles.slot}>{message ? <Message>{message}</Message> : <p className={styles.note}>NOSTAVIO NEVER SEES A KEY</p>}</div>}

      <div className={styles.foot}>
        <button type="button" className={parts.ink} data-disc="" data-first={ready || undefined} disabled={!ready} onClick={b.resume}>
          <span>Continue</span>
          <Disc />
        </button>
        {!ready && (
          <button type="button" className={parts.text} disabled={checking} onClick={() => void check()}>
            {checking ? (
              <span className={styles.inline}>
                <Spinner /> Checking
              </span>
            ) : (
              "Check again"
            )}
          </button>
        )}
      </div>
    </div>
  );
}
