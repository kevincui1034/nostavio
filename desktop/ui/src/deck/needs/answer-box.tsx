// The question's answer box (needs.tsx `QuestionField`): a text area that starts one line high
// and grows with the answer, so an essay question is written in a box, not a one-line field.
// Enter sends (submits the surrounding form, the same send control); Shift+Enter breaks the
// line. It reports when it holds more than one line, so the field can drop its pill ends.

import { useLayoutEffect, useRef } from "react";
import { boxHeight, sendsOnEnter } from "./answer-box.logic";
import styles from "./answer-box.module.css";

export function AnswerBox({
  value,
  onChange,
  label,
  readOnly,
  onMulti,
  className,
}: {
  value: string;
  onChange: (text: string) => void;
  label: string;
  readOnly: boolean;
  /** The box holds more than one line now. */
  onMulti: (multi: boolean) => void;
  className?: string;
}) {
  const ref = useRef<HTMLTextAreaElement>(null);

  // Height follows the content (measured at one line first, so it also shrinks).
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const css = getComputedStyle(el);
    const min = parseFloat(css.minHeight) || 0;
    el.style.height = "auto";
    const { height, multi } = boxHeight(el.scrollHeight, parseFloat(css.lineHeight), min);
    el.style.height = `${height}px`;
    onMulti(multi);
  }, [value, onMulti]);

  return (
    <textarea
      ref={ref}
      className={[styles.box, className].filter(Boolean).join(" ")}
      rows={1}
      value={value}
      onChange={(event) => onChange(event.target.value)}
      onKeyDown={(event) => {
        if (!sendsOnEnter({ key: event.key, shiftKey: event.shiftKey, isComposing: event.nativeEvent.isComposing })) return;
        event.preventDefault();
        event.currentTarget.form?.requestSubmit();
      }}
      aria-label={label}
      placeholder="Your answer"
      readOnly={readOnly}
      enterKeyHint="send"
      autoComplete="off"
    />
  );
}
