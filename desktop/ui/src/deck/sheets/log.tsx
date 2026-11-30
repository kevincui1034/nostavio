// LogSheet (forked from the website): everything the host did, oldest first, with expandable
// evidence, in local time. Owned by area 2 (Dossier).

import { useId, useLayoutEffect, useRef, useState } from "react";
import { clockSeconds } from "../../host/time";
import { Icon, cx } from "../../theme/parts";
import type { SheetProps } from "../contracts";
import type { LogDetail, LogEntry, SheetId } from "../model";
import { EASE_OUT, SheetHead, prefersReducedMotion } from "./sheet-parts";
import styles from "./log.module.css";

const JUMP_LABEL: Record<SheetId, string> = {
  proof: "→ PROOF",
  resume: "→ RESUME",
  answers: "→ ANSWERS",
  log: "→ LOG",
  track: "→ TRACK",
  posting: "→ POSTING",
};

/** The element that scrolls this sheet (owned by the frame). */
function findScroller(from: HTMLElement | null): HTMLElement | null {
  const marked = from?.closest<HTMLElement>("[data-sheet-body]");
  if (marked) return marked;
  for (let el = from?.parentElement ?? null; el && el !== document.body; el = el.parentElement) {
    const { overflowY } = getComputedStyle(el);
    if (overflowY !== "visible" && overflowY !== "clip") return el;
  }
  return null;
}

export function LogSheet({ app, active, onJump }: SheetProps) {
  const uid = useId();
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const rootRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLOListElement>(null);
  const known = useRef<Set<string> | null>(null);
  const scroll = useRef({ el: null as HTMLElement | null, pinned: true, first: true });

  const live = app.status === "flying" || app.status === "needs-you";
  const ghost = app.status === "flying" && app.doing ? app.doing : null;

  // Track whether the reader is at the bottom of the frame's scroller.
  useLayoutEffect(() => {
    const s = scroll.current;
    const el = findScroller(rootRef.current);
    s.el = el;
    if (!el) return;
    const measure = () => {
      s.pinned = el.scrollHeight - el.scrollTop - el.clientHeight < 8;
    };
    measure();
    el.addEventListener("scroll", measure, { passive: true });
    return () => el.removeEventListener("scroll", measure);
  }, []);

  // A live log opens at its newest entry.
  useLayoutEffect(() => {
    const s = scroll.current;
    if (!active || !s.first) return;
    s.first = false;
    if (live && s.el) {
      s.el.scrollTop = s.el.scrollHeight;
      s.pinned = true;
    }
  }, [active, live]);

  // Stay pinned to the bottom as rows arrive, but only if we already were.
  useLayoutEffect(() => {
    const s = scroll.current;
    if (s.el && s.pinned) s.el.scrollTop = s.el.scrollHeight;
  }, [app.log, ghost, app.status]);

  // Entries added while mounted flip down into place; the ones present at mount do not.
  useLayoutEffect(() => {
    const ids = app.log.map((e) => e.id);
    if (!known.current) {
      known.current = new Set(ids);
      return;
    }
    const seen = known.current;
    const fresh = ids.filter((id) => !seen.has(id));
    fresh.forEach((id) => seen.add(id));
    const list = listRef.current;
    if (!list || fresh.length === 0 || prefersReducedMotion()) return;
    for (const id of fresh) {
      list.querySelector<HTMLElement>(`[data-entry="${CSS.escape(id)}"]`)?.animate(
        [
          { transform: "rotateX(-60deg)", opacity: 0 },
          { transform: "rotateX(0deg)", opacity: 1 },
        ],
        { duration: 420, easing: EASE_OUT },
      );
    }
  }, [app.log]);

  const toggle = (id: string) => setOpen((o) => ({ ...o, [id]: !o[id] }));

  return (
    <div ref={rootRef} className={styles.root}>
      <SheetHead label="FLIGHT LOG" count={app.log.length > 0 ? app.log.length : undefined} />

      {app.log.length === 0 && !ghost && app.status !== "needs-you" && app.status !== "stopped" && (
        <p className={styles.emptyLine}>NOTHING LOGGED YET</p>
      )}

      <ol ref={listRef} className={styles.list}>
        {app.log.map((entry) => (
          <Entry
            key={entry.id}
            entry={entry}
            tone={live && entry.stage === app.stage ? "current" : "done"}
            open={!!open[entry.id]}
            panelId={`${uid}-${entry.id}`}
            onToggle={() => toggle(entry.id)}
            onJump={onJump}
          />
        ))}

        {ghost && (
          <li className={cx(styles.entry, styles.ghost)} data-tone="ghost">
            <span className={styles.time} />
            <span className={styles.rail} aria-hidden="true">
              <span className={styles.trail} />
              <svg className={styles.spinner} width="14" height="14" viewBox="0 0 14 14" fill="none">
                <circle cx="7" cy="7" r="5.5" stroke="currentColor" strokeOpacity="0.18" strokeWidth="1.5" />
                <path d="M7 1.5a5.5 5.5 0 0 1 5.5 5.5" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
              </svg>
            </span>
            <div className={styles.body}>
              <p className={styles.line}>
                {/* `doing` is the host's latest line; when that is the last entry, do not say it twice. */}
                <span className={styles.text}>{ghost === app.log[app.log.length - 1]?.text ? "Working" : ghost}</span>
              </p>
            </div>
          </li>
        )}

        {app.status === "needs-you" && (
          <li className={styles.entry} data-tone="needs">
            <time className={styles.time} dateTime={app.updatedAt}>
              {clockSeconds(app.updatedAt)}
            </time>
            <span className={styles.rail} aria-hidden="true">
              <span className={styles.node} />
            </span>
            <div className={styles.body}>
              <p className={styles.line}>
                <span className={cx(styles.text, styles.strong)}>Waiting for you</span>
              </p>
            </div>
          </li>
        )}

        {app.status === "stopped" && app.stopReason && (
          <li className={styles.entry} data-tone="stopped">
            <time className={styles.time} dateTime={app.updatedAt}>
              {clockSeconds(app.updatedAt)}
            </time>
            <span className={styles.rail} aria-hidden="true">
              <span className={styles.node}>
                <Icon name="cross" size={9} />
              </span>
            </span>
            <div className={styles.body}>
              <p className={styles.line}>
                <span className={cx(styles.text, styles.stopText)}>{app.stopReason}</span>
              </p>
            </div>
          </li>
        )}
      </ol>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* One entry                                                          */
/* ------------------------------------------------------------------ */

function Entry({
  entry,
  tone,
  open,
  panelId,
  onToggle,
  onJump,
}: {
  entry: LogEntry;
  tone: "current" | "done";
  open: boolean;
  panelId: string;
  onToggle: () => void;
  onJump: (sheet: SheetId) => void;
}) {
  const { detail, jump } = entry;
  return (
    <li className={styles.entry} data-entry={entry.id} data-tone={tone}>
      <time className={styles.time} dateTime={entry.at}>
        {clockSeconds(entry.at)}
      </time>
      <span className={styles.rail} aria-hidden="true">
        <span className={styles.node} />
      </span>
      <div className={styles.body}>
        <div className={styles.line}>
          {detail ? (
            <button
              type="button"
              className={styles.toggle}
              aria-expanded={open}
              aria-controls={panelId}
              onClick={onToggle}
            >
              <span className={styles.text}>{entry.text}</span>
              <Icon name="chevron" size={14} className={styles.chevron} />
            </button>
          ) : (
            <span className={styles.text}>{entry.text}</span>
          )}
          {jump && (
            <button type="button" className={styles.jump} onClick={() => onJump(jump)}>
              {JUMP_LABEL[jump]}
            </button>
          )}
        </div>
        {detail && (
          <div id={panelId} className={styles.panel} data-open={open || undefined} inert={!open}>
            <div className={styles.panelInner}>
              <Detail detail={detail} />
            </div>
          </div>
        )}
      </div>
    </li>
  );
}

function Detail({ detail }: { detail: LogDetail }) {
  switch (detail.kind) {
    case "fields":
      return (
        <ul className={styles.fields}>
          {detail.fields.map((field) => (
            <li key={field.label} className={styles.field}>
              <span className={styles.fieldLabel}>{field.label}</span>
              <span className={cx(styles.fieldValue, !field.value && styles.empty)}>{field.value || "—"}</span>
              <span className={styles.tag} data-source={field.source}>
                {field.source === "you" ? "YOU" : "PROFILE"}
              </span>
            </li>
          ))}
        </ul>
      );
    case "file":
      return (
        <span className={styles.chip}>
          <svg width="14" height="16" viewBox="0 0 14 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d="M8.5 1.25H3A1.75 1.75 0 0 0 1.25 3v10A1.75 1.75 0 0 0 3 14.75h8A1.75 1.75 0 0 0 12.75 13V5.5L8.5 1.25Z" />
            <path d="M8.5 1.25V5.5h4.25" />
          </svg>
          <span className={styles.chipName}>{detail.name}</span>
          <span className={styles.chipMeta}>{detail.size}</span>
        </span>
      );
    case "link":
      return (
        <span className={styles.chip}>
          <Icon name="lock" size={12} />
          <span className={styles.chipHost}>{detail.host}</span>
        </span>
      );
    case "lines":
      return (
        <ul className={styles.lines}>
          {detail.items.map((item, i) => (
            <li key={`${i}-${item}`}>{item}</li>
          ))}
        </ul>
      );
    case "matches":
      return (
        <div className={styles.matches}>
          <p className={styles.score}>
            <span className={styles.scoreNum}>{detail.matched}</span>
            <span className={styles.scoreOf}>/ {detail.total}</span>
          </p>
          <ul className={styles.pills}>
            {detail.items.map((item) => (
              <li key={item}>{item}</li>
            ))}
          </ul>
        </div>
      );
  }
}
