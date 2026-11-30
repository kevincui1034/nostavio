// The inline "confirm once" every view uses for an action that cannot be undone (the dossier's
// `Stop`, a device's `Revoke`, a saved PC's `Forget`): the button turns into a short question
// with the confirming answer and the safe one. One behaviour everywhere: focus moves to the safe
// answer, Escape (or the safe answer) goes back and returns focus to the button that asked.
//
//   const confirm = useConfirmOnce<string>();
//   confirm.asking === id
//     ? <span {...confirm.group}>… <button {...confirm.safe(id)} onClick={confirm.cancel}>Cancel</button></span>
//     : <button {...confirm.trigger(id)} onClick={() => confirm.ask(id)}>Revoke</button>

import { useCallback, useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from "react";

export function useConfirmOnce<K extends string = string>() {
  const uid = useId();
  const [asking, setAsking] = useState<K | null>(null);
  const last = useRef<K | null>(null);

  useEffect(() => {
    const find = (attr: string, key: K) => document.querySelector<HTMLElement>(`[${attr}="${CSS.escape(uid + key)}"]`);
    if (asking !== null) find("data-confirm-safe", asking)?.focus({ preventScroll: true });
    else if (last.current !== null) find("data-confirm-trigger", last.current)?.focus({ preventScroll: true });
    last.current = asking;
  }, [asking, uid]);

  const cancel = useCallback(() => setAsking(null), []);
  return useMemo(
    () => ({
      asking,
      ask: (key: K) => setAsking(key),
      cancel,
      /** On the button that asks. */
      trigger: (key: K) => ({ "data-confirm-trigger": uid + key }),
      /** On the safe answer (`Cancel`, `No`): it takes focus when the question opens. */
      safe: (key: K) => ({ "data-confirm-safe": uid + key }),
      /** On the question's wrapper: Escape goes back (and is not seen by the view behind). */
      group: {
        role: "group" as const,
        onKeyDown: (event: KeyboardEvent) => {
          if (event.key !== "Escape") return;
          event.preventDefault();
          event.stopPropagation();
          cancel();
        },
      },
    }),
    [asking, cancel, uid],
  );
}
