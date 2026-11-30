// An open chat on the stage (round 5, area G; `plans/nostavio-chat-permissions.md` §6, addendum
// §9; the chat's second layout pass). One calm reading column, top to bottom: a quiet one-line
// caption (the chat's title, mono, truncating), the conversation (log.tsx: turns as a work
// summary, the reply and an actions row), then the dock pinned to the bottom of the same column:
// the band of why nothing can be sent (gate.ts; locked in a terminal: `Bring it back`; the folder
// gone), the work strip (what is running or waiting now), the composer (one rounded box: what is
// attached and the text; `+`, the preset, the agent and model, send or `Stop`; the token total and the branch are on the status line) and
// the status line (the PC, the folder, `Open in terminal`, `⋯` with text size, rename, remove). A
// chat whose agent is gone is read-only with the reason and `Switch agent…`; after a switch, a
// one-time quiet line under the composer.

import { useCallback, useEffect, useRef, useState } from "react";
import { canPickFiles, openChat, pickChatFiles, refreshFolder, releaseChat, sendChat, stopChat, useAgents, useFolder, useReadOnly } from "../host/actions-chat";
import type { Chat, ClaudeStatus, TextSize } from "../host/gen";
import { getState, useConn, useStore } from "../host/store";
import { asHostError } from "../host/transport";
import { navigate } from "../shell/router";
import { Icon } from "../theme/parts";
import { agentWord, infoOf, nameOf, placeholderFor } from "./agents.logic";
import { Composer } from "./composer";
import { AddFiles, AgentModelMenu, PresetMenu } from "./composer-controls";
import { EMPTY_DRAFT, addFiles, draftOf, keepDraft, messageOf, offersFiles, type Draft } from "./composer.logic";
import { Examples } from "./examples";
import { GateBand } from "./gate-band";
import { blockedWord, gateOf } from "./gate";
import { isRunning, messageOfTurn } from "./items";
import { Log } from "./log";
import { folderName, titleLine } from "./rail.logic";
import { StatusLine } from "./status-line";
import { clearFresh, useFresh } from "./view-state";
import { WorkStrip } from "./work-strip";
import styles from "./conversation.module.css";

export function Conversation({
  chat,
  claude,
  textSize,
  onTextSize,
  onSwitch,
}: {
  chat: Chat;
  claude: ClaudeStatus | null;
  textSize: TextSize;
  onTextSize: (s: TextSize) => void;
  /** `Switch agent…`: the picker in its switch mode. */
  onSwitch: () => void;
}) {
  // Primitives only: streaming text redraws the log (log.tsx), never this whole stage.
  const count = useStore((s) => s.chatItems[chat.id]?.length ?? -1);
  const { conn, host } = useConn();
  const agentsState = useAgents();
  const agents = agentsState.status === "ready" ? agentsState.value : null;
  const info = infoOf(agents, chat.agent);
  const readOnly = useReadOnly(chat.id);
  const fresh = useFresh(chat.id);
  const remote = host.kind === "remote";
  const [loadError, setLoadError] = useState<string | null>(null);
  const [draft, setDraftState] = useState<Draft>(() => draftOf(chat.id));
  const [sending, setSending] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  // Whether the folder is gone comes from the host (`ChatView.folderMissing`), never from an
  // error's wording.
  const gone = useFolder(chat.id).missing;
  const [pin, setPin] = useState(0);
  /** The turn count when the model last changed here: `FROM THE NEXT MESSAGE` until a turn passes. */
  const [modelAt, setModelAt] = useState<number | null>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    openChat(chat.id).catch((e: unknown) => setLoadError(asHostError(e).message));
  }, [chat.id]);
  const reload = () => {
    setLoadError(null);
    openChat(chat.id).catch((e: unknown) => setLoadError(asHostError(e).message));
  };

  const setDraft = (d: Draft) => {
    setDraftState(d);
    keepDraft(chat.id, d);
  };

  const locked = chat.state.kind === "inTerminal";
  const running = isRunning(chat);
  const gate = gateOf(conn, claude, { locked, gone, agent: chat.agent, agents, readOnly });
  const offline = gate.kind === "host";
  const word = agentWord(agents, chat.agent);
  const name = nameOf(agents, chat.agent);
  // Only an agent whose permission prompts reach Nostavio can leave a card waiting on the user.
  const cards = info ? info.caps.permissionCards : chat.agent === "claude";
  const files = offersFiles(host.kind, canPickFiles());

  const send = (text: string, fromDraft: boolean) => {
    if (!text.trim() || sending) return;
    setSending(true);
    setNote(null);
    setPin((n) => n + 1);
    sendChat(chat.id, text).then(
      () => {
        setSending(false);
        clearFresh(chat.id);
        if (fromDraft) setDraft(EMPTY_DRAFT);
        requestAnimationFrame(() => inputRef.current?.focus());
      },
      (e: unknown) => {
        setSending(false);
        const message = asHostError(e).message;
        // Ask the host how the folder is now; a gone folder shows its own state, not the note.
        refreshFolder(chat.id).then(
          (f) => {
            if (!f.missing) setNote(message);
          },
          () => setNote(message),
        );
      },
    );
  };

  const stop = () => {
    setStopping(true);
    stopChat(chat.id).then(
      () => setStopping(false),
      (e: unknown) => {
        setStopping(false);
        setNote(asHostError(e).message);
      },
    );
  };

  const retry = useCallback(
    (turn: number) => {
      const text = messageOfTurn(getState().chatItems[chat.id] ?? [], turn);
      if (text) send(text, false);
    },
    // `send` reads the latest state when called.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [chat.id],
  );

  const pickFiles = () => {
    pickChatFiles(chat.cwd).then(
      (paths) => {
        if (!paths || paths.length === 0) return;
        // The latest draft (typing may have gone on while the dialog was open).
        const next = addFiles(draftOf(chat.id), chat.cwd, paths);
        setDraft(next);
        requestAnimationFrame(() => inputRef.current?.focus());
      },
      (e: unknown) => setNote(asHostError(e).message),
    );
  };

  const quiet = fresh ? "THE NEW AGENT HAS NOT SEEN THE EARLIER MESSAGES" : modelAt !== null && modelAt === chat.turns ? "THE MODEL CHANGES FROM THE NEXT MESSAGE" : null;

  return (
    <section className={styles.stage} aria-labelledby={`chat-title-${chat.id}`}>
      <div className={styles.caption}>
        <h1 id={`chat-title-${chat.id}`} className={styles.title} title={titleLine(chat)}>
          {titleLine(chat)}
        </h1>
      </div>

      {count < 0 ? (
        <div className={styles.loading}>
          {loadError ? (
            <>
              <p className={styles.loadWord}>COULD NOT LOAD</p>
              <p className={styles.loadLine}>{loadError}</p>
              <button type="button" className={styles.bandButton} onClick={reload}>
                Try again
              </button>
            </>
          ) : (
            <p className={styles.loadWord}>LOADING</p>
          )}
        </div>
      ) : count === 0 ? (
        <div className={styles.empty}>
          <Examples
            onPick={(text) => {
              setDraft({ ...draft, text });
              requestAnimationFrame(() => {
                const el = inputRef.current;
                el?.focus();
                el?.setSelectionRange(text.length, text.length);
              });
            }}
          />
        </div>
      ) : (
        <Log chatId={chat.id} offline={offline} onRetry={retry} chatState={chat.state.kind} pinSignal={pin} label={`Conversation: ${titleLine(chat)}`} agentWord={word} cards={cards} />
      )}

      <div className={styles.dock}>
        {locked && chat.state.kind === "inTerminal" && <LockedBand chat={chat} sessionId={chat.state.sessionId} offline={offline} onError={setNote} />}
        {gone && (
          <div className={styles.band} role="status">
            <Icon name="file" size={14} />
            <span className={styles.bandWord}>FOLDER NOT FOUND</span>
            <span className={styles.bandLine}>{chat.cwd}</span>
            <span className={styles.spacer} />
            <button type="button" className={styles.bandButton} onClick={() => navigate({ view: "chat", chatId: null })}>
              Back to chats
            </button>
          </div>
        )}
        <GateBand gate={gate} onSwitch={onSwitch} className={styles.gate} />
        <WorkStrip chatId={chat.id} state={chat.state} cards={cards} />
        <Composer
          draft={draft}
          onDraft={setDraft}
          onSend={() => send(messageOf(draft), true)}
          onStop={stop}
          running={running}
          blocked={blockedWord(gate)}
          sending={sending}
          stopping={stopping}
          placeholder={placeholderFor(info || agents ? chat.agent : null, running)}
          label={`Message ${name} about ${folderName(chat.cwd)}`}
          inputRef={inputRef}
          note={note}
          quiet={quiet}
          chatKey={chat.id}
          start={
            <>
              {files && <AddFiles onPick={pickFiles} disabled={gate.kind !== "open"} />}
              <PresetMenu chat={chat} info={info} name={name} />
            </>
          }
          end={
            <>
              <AgentModelMenu
                chat={chat}
                info={info}
                name={name}
                running={running}
                offline={offline}
                readOnly={gate.kind === "readOnly"}
                onSwitch={onSwitch}
                onError={setNote}
                onChanged={(c) => setModelAt(c.turns)}
              />
            </>
          }
        />
        <StatusLine
          chat={chat}
          name={name}
          pc={remote ? host.name.toUpperCase() : "THIS PC"}
          remote={remote}
          terminal={info ? info.caps.terminal : true}
          running={running}
          offline={offline}
          readOnly={gate.kind === "readOnly"}
          textSize={textSize}
          onTextSize={onTextSize}
          onError={setNote}
        />
      </div>
    </section>
  );
}

/* ------------------------------------------------------------------ */
/* Locked in a terminal                                               */
/* ------------------------------------------------------------------ */

function LockedBand({ chat, sessionId, offline, onError }: { chat: Chat; sessionId: string; offline: boolean; onError: (m: string) => void }) {
  const [busy, setBusy] = useState(false);
  const back = () => {
    setBusy(true);
    releaseChat(chat.id).then(
      () => setBusy(false),
      (e: unknown) => {
        setBusy(false);
        onError(asHostError(e).message);
      },
    );
  };
  return (
    <div className={styles.band} role="status">
      <Icon name="lock" size={14} />
      <span className={styles.bandWord}>OPEN IN TERMINAL</span>
      <span className={styles.bandLine}>Carry on there, or bring it back.</span>
      <span className={styles.spacer} />
      <button type="button" className={styles.bandLink} onClick={() => navigate({ view: "terminals", sessionId })}>
        Show terminal
      </button>
      <button type="button" className={styles.bandButton} onClick={back} disabled={busy || offline} aria-busy={busy || undefined}>
        Bring it back
      </button>
    </div>
  );
}
