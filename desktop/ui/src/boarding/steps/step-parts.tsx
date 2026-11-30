// Pieces shared by the boarding pass and its seven faces (forked from the website's
// boarding/steps/step-parts.tsx). Render-pure; the helpers that touch the DOM run in effects and
// handlers only. Window additions: `Facts` (the mono rows the host's status fills in) and
// `Ready` (a step already satisfied).

import { useId, useRef, type KeyboardEvent, type ReactNode } from "react";
import { Icon, cx, type IconName } from "../../theme/parts";
import { enterAction, submitsOnEnter } from "../keys";
import styles from "./step-parts.module.css";
import { prefersReducedMotion } from "../../theme/motion";

/** Class names shared by the faces (ink pill, cobalt disc, text button, hidden label …). */
export const parts = styles;

/**
 * A face's form `onKeyDown` (round 4, D9): Enter in a text field never submits the step (the
 * add fields handle their own Enter first); only the step's button advances.
 */
export function holdEnter(event: KeyboardEvent<HTMLFormElement>) {
  if (submitsOnEnter(event.key, event.target as HTMLInputElement)) event.preventDefault();
}

/** Mono caps label at the top of a face. */
export function Eyebrow({ children, className }: { children: ReactNode; className?: string }) {
  return <p className={cx(styles.eyebrow, className)}>{children}</p>;
}

/** The cobalt circle at the end of an ink pill (turns −45° on hover / focus). */
export function Disc({ icon = "arrow", className }: { icon?: IconName; className?: string }) {
  return (
    <span className={cx(styles.disc, className)} data-icon={icon} aria-hidden="true">
      <Icon name={icon} size={16} />
    </span>
  );
}

/** A one-line mono message with the citron "needs you" dot. */
export function Message({ id, children }: { id?: string; children: ReactNode }) {
  return (
    <p id={id} className={styles.message} role="alert">
      {children}
    </p>
  );
}

/** A spinning arc. */
export function Spinner() {
  return (
    <svg className={styles.spinner} width="18" height="18" viewBox="0 0 18 18" fill="none" aria-hidden="true" focusable="false">
      <circle cx="9" cy="9" r="7" stroke="currentColor" strokeOpacity="0.22" strokeWidth="1.8" />
      <path d="M9 2a7 7 0 0 1 7 7" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
    </svg>
  );
}

export { prefersReducedMotion };

/** One short horizontal shake (a one-shot WAAPI effect; nothing under reduced motion). */
export function shake(el: HTMLElement | null) {
  if (!el || prefersReducedMotion()) return;
  el.animate(
    [
      { transform: "translateX(0)" },
      { transform: "translateX(-7px)", offset: 0.16 },
      { transform: "translateX(6px)", offset: 0.36 },
      { transform: "translateX(-4px)", offset: 0.56 },
      { transform: "translateX(2px)", offset: 0.76 },
      { transform: "translateX(0)" },
    ],
    { duration: 420, easing: "cubic-bezier(0.36, 0.07, 0.19, 0.97)" },
  );
}

/* ------------------------------------------------------------------ */
/* Window additions: facts and the ready mark                         */
/* ------------------------------------------------------------------ */

export type Fact = { label: string; value: string; ok?: boolean | null };

/** Mono rows (`FOUND 2.1.322`, `SIGNED IN NO`): a check or a cross says it, never colour alone. */
export function Facts({ rows }: { rows: Fact[] }) {
  return (
    <dl className={styles.facts}>
      {rows.map((r) => (
        <div key={r.label} className={styles.fact}>
          <dt>{r.label}</dt>
          <dd data-ok={r.ok === true || undefined} data-no={r.ok === false || undefined}>
            {r.ok === true && <Icon name="check" size={13} className={styles.factMark} />}
            {r.ok === false && <Icon name="cross" size={13} className={styles.factMark} />}
            <span key={r.value} className={styles.factValue}>
              {r.value}
            </span>
          </dd>
        </div>
      ))}
    </dl>
  );
}

/** `✓ READY`: this step is already satisfied (shown ticked, and skipped). */
export function Ready({ children = "READY" }: { children?: ReactNode }) {
  return (
    <span className={styles.ready}>
      <Icon name="check" size={12} />
      {children}
    </span>
  );
}

/** A face's head: the eyebrow left, an optional mark right. */
export function FaceHead({ label, aside }: { label: string; aside?: ReactNode }) {
  return (
    <div className={styles.faceHead}>
      <Eyebrow>{label}</Eyebrow>
      {aside}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Steps 05–07: segmented control, toggle, switch, add field          */
/* ------------------------------------------------------------------ */

/**
 * Single choice as a radio group drawn as one segmented bar (54px tall). Arrow keys move and
 * select, Home/End jump; only the checked segment is in the tab order.
 */
export function Segmented<T extends string>({
  label,
  options,
  value,
  onChange,
  className,
}: {
  label: string;
  options: readonly { value: T; label: ReactNode }[];
  value: T;
  onChange: (value: T) => void;
  className?: string;
}) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const checked = options.findIndex((o) => o.value === value);

  const go = (i: number) => {
    const n = options.length;
    const next = ((i % n) + n) % n;
    onChange(options[next].value);
    refs.current[next]?.focus();
  };
  const onKeyDown = (event: KeyboardEvent<HTMLButtonElement>, i: number) => {
    const step =
      event.key === "ArrowRight" || event.key === "ArrowDown" ? 1 : event.key === "ArrowLeft" || event.key === "ArrowUp" ? -1 : 0;
    if (step) go(i + step);
    else if (event.key === "Home") go(0);
    else if (event.key === "End") go(options.length - 1);
    else return;
    event.preventDefault();
  };

  return (
    <div role="radiogroup" aria-label={label} className={cx(styles.segmented, className)}>
      {options.map((o, i) => {
        const on = o.value === value;
        return (
          <button
            key={o.value}
            ref={(el) => {
              refs.current[i] = el;
            }}
            type="button"
            role="radio"
            aria-checked={on}
            tabIndex={on || (checked < 0 && i === 0) ? 0 : -1}
            className={styles.segment}
            onClick={() => onChange(o.value)}
            onKeyDown={(event) => onKeyDown(event, i)}
          >
            <span>{o.label}</span>
          </button>
        );
      })}
    </div>
  );
}

/** A toggle chip / tile (`aria-pressed`; pressed = ink fill). 48px visible, a 54px hit area. */
export function Toggle({
  pressed,
  disabled,
  onClick,
  children,
  className,
}: {
  pressed: boolean;
  disabled?: boolean;
  onClick: () => void;
  children: ReactNode;
  className?: string;
}) {
  return (
    <button type="button" className={cx(styles.toggle, className)} aria-pressed={pressed} disabled={disabled} onClick={onClick}>
      <span className={styles.toggleText}>{children}</span>
    </button>
  );
}

/** A 54px row with its label on the left and the switch on the right (`role="switch"`). */
export function Switch({ checked, onChange, children }: { checked: boolean; onChange: (checked: boolean) => void; children: ReactNode }) {
  return (
    <button type="button" role="switch" aria-checked={checked} className={styles.switch} onClick={() => onChange(!checked)}>
      <span>{children}</span>
      <span className={styles.track} aria-hidden="true">
        <span className={styles.knob} />
      </span>
    </button>
  );
}

/**
 * A field that adds what is typed (Enter or the small `+`), optionally showing what was added as
 * removable chips inside it, before the input. Round 4: the chips wrap and the input follows the
 * last one; past two rows the field scrolls inside (up to ten places stay tidy), and an add
 * scrolls to the input. Enter with nothing typed does nothing. When `full`, the input is hidden
 * if there are chips to show (they need the room), else read-only.
 */
export function AddField({
  id,
  label,
  placeholder,
  draft,
  full,
  items,
  listLabel,
  autoComplete = "off",
  onDraft,
  onAdd,
  onRemove,
  first,
  className,
}: {
  id?: string;
  label: string;
  placeholder: string;
  draft: string;
  full: boolean;
  items?: string[];
  listLabel?: string;
  autoComplete?: string;
  onDraft: (value: string) => void;
  onAdd: () => void;
  onRemove?: (item: string) => void;
  first?: boolean;
  className?: string;
}) {
  const uid = useId();
  const inputId = id ?? `${uid}-input`;
  const inputRef = useRef<HTMLInputElement>(null);
  const boxRef = useRef<HTMLDivElement>(null);
  const chips = items ?? [];
  const hidden = full && chips.length > 0;
  const canAdd = !full && draft.trim() !== "";

  const remove = (item: string) => {
    onRemove?.(item);
    window.setTimeout(() => inputRef.current?.focus({ preventScroll: true }), 0);
  };
  const add = () => {
    onAdd();
    // The input follows the last chip: keep it in view once the new chip lands.
    window.setTimeout(() => {
      const box = boxRef.current;
      if (box) box.scrollTop = box.scrollHeight;
    }, 0);
  };

  return (
    <div
      ref={boxRef}
      className={cx(styles.box, chips.length > 0 && styles.boxChips, className)}
      data-disabled={(full && !hidden) || undefined}
    >
      {chips.length > 0 && (
        <ul className={styles.tokens} aria-label={listLabel}>
          {chips.map((item) => (
            <li key={item} className={styles.token}>
              <span className={styles.tokenText} title={item}>
                {item}
              </span>
              <button type="button" className={styles.remove} aria-label={`Remove ${item}`} onClick={() => remove(item)}>
                <Icon name="cross" size={13} />
              </button>
            </li>
          ))}
        </ul>
      )}
      {!hidden && (
        <>
          {!id && (
            <label htmlFor={inputId} className={styles.hidden}>
              {label}
            </label>
          )}
          <input
            ref={inputRef}
            id={inputId}
            data-first={first || undefined}
            className={styles.boxInput}
            placeholder={placeholder}
            value={draft}
            readOnly={full}
            aria-disabled={full || undefined}
            autoComplete={autoComplete}
            spellCheck={false}
            enterKeyHint="enter"
            onChange={(event) => onDraft(event.target.value)}
            onKeyDown={(event) => {
              // Enter adds what is typed, and never submits the step (empty: nothing at all).
              if (event.key !== "Enter") return;
              event.preventDefault();
              if (event.nativeEvent.isComposing) return;
              if (enterAction({ adds: true, text: draft }) === "add" && canAdd) add();
            }}
          />
          <button
            type="button"
            className={styles.add}
            aria-label={label}
            aria-disabled={!canAdd || undefined}
            onClick={() => {
              if (canAdd) add();
            }}
          >
            <span>
              <Icon name="plus" size={14} />
            </span>
          </button>
        </>
      )}
    </div>
  );
}

/** A field label (mono caps) with, at its right, a hint or a one-tap suggestion. */
export function FieldLabel({ htmlFor, children, aside }: { htmlFor?: string; children: ReactNode; aside?: ReactNode }) {
  return (
    <div className={styles.labelRow}>
      {htmlFor ? (
        <label htmlFor={htmlFor} className={styles.label}>
          {children}
        </label>
      ) : (
        <p className={styles.label}>{children}</p>
      )}
      {aside}
    </div>
  );
}

/** `+ Tacoma, WA`: a suggestion the user may take. Never added for them. */
export function Suggest({ value, onTake, label }: { value: string; onTake: () => void; label: string }) {
  return (
    <button type="button" className={styles.suggest} aria-label={`${label}: ${value}`} onClick={onTake}>
      <Icon name="plus" size={11} />
      <span>{value}</span>
    </button>
  );
}
