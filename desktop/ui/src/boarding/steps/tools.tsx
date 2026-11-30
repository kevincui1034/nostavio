// TOOLS asks for a text-capable agent and a Chrome profile. Sign-in opens a host terminal
// with the agent's command typed.
// Chrome: found, the profile of its own; `Install`, or `Set up` (long: `SETTING UP 3s`; on another
// PC that PC's alone). `Check again` re-reads both. `Continue` once both are ready.

import { useState } from "react";
import { AGENT_INSTALL } from "../../chat/agents.logic";
import { LONG, openTerminal, openUrl, refreshStatus, setupChrome, termInput } from "../../host/actions";
import { refreshAgents } from "../../host/actions-chat";
import { useLong } from "../../host/store";
import { asHostError } from "../../host/transport";
import { navigate } from "../../shell/router";
import { automationAgentName } from "../../settings/automation.logic";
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
  const signIn = async () => {
    if (!agent) return;
    setOpening(true);
    setError(null);
    try {
      const session = await openTerminal(100, 30, `${name} sign-in`);
      // Typed, not run: the person presses Enter in the terminal.
      await termInput(session.id, agent.kind);
      navigate({ view: "terminals", sessionId: session.id });
    } catch (e) {
      setError(asHostError(e).message);
      setOpening(false);
    }
  };

  const agentLine = agent
    ? `${agent.version ?? "FOUND"} · ${agent.signedIn === "yes" ? "SIGNED IN" : agent.signedIn === "no" ? "SIGNED OUT" : "SIGN-IN NOT CHECKED"}`
    : agents === null ? "COULD NOT CHECK AGENTS" : "NO TEXT-CAPABLE AGENT FOUND";
  const chromeLine = !chromeFound
    ? "NOT FOUND"
    : `${chrome?.version ? `CHROME ${chrome.version}` : "FOUND"} · ${chromeReady ? "PROFILE READY" : settingUp ? "SETTING UP" : "NO PROFILE YET"}`;

  // The first tool that is not ready takes the face's first focus.
  const firstAgent = !agentReady;

  return (
    <div className={cx(parts.face, styles.face)}>
      <FaceHead label="TOOLS" aside={ready ? <Ready /> : undefined} />

      <section className={styles.tool} aria-label={name}>
        <div className={styles.toolHead}>
          <p className={styles.name}>{name}</p>
          <State ok={agentReady}>{agentReady ? "READY" : agent ? "SIGN IN" : "MISSING"}</State>
        </div>
        <p className={styles.line}>{agentLine}</p>
        {runnable && runnable.tasks.formFill.state !== "ready" && (
          <p className={styles.line}>
            {formAgent ? `FORM FIELDS NEED ${automationAgentName(formAgent.kind).toUpperCase()} FOR NOW` : `FORM FIELDS ARE UNAVAILABLE WITH ${name.toUpperCase()}`}
          </p>
        )}
        {!agentReady && (
          <div className={styles.acts}>
            {!agent ? (
              (["claude", "codex"] as const).map((kind, i) => (
                <button key={kind} type="button" className={styles.act} data-first={i === 0 || undefined}
                  onClick={() => void openUrl(AGENT_INSTALL[kind]).catch(() => {})}>
                  Install {automationAgentName(kind)}
                  <Icon name="arrowUpRight" size={14} />
                </button>
              ))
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
              <button type="button" className={styles.act} data-first={(!firstAgent) || undefined} onClick={() => void openUrl(CHROME).catch(() => {})}>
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

      <div className={styles.slot}>
        {error ? <Message>{error}</Message> : run.failed && !settingUp ? <Message>{run.failed}</Message> : <p className={styles.note}>NOSTAVIO NEVER SEES A KEY</p>}
      </div>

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
