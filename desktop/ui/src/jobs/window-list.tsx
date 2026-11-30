// The windowed list (spec §6.2; no dependency): fixed 64px rows placed by `transform` inside a
// sizer as tall as every row, only the rows in view plus six each side mounted (window-math.ts).
// Listbox semantics: the list itself holds focus and points at its active row
// (`aria-activedescendant`), so focus survives rows being recycled; each option carries
// `aria-setsize` and `aria-posinset`. ↑/↓, Page Up/Down, Home/End move; Enter opens; other keys
// go to `onKey` (`s` saves, `h` hides). Rows are keyed by their slot in the window, so a row
// scrolled away is reused for the one scrolled in, and a row whose item, state and place did not
// change does not render again. The view re-renders only when the window moves by a whole row.

import { memo, useCallback, useEffect, useId, useImperativeHandle, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode, type Ref } from "react";
import { cx } from "../theme/parts";
import { OVERSCAN, ROW_H, moveActive, revealTop, windowRange, type NavKey, type Range } from "./window-math";
import styles from "./window-list.module.css";

export type WindowListHandle = {
  /** Make row `i` active, scroll it into view and focus the list. */
  focusRow: (i: number) => void;
  /** Scroll so row `i` is in view (no focus change). */
  reveal: (i: number) => void;
  /** The list's scroll box (measurements). */
  scroller: () => HTMLDivElement | null;
};

export type WindowListProps<T> = {
  total: number;
  /** The listbox's accessible name. */
  label: string;
  /** The item at row `i`, or null while it loads. */
  itemAt: (i: number) => T | null;
  /** Row content for an item (null: the loading skeleton). Keep it stable. */
  renderItem: (item: T | null) => ReactNode;
  /** An option's accessible name. Keep it stable. */
  labelOf: (item: T | null) => string;
  /** The open row (`aria-selected`), or -1. */
  selected: number;
  /** A new query: back to the top. */
  resetKey: string;
  /** Where the list starts when it mounts (px; round 4 correction: the page keeps its scroll). */
  startTop?: number;
  /** The scroll position after each scroll (once per frame). */
  onScrollTop?: (top: number) => void;
  onRange: (range: Range) => void;
  onOpen: (i: number) => void;
  /** Keys the list does not use itself, with the active row. */
  onKey?: (event: KeyboardEvent<HTMLDivElement>, active: number) => void;
  /** Rows marked stale render dimmed while they refetch. */
  isStale?: (i: number) => boolean;
  ref?: Ref<WindowListHandle>;
  className?: string;
};

const NAV = new Set<string>(["ArrowDown", "ArrowUp", "PageDown", "PageUp", "Home", "End"]);

type RowProps = {
  i: number;
  id: string;
  total: number;
  active: boolean;
  selected: boolean;
  stale: boolean;
  item: unknown;
  render: (item: never) => ReactNode;
  labelOf: (item: never) => string;
  onPick: (i: number) => void;
};

const Row = memo(function Row({ i, id, total, active, selected, stale, item, render, labelOf, onPick }: RowProps) {
  return (
    <div
      id={id}
      role="option"
      aria-setsize={total}
      aria-posinset={i + 1}
      aria-selected={selected}
      aria-label={labelOf(item as never)}
      data-row-index={i}
      data-active={active ? "" : undefined}
      data-stale={stale ? "" : undefined}
      className={styles.row}
      style={{ transform: `translate3d(0, ${i * ROW_H}px, 0)` }}
      onClick={() => onPick(i)}
    >
      {render(item as never)}
    </div>
  );
});

export function WindowList<T>({ total, label, itemAt, renderItem, labelOf, selected, resetKey, startTop = 0, onScrollTop, onRange, onOpen, onKey, isStale, ref, className }: WindowListProps<T>) {
  const uid = useId().replace(/:/g, "");
  const scrollRef = useRef<HTMLDivElement>(null);
  const [topRow, setTopRow] = useState(() => Math.floor(Math.max(0, startTop) / ROW_H));
  /** The query the scroll was placed for: the mount starts where the page left it, a later new query at the top. */
  const placed = useRef<string | null>(null);
  const [viewport, setViewport] = useState(0);
  const [active, setActive] = useState(-1);
  const [focused, setFocused] = useState(false);
  const frame = useRef(0);

  // A new query starts at the top with nothing active.
  const [seenReset, setSeenReset] = useState(resetKey);
  if (seenReset !== resetKey) {
    setSeenReset(resetKey);
    setActive(-1);
    setTopRow(0);
  }
  useLayoutEffect(() => {
    // StrictMode runs this twice on mount: the second run finds it placed.
    if (placed.current === resetKey) return;
    const first = placed.current === null;
    placed.current = resetKey;
    const el = scrollRef.current;
    const top = first ? Math.min(Math.max(0, startTop), Math.max(0, total * ROW_H - (el?.clientHeight ?? 0))) : 0;
    // The scroll event that follows moves the window (`topRow` already starts from `startTop`).
    el?.scrollTo({ top });
    // Only a new query moves the list; `startTop` and `total` are read at that moment.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [resetKey]);

  const range = windowRange(topRow * ROW_H, viewport, total);
  const clampedActive = active >= total ? total - 1 : active;

  useEffect(() => {
    onRange(range);
    // The range's ends are what matter.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [range.first, range.last, onRange]);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const observer = new ResizeObserver(() => setViewport(el.clientHeight));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  useEffect(() => () => cancelAnimationFrame(frame.current), []);

  const onScroll = () => {
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      const el = scrollRef.current;
      if (!el) return;
      setTopRow(Math.floor(el.scrollTop / ROW_H));
      onScrollTop?.(el.scrollTop);
    });
  };

  const reveal = useCallback((i: number) => {
    const el = scrollRef.current;
    if (!el || i < 0) return;
    const top = revealTop(i, el.scrollTop, el.clientHeight);
    if (top !== null) {
      el.scrollTop = top;
      setTopRow(Math.floor(top / ROW_H));
    }
  }, []);

  useImperativeHandle(
    ref,
    () => ({
      focusRow: (i: number) => {
        setActive(i);
        reveal(i);
        scrollRef.current?.focus({ preventScroll: true });
      },
      reveal,
      scroller: () => scrollRef.current,
    }),
    [reveal],
  );

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    if (NAV.has(event.key)) {
      event.preventDefault();
      const next = moveActive(clampedActive, event.key as NavKey, total, viewport);
      setActive(next);
      reveal(next);
      return;
    }
    if (event.key === "Enter" && clampedActive >= 0) {
      event.preventDefault();
      onOpen(clampedActive);
      return;
    }
    onKey?.(event, clampedActive);
  };

  const pick = useCallback(
    (i: number) => {
      setActive(i);
      onOpen(i);
    },
    [onOpen],
  );

  // Slots: a window of `span` rows reuses `span` keys, so a row leaving at one edge is the row
  // arriving at the other (an update, not an unmount and a mount).
  const span = Math.max(1, Math.ceil(viewport / ROW_H) + 2 * OVERSCAN + 2);
  const rows: ReactNode[] = [];
  for (let i = range.first; i <= range.last && total > 0; i++) {
    rows.push(
      <Row
        key={i % span}
        i={i}
        id={`${uid}-r${i}`}
        total={total}
        active={i === clampedActive}
        selected={i === selected}
        stale={isStale?.(i) ?? false}
        item={itemAt(i)}
        render={renderItem}
        labelOf={labelOf}
        onPick={pick}
      />,
    );
  }

  return (
    <div
      ref={scrollRef}
      className={cx(styles.scroller, className)}
      role="listbox"
      aria-label={label}
      aria-activedescendant={clampedActive >= range.first && clampedActive <= range.last && clampedActive >= 0 ? `${uid}-r${clampedActive}` : undefined}
      tabIndex={0}
      data-focus={focused ? "" : undefined}
      onScroll={onScroll}
      onKeyDown={onKeyDown}
      onFocus={(event) => {
        if (event.target !== event.currentTarget) return;
        setFocused(true);
        if (active < 0 && total > 0) setActive(selected >= 0 ? selected : Math.min(total - 1, Math.max(range.first, topRow)));
      }}
      onBlur={() => setFocused(false)}
    >
      <div className={styles.sizer} style={{ height: total * ROW_H }}>
        {rows}
      </div>
    </div>
  );
}
