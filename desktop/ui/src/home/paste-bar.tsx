// `Paste a job link` on Home: the deck's dock, same behaviour (deck/manifest-links.ts: one link
// or several split on whitespace, links that are not links refused here, the rest added by the
// host, the same one mono line after: `NOT A LINK`, `ALREADY ON CHART`, `2 LINKS NOT
// RECOGNISED` with each refused link on hover or focus, `HOST DID NOT ANSWER` / `NOT
// CONNECTED`). Home has no chart for the dart to fly to, so a clean launch says `ADDED` with a
// link to the new application's dossier.

import { useEffect, useId, useRef, useState, type ClipboardEvent, type FormEvent } from "react";
import type { LaunchResult } from "../deck/contracts";
import { DOCK_WORDS, flattenPaste, invalidResult, messageOf, resultOf, sortLinks, splitLinks } from "../deck/manifest-links";
import { addLinks } from "../host/actions";
import type { RejectedLink } from "../host/gen";
import { asHostError } from "../host/transport";
import { navigate } from "../shell/router";
import { prefersReducedMotion } from "../theme/motion";
import { Icon } from "../theme/parts";
import { messageMs } from "../theme/marks";
import styles from "./paste-bar.module.css";


type Message = { text: string; details?: RejectedLink[]; openId?: string };

async function launch(text: string): Promise<LaunchResult> {
  const { valid, invalid } = sortLinks(splitLinks(text));
  if (valid.length === 0) return invalidResult(invalid);
  try {
    return resultOf(await addLinks(valid), invalid);
  } catch (e) {
    return asHostError(e).code === "unavailable" ? { ok: false, reason: "failed", message: "NOT CONNECTED" } : { ok: false, reason: "failed" };
  }
}

export function PasteBar() {
  const detailsId = useId();
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<Message | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const pillRef = useRef<HTMLDivElement>(null);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  const hideIn = (ms: number) => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setMessage(null), ms);
  };
  const say = (next: Message | null) => {
    window.clearTimeout(timer.current);
    setMessage(next);
    if (next) settle(next);
  };
  /** Start (again) the time `m` stays; refused links stay until replaced or the field is edited. */
  const settle = (m: Message) => {
    const ms = messageMs(m);
    if (ms !== null) hideIn(ms);
  };

  const shake = () => {
    if (prefersReducedMotion()) return;
    pillRef.current?.animate(
      [
        { transform: "translateX(0)" },
        { transform: "translateX(-7px)" },
        { transform: "translateX(6px)" },
        { transform: "translateX(-4px)" },
        { transform: "translateX(2px)" },
        { transform: "translateX(0)" },
      ],
      { duration: 440, easing: "cubic-bezier(0.22, 1, 0.36, 1)" },
    );
  };

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    inputRef.current?.focus();
    if (splitLinks(value).length === 0 || busy) return;
    setBusy(true);
    const result = await launch(value);
    setBusy(false);
    const text = messageOf(result);
    const details = result.rejected?.length ? { details: result.rejected } : {};
    if (result.ok) {
      setValue((result.rejected ?? []).map((r) => r.link).join(" "));
      const added = result.ids.length;
      say({ text: text ?? (added === 1 ? "ADDED" : `${added} ADDED`), ...details, ...(added === 1 ? { openId: result.ids[0] } : {}) });
      return;
    }
    say(text ? { text, ...details } : null);
    if (result.reason === "invalid") shake();
  };

  /** A plain input drops new lines: put the pasted links in one space apart instead. */
  const onPaste = (event: ClipboardEvent<HTMLInputElement>) => {
    const text = event.clipboardData.getData("text");
    if (!/\s/.test(text.trim())) return;
    event.preventDefault();
    const el = event.currentTarget;
    const start = el.selectionStart ?? value.length;
    const end = el.selectionEnd ?? value.length;
    const before = value.slice(0, start).trimEnd();
    const inserted = flattenPaste(text);
    setValue([before, inserted, value.slice(end).trimStart()].filter(Boolean).join(" "));
    const caret = (before ? before.length + 1 : 0) + inserted.length;
    requestAnimationFrame(() => el.setSelectionRange(caret, caret));
  };

  return (
    <form className={styles.dock} onSubmit={(e) => void submit(e)} noValidate data-paste-bar="">
      <div ref={pillRef} className={styles.pill}>
        <span className={styles.plus} aria-hidden="true">
          <Icon name="plus" size={15} />
        </span>
        <input
          ref={inputRef}
          className={styles.input}
          type="text"
          inputMode="url"
          enterKeyHint="go"
          value={value}
          onChange={(e) => {
            setValue(e.target.value);
            // The refused links are being fixed: their message has done its work.
            if (message?.details?.length) say(null);
          }}
          onPaste={onPaste}
          placeholder="Paste a job link"
          aria-label="Job link, or several"
          aria-invalid={message?.text === DOCK_WORDS.invalid ? true : undefined}
          autoComplete="off"
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
        />
        <button type="submit" className={styles.go} aria-label="Launch" aria-busy={busy || undefined}>
          <Icon name="arrow" size={15} />
        </button>
      </div>
      <p
        className={styles.message}
        role="status"
        data-on={message ? "" : undefined}
        onPointerEnter={() => window.clearTimeout(timer.current)}
        onPointerLeave={() => message && settle(message)}
        onFocus={() => window.clearTimeout(timer.current)}
        onBlur={() => message && settle(message)}
      >
        {message?.details?.length ? (
          <span
            className={styles.why}
            tabIndex={0}
            aria-describedby={detailsId}
          >
            {message.text}
            <span className={styles.whyMark} aria-hidden="true">
              ?
            </span>
          </span>
        ) : (
          message?.text
        )}
        {message?.openId && (
          <button type="button" className={styles.open} onClick={() => message.openId && navigate({ view: "deck", appId: message.openId })}>
            Open
          </button>
        )}
      </p>
      {message?.details?.length ? (
        <ul id={detailsId} role="tooltip" className={styles.refused}>
          {message.details.map((r) => (
            <li key={r.link}>
              <span className={styles.refusedLink}>{r.link}</span>
              <span className={styles.refusedWhy}>{r.reason}</span>
            </li>
          ))}
        </ul>
      ) : null}
    </form>
  );
}
