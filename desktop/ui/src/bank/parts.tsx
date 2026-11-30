// Pieces the Bank's sheets share: the sheet head, section labels, quiet buttons, the in-place
// editor (click a value, Enter saves, Escape cancels, a brief SAVED), the one-line failure and
// the sheet states (loading, failed). The long-call line and `ON THAT PC ONLY` are theme/parts
// (`LongCall`, `ThatPcOnly`), shared with Settings, Devices and boarding.

import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { asHostError } from "../host/transport";
import { refreshAll } from "../host/store";
import { SAVED_MS } from "../theme/marks";
import { Icon, SaveMark, cx, type IconName } from "../theme/parts";
import styles from "./parts.module.css";

export const bankParts = styles;

/* ------------------------------------------------------------------ */
/* Heads and labels                                                   */
/* ------------------------------------------------------------------ */

/** Mono caps label, an optional upright serif count, and a right-hand slot. */
export function SheetHead({ label, count, children }: { label: string; count?: number; children?: ReactNode }) {
  return (
    <header className={styles.head}>
      <h3 className={styles.headLabel}>
        <span>{label}</span>
        {count !== undefined && <span className={styles.headCount}>{count}</span>}
      </h3>
      {children}
    </header>
  );
}

/** A mono section label with a hairline under it. */
export function SectionLabel({ children, aside }: { children: ReactNode; aside?: ReactNode }) {
  return (
    <div className={styles.section}>
      <h4 className={styles.sectionLabel}>{children}</h4>
      {aside}
    </div>
  );
}

/** Mono caps line (counts, notes, times). */
export function Mono({ children, tone = "soft", className }: { children: ReactNode; tone?: "soft" | "muted" | "ink" | "cobalt"; className?: string }) {
  return (
    <span className={cx(styles.mono, className)} data-tone={tone}>
      {children}
    </span>
  );
}

/* ------------------------------------------------------------------ */
/* Buttons                                                            */
/* ------------------------------------------------------------------ */

type ButtonProps = {
  children: ReactNode;
  onClick?: () => void;
  disabled?: boolean;
  icon?: IconName;
  label?: string;
  className?: string;
  type?: "button" | "submit";
};

/** Small ink pill (`Confirm`, `Add`). */
export function InkButton({ children, onClick, disabled, icon, label, className, type = "button" }: ButtonProps) {
  return (
    <button type={type} className={cx(styles.ink, className)} onClick={onClick} disabled={disabled} aria-label={label}>
      {icon && <Icon name={icon} size={13} />}
      <span>{children}</span>
    </button>
  );
}

/** Small outline pill (`Sync`, `Choose file`). */
export function OutlineButton({ children, onClick, disabled, icon, label, className, type = "button" }: ButtonProps) {
  return (
    <button type={type} className={cx(styles.outline, className)} onClick={onClick} disabled={disabled} aria-label={label}>
      {icon && <Icon name={icon} size={13} />}
      <span>{children}</span>
    </button>
  );
}

/** Underlined text button (`Remove`, `Dismiss`). */
export function TextButton({ children, onClick, disabled, label, className }: ButtonProps) {
  return (
    <button type="button" className={cx(styles.text, className)} onClick={onClick} disabled={disabled} aria-label={label}>
      {children}
    </button>
  );
}

/** A round icon button (the folder picker). `label` is required: it has no text. */
export function IconButton({ icon, label, onClick, disabled, className }: { icon: IconName; label: string; onClick?: () => void; disabled?: boolean; className?: string }) {
  return (
    <button type="button" className={cx(styles.iconButton, className)} onClick={onClick} disabled={disabled} aria-label={label} title={label}>
      <Icon name={icon} size={15} />
    </button>
  );
}

/* ------------------------------------------------------------------ */
/* Status lines                                                       */
/* ------------------------------------------------------------------ */

/** One mono line with the citron dot: a failure's reason. */
export function Failure({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <p className={cx(styles.failure, className)} role="alert">
      {children}
    </p>
  );
}

/** The brief `SAVED` (or a failure) after an edit. */
export function useSaved(): { saved: boolean; error: string | null; run: (save: () => Promise<unknown>) => Promise<boolean> } {
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const run = async (save: () => Promise<unknown>) => {
    setError(null);
    try {
      await save();
      setSaved(true);
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setSaved(false), SAVED_MS);
      return true;
    } catch (e) {
      setError(asHostError(e).message);
      return false;
    }
  };
  return { saved, error, run };
}

/* ------------------------------------------------------------------ */
/* In-place editing                                                   */
/* ------------------------------------------------------------------ */

/**
 * A value that edits in place: click (or Enter) to edit; Enter saves, Escape cancels; Shift+Enter
 * makes a new line where `multiline`. An empty value reads `NOT SET` in muted mono, never a
 * guess. `render` draws the resting value (bold runs, say).
 */
export function EditText({
  value,
  label,
  onSave,
  multiline = false,
  placeholder,
  render,
  disabled = false,
  className,
}: {
  value: string;
  /** For assistive tech: `Edit email`. */
  label: string;
  onSave: (next: string) => Promise<unknown>;
  multiline?: boolean;
  placeholder?: string;
  render?: (value: string) => ReactNode;
  disabled?: boolean;
  className?: string;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const { saved, error, run } = useSaved();
  const errorId = useId();
  const editing = draft !== null;

  const commit = async () => {
    if (draft === null || busy) return;
    if (draft.trim() === value.trim()) {
      setDraft(null);
      return;
    }
    setBusy(true);
    const ok = await run(() => onSave(draft.trim()));
    setBusy(false);
    if (ok) setDraft(null);
  };
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      setDraft(null);
    } else if (event.key === "Enter" && !(multiline && event.shiftKey)) {
      event.preventDefault();
      void commit();
    }
  };

  return (
    <div className={cx(styles.edit, className)} data-editing={editing || undefined}>
      {editing ? (
        multiline ? (
          <textarea
            className={styles.editInput}
            aria-label={label}
            aria-describedby={error ? errorId : undefined}
            value={draft}
            rows={Math.min(6, Math.max(2, Math.ceil(draft.length / 60)))}
            disabled={busy}
            autoFocus
            spellCheck
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={onKeyDown}
            onBlur={() => {
              if (!busy && !error) setDraft(null);
            }}
          />
        ) : (
          <input
            className={styles.editInput}
            aria-label={label}
            aria-describedby={error ? errorId : undefined}
            value={draft}
            placeholder={placeholder}
            disabled={busy}
            autoFocus
            spellCheck={false}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={onKeyDown}
            onBlur={() => {
              if (!busy && !error) setDraft(null);
            }}
          />
        )
      ) : (
        <button
          type="button"
          className={styles.editValue}
          aria-label={`${label}: ${value || "not set"}`}
          disabled={disabled}
          onClick={() => setDraft(value)}
        >
          {value ? (render ? render(value) : value) : <span className={styles.unset}>NOT SET</span>}
        </button>
      )}
      {saved && !editing && <SaveMark state="saved" />}
      {error && (
        <p id={errorId} className={styles.editError} role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Sheet states                                                       */
/* ------------------------------------------------------------------ */

/** Loading: a few faint lines. */
export function SheetLoading() {
  return (
    <div className={styles.state} aria-busy="true">
      <Mono tone="muted">LOADING</Mono>
      <span className={styles.ghost} />
      <span className={styles.ghost} />
      <span className={styles.ghost} data-short="" />
    </div>
  );
}

/** Failed: the reason and `Try again`. */
export function SheetFailed({ error }: { error: string }) {
  return (
    <div className={styles.state}>
      <Mono tone="ink">COULD NOT READ THE FILE</Mono>
      <Failure>{error}</Failure>
      <OutlineButton icon="rotate" onClick={() => refreshAll()}>
        Try again
      </OutlineButton>
    </div>
  );
}

/** Empty: one mono line and, maybe, one short sentence. */
export function SheetEmpty({ title, line, children }: { title: string; line?: string; children?: ReactNode }) {
  return (
    <div className={styles.empty}>
      <Mono tone="ink">{title}</Mono>
      {line && <p className={styles.emptyLine}>{line}</p>}
      {children}
    </div>
  );
}
