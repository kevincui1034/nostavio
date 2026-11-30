// Bank › Experience: the entry's small pieces. A growing text box (Enter saves, Shift+Enter
// breaks the line, Escape cancels), a field that edits in place on the entry's meta line, a
// bullet row (click the text to edit; `Remove` asks once), and the `Add a job` / `Add a
// project` form. None of these save by themselves: the entry runs the save and shows its mark.

import { useEffect, useId, useRef, useState, type FormEvent, type KeyboardEvent, type ReactNode } from "react";
import type { NoteBullet, NoteKind, ProjectNote } from "../host/gen";
import { Icon, Tag, cx } from "../theme/parts";
import { boldRuns } from "./model";
import { checkEntry, emptyDraft, originTag, type DraftField, type EntryDraft, type EntryValue } from "./experience.logic";
import { InkButton, TextButton } from "./parts";
import styles from "./experience.module.css";

/** `**bold**` runs drawn bold; line breaks kept by the CSS. */
export function Bold({ text }: { text: string }) {
  return (
    <>
      {boldRuns(text).map((r, i) => (r.bold ? <strong key={i}>{r.text}</strong> : <span key={i}>{r.text}</span>))}
    </>
  );
}

/* ------------------------------------------------------------------ */
/* A growing box                                                      */
/* ------------------------------------------------------------------ */

export function GrowBox({
  value,
  label,
  placeholder,
  busy,
  onChange,
  onSave,
  onCancel,
}: {
  value: string;
  label: string;
  placeholder?: string;
  busy: boolean;
  onChange: (text: string) => void;
  onSave: () => void;
  onCancel: () => void;
}) {
  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.nativeEvent.isComposing) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onCancel();
    } else if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      if (!busy) onSave();
    }
  };
  return (
    <span className={styles.grow}>
      <textarea
        className={styles.growInput}
        aria-label={label}
        placeholder={placeholder}
        value={value}
        rows={1}
        autoFocus
        spellCheck
        readOnly={busy}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={onKeyDown}
      />
      <span className={styles.growHint} aria-hidden="true">
        ENTER SAVES · ESC CANCELS
      </span>
    </span>
  );
}

/* ------------------------------------------------------------------ */
/* A meta field (role, dates, place, link)                            */
/* ------------------------------------------------------------------ */

export function InlineField({ value, label, empty, onSave }: { value: string; label: string; empty: string; onSave: (next: string) => Promise<boolean> }) {
  const [draft, setDraft] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const commit = async () => {
    if (draft === null || busy) return;
    const next = draft.replace(/\s+/g, " ").trim();
    if (next === value.trim()) {
      setDraft(null);
      return;
    }
    setBusy(true);
    const ok = await onSave(next);
    setBusy(false);
    // A refused save keeps what was typed.
    if (ok) setDraft(null);
  };
  if (draft !== null) {
    return (
      <input
        className={styles.fieldInput}
        aria-label={label}
        value={draft}
        size={Math.max(8, Math.min(40, draft.length + 1))}
        autoFocus
        readOnly={busy}
        spellCheck={false}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => {
          if (!busy && draft.trim() === value.trim()) setDraft(null);
        }}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            setDraft(null);
          } else if (e.key === "Enter") {
            e.preventDefault();
            void commit();
          }
        }}
      />
    );
  }
  return (
    <button type="button" className={styles.field} data-empty={value ? undefined : ""} aria-label={`${label}: ${value || "not set"}`} onClick={() => setDraft(value)}>
      {value || empty}
    </button>
  );
}

/* ------------------------------------------------------------------ */
/* A bullet                                                           */
/* ------------------------------------------------------------------ */

export function BulletRow({
  bullet,
  editing,
  asking,
  busy,
  proposed = false,
  onEdit,
  onDraft,
  onSave,
  onCancel,
  onAsk,
  onRemove,
  onKeep,
  onConfirm,
  onChecked,
}: {
  bullet: NoteBullet;
  /** The draft while this bullet is edited in place. */
  editing: string | null;
  asking: boolean;
  busy: boolean;
  proposed?: boolean;
  onEdit: () => void;
  onDraft: (text: string) => void;
  onSave: () => void;
  onCancel: () => void;
  onAsk: () => void;
  onRemove: () => void;
  onKeep: () => void;
  onConfirm?: () => void;
  onChecked?: () => void;
}) {
  const tag = originTag(bullet.origin);
  return (
    <li className={styles.bullet} data-proposed={proposed || undefined} data-editing={editing !== null || undefined}>
      {editing !== null ? (
        <GrowBox value={editing} label="Edit bullet" busy={busy} onChange={onDraft} onSave={onSave} onCancel={onCancel} />
      ) : proposed ? (
        <span className={styles.text}>
          <Bold text={bullet.text} />
        </span>
      ) : (
        <button type="button" className={cx(styles.text, styles.textButton)} aria-label={`Edit bullet: ${bullet.text}`} onClick={onEdit}>
          <Bold text={bullet.text} />
        </button>
      )}
      {editing === null && (
        <span className={styles.side}>
          <span className={styles.origin} title={tag}>
            {tag}
          </span>
          {asking ? (
            <span
              className={styles.ask}
              role="group"
              aria-label="Remove this bullet?"
              onKeyDown={(e) => {
                if (e.key !== "Escape") return;
                e.preventDefault();
                e.stopPropagation();
                onKeep();
              }}
            >
              <span className={styles.askWord}>REMOVE IT?</span>
              <InkButton onClick={onRemove} disabled={busy}>
                Remove
              </InkButton>
              <KeepButton onKeep={onKeep} />
            </span>
          ) : (
            <>
              {proposed && onConfirm && (
                <InkButton icon="check" onClick={onConfirm} disabled={busy}>
                  Confirm
                </InkButton>
              )}
              {proposed ? (
                <TextButton onClick={onAsk} disabled={busy}>
                  Remove
                </TextButton>
              ) : (
                <button type="button" className={styles.remove} aria-label="Remove bullet" title="Remove bullet" disabled={busy} onClick={onAsk}>
                  <Icon name="cross" size={12} />
                </button>
              )}
            </>
          )}
        </span>
      )}
      {!proposed && !bullet.verified && editing === null && !asking && (
        <span className={styles.check}>
          <Tag tone="citron">NOT CHECKED</Tag>
          <span className={styles.checkWord}>NOT USED UNTIL CHECKED</span>
          {onChecked && (
            <TextButton onClick={onChecked} disabled={busy}>
              Looks right
            </TextButton>
          )}
        </span>
      )}
    </li>
  );
}

/** The safe answer of `REMOVE IT?`: it takes focus when the question opens. */
function KeepButton({ onKeep }: { onKeep: () => void }) {
  const ref = useRef<HTMLButtonElement>(null);
  useEffect(() => ref.current?.focus({ preventScroll: true }), []);
  return (
    <button ref={ref} type="button" className={styles.keep} onClick={onKeep}>
      Keep
    </button>
  );
}

/* ------------------------------------------------------------------ */
/* Add a job or a project                                             */
/* ------------------------------------------------------------------ */

const LABELS: Record<NoteKind, Record<DraftField, string>> = {
  job: { name: "EMPLOYER", role: "ROLE", from: "FROM", to: "TO", link: "LINK", location: "PLACE" },
  project: { name: "NAME", role: "ABOUT", from: "FROM", to: "TO", link: "LINK", location: "PLACE" },
};

// Hints, not values: the shape a field takes (dates as month and year).
const HOLDERS: Record<NoteKind, Partial<Record<DraftField, string>>> = {
  job: { from: "Mar 2023", to: "Feb 2025", link: "site.example" },
  project: { role: "One line", from: "2024", to: "Feb 2025", link: "site.example" },
};

export function AddEntry({
  kind,
  notes,
  busy,
  failed,
  onSave,
  onCancel,
}: {
  kind: NoteKind;
  notes: readonly ProjectNote[];
  busy: boolean;
  /** The host's reason a save failed (the form keeps what was typed). */
  failed: string | null;
  onSave: (value: EntryValue) => void;
  onCancel: () => void;
}) {
  const uid = useId();
  const [draft, setDraft] = useState<EntryDraft>(() => emptyDraft(kind));
  const [tried, setTried] = useState(false);
  const check = checkEntry(draft, notes);
  const errors = tried && !check.ok ? check.errors : {};
  const set = (patch: Partial<EntryDraft>) => setDraft((d) => ({ ...d, ...patch }));
  const L = LABELS[kind];

  const submit = (e: FormEvent) => {
    e.preventDefault();
    setTried(true);
    if (check.ok && !busy) onSave(check.value);
  };

  const field = (f: DraftField, node?: ReactNode) => (
    <div className={styles.formRow} data-wide={f === "role" || f === "name" ? "" : undefined}>
      <label className={styles.formLabel} htmlFor={`${uid}-${f}`}>
        {L[f]}
      </label>
      {node ?? (
        <input
          id={`${uid}-${f}`}
          className={styles.formInput}
          value={draft[f]}
          placeholder={HOLDERS[kind][f]}
          autoFocus={f === "name"}
          autoComplete="off"
          spellCheck={f === "role"}
          aria-invalid={errors[f] ? true : undefined}
          aria-describedby={errors[f] ? `${uid}-${f}-err` : undefined}
          onChange={(ev) => set({ [f]: ev.target.value })}
        />
      )}
      {errors[f] && (
        <span id={`${uid}-${f}-err`} className={styles.formError}>
          {errors[f]}
        </span>
      )}
    </div>
  );

  return (
    <form
      className={styles.form}
      aria-label={kind === "job" ? "Add a job" : "Add a project"}
      onSubmit={submit}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          onCancel();
        }
      }}
    >
      <div className={styles.formGrid}>
        {field("name")}
        {field("role")}
        {field("from")}
        <span className={styles.formRow}>
          <span className={styles.formLabel}>{L.to}</span>
          <span className={styles.toPair}>
            <input
              className={styles.formInput}
              aria-label={L.to}
              value={draft.present ? "" : draft.to}
              placeholder={draft.present ? "Present" : HOLDERS[kind].to || "Feb 2025"}
              disabled={draft.present}
              autoComplete="off"
              aria-invalid={errors.to ? true : undefined}
              onChange={(ev) => set({ to: ev.target.value })}
            />
            <button type="button" className={styles.present} aria-pressed={draft.present} onClick={() => set({ present: !draft.present })}>
              {draft.present && <Icon name="check" size={11} />}
              Present
            </button>
          </span>
          {errors.to && <span className={styles.formError}>{errors.to}</span>}
        </span>
        {kind === "job" && field("location")}
        {field("link")}
      </div>
      <div className={styles.formFoot}>
        {failed && <span className={styles.formFailed}>NOT SAVED · {failed}</span>}
        <TextButton onClick={onCancel}>Cancel</TextButton>
        <InkButton type="submit" icon="plus" disabled={busy}>
          {kind === "job" ? "Add job" : "Add project"}
        </InkButton>
      </div>
    </form>
  );
}
