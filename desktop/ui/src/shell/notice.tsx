// The window's notice (host/notice.ts): one line, bottom left, over every view, never modal. It
// stays until `×`, Esc with focus inside, or the next notice. The update card keeps the bottom
// right.

import type { KeyboardEvent } from "react";
import { dismissNotice, useNotice } from "../host/notice";
import { Icon } from "../theme/parts";
import styles from "./notice.module.css";

export function NoticeBar({ view }: { view: string }) {
  const n = useNotice();
  if (!n) return null;
  const onKey = (e: KeyboardEvent<HTMLElement>) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    dismissNotice(n.id);
  };
  return (
    <section key={n.id} className={styles.notice} data-notice="" data-on-view={view} role="alert" onKeyDown={onKey}>
      <p className={styles.text}>{n.text}</p>
      <button type="button" className={styles.close} aria-label="Close" onClick={() => dismissNotice(n.id)}>
        <Icon name="cross" size={12} />
      </button>
    </section>
  );
}
