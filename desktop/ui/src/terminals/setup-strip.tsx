// The strip under a terminal the window opened to set an agent up (`Install Claude Code`,
// `Sign in`): what is happening in plain words, `Sign in` once the installer has ended and the
// agent is found, and the way back to where the terminal was opened from. Going back from a
// sign-in looks for the agents again first, so the page it returns to is already up to date.
// Any other terminal has no strip.

import { useState } from "react";
import { AGENT_NAME } from "../chat/agents.logic";
import { refreshStatus } from "../host/actions";
import { refreshAgents, useAgents } from "../host/actions-chat";
import type { TermSession } from "../host/gen";
import { useConn } from "../host/store";
import { asHostError } from "../host/transport";
import { startSignIn } from "../setup/agent-setup";
import { backLabel, looksAgainOnBack, stripFor, type SetupTerm } from "../setup/agent-setup.logic";
import { navigate } from "../shell/router";
import styles from "./terminals.module.css";

export function SetupStrip({ term, session, exitCode }: { term: SetupTerm; session: TermSession; exitCode: number | null }) {
  const agents = useAgents();
  const { host } = useConn();
  const [busy, setBusy] = useState<"back" | "signIn" | null>(null);
  const [error, setError] = useState<string | null>(null);

  const info = agents.status === "ready" ? agents.value.find((a) => a.kind === term.agent) : undefined;
  const signedIn = info?.signedIn ?? null;
  const strip = stripFor(term, AGENT_NAME[term.agent], { alive: session.alive, exitCode }, { found: Boolean(info), signedIn });

  const back = async () => {
    if (looksAgainOnBack(term, signedIn)) {
      setBusy("back");
      // A failed look changes nothing here: the page it goes back to has `Check again`.
      await Promise.allSettled([refreshStatus(), refreshAgents()]);
    }
    navigate(term.from);
  };
  const signIn = () => {
    setBusy("signIn");
    setError(null);
    startSignIn(term.agent, host.kind === "remote", term.from).catch((e: unknown) => {
      setBusy(null);
      setError(asHostError(e).message);
    });
  };

  return (
    <div className={styles.strip} role="status" data-setup-strip={term.step}>
      <span className={strip.busy ? styles.pulse : styles.stripDot} aria-hidden="true" />
      <p className={styles.stripWords}>
        <span className={styles.stripWord}>{strip.word}</span>
        <span className={styles.stripLine}>{error ?? strip.line}</span>
      </p>
      <span className={styles.stripActs}>
        {strip.next === "signIn" && (
          <button type="button" className={styles.stripAct} disabled={busy !== null} aria-busy={busy === "signIn" || undefined} onClick={signIn}>
            Sign in
          </button>
        )}
        <button type="button" className={strip.next || strip.busy ? styles.ghost : styles.stripAct} disabled={busy !== null} aria-busy={busy === "back" || undefined} onClick={() => void back()}>
          {busy === "back" ? "Checking" : backLabel(term.from)}
        </button>
      </span>
    </div>
  );
}
