// Why the chat cannot send right now, with the fix (round 5, area G; addendum §9): the host is
// down; the chat's agent is not found (`Install`, the agent's own install page) or signed out
// (`Sign in`: a terminal on the host for the agent's own sign-in, as first run opens it:
// setup/agent-setup.ts); `Check again`. A chat whose agent is gone is read-only: the host's
// reason and `Switch agent…`.

import { useState } from "react";
import { refreshStatus } from "../host/actions";
import { openLink } from "../host/links";
import { refreshAgents } from "../host/actions-chat";
import type { AgentKind } from "../host/gen";
import { useConn } from "../host/store";
import { asHostError } from "../host/transport";
import { startSignIn } from "../setup/agent-setup";
import { useRoute } from "../shell/router";
import { Icon, cx } from "../theme/parts";
import { AGENT_INSTALL } from "./agents.logic";
import type { Gate } from "./gate";
import styles from "./gate-band.module.css";

export function GateBand({ gate, className, onSwitch }: { gate: Gate; className?: string; onSwitch?: () => void }) {
  const [busy, setBusy] = useState<"check" | "sign" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const { host } = useConn();
  const route = useRoute();
  if (gate.kind !== "host" && gate.kind !== "agent" && gate.kind !== "readOnly") return null;

  const check = () => {
    setBusy("check");
    setError(null);
    const again = gate.kind === "agent" && gate.agent === "claude" ? refreshStatus() : refreshAgents();
    again.then(
      () => setBusy(null),
      (e) => {
        setBusy(null);
        setError(asHostError(e).message);
      },
    );
  };
  const signIn = (agent: AgentKind) => {
    setBusy("sign");
    setError(null);
    // The terminal leads back to this chat.
    startSignIn(agent, host.kind === "remote", route).catch((e: unknown) => {
      setBusy(null);
      setError(asHostError(e).message);
    });
  };

  return (
    <div className={cx(styles.band, className)} role="status">
      <span className={styles.glyph} aria-hidden="true">
        <svg width="16" height="16" viewBox="0 0 16 16" fill="none">
          <circle cx="8" cy="8" r="6.5" stroke="currentColor" strokeWidth="1.3" strokeDasharray="2.4 2.4" />
          <path d="M8 4.9v3.6M8 11v.05" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
        </svg>
      </span>
      <span className={styles.words}>
        <span className={styles.word}>{gate.word}</span>
        {gate.kind === "host" && gate.line && <span className={styles.line}>{gate.line}</span>}
        {gate.kind === "agent" && <span className={styles.line}>{gate.fix === "install" ? "Install it on the PC, then check again." : "Sign in once in a terminal."}</span>}
        {gate.kind === "readOnly" && <span className={styles.line}>{gate.line} This chat is read-only.</span>}
        {error && (
          <span className={styles.line} role="alert">
            {error}
          </span>
        )}
      </span>
      {gate.kind === "agent" && (
        <span className={styles.fixes}>
          {gate.fix === "install" ? (
            <button type="button" className={styles.fix} onClick={() => void openLink(AGENT_INSTALL[gate.agent])}>
              Install
              <Icon name="arrowUpRight" size={13} />
            </button>
          ) : (
            <button type="button" className={styles.fix} onClick={() => signIn(gate.agent)} disabled={busy !== null} aria-busy={busy === "sign" || undefined}>
              Sign in
              <Icon name="terminal" size={13} />
            </button>
          )}
          <button type="button" className={styles.again} onClick={check} disabled={busy !== null} aria-busy={busy === "check" || undefined}>
            {busy === "check" ? "Checking" : "Check again"}
          </button>
        </span>
      )}
      {gate.kind === "readOnly" && onSwitch && (
        <span className={styles.fixes}>
          <button type="button" className={styles.fix} onClick={onSwitch}>
            Switch agent…
          </button>
        </span>
      )}
    </div>
  );
}
