// Bank › Forms: the sheet's small controls. A pill scale (`Pills`), a reorderable chip list
// (`OrderChips`: arrow buttons, or drag), a one-line add field, and country rows with a yes / no
// pill. Every control is a real button with a label; nothing here saves by itself (the sheet
// passes the change up and shows the section's save mark).

import { useId, useState, type DragEvent, type FormEvent, type ReactNode } from "react";
import type { CountryFact, PermitAnswer } from "../host/gen";
import { Icon, cx } from "../theme/parts";
import { addOrdered, moveItem, removeAt, setCountry } from "./forms.logic";
import styles from "./forms.module.css";

/* ------------------------------------------------------------------ */
/* Pills: one pill per value, the chosen one in ink                   */
/* ------------------------------------------------------------------ */

export function Pills<T extends string | boolean | null>({
  label,
  value,
  options,
  onPick,
  disabled = false,
  className,
}: {
  label: string;
  /** `undefined`: nothing chosen yet (no pill pressed). */
  value: T | undefined;
  options: { value: T; label: string }[];
  onPick: (v: T) => void;
  disabled?: boolean;
  className?: string;
}) {
  return (
    <span className={cx(styles.pills, className)} role="group" aria-label={label}>
      {options.map((o) => {
        const on = value !== undefined && o.value === value;
        return (
          <button
            key={String(o.value)}
            type="button"
            className={styles.pill}
            aria-pressed={on}
            disabled={disabled}
            onClick={() => {
              if (!on) onPick(o.value);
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
/* Add field                                                          */
/* ------------------------------------------------------------------ */

/** A short input with `Add` (Enter adds). `children` sit between the input and `Add`. */
export function AddField({
  label,
  placeholder,
  onAdd,
  children,
  canAdd = true,
  className,
  initial,
}: {
  label: string;
  placeholder: string;
  onAdd: (text: string) => void;
  children?: ReactNode;
  /** Extra condition besides some text (a level chosen). */
  canAdd?: boolean;
  className?: string;
  /** Text to start from (an old answer to finish); the field takes focus. */
  initial?: string;
}) {
  const [text, setText] = useState(initial ?? "");
  const ok = text.trim().length > 0 && canAdd;
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!ok) return;
    onAdd(text.trim());
    setText("");
  };
  return (
    <form className={cx(styles.add, className)} onSubmit={submit}>
      <input
        className={styles.addInput}
        value={text}
        placeholder={placeholder}
        aria-label={label}
        autoComplete="off"
        spellCheck={false}
        autoFocus={initial !== undefined}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape" && text) {
            e.stopPropagation();
            setText("");
          }
        }}
      />
      {children}
      <button type="submit" className={styles.addButton} disabled={!ok}>
        <Icon name="plus" size={12} />
        Add
      </button>
    </form>
  );
}

/* ------------------------------------------------------------------ */
/* Ordered chips                                                      */
/* ------------------------------------------------------------------ */

/**
 * An order of preference as numbered chips. Each chip moves with its arrow buttons (or by
 * dragging it onto another chip) and leaves with `×`. Every change hands the whole new order up.
 */
export function OrderChips({
  label,
  items,
  placeholder,
  onChange,
}: {
  label: string;
  items: readonly string[];
  placeholder: string;
  onChange: (next: string[]) => void;
}) {
  const uid = useId();
  const [dragging, setDragging] = useState<number | null>(null);
  const [over, setOver] = useState<number | null>(null);
  const [moved, setMoved] = useState<string | null>(null);

  const move = (from: number, to: number) => {
    if (to < 0 || to >= items.length || from === to) return;
    setMoved(items[from]);
    onChange(moveItem(items, from, to));
    // Keep focus on the chip that moved: its arrow buttons follow it.
    requestAnimationFrame(() => {
      const dir = to < from ? "up" : "down";
      const el =
        document.querySelector<HTMLButtonElement>(`[data-order="${CSS.escape(uid)}"][data-at="${to}"][data-dir="${dir}"]:not(:disabled)`) ??
        document.querySelector<HTMLButtonElement>(`[data-order="${CSS.escape(uid)}"][data-at="${to}"]:not(:disabled)`);
      el?.focus({ preventScroll: true });
    });
  };

  const onDrop = (e: DragEvent, to: number) => {
    e.preventDefault();
    if (dragging !== null) move(dragging, to);
    setDragging(null);
    setOver(null);
  };

  return (
    <div className={styles.order}>
      {items.length > 0 ? (
        <ol className={styles.orderList} aria-label={label}>
          {items.map((item, i) => (
            <li
              key={`${item}-${i}`}
              className={styles.orderChip}
              draggable
              data-dragging={dragging === i || undefined}
              data-over={over === i && dragging !== i ? "" : undefined}
              data-moved={moved === item || undefined}
              onAnimationEnd={() => setMoved(null)}
              onDragStart={(e) => {
                setDragging(i);
                e.dataTransfer.effectAllowed = "move";
                e.dataTransfer.setData("text/plain", item);
              }}
              onDragEnd={() => {
                setDragging(null);
                setOver(null);
              }}
              onDragOver={(e) => {
                if (dragging === null) return;
                e.preventDefault();
                if (over !== i) setOver(i);
              }}
              onDrop={(e) => onDrop(e, i)}
            >
              <span className={styles.orderNum} aria-hidden="true">
                {i + 1}
              </span>
              <span className={styles.orderText}>{item}</span>
              <span className={styles.orderTools}>
                <button
                  type="button"
                  className={styles.orderButton}
                  data-order={uid}
                  data-at={i}
                  data-dir="up"
                  aria-label={`Move ${item} earlier`}
                  disabled={i === 0}
                  onClick={() => move(i, i - 1)}
                >
                  <svg width="11" height="11" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
                    <path d="M10 3.5 5.5 8l4.5 4.5" />
                  </svg>
                </button>
                <button
                  type="button"
                  className={styles.orderButton}
                  data-order={uid}
                  data-at={i}
                  data-dir="down"
                  aria-label={`Move ${item} later`}
                  disabled={i === items.length - 1}
                  onClick={() => move(i, i + 1)}
                >
                  <svg width="11" height="11" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
                    <path d="M6 3.5 10.5 8 6 12.5" />
                  </svg>
                </button>
                <button type="button" className={styles.orderButton} aria-label={`Remove ${item}`} onClick={() => onChange(removeAt(items, i))}>
                  <Icon name="cross" size={11} />
                </button>
              </span>
            </li>
          ))}
        </ol>
      ) : (
        <span className={styles.unset}>NOT SET</span>
      )}
      <AddField label={`Add to ${label.toLowerCase()}`} placeholder={placeholder} onAdd={(v) => onChange(addOrdered(items, v))} />
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Country rows                                                       */
/* ------------------------------------------------------------------ */

// Round 4 (D13): the answer is a `PermitAnswer`; some people's standing answer is "Not applicable".
const YES_NO: { value: PermitAnswer; label: string }[] = [
  { value: "yes", label: "Yes" },
  { value: "no", label: "No" },
  { value: "notApplicable", label: "Not applicable" },
];

/** `United States  [Yes|No|Not applicable]  Remove`, and an add field that takes the answer with it. */
export function CountryRows({ label, list, onChange }: { label: string; list: readonly CountryFact[]; onChange: (next: CountryFact[]) => void }) {
  const [pending, setPending] = useState<PermitAnswer | undefined>(undefined);
  return (
    <div className={styles.countries}>
      {list.length === 0 && <span className={styles.unset}>NOT SET</span>}
      {list.length > 0 && (
        <ul className={styles.countryList} aria-label={label}>
          {list.map((c, i) => (
            <li key={`${c.country}-${i}`} className={styles.countryRow}>
              <span className={styles.countryName}>{c.country}</span>
              <Pills label={`${label}: ${c.country}`} value={c.answer} options={YES_NO} onPick={(v) => onChange(setCountry(list, c.country, v))} />
              <button type="button" className={styles.quiet} aria-label={`Remove ${c.country}`} onClick={() => onChange(removeAt(list, i))}>
                <Icon name="cross" size={11} />
              </button>
            </li>
          ))}
        </ul>
      )}
      <AddField
        label={`Add a country to ${label.toLowerCase()}`}
        placeholder="Add a country"
        canAdd={pending !== undefined}
        onAdd={(country) => {
          if (pending === undefined) return;
          onChange(setCountry(list, country, pending));
          setPending(undefined);
        }}
      >
        <Pills label="Holds it" value={pending} options={YES_NO} onPick={(v) => setPending(v)} />
      </AddField>
    </div>
  );
}
