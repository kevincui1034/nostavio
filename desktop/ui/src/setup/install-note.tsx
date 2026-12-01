// What `Install Claude Code` will do, shown beside the button before it is pressed: where the
// installer comes from, the exact line the host runs (its own, read from the host's status),
// what Claude Code needs, and the instructions as the other way to install it. Three short
// rows, so it also fits first run's pass.

import { AGENT_INSTALL } from "../chat/agents.logic";
import { openUrl } from "../host/actions";
import { Icon, cx } from "../theme/parts";
import { INSTALL_NEEDS, INSTALL_SOURCE } from "./agent-setup.logic";
import styles from "./install-note.module.css";

export function InstallNote({ command, className }: { command: string; className?: string }) {
  return (
    <div className={cx(styles.note, className)} data-install-note="">
      <p className={styles.top}>
        <span className={styles.words}>RUNS {INSTALL_SOURCE}:</span>
        <button type="button" className={styles.link} onClick={() => void openUrl(AGENT_INSTALL.claude).catch(() => {})}>
          Instructions
          <Icon name="arrowUpRight" size={11} />
        </button>
      </p>
      <code className={styles.command}>{command}</code>
      <p className={styles.words}>{INSTALL_NEEDS}</p>
    </div>
  );
}
