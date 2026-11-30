// The composer (round 5, area G; second layout pass): one large rounded paper box with two rows
// inside. Top: what is attached (files added with `+` as chips, pasted text over 2,000
// characters as chips that expand), then the growing text area (to eight lines, then it scrolls).
// Bottom: the caller's controls at the left (`+`, the preset) and right (the agent and model,
// the token total is on the status line), then the send disc, which becomes `Stop` while a turn runs (the box stays
// editable for the next message; sending waits). Enter sends, Shift+Enter breaks the line. A
// quiet line under the box only when there is something to say (an error, why nothing can be
// sent). The draft belongs to the caller (kept per chat for the life of the window).

import { useId, useLayoutEffect, useRef, useState, type ClipboardEvent, type KeyboardEvent, type ReactNode, type Ref } from "react";
import { Icon, cx } from "../theme/parts";
import { boxHeight, canSend, keyAction, pasteInto, pasteLabel, removeFile, removePaste, type Draft } from "./composer.logic";
import styles from "./composer.module.css";

export type ComposerProps = {
  draft: Draft;
  onDraft: (d: Draft) => void;
  onSend: () => void;
  onStop?: () => void;
  /** A turn runs: `Stop` replaces send; sending waits. */
  running: boolean;
  /** Why the box cannot be used at all (`OPEN IN TERMINAL`, `HOST NOT RUNNING`), or null. */
  blocked: string | null;
  /** A send is on its way. */
  sending?: boolean;
  stopping?: boolean;
  placeholder: string;
  label: string;
  inputRef?: Ref<HTMLTextAreaElement>;
  /** A line under the box (an error), or null. */
  note?: string | null;
  /** A quiet line under the box (`THE NEW AGENT HAS NOT SEEN THE EARLIER MESSAGES`). */
  quiet?: string | null;
  /** The chat it writes to (`data-chat-composer`, so the picker can focus it after a start). */
  chatKey?: string;
  /** The bottom row's controls, left (`+`, the preset) and right (agent and model, usage). */
  start?: ReactNode;
  end?: ReactNode;
};

export function Composer({ draft, onDraft, onSend, onStop, running, blocked, sending = false, stopping = false, placeholder, label, inputRef, note = null, quiet = null, chatKey, start, end }: ComposerProps) {
  const lineRef = useRef<HTMLDivElement>(null);
  const uid = useId();
  const [open, setOpen] = useState<string | null>(null);
  const files = draft.files ?? [];

  // Grow with the text: whole lines, up to eight, then scroll.
  useLayoutEffect(() => {
    const el = lineRef.current?.querySelector("textarea");
    if (!el) return;
    const cs = getComputedStyle(el);
    const line = parseFloat(cs.lineHeight) || 22;
    const pad = parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom);
    el.style.height = "auto";
    const { height, scrolls } = boxHeight(el.scrollHeight, line, pad);
    el.style.height = `${height}px`;
    el.style.overflowY = scrolls ? "auto" : "hidden";
  }, [draft.text]);

  const ready = canSend(draft) && !running && !blocked && !sending;

  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    const act = keyAction({ key: e.key, shiftKey: e.shiftKey, ctrlKey: e.ctrlKey, altKey: e.altKey, metaKey: e.metaKey, isComposing: e.nativeEvent.isComposing });
    if (act !== "send") return;
    e.preventDefault();
    if (ready) onSend();
  };

  const onPaste = (e: ClipboardEvent<HTMLTextAreaElement>) => {
    const text = e.clipboardData.getData("text/plain");
    const next = pasteInto(draft, text);
    if (!next) return;
    e.preventDefault();
    onDraft(next);
  };

  // Why nothing can be sent is said by the band above the composer (gate-band, the locked band).
  const hint = running && canSend(draft) && !blocked ? "ONE TURN AT A TIME" : null;
  const under = note ? (
    <span className={styles.note} role="alert">
      {note}
    </span>
  ) : hint ? (
    <span className={styles.hint}>{hint}</span>
  ) : quiet ? (
    <span className={styles.hint} role="status">
      {quiet}
    </span>
  ) : null;

  return (
    <div className={styles.wrap}>
      <div className={cx(styles.box, blocked && styles.blocked)} data-running={running || undefined}>
        {(files.length > 0 || draft.pastes.length > 0) && (
          <ul className={styles.attached} aria-label="Attached">
            {files.map((f) => (
              <li key={`f:${f}`} className={styles.chip}>
                <span className={styles.chipWords} title={f}>
                  <Icon name="file" size={12} />
                  <span className={styles.chipName}>{f}</span>
                </span>
                <button type="button" className={styles.chipX} aria-label={`Remove ${f}`} onClick={() => onDraft(removeFile(draft, f))}>
                  <Icon name="cross" size={11} />
                </button>
              </li>
            ))}
            {draft.pastes.map((p) => (
              <li key={p.id} className={cx(styles.chip, styles.paste)} data-open={open === p.id || undefined}>
                <span className={styles.chipHead}>
                  <button
                    type="button"
                    className={styles.pasteToggle}
                    aria-expanded={open === p.id}
                    aria-controls={`${uid}-${p.id}`}
                    onClick={() => setOpen((o) => (o === p.id ? null : p.id))}
                  >
                    <Icon name="file" size={12} />
                    {pasteLabel(p.text)}
                    <Icon name="chevron" size={11} className={styles.pasteChev} />
                  </button>
                  <button type="button" className={styles.chipX} aria-label={`Remove the pasted text (${p.text.length} characters)`} onClick={() => onDraft(removePaste(draft, p.id))}>
                    <Icon name="cross" size={11} />
                  </button>
                </span>
                {open === p.id && (
                  <pre id={`${uid}-${p.id}`} className={styles.pasteText} tabIndex={0}>
                    {p.text}
                  </pre>
                )}
              </li>
            ))}
          </ul>
        )}
        <div ref={lineRef} className={styles.line}>
          <textarea
            ref={inputRef}
            data-chat-composer={chatKey}
            className={styles.input}
            rows={1}
            value={draft.text}
            placeholder={placeholder}
            aria-label={label}
            aria-describedby={`${uid}-keys${under ? ` ${uid}-hint` : ""}`}
            aria-keyshortcuts="Enter Shift+Enter"
            disabled={blocked !== null}
            spellCheck
            onChange={(e) => onDraft({ ...draft, text: e.target.value })}
            onKeyDown={onKeyDown}
            onPaste={onPaste}
          />
        </div>
        <div className={styles.tools}>
          <span className={styles.toolsStart}>{start}</span>
          <span className={styles.toolsEnd}>
            {end}
            {running && onStop ? (
              <button type="button" className={styles.stop} aria-label="Stop" title="Stop" onClick={onStop} disabled={stopping} aria-busy={stopping || undefined}>
                <span className={styles.stopSquare} aria-hidden="true" />
              </button>
            ) : (
              <button type="button" className={styles.send} aria-label="Send" title="Send" disabled={!ready} aria-busy={sending || undefined} onClick={onSend}>
                <Icon name="arrow" size={15} />
              </button>
            )}
          </span>
        </div>
      </div>
      <span id={`${uid}-keys`} className="sr-only">
        Enter sends. Shift+Enter starts a new line.
      </span>
      {under && (
        <p className={styles.under} id={`${uid}-hint`}>
          {under}
        </p>
      )}
    </div>
  );
}
