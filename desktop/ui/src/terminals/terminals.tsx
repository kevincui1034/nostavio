// Terminals (design spec section 11): an ink instrument panel filling the stage, the sessions
// as folder tabs along its top edge, `+ New terminal`, and where they run. The screen is
// xterm.js (screens.ts) fed by `attachTerminal`; keys go to `term.input` in order.
//
// States: loading, no sessions (`No terminals`), host offline (`HOST NOT RUNNING`),
// reconnecting (the screen stays; `RECONNECTING` in the tab row), attach failed (the reason
// once, `Try again`), ended (`ENDED · EXIT 0` over the last screen, read-only). A terminal the
// window opened to install an agent or sign in to it has a strip under its screen
// (setup-strip.tsx): what is happening, what comes next, and the way back.

import { useEffect, useMemo, useRef, useState, useSyncExternalStore, type KeyboardEvent } from "react";
import { closeTerminalTab, openTerminalTab, refreshTerminals } from "../host/actions";
import type { TermSession } from "../host/gen";
import { useConn, useTerminals } from "../host/store";
import { asHostError } from "../host/transport";
import { useSetupTerm } from "../setup/agent-setup";
import { navigate } from "../shell/router";
import { Stage } from "../shell/stage";
import { Icon, InkPill, cx } from "../theme/parts";
import type { TerminalsViewProps } from "./contracts";
import { SetupStrip } from "./setup-strip";
import styles from "./terminals.module.css";

// xterm.js loads with the view, not with the window (its own chunk): the deck never pays for
// it, and a screen that cannot load leaves the rest of the window working.
type Screens = typeof import("./screens");
let screensLoad: Promise<Screens> | null = null;
const loadScreens = () => (screensLoad ??= import("./screens"));

function useScreens(): Screens | "failed" | null {
  const [mod, setMod] = useState<Screens | "failed" | null>(null);
  useEffect(() => {
    let on = true;
    loadScreens().then(
      (m) => on && setMod(m),
      () => on && setMod("failed"),
    );
    return () => {
      on = false;
    };
  }, []);
  return mod;
}

/** Tab labels: the title in caps, numbered when two sessions share one. */
function labels(list: TermSession[]): Map<string, string> {
  const seen = new Map<string, number>();
  const total = new Map<string, number>();
  list.forEach((s) => total.set(s.title, (total.get(s.title) ?? 0) + 1));
  const out = new Map<string, string>();
  list.forEach((s) => {
    const n = (seen.get(s.title) ?? 0) + 1;
    seen.set(s.title, n);
    const base = s.title.toUpperCase();
    out.set(s.id, (total.get(s.title) ?? 0) > 1 ? `${base} ${n}` : base);
  });
  return out;
}

function ScreenPane({ screens, session, label }: { screens: Screens; session: TermSession; label: string }) {
  const box = useRef<HTMLDivElement>(null);
  const screen = screens.screenFor(session.id, session.alive);
  const snap = useSyncExternalStore(screen.subscribe, screen.getSnapshot, screen.getSnapshot);
  const setup = useSetupTerm(session.id);

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const unmount = screen.mount(el);
    screen.focus();
    return unmount;
  }, [screen]);

  useEffect(() => {
    screen.setAlive(session.alive);
  }, [screen, session.alive]);

  const ended = !session.alive;
  // The code from `term.closed` if this page heard it, else the one the host recorded.
  const exit = snap.exitCode ?? session.exitCode;
  return (
    <div className={styles.pane} role="tabpanel" aria-label={label} data-strip={setup ? "" : undefined}>
      <div ref={box} className={styles.screenBox} data-ended={ended || undefined} />
      {ended && (
        <p className={styles.ended}>
          <span className={styles.endedRing} aria-hidden="true" />
          ENDED{exit !== null ? ` · EXIT ${exit}` : ""}
        </p>
      )}
      {snap.phase === "failed" && (
        <div className={styles.failed} role="alert">
          <p className={styles.failedWhy}>{snap.error ?? "Could not attach"}</p>
          <button type="button" className={styles.ghost} onClick={() => void screen.attach()}>
            Try again
          </button>
        </div>
      )}
      {setup && <SetupStrip term={setup} session={session} exitCode={exit ?? null} />}
    </div>
  );
}

function Tab({
  session,
  label,
  on,
  onSelect,
  onClose,
  onKey,
}: {
  session: TermSession;
  label: string;
  on: boolean;
  onSelect: () => void;
  onClose: () => void;
  onKey: (e: KeyboardEvent<HTMLButtonElement>) => void;
}) {
  return (
    <div className={cx(styles.tab, on && styles.tabOn)} role="presentation">
      <button
        type="button"
        role="tab"
        id={`term-tab-${session.id}`}
        aria-selected={on}
        tabIndex={on ? 0 : -1}
        className={styles.tabMain}
        onClick={onSelect}
        onKeyDown={onKey}
      >
        <span className={session.alive ? styles.dotLive : styles.dotEnded} aria-hidden="true" />
        <span className={styles.tabLabel}>{label}</span>
        <span className={styles.srOnly}>{session.alive ? "running" : "ended"}</span>
      </button>
      <button type="button" className={styles.tabClose} aria-label={`Close ${label.toLowerCase()}`} onClick={onClose}>
        <Icon name="cross" size={12} />
      </button>
    </div>
  );
}

export function TerminalsView({ sessionId }: TerminalsViewProps) {
  const terms = useTerminals();
  const { conn, host } = useConn();
  const [opening, setOpening] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const tabsRef = useRef<HTMLDivElement>(null);
  const screens = useScreens();
  const mod = screens === "failed" ? null : screens;

  const live = conn.state === "connected" || conn.state === "demo";
  const reconnecting = conn.state === "reconnecting";
  const offline = conn.state === "offline";

  // `term.list` on entry and whenever the host comes (back) up.
  useEffect(() => {
    if (!live) return;
    refreshTerminals().catch(() => {});
  }, [live]);

  const list = useMemo(() => (terms.status === "ready" ? terms.value : []), [terms]);
  const names = useMemo(() => labels(list), [list]);
  const current = list.find((t) => t.id === sessionId) ?? list[0];

  // Screens of sessions the host no longer lists go away.
  useEffect(() => {
    if (terms.status === "ready") mod?.pruneScreens(new Set(terms.value.map((s) => s.id)));
  }, [terms, mod]);

  const select = (id: string) => navigate({ view: "terminals", sessionId: id }, "replace");

  const open = async () => {
    if (opening) return;
    setOpening(true);
    setProblem(null);
    try {
      const { cols, rows } = mod?.newScreenSize() ?? { cols: 120, rows: 32 };
      const s = await openTerminalTab(cols, rows);
      select(s.id);
    } catch (e) {
      setProblem(asHostError(e).message);
    } finally {
      setOpening(false);
    }
  };

  const close = async (s: TermSession) => {
    setProblem(null);
    const at = list.findIndex((x) => x.id === s.id);
    try {
      await closeTerminalTab(s.id);
      mod?.dropScreen(s.id);
      if (current?.id === s.id) {
        const next = list[at + 1] ?? list[at - 1];
        navigate({ view: "terminals", sessionId: next && next.id !== s.id ? next.id : null }, "replace");
      }
    } catch (e) {
      setProblem(asHostError(e).message);
    }
  };

  const onTabKey = (e: KeyboardEvent<HTMLButtonElement>, index: number) => {
    let to = -1;
    if (e.key === "ArrowRight") to = (index + 1) % list.length;
    else if (e.key === "ArrowLeft") to = (index - 1 + list.length) % list.length;
    else if (e.key === "Home") to = 0;
    else if (e.key === "End") to = list.length - 1;
    if (to < 0) return;
    e.preventDefault();
    select(list[to].id);
    tabsRef.current?.querySelector<HTMLButtonElement>(`#term-tab-${CSS.escape(list[to].id)}`)?.focus();
  };

  const where = host.kind === "remote" ? `RUNS ON ${host.name.toUpperCase()}` : "RUNS ON THIS PC";
  const empty = terms.status === "ready" && list.length === 0;

  let body;
  if (offline && !current) {
    body = (
      <div className={styles.state}>
        <span className={styles.stateGlyph} aria-hidden="true" />
        <p className={styles.stateMono}>HOST NOT RUNNING</p>
      </div>
    );
  } else if (current && screens === "failed") {
    body = (
      <div className={styles.state} role="alert">
        <p className={styles.failedWhy}>The terminal screen did not load.</p>
      </div>
    );
  } else if (current && mod) {
    body = <ScreenPane key={current.id} screens={mod} session={current} label={names.get(current.id) ?? current.title} />;
  } else if (current) {
    body = null;
  } else if (empty) {
    body = (
      <div className={styles.state}>
        <p className={styles.stateTitle}>No terminals</p>
        <InkPill icon="plus" className={styles.pillOnInk} onClick={() => void open()} disabled={opening || !live}>
          New terminal
        </InkPill>
      </div>
    );
  } else if (terms.status === "failed" && live) {
    body = (
      <div className={styles.state} role="alert">
        <p className={styles.failedWhy}>{terms.error}</p>
        <button type="button" className={styles.ghost} onClick={() => void refreshTerminals().catch(() => {})}>
          Try again
        </button>
      </div>
    );
  } else {
    body = (
      <div className={styles.state}>
        <p className={styles.stateMono}>{reconnecting ? "RECONNECTING" : "CONNECTING"}</p>
      </div>
    );
  }

  return (
    <Stage fig="07" figLabel="TERMINALS" layout="panel">
      <div className={styles.panel}>
        <div className={styles.rail}>
          <div ref={tabsRef} className={styles.tabs} role="tablist" aria-label="Terminals">
            {list.map((s, i) => (
              <Tab
                key={s.id}
                session={s}
                label={names.get(s.id) ?? s.title}
                on={s.id === current?.id}
                onSelect={() => select(s.id)}
                onClose={() => void close(s)}
                onKey={(e) => onTabKey(e, i)}
              />
            ))}
          </div>
          {list.length > 0 && (
            <button type="button" className={styles.newTab} onClick={() => void open()} disabled={opening || !live}>
              <Icon name="plus" size={12} />
              <span>New terminal</span>
            </button>
          )}
          <div className={styles.railEnd}>
            {problem && (
              <p className={styles.problem} role="alert">
                {problem}
              </p>
            )}
            {reconnecting && current && (
              <p className={styles.reconnecting} role="status">
                <span className={styles.pulse} aria-hidden="true" />
                RECONNECTING
              </p>
            )}
            {offline && current && <p className={styles.reconnecting}>HOST NOT RUNNING</p>}
            <p className={styles.where}>{where}</p>
          </div>
        </div>
        <div className={styles.body}>{body}</div>
      </div>
    </Stage>
  );
}
