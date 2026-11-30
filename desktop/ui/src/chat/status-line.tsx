// The quiet line under the composer (the chat's second layout pass): where the chat runs, the
// PC (`THIS PC` or the remote PC's name), the folder (its name; opens it on this PC) and its git
// branch when the host reports one (`ChatView.branch`, read from `.git/HEAD`). At the right:
// `Open in terminal` (asks once: `THIS CHAT WAITS WHILE THE TERMINAL HAS IT`), this chat's token
// total so far (quiet; no agent reports how full its context is, so there is no gauge), and `⋯`,
// a small menu with the text size (three steps), `Rename` and `Remove` (asks once: `THE AGENT
// KEEPS ITS OWN COPY`).

import { useRef, useState } from "react";
import { openPath } from "../host/actions";
import { openInTerminal, removeChat, renameChat, useFolder } from "../host/actions-chat";
import { useStore } from "../host/store";
import { chatTokens } from "./turns";
import type { Chat, TextSize } from "../host/gen";
import { asHostError } from "../host/transport";
import { navigate } from "../shell/router";
import { useConfirmOnce } from "../theme/confirm";
import { Icon, cx } from "../theme/parts";
import { Popover } from "./popover";
import popStyles from "./popover.module.css";
import { folderName, titleLine } from "./rail.logic";
import { TEXT_SIZES, TEXT_SIZE_NAME } from "./view-state";
import styles from "./status-line.module.css";

export function StatusLine({
  chat,
  name,
  pc,
  remote,
  terminal,
  running,
  offline,
  readOnly,
  textSize,
  onTextSize,
  onError,
}: {
  chat: Chat;
  /** The agent's name (`Open Claude Code in terminal` for screen readers). */
  name: string;
  /** `THIS PC`, or the remote PC's name. */
  pc: string;
  remote: boolean;
  /** The agent can be opened in a terminal (`caps.terminal`). */
  terminal: boolean;
  running: boolean;
  offline: boolean;
  readOnly: boolean;
  textSize: TextSize;
  onTextSize: (s: TextSize) => void;
  onError: (m: string) => void;
}) {
  const confirm = useConfirmOnce<"term">();
  const [opening, setOpening] = useState(false);
  const locked = chat.state.kind === "inTerminal";
  const folder = folderName(chat.cwd);
  const branch = useFolder(chat.id).branch;
  const tokens = useStore((s) => chatTokens(s.chatItems[chat.id]));

  const openTerm = () => {
    setOpening(true);
    openInTerminal(chat.id).then(
      (s) => {
        setOpening(false);
        confirm.cancel();
        navigate({ view: "terminals", sessionId: s.id });
      },
      (e: unknown) => {
        setOpening(false);
        confirm.cancel();
        onError(asHostError(e).message);
      },
    );
  };

  return (
    <div className={styles.line}>
      <span className={styles.where}>
        <span className={styles.fact}>
          <PcGlyph />
          {pc}
        </span>
        {remote ? (
          <span className={styles.fact} title={chat.cwd}>
            <FolderGlyph />
            <span className={styles.folderName}>{folder}</span>
          </span>
        ) : (
          <button type="button" className={styles.factButton} title={chat.cwd} aria-label={`Open the folder ${chat.cwd}`} onClick={() => void openPath(chat.cwd).catch((e: unknown) => onError(asHostError(e).message))}>
            <FolderGlyph />
            <span className={styles.folderName}>{folder}</span>
          </button>
        )}
        {branch && (
          <span className={styles.fact} title={`Git branch ${branch}`}>
            <BranchGlyph />
            <span className={styles.folderName}>{branch}</span>
          </span>
        )}
      </span>
      <span className={styles.end}>
        {!locked &&
          terminal &&
          (confirm.asking === "term" ? (
            <span className={styles.ask} aria-label="Open in terminal?" {...confirm.group}>
              <span className={styles.askWord}>THIS CHAT WAITS WHILE THE TERMINAL HAS IT</span>
              <button type="button" className={styles.askYes} onClick={openTerm} disabled={opening} aria-busy={opening || undefined}>
                Open
              </button>
              <button type="button" className={styles.askNo} {...confirm.safe("term")} onClick={confirm.cancel}>
                Cancel
              </button>
            </span>
          ) : (
            <button
              type="button"
              className={styles.term}
              {...confirm.trigger("term")}
              disabled={running || offline || readOnly}
              aria-label={`Open ${name} in terminal`}
              title={running ? "Stop the turn first" : `Open ${name} in terminal`}
              onClick={() => confirm.ask("term")}
            >
              <Icon name="terminal" size={13} />
              Open in terminal
            </button>
          ))}
        {tokens > 0 && (
          <span className={styles.tokens} title={`${tokens.toLocaleString("en-US")} tokens in this chat`}>
            {tokens.toLocaleString("en-US")} TOKENS
          </span>
        )}
        <MoreMenu chat={chat} textSize={textSize} onTextSize={onTextSize} />
      </span>
    </div>
  );
}

function BranchGlyph() {
  return (
    <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <circle cx="4.5" cy="3.5" r="1.5" />
      <circle cx="4.5" cy="12.5" r="1.5" />
      <circle cx="11.5" cy="5.5" r="1.5" />
      <path d="M4.5 5v6M11.5 7c0 2.5-2.5 3-7 4" />
    </svg>
  );
}

/* ------------------------------------------------------------------ */
/* `⋯`                                                                */
/* ------------------------------------------------------------------ */

function MoreMenu({ chat, textSize, onTextSize }: { chat: Chat; textSize: TextSize; onTextSize: (s: TextSize) => void }) {
  const [open, setOpen] = useState(false);
  const [mode, setMode] = useState<"menu" | "rename" | "remove">("menu");
  const ref = useRef<HTMLButtonElement>(null);
  const close = () => {
    setOpen(false);
    setMode("menu");
  };
  return (
    <span className={styles.anchor}>
      <button
        ref={ref}
        type="button"
        className={styles.more}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label="More for this chat"
        title="More for this chat"
        onClick={() => (open ? close() : setOpen(true))}
      >
        <svg width="16" height="16" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
          <circle cx="3.5" cy="8" r="1.25" />
          <circle cx="8" cy="8" r="1.25" />
          <circle cx="12.5" cy="8" r="1.25" />
        </svg>
      </button>
      <Popover open={open} onClose={close} triggerRef={ref} label="More for this chat" side="above" align="end" className={styles.panel}>
        {mode === "menu" && (
          <>
            <p className={popStyles.head}>TEXT SIZE</p>
            <span className={styles.sizes} role="group" aria-label="Text size">
              {TEXT_SIZES.map((s) => (
                <button key={s} type="button" className={styles.size} data-step={s} aria-pressed={s === textSize} aria-label={TEXT_SIZE_NAME[s]} title={TEXT_SIZE_NAME[s]} onClick={() => onTextSize(s)}>
                  A
                </button>
              ))}
            </span>
            <div className={popStyles.rule} />
            <button type="button" className={cx(popStyles.choice, popStyles.action)} onClick={() => setMode("rename")}>
              <span className={popStyles.tick} aria-hidden="true">
                <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
                  <path d="M10.5 2.75 13.25 5.5 5.5 13.25H2.75V10.5z" />
                </svg>
              </span>
              <span className={popStyles.choiceWords}>Rename</span>
            </button>
            <button type="button" className={cx(popStyles.choice, popStyles.action)} onClick={() => setMode("remove")}>
              <span className={popStyles.tick} aria-hidden="true">
                <Icon name="cross" size={12} />
              </span>
              <span className={popStyles.choiceWords}>Remove…</span>
            </button>
          </>
        )}
        {mode === "rename" && <RenameForm chat={chat} onDone={close} />}
        {mode === "remove" && <RemoveAsk chat={chat} onCancel={() => setMode("menu")} />}
      </Popover>
    </span>
  );
}

function RenameForm({ chat, onDone }: { chat: Chat; onDone: () => void }) {
  const [draft, setDraft] = useState(titleLine(chat));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const keep = () => {
    const next = draft.trim();
    if (!next || next === chat.title) return onDone();
    setBusy(true);
    renameChat(chat.id, next).then(onDone, (e: unknown) => {
      setBusy(false);
      setError(asHostError(e).message);
    });
  };
  return (
    <form
      className={styles.form}
      onSubmit={(e) => {
        e.preventDefault();
        keep();
      }}
    >
      <label className={popStyles.head} htmlFor={`rename-${chat.id}`}>
        CHAT NAME
      </label>
      <input
        id={`rename-${chat.id}`}
        className={styles.input}
        value={draft}
        maxLength={120}
        autoFocus
        disabled={busy}
        onFocus={(e) => e.currentTarget.select()}
        onChange={(e) => {
          setDraft(e.target.value);
          setError(null);
        }}
      />
      <span className={styles.formFoot}>
        <span className={styles.formNote}>{error ?? "ENTER KEEPS · ESC DROPS"}</span>
        <button type="submit" className={styles.askYes} disabled={busy} aria-busy={busy || undefined}>
          Keep
        </button>
      </span>
    </form>
  );
}

function RemoveAsk({ chat, onCancel }: { chat: Chat; onCancel: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const remove = () => {
    setBusy(true);
    removeChat(chat.id).then(
      () => navigate({ view: "chat", chatId: null }, "replace"),
      (e: unknown) => {
        setBusy(false);
        setError(asHostError(e).message);
      },
    );
  };
  return (
    <div className={styles.form} aria-label={`Remove ${titleLine(chat)}?`} role="group">
      <p className={styles.askTitle}>Remove this chat?</p>
      <p className={styles.formNote}>{error ?? "THE AGENT KEEPS ITS OWN COPY"}</p>
      <span className={styles.formFoot}>
        <button type="button" className={styles.askYes} onClick={remove} disabled={busy} aria-busy={busy || undefined}>
          Remove
        </button>
        <button type="button" className={styles.askNo} onClick={onCancel}>
          Cancel
        </button>
      </span>
    </div>
  );
}

function PcGlyph() {
  return (
    <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="1.75" y="2.75" width="12.5" height="8.5" rx="1.5" />
      <path d="M5.5 13.75h5M8 11.25v2.5" />
    </svg>
  );
}

function FolderGlyph() {
  return (
    <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M1.75 4.25a1.5 1.5 0 0 1 1.5-1.5h2.9l1.6 1.75h4.99a1.5 1.5 0 0 1 1.5 1.5v5.75a1.5 1.5 0 0 1-1.5 1.5H3.25a1.5 1.5 0 0 1-1.5-1.5z" />
    </svg>
  );
}
