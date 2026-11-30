// The chat rail (round 5, area G; `plans/nostavio-chat-permissions.md` §6, addendum §9): `New
// chat` (ink pill; opens the picker), the collapse control (`[`), the search field in the Jobs
// page's ink-pill language (`/` focuses it, Esc clears; it matches title and folder), then the
// chats, newest first: title, folder and agent in mono, age, a moving dot while a turn runs,
// citron `NEEDS YOU` while a card waits, `IN TERMINAL` while locked. Rename in place
// (double-click or F2; Enter keeps, Esc drops); remove asks once inline (`THE AGENT KEEPS ITS OWN
// COPY`). ↑/↓ move between chats, Enter opens. Collapsed: a strip with the expand control, `New
// chat` and how many chats need you, so the conversation takes the width.

import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { removeChat, renameChat } from "../host/actions-chat";
import type { Chat } from "../host/gen";
import { ago } from "../host/time";
import { asHostError } from "../host/transport";
import { hrefOf, navigate } from "../shell/router";
import { useConfirmOnce } from "../theme/confirm";
import { Icon, InkPill, cx } from "../theme/parts";
import { AGENT_SHORT } from "./agents.logic";
import { filterChats, folderName, isPlainKey, moveRow, rowState, titleLine } from "./rail.logic";
import styles from "./rail.module.css";

type ConfirmApi = ReturnType<typeof useConfirmOnce<string>>;

export function ChatRail({
  chats,
  loading,
  failed,
  openId,
  now,
  down,
  collapsed,
  onToggle,
  onNew,
}: {
  chats: readonly Chat[];
  loading: boolean;
  failed: string | null;
  openId: string | null;
  now: number;
  /** The host is not there (`HOST NOT RUNNING`, `CONNECTING`), or null. */
  down: string | null;
  /** Folded to a strip (`[` toggles). */
  collapsed: boolean;
  onToggle: () => void;
  /** `New chat`: the picker. */
  onNew: () => void;
}) {
  const [query, setQuery] = useState("");
  const searchRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLUListElement>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const confirm = useConfirmOnce<string>();
  const shown = filterChats(chats, query);

  // `/` focuses the search.
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key === "/" && isPlainKey(e)) {
        e.preventDefault();
        searchRef.current?.focus();
        searchRef.current?.select();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);

  const rows = () => [...(listRef.current?.querySelectorAll<HTMLAnchorElement>("a[data-row]") ?? [])];
  const onListKey = (e: KeyboardEvent<HTMLUListElement>) => {
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    const target = e.target as HTMLElement;
    if (target.closest("input")) return;
    const all = rows();
    const at = all.findIndex((a) => a === target);
    if (e.key === "ArrowDown" || e.key === "ArrowUp" || e.key === "Home" || e.key === "End") {
      e.preventDefault();
      const next = moveRow(at, e.key, all.length);
      all[next]?.focus();
      return;
    }
    const id = target.dataset.row;
    if (!id) return;
    if (e.key === "F2") {
      e.preventDefault();
      setRenaming(id);
    } else if (e.key === "Delete") {
      e.preventDefault();
      confirm.ask(id);
    }
  };

  if (collapsed) {
    const needs = chats.filter((c) => rowState(c) === "needs").length;
    return (
      <aside className={cx(styles.rail, styles.strip)} aria-label="Chats">
        <button type="button" className={styles.fold} aria-label="Show the chats" aria-expanded={false} aria-keyshortcuts="[" title="Show the chats  [" onClick={onToggle}>
          <FoldGlyph open={false} />
        </button>
        <button type="button" className={styles.stripNew} aria-label="New chat" title="New chat" onClick={onNew}>
          <Icon name="plus" size={16} />
        </button>
        {needs > 0 && (
          <button type="button" className={styles.stripNeeds} aria-label={`${needs} ${needs === 1 ? "chat needs" : "chats need"} you. Show the chats`} onClick={onToggle}>
            {needs}
          </button>
        )}
      </aside>
    );
  }

  return (
    <aside className={styles.rail} aria-label="Chats">
      <div className={styles.head}>
        <InkPill icon="plus" onClick={onNew}>
          New chat
        </InkPill>
        <span className={styles.count} aria-live="polite">
          {chats.length > 0 ? `${chats.length} ${chats.length === 1 ? "CHAT" : "CHATS"}` : ""}
        </span>
        <button type="button" className={styles.fold} aria-label="Fold the chats away" aria-expanded={true} aria-keyshortcuts="[" title="Fold the chats away  [" onClick={onToggle}>
          <FoldGlyph open={true} />
        </button>
      </div>

      <div className={styles.searchRow}>
        <div className={styles.pill}>
          <svg className={styles.lens} width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden="true">
            <circle cx="7" cy="7" r="4.5" />
            <path d="m10.5 10.5 3 3" />
          </svg>
          <input
            ref={searchRef}
            className={styles.input}
            type="search"
            value={query}
            placeholder="Search chats"
            aria-label="Search chats"
            aria-keyshortcuts="/"
            autoComplete="off"
            spellCheck={false}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && query) {
                e.preventDefault();
                e.stopPropagation();
                setQuery("");
              } else if (e.key === "ArrowDown") {
                e.preventDefault();
                rows()[0]?.focus();
              }
            }}
          />
          {query ? (
            <button type="button" className={styles.clearText} aria-label="Clear search" onClick={() => setQuery("")}>
              <Icon name="cross" size={13} />
            </button>
          ) : (
            <kbd className={styles.slash} aria-hidden="true">
              /
            </kbd>
          )}
        </div>
      </div>

      <div className={styles.list}>
        {down && chats.length === 0 ? (
          <div className={styles.state}>
            <p className={styles.stateWord}>{down}</p>
          </div>
        ) : loading ? (
          <div className={styles.state} aria-busy="true">
            <p className={styles.stateWord}>LOADING</p>
          </div>
        ) : failed ? (
          <div className={styles.state}>
            <p className={styles.stateWord}>COULD NOT LOAD</p>
            <p className={styles.stateLine}>{failed}</p>
          </div>
        ) : chats.length === 0 ? (
          <div className={styles.state}>
            <p className={styles.stateWord}>NO CHATS YET</p>
            <p className={styles.stateLine}>New chat starts one.</p>
          </div>
        ) : shown.length === 0 ? (
          <div className={styles.state}>
            <p className={styles.stateWord}>NO CHATS MATCH</p>
            <button type="button" className={styles.stateButton} onClick={() => setQuery("")}>
              Clear
            </button>
          </div>
        ) : (
          <ul ref={listRef} className={styles.rows} aria-label="Chats, newest first" onKeyDown={onListKey}>
            {shown.map((c) =>
              confirm.asking === c.id ? (
                <RemoveRow key={c.id} chat={c} confirm={confirm} open={c.id === openId} />
              ) : (
                <ChatRow
                  key={c.id}
                  chat={c}
                  now={now}
                  open={c.id === openId}
                  renaming={renaming === c.id}
                  onRename={() => setRenaming(c.id)}
                  onRenamed={() => setRenaming(null)}
                  confirm={confirm}
                />
              ),
            )}
          </ul>
        )}
      </div>
    </aside>
  );
}

/* ------------------------------------------------------------------ */
/* A row                                                              */
/* ------------------------------------------------------------------ */

function ChatRow({
  chat,
  now,
  open,
  renaming,
  onRename,
  onRenamed,
  confirm,
}: {
  chat: Chat;
  now: number;
  open: boolean;
  renaming: boolean;
  onRename: () => void;
  onRenamed: () => void;
  confirm: ConfirmApi;
}) {
  const state = rowState(chat);
  const title = titleLine(chat);
  const folder = folderName(chat.cwd);
  const age = ago(chat.updated, now);
  const stateWord = state === "running" ? "The agent is working" : state === "needs" ? "Needs you" : state === "locked" ? "In terminal" : "";

  const go = (e: MouseEvent<HTMLAnchorElement>) => {
    e.preventDefault();
    navigate({ view: "chat", chatId: chat.id }, open ? "replace" : "push");
  };

  return (
    <li className={styles.row} data-open={open || undefined} data-state={state}>
      {renaming ? (
        <RenameField chat={chat} onDone={onRenamed} />
      ) : (
        <a
          href={hrefOf({ view: "chat", chatId: chat.id })}
          className={styles.main}
          data-row={chat.id}
          aria-current={open ? "page" : undefined}
          aria-label={`${title}, ${folder}, ${AGENT_SHORT[chat.agent]}, ${age === "now" ? "now" : `${age} ago`}${stateWord ? `, ${stateWord}` : ""}`}
          aria-keyshortcuts="F2 Delete"
          onClick={go}
          onDoubleClick={(e) => {
            e.preventDefault();
            onRename();
          }}
          {...confirm.trigger(chat.id)}
        >
          <span className={styles.title}>{title}</span>
          <span className={styles.sub}>
            <span className={styles.folder}>{folder}</span>
            <span className={styles.agent}>{AGENT_SHORT[chat.agent].toUpperCase()}</span>
          </span>
          <span className={styles.end}>
            <span className={styles.age}>{age.toUpperCase()}</span>
            {state === "running" && <span className={styles.dot} aria-hidden="true" />}
            {state === "needs" && <span className={styles.needs}>NEEDS YOU</span>}
            {state === "locked" && <span className={styles.locked}>IN TERMINAL</span>}
          </span>
        </a>
      )}
      {!renaming && (
        <span className={styles.actions}>
          <button type="button" className={styles.act} aria-label={`Rename ${title}`} onClick={onRename}>
            <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M10.5 2.75 13.25 5.5 5.5 13.25H2.75V10.5z" />
            </svg>
          </button>
          <button type="button" className={styles.act} aria-label={`Remove ${title}`} onClick={() => confirm.ask(chat.id)}>
            <Icon name="cross" size={12} />
          </button>
        </span>
      )}
    </li>
  );
}

function RenameField({ chat, onDone }: { chat: Chat; onDone: () => void }) {
  const [draft, setDraft] = useState(titleLine(chat));
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const done = useRef(false);
  const commit = () => {
    if (done.current || busy) return;
    const next = draft.trim();
    if (!next || next === chat.title) {
      done.current = true;
      onDone();
      return;
    }
    setBusy(true);
    renameChat(chat.id, next).then(
      () => {
        done.current = true;
        onDone();
        requestAnimationFrame(() => document.querySelector<HTMLElement>(`a[data-row="${CSS.escape(chat.id)}"]`)?.focus());
      },
      (e) => {
        setBusy(false);
        setError(asHostError(e).message);
      },
    );
  };
  return (
    <span className={styles.rename}>
      <input
        className={styles.renameInput}
        value={draft}
        autoFocus
        maxLength={120}
        aria-label="Chat name"
        disabled={busy}
        onFocus={(e) => e.currentTarget.setSelectionRange(0, e.currentTarget.value.length, "backward")}
        onChange={(e) => {
          setDraft(e.target.value);
          setError(null);
        }}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            commit();
          } else if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            done.current = true;
            onDone();
            requestAnimationFrame(() => document.querySelector<HTMLElement>(`a[data-row="${CSS.escape(chat.id)}"]`)?.focus());
          }
        }}
      />
      <span className={styles.renameHint}>{error ?? "ENTER KEEPS · ESC DROPS"}</span>
    </span>
  );
}

function RemoveRow({ chat, confirm, open }: { chat: Chat; confirm: ConfirmApi; open: boolean }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const remove = () => {
    if (busy) return;
    setBusy(true);
    removeChat(chat.id).then(
      () => {
        confirm.cancel();
        if (open) navigate({ view: "chat", chatId: null }, "replace");
      },
      (e) => {
        setBusy(false);
        setError(asHostError(e).message);
      },
    );
  };
  return (
    <li className={cx(styles.row, styles.asking)} data-open={open || undefined}>
      <span className={styles.ask} aria-label={`Remove ${titleLine(chat)}?`} {...confirm.group}>
        <span className={styles.askWord}>Remove this chat?</span>
        <span className={styles.askNote}>{error ?? "THE AGENT KEEPS ITS OWN COPY"}</span>
        <span className={styles.askButtons}>
          <button type="button" className={styles.askYes} onClick={remove} aria-busy={busy || undefined}>
            Remove
          </button>
          <button type="button" className={styles.askNo} {...confirm.safe(chat.id)} onClick={confirm.cancel}>
            Cancel
          </button>
        </span>
      </span>
    </li>
  );
}

/** The fold control's glyph: a panel edge with a chevron (in or out). */
function FoldGlyph({ open }: { open: boolean }) {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="1.75" y="2.75" width="12.5" height="10.5" rx="2" />
      <path d="M5.75 2.75v10.5" />
      <path d={open ? "M10.75 6 8.75 8l2 2" : "M8.75 6l2 2-2 2"} />
    </svg>
  );
}
