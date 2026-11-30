// The sheet's controls in the site's pill language: a segmented pair (one pill, the chosen half
// in ink), small toggle pills, short mono number fields, chips with `×`, and a mono state word
// with its glyph (status is never colour alone).

import { useId, useState, type ReactNode } from "react";
import { Icon, cx } from "../theme/parts";
import type { Parsed } from "./model";
import styles from "./controls.module.css";

/* ------------------------------------------------------------------ */
/* Segmented                                                          */
/* ------------------------------------------------------------------ */

export function Segmented<T extends string>({
  label,
  value,
  options,
  onChange,
  disabled = false,
  wrap = false,
  describedBy,
}: {
  label: string;
  value: T;
  options: { value: T; label: ReactNode; unavailable?: string }[];
  onChange: (v: T) => void;
  disabled?: boolean;
  wrap?: boolean;
  /** The id of a line that describes every option (Settings' `Basic | Advanced` hint). */
  describedBy?: string;
}) {
  return (
    <span className={styles.seg} data-wrap={wrap || undefined} role="group" aria-label={label}>
      {options.map((o) => {
        const on = o.value === value;
        return (
          <button
            key={o.value}
            type="button"
            className={cx(styles.segItem, on && styles.segOn)}
            aria-pressed={on}
            disabled={disabled || Boolean(o.unavailable)}
            title={o.unavailable}
            aria-description={o.unavailable}
            aria-describedby={describedBy}
            onClick={() => {
              if (!on) onChange(o.value);
            }}
          >
            {o.label}
          </button>
        );
      })}
    </span>
  );
}

/* ------------------------------------------------------------------ */
/* Toggle: a small pill switch                                        */
/* ------------------------------------------------------------------ */

export function Toggle({
  label,
  on,
  onChange,
  disabled = false,
  extra,
}: {
  label: string;
  on: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
  /** Extra attributes on the button (a confirm's `trigger`, so focus comes back to it). */
  extra?: Record<string, string>;
}) {
  return (
    <button type="button" role="switch" aria-checked={on} aria-label={label} className={styles.toggle} disabled={disabled} onClick={() => onChange(!on)} {...extra}>
      <span className={styles.toggleWord}>{on ? "ON" : "OFF"}</span>
      <span className={styles.knob} aria-hidden="true" />
    </button>
  );
}

/* ------------------------------------------------------------------ */
/* Toggle chips (work mode)                                           */
/* ------------------------------------------------------------------ */

export function ChipToggles<T extends string>({
  label,
  options,
  selected,
  onToggle,
}: {
  label: string;
  options: { value: T; label: string }[];
  selected: readonly T[];
  onToggle: (v: T) => void;
}) {
  return (
    <span className={styles.chips} role="group" aria-label={label}>
      {options.map((o) => {
        const on = selected.includes(o.value);
        const last = on && selected.length === 1;
        return (
          <button
            key={o.value}
            type="button"
            className={cx(styles.chipToggle, on && styles.chipOn)}
            aria-pressed={on}
            aria-disabled={last || undefined}
            title={last ? "At least one stays on" : undefined}
            onClick={() => {
              if (!last) onToggle(o.value);
            }}
          >
            {on && <Icon name="check" size={12} />}
            {o.label}
          </button>
        );
      })}
    </span>
  );
}

/* ------------------------------------------------------------------ */
/* Chip list with `×` and an inline add                                */
/* ------------------------------------------------------------------ */

export function ChipList({
  label,
  items,
  max,
  placeholder,
  onAdd,
  onRemove,
  maxLength,
}: {
  label: string;
  items: readonly string[];
  max: number;
  placeholder: string;
  onAdd: (v: string) => void;
  onRemove: (v: string) => void;
  /** The longest entry that can be typed. */
  maxLength?: number;
}) {
  const [adding, setAdding] = useState(false);
  const [draft, setDraft] = useState("");
  const commit = () => {
    if (draft.trim()) onAdd(draft);
    setDraft("");
    setAdding(false);
  };
  return (
    <span className={styles.chips} role="group" aria-label={label}>
      {items.map((v) => (
        <span key={v} className={styles.chip}>
          {v}
          <button type="button" className={styles.chipX} aria-label={`Remove ${v}`} onClick={() => onRemove(v)}>
            <Icon name="cross" size={11} />
          </button>
        </span>
      ))}
      {items.length < max &&
        (adding ? (
          <input
            className={styles.chipInput}
            autoFocus
            maxLength={maxLength}
            value={draft}
            placeholder={placeholder}
            aria-label={`Add to ${label.toLowerCase()}`}
            onChange={(e) => setDraft(e.target.value)}
            onBlur={commit}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                commit();
              } else if (e.key === "Escape") {
                e.stopPropagation();
                setDraft("");
                setAdding(false);
              }
            }}
          />
        ) : (
          <button type="button" className={styles.chipAdd} onClick={() => setAdding(true)}>
            <Icon name="plus" size={11} />
            Add
          </button>
        ))}
    </span>
  );
}

/* ------------------------------------------------------------------ */
/* Multi-select chips where none is allowed (levels)                  */
/* ------------------------------------------------------------------ */

export function PickChips<T extends string>({ label, options, selected, onToggle }: { label: string; options: { value: T; label: string }[]; selected: readonly T[]; onToggle: (v: T) => void }) {
  return (
    <span className={styles.chips} role="group" aria-label={label}>
      {options.map((o) => {
        const on = selected.includes(o.value);
        return (
          <button key={o.value} type="button" className={cx(styles.chipToggle, on && styles.chipOn)} aria-pressed={on} onClick={() => onToggle(o.value)}>
            {on && <Icon name="check" size={12} />}
            {o.label}
          </button>
        );
      })}
    </span>
  );
}

/* ------------------------------------------------------------------ */
/* Stepper: − n +                                                      */
/* ------------------------------------------------------------------ */

/**
 * A whole number with `−` and `+` (and the arrow keys); typed values commit on Enter or blur.
 * Anything outside `min`..`max` or not a whole number shakes once and goes back: it never
 * reaches `onChange`.
 */
export function Stepper({
  label,
  value,
  min,
  max,
  onChange,
  disabled = false,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  onChange: (v: number) => void;
  disabled?: boolean;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const [bad, setBad] = useState(0);
  const clamp = (v: number) => Math.max(min, Math.min(max, Math.round(v)));
  const put = (v: number) => {
    const n = clamp(v);
    if (n !== value) onChange(n);
  };
  const commit = () => {
    if (draft === null) return;
    const t = draft.trim();
    setDraft(null);
    const n = /^\d{1,3}$/.test(t) ? Number(t) : NaN;
    if (!(n >= min && n <= max)) {
      if (t !== String(value)) setBad((k) => k + 1);
      return;
    }
    put(n);
  };
  return (
    <span className={styles.stepper} role="group" aria-label={label} data-disabled={disabled || undefined}>
      <button type="button" className={styles.stepButton} aria-label={`${label}: less`} disabled={disabled || value <= min} onClick={() => put(value - 1)}>
        <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden="true">
          <path d="M3.5 8h9" />
        </svg>
      </button>
      <input
        key={bad}
        className={cx(styles.stepInput, bad > 0 && styles.shake)}
        inputMode="numeric"
        aria-label={label}
        disabled={disabled}
        value={draft ?? String(value)}
        onFocus={(e) => {
          setDraft(e.currentTarget.value);
          e.currentTarget.select();
        }}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            commit();
          } else if (e.key === "Escape") {
            e.stopPropagation();
            setDraft(null);
            e.currentTarget.blur();
          } else if (e.key === "ArrowUp" || e.key === "ArrowDown") {
            e.preventDefault();
            setDraft(null);
            put(value + (e.key === "ArrowUp" ? 1 : -1));
          }
        }}
      />
      <button type="button" className={styles.stepButton} aria-label={`${label}: more`} disabled={disabled || value >= max} onClick={() => put(value + 1)}>
        <Icon name="plus" size={12} />
      </button>
    </span>
  );
}

/* ------------------------------------------------------------------ */
/* Short mono fields                                                  */
/* ------------------------------------------------------------------ */

/**
 * A short mono input that commits on Enter or blur and shows the saved value otherwise.
 * Unreadable input shakes once and goes back. Escape cancels.
 */
export function NumberField({
  label,
  value,
  format,
  parse,
  onCommit,
  unit,
  width = "7.5rem",
  placeholder,
  disabled = false,
  seed,
}: {
  label: string;
  value: number | null;
  format: (v: number | null) => string;
  parse: (text: string) => Parsed;
  onCommit: (v: number | null) => void;
  unit?: string;
  width?: string;
  placeholder?: string;
  disabled?: boolean;
  /** Text to start editing from (an old answer to finish); the field takes focus. */
  seed?: string;
}) {
  const [draft, setDraft] = useState<string | null>(seed ?? null);
  const [bad, setBad] = useState(0);
  const commit = () => {
    if (draft === null) return;
    const p = parse(draft);
    setDraft(null);
    if (!p.ok) {
      setBad((n) => n + 1);
      return;
    }
    if (p.value !== value) onCommit(p.value);
  };
  return (
    <span className={styles.field}>
      <input
        key={bad}
        className={cx(styles.input, bad > 0 && styles.shake)}
        style={{ width }}
        inputMode="decimal"
        aria-label={label}
        placeholder={placeholder}
        disabled={disabled}
        autoFocus={seed !== undefined}
        value={draft ?? format(value)}
        onFocus={(e) => {
          setDraft(e.currentTarget.value);
          e.currentTarget.select();
        }}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            commit();
          } else if (e.key === "Escape") {
            e.stopPropagation();
            setDraft(null);
            e.currentTarget.blur();
          }
        }}
      />
      {unit && <span className={styles.unit}>{unit}</span>}
    </span>
  );
}

/** A mono text field (small model, upload address) that commits on Enter or blur. */
export function TextField({
  label,
  value,
  onCommit,
  placeholder,
  width = "14rem",
  type = "text",
  disabled = false,
}: {
  label: string;
  value: string;
  onCommit: (v: string) => void;
  placeholder?: string;
  width?: string;
  type?: "text" | "password" | "url";
  disabled?: boolean;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const id = useId();
  const commit = () => {
    if (draft === null) return;
    const v = draft.trim();
    setDraft(null);
    if (v !== value) onCommit(v);
  };
  return (
    <input
      id={id}
      className={styles.input}
      style={{ width }}
      type={type}
      aria-label={label}
      placeholder={placeholder}
      autoComplete="off"
      spellCheck={false}
      disabled={disabled}
      value={draft ?? value}
      onFocus={(e) => setDraft(e.currentTarget.value)}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          commit();
        } else if (e.key === "Escape") {
          e.stopPropagation();
          setDraft(null);
          e.currentTarget.blur();
        }
      }}
    />
  );
}

/* ------------------------------------------------------------------ */
/* State word: a glyph and a mono word                                 */
/* ------------------------------------------------------------------ */

export function StateWord({ tone, children }: { tone: "ok" | "off" | "warn"; children: ReactNode }) {
  return (
    <span className={styles.state} data-tone={tone}>
      <svg width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden="true">
        {tone === "ok" ? (
          <>
            <circle cx="7" cy="7" r="6.25" className={styles.stateDisc} />
            <path d="M4.1 7.2 6.1 9.1 9.9 4.9" className={styles.stateMark} />
          </>
        ) : tone === "warn" ? (
          <>
            <circle cx="7" cy="7" r="6.25" className={styles.stateWarn} />
            <path d="M7 3.9v3.6M7 9.9v.05" className={styles.stateMarkInk} />
          </>
        ) : (
          <>
            <circle cx="7" cy="7" r="5.9" className={styles.stateOff} />
            <path d="M5 5l4 4M9 5 5 9" className={styles.stateCross} />
          </>
        )}
      </svg>
      {children}
    </span>
  );
}
