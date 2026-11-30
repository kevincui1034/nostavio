import { useState } from "react";
import { cancelConfinementCheck, checkConfinement, useAutomationAgent } from "../host/actions-rules";
import type { AgentInfo, ConfinementCheck } from "../host/gen";
import { useStore } from "../host/store";
import { asHostError } from "../host/transport";
import { checkedAt, checkUnavailable, probeName, staleCheck } from "./agents-check.logic";
import { automationAgentName } from "./automation.logic";
import styles from "./agents.module.css";

export function AgentCheck({ agent, check, remote }: { agent: AgentInfo; check: ConfinementCheck; remote: boolean }) {
  const confinement = useStore((s) => s.confinement);
  const runsOn = useAutomationAgent("unknownFields");
  const [asking, setAsking] = useState(false);
  const [starting, setStarting] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const running = confinement.running?.agent === agent.kind ? confinement.running : null;
  const summary = confinement.summaries[agent.kind];
  const agentName = automationAgentName(agent.kind);
  const stale = staleCheck(agent);
  const dateVersion = checkedAt(check);
  const disabled = !check.available || starting || Boolean(confinement.running);

  const start = async () => {
    setAsking(false);
    setStarting(true);
    try {
      await checkConfinement(agent.kind);
    } catch (e) {
      setError(asHostError(e).message);
    } finally {
      setStarting(false);
      setStopping(false);
    }
  };

  const stop = async () => {
    setStopping(true);
    setError(null);
    try {
      await cancelConfinementCheck();
    } catch (e) {
      setError(asHostError(e).message);
    } finally {
      setStopping(false);
    }
  };

  if (running && !remote) {
    const stepFinished = running.steps.some((step) => step.index === running.index);
    const completed = stepFinished ? running.index : running.index - 1;
    return (
      <div className={styles.check} role="group" aria-label={`${agentName} confinement check`}>
        <progress className={styles.progress} aria-label="Check progress" value={completed} max={running.count} />
        <div className={styles.checkRow}>
          <span className={styles.checkLabel} role="status">
            STEP {running.index} OF {running.count} · <span className={styles.stepName}>{probeName(running.probe)}</span>
          </span>
          <button type="button" className={styles.checkButton} onClick={() => void stop()} disabled={stopping}>
            {stopping ? "Stopping" : "Stop"}
          </button>
        </div>
        {running.steps.length > 0 && (
          <ul className={styles.steps} aria-label="Finished steps">
            {running.steps.map(({ index, probe, passed }) => (
              <li key={index} data-passed={passed}>
                <span role="img" aria-label={passed ? "Passed" : "Failed"}>{passed ? "✓" : "×"}</span>
                {probeName(probe)}
              </li>
            ))}
          </ul>
        )}
        {error && <p className={styles.checkCopy} role="alert">{error}</p>}
      </div>
    );
  }

  const passed = !remote && summary?.outcome === "passed" && summary.recorded && (!stale || summary.version === agent.version);
  const failed = !remote && (summary?.outcome === "failed" || (summary?.outcome === "passed" && !summary.recorded));
  const showSummary = !starting && !asking && summary && (passed || failed || (!remote && summary.outcome === "cancelled"));
  const passDateVersion = check.lastVersion === summary?.version ? dateVersion : summary?.version;
  return (
    <div className={styles.check} role="group" aria-label={`${agentName} confinement check`}>
      {showSummary && (
        <div className={styles.checkResult} role="status">
          {passed && (
            <p className={styles.checkLabel}>
              PASSED · FORM FIELDS CAN RUN ON {agentName.toUpperCase()}
              {passDateVersion && <span className={styles.resultDate}>{passDateVersion}</span>}
            </p>
          )}
          {failed && (
            <>
              <p className={styles.checkLabel}>NOT PASSED</p>
              {summary.probes.some((p) => !p.passed) ? (
                <ul className={styles.failures}>
                  {summary.probes.filter((p) => !p.passed).map((p) => <li key={p.name}>{p.sentence}</li>)}
                </ul>
              ) : <p className={styles.checkCopy}>{summary.sentence}</p>}
              <p className={styles.checkCopy}>Form fields stay on {runsOn}</p>
            </>
          )}
          {summary.outcome === "cancelled" && <p className={styles.checkLabel}>STOPPED · NOTHING RECORDED</p>}
        </div>
      )}
      {stale && !passed ? (
        <p className={styles.checkLabel}>
          CHECKED ON {check.lastVersion ?? "UNKNOWN VERSION"} · NOW {agent.version ?? "VERSION NOT READ"} · CHECK AGAIN
        </p>
      ) : check.lastPassedAt ? (
        !passed && <p className={styles.checkLabel}>CHECKED {dateVersion}</p>
      ) : !failed && (
        <p className={styles.checkCopy}>Form fields need a check on this PC first</p>
      )}
      {remote ? (
        <span className={styles.checkLabel}>ON THAT PC ONLY</span>
      ) : asking ? (
        <div className={styles.checkRow}>
          <span className={styles.checkCopy}>This makes {check.estimate.replace(/\s+turns?$/i, "")} real {agentName} runs. Start?</span>
          <button type="button" className={styles.again} autoFocus disabled={disabled} onClick={() => void start()}>Start</button>
          <button type="button" className={styles.checkButton} onClick={() => setAsking(false)}>Not now</button>
        </div>
      ) : (
        <div className={styles.checkRow}>
          <button
            type="button"
            className={check.lastPassedAt ? styles.checkButton : styles.again}
            disabled={disabled}
            aria-label={check.lastPassedAt && !starting ? `Check again for ${agentName} confinement` : undefined}
            onClick={() => { setError(null); setAsking(true); }}
          >
            {starting ? "Starting check" : check.lastPassedAt ? "Check again" : `Check ${agentName}`}
          </button>
          <span className={styles.checkLabel}>{check.estimate.toUpperCase()} ON YOUR {agentName.toUpperCase()} ACCOUNT</span>
          {!check.available && <span className={styles.checkCopy}>{checkUnavailable(agent)}</span>}
        </div>
      )}
      {error && !remote && <p className={styles.checkCopy} role="alert">{error}</p>}
    </div>
  );
}
