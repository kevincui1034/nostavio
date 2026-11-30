// The conversation's log (round 5, area G): `role="log"`, windowed so a long chat stays fast.
// The items are grouped into blocks (turns.ts: the user's message, a divider, or the agent's part
// of one turn, shown by turn-view.tsx). Only the blocks within `OVERSCAN_PX` of the viewport are
// mounted; the rest are two spacers whose heights come from each block's measured height
// (estimated until it was first mounted). The view
// stays pinned to the bottom while the user has not scrolled up; scrolled up, new content shows
// the `NEW ↓` chip instead of moving the view. Items above the viewport that change height are
// kept in place by the browser's scroll anchoring (normal flow, no absolute placement).

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { ChatItem, ChatState } from "../host/gen";
import { prefersReducedMotion } from "../theme/motion";
import { flushSync } from "react-dom";
import { useChatItems } from "../host/store";
import { perfEnd, perfStart, useFrameValue } from "./frame";
import { ItemView } from "./item-views";
import { streaming } from "./items";
import { atBottom, offsetsOf, windowOf } from "./log-window";
import { PendingTurn, TurnView } from "./turn-view";
import { canRetry, estimateBlock, groupTurns, type Block } from "./turns";
import styles from "./log.module.css";

const NO_ITEMS: readonly ChatItem[] = [];

/** Each chat's last blocks, so a regrouping keeps the unchanged blocks' identity (turns.ts). */
const lastBlocks = new Map<string, Block[]>();
/** Each chat's unfolded turns, for the life of the window (a turn scrolled away and back stays open). */
const unfolded = new Map<string, ReadonlySet<string>>();
const NONE: ReadonlySet<string> = new Set();

export function Log({
  chatId,
  offline,
  onRetry,
  chatState,
  pinSignal,
  label,
  agentWord,
  cards,
}: {
  chatId: string;
  offline: boolean;
  /** `Retry` on the last turn: resend its message. */
  onRetry: ((turn: number) => void) | null;
  /** The chat's state: while it runs, its latest turn is live. */
  chatState: ChatState["kind"];
  /** Changes when the user sends: the view goes back to the bottom and stays there. */
  pinSignal: number;
  label: string;
  /** The chat's agent in caps (a permission card's head). */
  agentWord: string;
  /** The chat's agent raises permission cards here (`caps.permissionCards`). */
  cards: boolean;
}) {
  // The items, redrawn at most once a frame however often they arrive.
  const items = useFrameValue(useChatItems(chatId) ?? NO_ITEMS);
  const scrollRef = useRef<HTMLDivElement>(null);
  /** Heights measured so far (what the ResizeObserver compares against). */
  const known = useRef(new Map<string, number>());
  /** The same, as rendered: replaced at most once a frame. */
  const [heights, setHeights] = useState<ReadonlyMap<string, number>>(() => new Map());
  const observer = useRef<ResizeObserver | null>(null);
  const [view, setView] = useState({ top: 0, height: 800, width: 680 });
  const [pinned, setPinned] = useState(true);
  const [fresh, setFresh] = useState(false);
  const scrollFrame = useRef(0);
  const measureFrame = useRef(0);
  const pinnedRef = useRef(true);

  const running = chatState === "running" || chatState === "needsYou";

  // The blocks (a block whose items did not change keeps its identity, so its view skips the frame).
  const blocks = useMemo(() => {
    const next = groupTurns(items, lastBlocks.get(chatId));
    lastBlocks.set(chatId, next);
    return next;
  }, [items, chatId]);
  const [open, setOpen] = useState<ReadonlySet<string>>(() => unfolded.get(chatId) ?? NONE);
  const toggle = useCallback(
    (id: string) =>
      setOpen((was) => {
        const next = new Set(was);
        if (!next.delete(id)) next.add(id);
        unfolded.set(chatId, next);
        return next;
      }),
    [chatId],
  );

  // Heights: measured when mounted, estimated before.
  const offsets = useMemo(
    () => offsetsOf(blocks.length, (i) => heights.get(blocks[i].id) ?? estimateBlock(blocks[i], view.width, open.has(blocks[i].id), cards)),
    [blocks, heights, view.width, open, cards],
  );
  const total = offsets[blocks.length];
  const top = pinned ? Math.max(0, total - view.height) : view.top;
  const range = windowOf(offsets, top, view.height);
  const padTop = blocks.length ? offsets[range.first] : 0;
  const padBottom = blocks.length ? total - offsets[range.last + 1] : 0;

  const stick = useCallback(() => {
    const el = scrollRef.current;
    if (el && pinnedRef.current) el.scrollTop = el.scrollHeight;
  }, []);

  // One observer for every mounted item (made on first use: item refs attach before effects
  // run). A changed height re-windows once per frame; a pinned view follows the bottom.
  const observerOf = useCallback(() => {
    if (observer.current) return observer.current;
    observer.current = new ResizeObserver((entries) => {
      let changed = false;
      for (const e of entries) {
        const id = (e.target as HTMLElement).dataset.item;
        if (!id) continue;
        const h = e.borderBoxSize?.[0]?.blockSize ?? (e.target as HTMLElement).offsetHeight;
        if (h > 0 && known.current.get(id) !== h) {
          known.current.set(id, h);
          changed = true;
        }
      }
      stick();
      if (changed && !measureFrame.current) {
        measureFrame.current = requestAnimationFrame(() => {
          measureFrame.current = 0;
          perfStart();
          flushSync(() => setHeights(new Map(known.current)));
          perfEnd(() => scrollRef.current?.scrollHeight);
        });
      }
    });
    return observer.current;
  }, [stick]);

  // The scroll box: its size sets the window.
  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const box = new ResizeObserver(() => {
      setView((v) => (v.height === el.clientHeight && v.width === el.clientWidth ? v : { ...v, height: el.clientHeight, width: el.clientWidth }));
      stick();
    });
    box.observe(el);
    return () => {
      box.disconnect();
      observer.current?.disconnect();
      observer.current = null;
      cancelAnimationFrame(measureFrame.current);
      cancelAnimationFrame(scrollFrame.current);
    };
  }, [stick]);

  const measure = useCallback(
    (node: HTMLDivElement | null) => {
      if (!node) return;
      const ro = observerOf();
      ro.observe(node);
      return () => ro.unobserve(node);
    },
    [observerOf],
  );

  // After each commit: a pinned view goes to the bottom; scrolled up, new content raises `NEW`.
  const lastSig = useRef("");
  useLayoutEffect(() => {
    const el = scrollRef.current;
    const last = items[items.length - 1];
    const sig = `${items.length}|${last?.id ?? ""}|${last && last.body.kind === "assistant" ? last.body.text.length : ""}`;
    const grew = lastSig.current !== "" && sig !== lastSig.current;
    lastSig.current = sig;
    if (!el) return;
    if (pinnedRef.current) el.scrollTop = el.scrollHeight;
    else if (grew) setFresh(true);
    // The frame's chat work ends here (while measuring, the probe forces its layout to time it).
    perfEnd(() => el.scrollHeight);
  }, [items]);

  // A send: back to the bottom.
  const [seenPin, setSeenPin] = useState(pinSignal);
  if (seenPin !== pinSignal) {
    setSeenPin(pinSignal);
    setPinned(true);
    setFresh(false);
  }
  useLayoutEffect(() => {
    pinnedRef.current = true;
    const el = scrollRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [pinSignal]);

  const onScroll = () => {
    const el = scrollRef.current;
    if (!el) return;
    const bottom = atBottom(el.scrollTop, el.clientHeight, el.scrollHeight);
    if (bottom !== pinnedRef.current) {
      pinnedRef.current = bottom;
      setPinned(bottom);
      if (bottom) setFresh(false);
      // Leaving the bottom: the window follows the scroll from where it is now (not a stale top).
      else {
        const t = el.scrollTop;
        setView((v) => ({ ...v, top: t }));
      }
    }
    // Pinned, the window is worked out from the bottom: the scroll position is not needed.
    if (bottom || scrollFrame.current) return;
    scrollFrame.current = requestAnimationFrame(() => {
      scrollFrame.current = 0;
      const t = scrollRef.current?.scrollTop ?? 0;
      perfStart();
      flushSync(() => setView((v) => (Math.abs(v.top - t) < 1 ? v : { ...v, top: t })));
      perfEnd(() => scrollRef.current?.scrollHeight);
    });
  };

  const toBottom = () => {
    const el = scrollRef.current;
    if (!el) return;
    pinnedRef.current = true;
    setPinned(true);
    setFresh(false);
    el.scrollTo({ top: el.scrollHeight, behavior: prefersReducedMotion() ? "auto" : "smooth" });
  };

  const rows: ReactNode[] = [];
  const lastIndex = blocks.length - 1;
  for (let i = range.first; i <= range.last && i < blocks.length; i++) {
    const block = blocks[i];
    const before = blocks[i - 1];
    rows.push(
      <div key={block.id} ref={measure} data-item={block.id} className={styles.item}>
        {block.kind === "turn" ? (
          <TurnView
            block={block}
            chatId={chatId}
            offline={offline}
            agentWord={agentWord}
            cards={cards}
            live={running && i === lastIndex}
            startedAt={running && i === lastIndex && before?.kind === "user" ? before.item.at : null}
            expanded={open.has(block.id)}
            onToggle={toggle}
            retry={canRetry(block.id, blocks, running)}
            onRetry={onRetry}
          />
        ) : (
          <ItemView item={block.item} chatId={chatId} offline={offline} agentWord={agentWord} cards={cards} />
        )}
      </div>,
    );
  }
  // Sent, and nothing back yet: the turn's `Working` line on its own.
  const last = blocks[lastIndex];
  const after = running && last?.kind === "user" ? <PendingTurn startedAt={last.item.at} /> : null;

  return (
    <div className={styles.wrap}>
      <div
        ref={scrollRef}
        className={styles.scroller}
        role="log"
        aria-live="polite"
        aria-label={label}
        aria-busy={streaming(items) || undefined}
        tabIndex={0}
        onScroll={onScroll}
        data-chat={chatId}
      >
        <div className={styles.column} style={{ paddingTop: padTop, paddingBottom: padBottom }}>
          {rows}
          {range.last >= blocks.length - 1 && after}
        </div>
      </div>
      {fresh && !pinned && (
        <button type="button" className={styles.newChip} onClick={toBottom}>
          NEW
          <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d="M8 2.5v10.5M3.75 9 8 13.25 12.25 9" />
          </svg>
        </button>
      )}
    </div>
  );
}
