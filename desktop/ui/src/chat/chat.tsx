// The Chat tab (round 5, area G; `plans/nostavio-chat-permissions.md` §6, addendum §9): the user's
// own agent CLI (Claude Code, Codex CLI, OpenCode or Gemini CLI, whichever is detected), one turn
// at a time, in a folder they chose, shown as a conversation. The Jobs page's frame: the rail of
// chats (rail.tsx; collapses to a strip, `[` toggles) at left, the stage at right: an intro at
// `#/chat`, an open chat (conversation.tsx) at `#/chat/<id>`. `New chat` and `Switch agent…`
// open the picker (picker.tsx). The text size (three steps) is set on the root here and read by
// every part as `--chat-fs` (view-state.ts).

import { useCallback, useEffect, useRef, useState } from "react";
import { saveSettings } from "../host/actions";
import { loadAgentPerms, loadAgents } from "../host/actions-chat";
import type { TextSize } from "../host/gen";
import { noticeFailure } from "../host/notice";
import { getState, useChats, useConn, useSettings, useStatus } from "../host/store";
import { useNow } from "../host/time";
import { navigate } from "../shell/router";
import type { PickerMode } from "./agents.logic";
import type { ChatViewProps } from "./contracts";
import { Conversation } from "./conversation";
import { NewChat } from "./new-chat";
import { Picker } from "./picker";
import { ChatRail } from "./rail";
import { isPlainKey, newestFirst } from "./rail.logic";
import { railCollapsed, setRailChoice, storeSize, textSizeOf, useRailChoice, useStoredSize, useWindowWidth } from "./view-state";
import styles from "./chat.module.css";

export function ChatView({ chatId }: ChatViewProps) {
  const chats = useChats();
  const status = useStatus();
  const settings = useSettings();
  const { conn, host } = useConn();
  const now = useNow(30_000);
  const list = chats.status === "ready" ? newestFirst(chats.value) : [];
  const open = chatId ? list.find((c) => c.id === chatId) ?? null : null;
  const claude = status.status === "ready" ? status.value.claude : null;
  const hostKey = host.kind === "remote" ? host.id : "local";

  // The text size: Settings (`chat.textSize`), else this browser's copy.
  const stored = useStoredSize();
  const size = textSizeOf(settings.status === "ready" ? settings.value.chat : null, stored);
  const setSize = useCallback((next: TextSize) => {
    storeSize(next);
    const s = getState().settings;
    if (s.status === "ready" && s.value.chat) void saveSettings({ ...s.value, chat: { ...s.value.chat, textSize: next } }).catch(noticeFailure("The text size is kept for this window only"));
  }, []);

  // The rail: the user's choice for this window, else a strip on a narrow window with a chat open.
  const width = useWindowWidth();
  const choice = useRailChoice();
  const collapsed = railCollapsed(choice, chatId !== null, width);
  const collapsedRef = useRef(collapsed);
  useEffect(() => {
    collapsedRef.current = collapsed;
  });
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "[" && isPlainKey(e) && !document.querySelector("[aria-modal='true']")) {
        e.preventDefault();
        setRailChoice(!collapsedRef.current);
      }
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);

  // The picker: what opened it gets the focus back.
  const [picker, setPicker] = useState<PickerMode | null>(null);
  const opener = useRef<HTMLElement | null>(null);
  const openPicker = useCallback((mode: PickerMode) => {
    opener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setPicker(mode);
  }, []);
  const closePicker = (restore: boolean) => {
    setPicker(null);
    const back = opener.current;
    opener.current = null;
    if (restore && back?.isConnected) requestAnimationFrame(() => back.focus());
  };

  // What the agents may do (the header's preset chip) and which agents there are: read again on another PC.
  useEffect(() => {
    void loadAgentPerms();
    void loadAgents();
  }, [hostKey]);

  const down = conn.state === "offline" ? "HOST NOT RUNNING" : conn.state === "reconnecting" ? "RECONNECTING" : conn.state === "connecting" ? "CONNECTING" : null;

  let stage;
  if (chatId && open) {
    stage = (
      <Conversation
        key={open.id}
        chat={open}
        claude={claude}
        textSize={size}
        onTextSize={setSize}
        onSwitch={() => openPicker({ kind: "switch", chatId: open.id, current: open.agent, cwd: open.cwd })}
      />
    );
  } else if (chatId && chats.status === "ready") {
    stage = (
      <div className={styles.missing}>
        <p className={styles.missingWord}>CHAT NOT FOUND</p>
        <button type="button" className={styles.missingButton} onClick={() => navigate({ view: "chat", chatId: null }, "replace")}>
          Back to chats
        </button>
      </div>
    );
  } else if (chatId) stage = null;
  else stage = <NewChat known={chats.status === "ready"} none={chats.status === "ready" && list.length === 0} onNew={() => openPicker({ kind: "new" })} />;

  return (
    <div className={styles.root} data-text={size} data-rail={collapsed ? "collapsed" : undefined}>
      <ChatRail
        chats={list}
        loading={chats.status === "loading"}
        failed={chats.status === "failed" ? chats.error : null}
        openId={chatId}
        now={now}
        down={down}
        collapsed={collapsed}
        onToggle={() => setRailChoice(!collapsed)}
        onNew={() => openPicker({ kind: "new" })}
      />
      <main className={styles.stage}>{stage}</main>
      {picker && <Picker mode={picker} chats={list} onClose={closePicker} />}
    </div>
  );
}
