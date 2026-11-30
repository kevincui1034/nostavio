// The stage with no chat open (round 5, area G; addendum §9.1.3): the serif line, the agents
// detected on the host PC in one mono line, and `New chat`, which opens the picker (picker.tsx:
// agent, model, folder, `Start`). No chats yet: `NO CHATS YET`. With no agent found, the line
// says so and the picker explains what to install.

import { useAgents } from "../host/actions-chat";
import { useConn } from "../host/store";
import { Fig, InkPill } from "../theme/parts";
import styles from "./new-chat.module.css";

export function NewChat({ known, none, onNew }: { known: boolean; none: boolean; onNew: () => void }) {
  const agents = useAgents();
  const { conn, host } = useConn();
  const down = conn.state === "offline" || conn.state === "connecting" || conn.state === "reconnecting";
  const list = agents.status === "ready" ? agents.value : null;
  const where = host.kind === "remote" ? " · ON THAT PC" : "";
  const line =
    agents.status === "loading"
      ? "LOOKING FOR AGENTS"
      : agents.status === "failed"
        ? "COULD NOT LIST THE AGENTS"
        : list && list.length > 0
          ? `${list.map((a) => a.name.toUpperCase()).join(" · ")}${where}`
          : `NO AGENT FOUND${where}`;

  return (
    <section className={styles.stage} aria-labelledby="chat-new-title">
      <Fig n="09" label="CHAT" className={styles.fig} />
      <div className={styles.column}>
        <div className={styles.intro}>
          <p className={styles.eyebrow}>{known && none ? "NO CHATS YET" : "NO CHAT OPEN"}</p>
          <h1 id="chat-new-title" className={styles.title}>
            Talk to your agent here.
          </h1>
          <p className={styles.sub}>YOUR OWN AGENT · ONE FOLDER · ONE TURN AT A TIME</p>
        </div>
        <div className={styles.found}>
          <span className={styles.foundLabel}>FOUND</span>
          <span className={styles.foundLine}>{line}</span>
        </div>
        <div className={styles.actions}>
          <InkPill icon="plus" onClick={onNew} disabled={down}>
            New chat
          </InkPill>
          {down && <span className={styles.down}>HOST NOT RUNNING</span>}
        </div>
      </div>
    </section>
  );
}
