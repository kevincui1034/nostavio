// A small popover by a control (round 5 addendum, area G): the agent-and-model menu, what the
// preset means, the chat's `⋯` menu. Under its trigger, or over it (`side="above"`, the
// composer's controls). Glass paper, anchored under its trigger (the caller's wrapper is
// `position: relative`). Opening moves focus in (the checked item, else the first control); Esc
// or a click outside closes it and focus returns to the trigger. A `menu` moves with ↑/↓, Home,
// End.

import { useEffect, useRef, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { cx } from "../theme/parts";
import styles from "./popover.module.css";

const FOCUSABLE = 'button:not(:disabled), [href], input:not(:disabled), [tabindex]:not([tabindex="-1"])';

export function Popover({
  open,
  onClose,
  triggerRef,
  label,
  role = "dialog",
  align = "start",
  side = "below",
  className,
  children,
}: {
  open: boolean;
  onClose: () => void;
  triggerRef: RefObject<HTMLElement | null>;
  label: string;
  role?: "dialog" | "menu";
  align?: "start" | "end";
  /** Under the trigger (the default), or over it (the composer's controls). */
  side?: "below" | "above";
  className?: string;
  children: ReactNode;
}) {
  const panelRef = useRef<HTMLDivElement>(null);
  const closeRef = useRef(onClose);
  useEffect(() => {
    closeRef.current = onClose;
  });

  useEffect(() => {
    if (!open) return;
    const panel = panelRef.current;
    const first = panel?.querySelector<HTMLElement>('[aria-checked="true"]') ?? panel?.querySelector<HTMLElement>(FOCUSABLE);
    first?.focus();
    const onDown = (e: PointerEvent) => {
      const t = e.target as Node;
      if (panelRef.current?.contains(t) || triggerRef.current?.contains(t)) return;
      closeRef.current();
    };
    document.addEventListener("pointerdown", onDown);
    return () => document.removeEventListener("pointerdown", onDown);
  }, [open, triggerRef]);

  if (!open) return null;

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
      triggerRef.current?.focus();
      return;
    }
    if (e.key === "Tab" && role === "menu") {
      // A menu is left with Tab: it closes, focus goes on from the trigger.
      onClose();
      return;
    }
    if (role !== "menu" || !["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
    const items = [...(panelRef.current?.querySelectorAll<HTMLElement>('[role^="menuitem"]:not(:disabled)') ?? [])];
    if (items.length === 0) return;
    e.preventDefault();
    const at = items.indexOf(document.activeElement as HTMLElement);
    const next = e.key === "Home" ? 0 : e.key === "End" ? items.length - 1 : e.key === "ArrowDown" ? (at + 1) % items.length : (at - 1 + items.length) % items.length;
    items[next].focus();
  };

  return (
    <div ref={panelRef} className={cx(styles.panel, className)} data-align={align} data-side={side} role={role} aria-label={label} onKeyDown={onKeyDown}>
      {children}
    </div>
  );
}

/** One choice in a menu (a radio item: the model). */
export function MenuChoice({ checked, onPick, children, note, disabled }: { checked: boolean; onPick: () => void; children: ReactNode; note?: ReactNode; disabled?: boolean }) {
  return (
    <button type="button" role="menuitemradio" aria-checked={checked} className={styles.choice} tabIndex={checked ? 0 : -1} disabled={disabled} onClick={onPick}>
      <span className={styles.tick} aria-hidden="true">
        {checked && (
          <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
            <path d="M3.25 8.4 6.5 11.5l6.25-7" />
          </svg>
        )}
      </span>
      <span className={styles.choiceWords}>{children}</span>
      {note && <span className={styles.choiceNote}>{note}</span>}
    </button>
  );
}

/** An action in a menu (`Switch agent…`). */
export function MenuAction({ onPick, children, disabled }: { onPick: () => void; children: ReactNode; disabled?: boolean }) {
  return (
    <button type="button" role="menuitem" className={cx(styles.choice, styles.action)} tabIndex={-1} disabled={disabled} onClick={onPick}>
      <span className={styles.tick} aria-hidden="true" />
      <span className={styles.choiceWords}>{children}</span>
    </button>
  );
}
