// The agent's part of one turn (the chat's second layout pass; grouping in turns.ts). Top to
// bottom: the work summary (`Worked for 15s ›`; while running `Working · 12s` with the latest
// step's line live under it; `Waiting for you` while a card waits), folded to one line of what it
// did (`Ran 1 command and read 3 files ✓`) or unfolded to the steps themselves (the tool notes,
// each opening to its output as before, settled cards, text written between them); a waiting
// permission card where it was raised; the reply (plain text); a failed turn's note; then the
// actions row: `Copy` (the reply as Markdown), `Retry` (the last turn only), `Jump to the start of
// this reply`, the time, and on hover or focus the turn's time taken and tokens.

import { memo, useMemo, useRef, useState, type RefObject } from "react";
import type { ChatItem, ChatItemBody } from "../host/gen";
import { secondsBetween, useNow } from "../host/time";
import { copyText } from "../terminals/clipboard";
import { prefersReducedMotion } from "../theme/motion";
import { Icon } from "../theme/parts";
import { footerLine } from "./items";
import { AssistantMessage, FailedNote, PermissionCard, ToolCard } from "./item-views";
import { clockTime, hasSummary, latestStep, replyText, splitTurn, stepsSentence, summaryLine, turnState, type TurnBlock } from "./turns";
import styles from "./turn-view.module.css";

type Body<K extends ChatItemBody["kind"]> = Extract<ChatItemBody, { kind: K }>;

export type TurnViewProps = {
  block: TurnBlock;
  chatId: string;
  offline: boolean;
  agentWord: string;
  cards: boolean;
  /** The chat's latest turn while the chat runs. */
  live: boolean;
  /** When the user's message of this turn was sent (the running clock). */
  startedAt: string | null;
  expanded: boolean;
  onToggle: (blockId: string) => void;
  /** `Retry` is offered (the last turn, nothing running). */
  retry: boolean;
  onRetry: ((turn: number) => void) | null;
};

export const TurnView = memo(function TurnView({ block, chatId, offline, agentWord, cards, live, startedAt, expanded, onToggle, retry, onRetry }: TurnViewProps) {
  const rootRef = useRef<HTMLDivElement>(null);
  const parts = useMemo(() => splitTurn(block.items, cards), [block.items, cards]);
  const state = turnState(parts, live);
  const summary = hasSummary(parts, state);
  const foldable = parts.steps.length > 0;
  const finished = !live && state !== "waiting";

  const step = (i: ChatItem) => {
    const b = i.body;
    if (b.kind === "tool") return <ToolCard key={i.id} body={b} />;
    if (b.kind === "permission") return <PermissionCard key={i.id} chatId={chatId} item={i as ChatItem & { body: Body<"permission"> }} offline={offline} agentWord={agentWord} cards={cards} />;
    if (b.kind === "assistant") return <AssistantMessage key={i.id} id={i.id} body={b} />;
    return null;
  };

  return (
    <div ref={rootRef} className={styles.turn} data-state={state} tabIndex={-1}>
      {summary && (
        <div className={styles.summary}>
          <button
            type="button"
            className={styles.summaryButton}
            aria-expanded={foldable ? expanded : undefined}
            aria-controls={foldable ? `${block.id}-steps` : undefined}
            disabled={!foldable}
            onClick={() => onToggle(block.id)}
          >
            {state === "running" ? <RunningWords startedAt={startedAt} /> : <span>{summaryLine(state, parts.end?.body.ms ?? 0, 0)}</span>}
            {foldable && <Chevron />}
          </button>
          {!expanded && <FoldedLine parts={parts} running={state === "running"} cards={cards} />}
        </div>
      )}
      {expanded && foldable && (
        <div id={`${block.id}-steps`} className={styles.steps}>
          {parts.steps.map(step)}
        </div>
      )}
      {parts.tail.map(step)}
      {parts.end?.body.status === "failed" && <FailedNote body={parts.end.body} />}
      {finished && <Actions parts={parts} rootRef={rootRef} retry={retry && onRetry ? () => onRetry(block.turn) : null} failed={state === "failed"} at={parts.end?.at ?? block.items[block.items.length - 1].at} />}
    </div>
  );
});

/** `Working · 12s`, ticking once a second. */
function RunningWords({ startedAt }: { startedAt: string | null }) {
  const now = useNow(1000);
  const ms = startedAt ? secondsBetween(startedAt, now) * 1000 : 0;
  return <span role="status">{summaryLine("running", 0, ms)}</span>;
}

/** The turn before the agent's first item arrived: `Working · 2s` alone. */
export function PendingTurn({ startedAt }: { startedAt: string | null }) {
  return (
    <div className={styles.turn} data-state="running">
      <div className={styles.summary}>
        <span className={styles.summaryButton}>
          <RunningWords startedAt={startedAt} />
        </span>
      </div>
    </div>
  );
}

/** Folded: the latest step live while running, else what the steps did in one line. */
function FoldedLine({ parts, running, cards }: { parts: ReturnType<typeof splitTurn>; running: boolean; cards: boolean }) {
  if (running) {
    const last = latestStep(parts);
    return last && last.body.kind === "tool" ? (
      <div className={styles.live}>
        <ToolCard body={last.body} />
      </div>
    ) : null;
  }
  if (parts.steps.length === 0) return null;
  const { text, clean } = stepsSentence(parts.steps, cards);
  if (!text) return null;
  return (
    <p className={styles.sentence}>
      <svg className={styles.wrench} width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <path d="M9.9 2.6a3.4 3.4 0 0 0-4 4.4L2.6 10.3a1.5 1.5 0 0 0 2.1 2.1l3.3-3.3a3.4 3.4 0 0 0 4.4-4l-2 2-2-.6-.6-2z" />
      </svg>
      <span>{text}</span>
      {clean ? (
        <svg className={styles.tick} width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-label="All done" role="img">
          <path d="M3.25 8.4 6.5 11.5l6.25-7" />
        </svg>
      ) : (
        <svg className={styles.tick} width="13" height="13" viewBox="0 0 14 14" fill="none" aria-hidden="true">
          <circle cx="7" cy="7" r="5.5" stroke="currentColor" strokeWidth="1.2" strokeDasharray="2 2.2" />
          <path d="M5 5l4 4M9 5 5 9" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
        </svg>
      )}
    </p>
  );
}

function Chevron() {
  return (
    <svg className={styles.chev} width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M6.25 4 10.25 8l-4 4" />
    </svg>
  );
}

/* ------------------------------------------------------------------ */
/* The actions row                                                    */
/* ------------------------------------------------------------------ */

function Actions({
  parts,
  rootRef,
  retry,
  failed,
  at,
}: {
  parts: ReturnType<typeof splitTurn>;
  rootRef: RefObject<HTMLDivElement | null>;
  retry: (() => void) | null;
  failed: boolean;
  at: string;
}) {
  const [copied, setCopied] = useState<"ok" | "failed" | null>(null);
  const timer = useRef(0);
  const text = replyText(parts);
  const time = clockTime(at);
  const details = parts.end ? footerLine(parts.end.body) : null;

  const copy = () => {
    void copyText(text).then((ok) => {
      setCopied(ok ? "ok" : "failed");
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setCopied(null), 1600);
    });
  };

  const jump = () => {
    const el = rootRef.current;
    const box = el?.closest<HTMLElement>('[role="log"]');
    if (!el || !box) return;
    const top = box.scrollTop + el.getBoundingClientRect().top - box.getBoundingClientRect().top - 12;
    box.scrollTo({ top, behavior: prefersReducedMotion() ? "auto" : "smooth" });
    el.focus({ preventScroll: true });
  };

  return (
    <div className={styles.actions}>
      {text && (
        <button type="button" className={styles.act} aria-label="Copy" title="Copy" onClick={copy}>
          {copied === "ok" ? <Icon name="check" size={14} /> : <Icon name="copy" size={14} />}
        </button>
      )}
      {retry && (
        <button type="button" className={styles.act} aria-label={failed ? "Try again" : "Retry"} title={failed ? "Try again" : "Retry"} onClick={retry}>
          <Icon name="rotate" size={14} />
        </button>
      )}
      <button type="button" className={styles.act} aria-label="Jump to the start of this reply" title="Jump to the start of this reply" onClick={jump}>
        <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <path d="M8 13.5V3M3.75 7.25 8 3l4.25 4.25" />
        </svg>
      </button>
      {time && (
        <time className={styles.time} dateTime={at}>
          {time}
        </time>
      )}
      {details && <span className={styles.details}>{details}</span>}
      <span className={styles.copied} aria-live="polite">
        {copied === "ok" ? "COPIED" : copied === "failed" ? "NOT COPIED" : ""}
      </span>
    </div>
  );
}
