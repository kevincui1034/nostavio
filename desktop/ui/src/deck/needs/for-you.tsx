// Round 7: `ANSWERED FOR YOU · n` in the submit review (the `Ready to send` card): each answer
// Automatic mode chose, its question, the answer, the rule in plain words, and `Change` (the
// field's other options, or a box for text). A change goes to the host (`apps.edit_answer`: set
// on the form, read back, kept as yours), and the row leaves the list (its source is then you).
// A refusal shows the host's sentence (a multi-step site: change it there in the takeover view).

import { useState } from "react";
import { editAnswer } from "../../host/actions";
import type { Answer } from "../../host/gen";
import { cx } from "../../theme/parts";
import { answeredForYou, editFailLine, otherOptions, ruleWords } from "./direct.logic";
import styles from "./for-you.module.css";

export function ForYouList({ appId, answers, busy }: { appId: string; answers: readonly Answer[]; busy: boolean }) {
  const rows = answeredForYou(answers);
  if (rows.length === 0) return null;
  return (
    <section className={styles.block} aria-label={`Answered for you, ${rows.length}`}>
      <p className={styles.label}>
        ANSWERED FOR YOU · {rows.length}
      </p>
      <ul className={styles.rows}>
        {rows.map((a) => (
          <ForYouRow key={a.question} appId={appId} a={a} busy={busy} />
        ))}
      </ul>
    </section>
  );
}

function ForYouRow({ appId, a, busy }: { appId: string; a: Answer; busy: boolean }) {
  const [open, setOpen] = useState(false);
  const [sending, setSending] = useState<string | null>(null);
  const [text, setText] = useState(a.answer);
  const [error, setError] = useState<string | null>(null);
  const others = otherOptions(a);
  const choice = (a.options ?? []).length > 0;

  const send = (value: string) => {
    const v = value.trim();
    if (!v || sending !== null || v === a.answer) return;
    setError(null);
    setSending(v);
    editAnswer(appId, a.question, v).then(
      () => setSending(null),
      (e) => {
        setSending(null);
        setError(editFailLine(e));
      },
    );
  };

  return (
    <li className={styles.row} data-open={open || undefined}>
      <span className={styles.question}>{a.question}</span>
      <span className={styles.line}>
        <span className={styles.answer}>{a.answer}</span>
        <button
          type="button"
          className={styles.change}
          aria-expanded={open}
          aria-disabled={busy || undefined}
          onClick={() => {
            if (busy) return;
            setOpen((o) => !o);
            setError(null);
          }}
        >
          {open ? "Keep it" : "Change"}
        </button>
      </span>
      <span className={styles.rule}>{ruleWords(a)}</span>
      {open &&
        (choice ? (
          <span className={styles.options} role="group" aria-label={`Change: ${a.question}`}>
            {others.map((o) => (
              <button
                key={o}
                type="button"
                className={cx(styles.option)}
                data-picked={sending === o || undefined}
                aria-disabled={sending !== null || undefined}
                onClick={() => send(o)}
              >
                {o}
              </button>
            ))}
          </span>
        ) : (
          <form
            className={styles.edit}
            onSubmit={(event) => {
              event.preventDefault();
              send(text);
            }}
          >
            <input className={styles.input} value={text} onChange={(e) => setText(e.target.value)} aria-label={`Change: ${a.question}`} readOnly={sending !== null} />
            <button type="submit" className={styles.option} aria-disabled={sending !== null || !text.trim() || text.trim() === a.answer || undefined}>
              Save
            </button>
          </form>
        ))}
      {error && (
        <span className={styles.error} role="alert">
          {error}
        </span>
      )}
    </li>
  );
}
