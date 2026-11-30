// Settings (design spec section 10; `plans/nostavio-settings-pages.md`): one paper sheet over the
// backdrop, under the stage's `FIG. 05 · SETTINGS` annotation, in two columns with their own
// scrolls: the rail (the PC's name, `Search settings`, the pages in groups, the `Basic |
// Advanced` switch) and the chosen page (its serif title, one plain sentence, its blocks). One
// page is mounted at a time. The route names the page and, from a link or a search, a row to
// bring into view (`#/settings/<page>/<row>`); the bare route opens the last page viewed this
// session, else the first.
//
// Saving is as it was: every change saves at once (the whole object, through `saveSettings`),
// shows `SAVED` by its block's heading, and on failure the store puts the old value back and the
// block says why. The saver lives here, not in a page, so a mark in flight survives a page change.
// Basic hides rows and pages from view only; a hidden setting keeps its value and keeps working.

import { useEffect, useReducer, useRef, useState } from "react";
import { LONG, saveSettings } from "../host/actions";
import { useAgents } from "../host/actions-chat";
import type { AnswerMode, Settings } from "../host/gen";
import { useBoards, useConn, useLong, useSessions, useSettings, useStatus, useUsage } from "../host/store";
import { asHostError } from "../host/transport";
import { useUpdates } from "../host/updates";
import { navigate, parseHash, type SettingsPageId } from "../shell/router";
import { Stage } from "../shell/stage";
import { prefersReducedMotion } from "../theme/motion";
import { attentionPages } from "./attention";
import { aboutNeedsAttention } from "./updates.logic";
import type { SettingsViewProps } from "./contracts";
import { createHidden, moreLine, type Hidden } from "./level.logic";
import { LevelProvider, setLevel, useHiddenSummary, useLevel } from "./level";
import { FAILED_MS, SAVED_MS, keepBrowserAgent, marksReducer, reasonOf, type SectionId } from "./model";
import { PageBody } from "./page";
import { FIRST_PAGE, needsAdvanced, pageAfterSwitch, pageDef, shown, type Level } from "./pages";
import { Rail } from "./rail";
import type { Kit } from "./sections";
import styles from "./settings.module.css";
import { landing, setWhenHint, whenHint } from "./when-hint";

/** How long a row brought into view keeps its highlight (the boards' fresh-row wash). */
const FLASH_MS = 1600;

/** The last page viewed in this session (the bare route opens it). */
let lastPage: SettingsPageId | null = null;

/** Save marks per section, with their timers. */
function useSaver() {
  const [marks, dispatch] = useReducer(marksReducer, {});
  const seq = useRef(0);
  const timers = useRef(new Set<number>());
  useEffect(() => {
    const set = timers.current;
    return () => set.forEach((t) => window.clearTimeout(t));
  }, []);
  const later = (ms: number, fn: () => void) => {
    const t = window.setTimeout(() => {
      timers.current.delete(t);
      fn();
    }, ms);
    timers.current.add(t);
  };
  /** Run one save for a section: `SAVED` for a moment, or the reason it failed. */
  const run = (section: SectionId, work: () => Promise<unknown>) => {
    const n = ++seq.current;
    dispatch({ type: "start", section, seq: n });
    work().then(
      () => {
        dispatch({ type: "ok", section, seq: n });
        later(SAVED_MS, () => dispatch({ type: "settle", section, seq: n }));
      },
      (e: unknown) => {
        dispatch({ type: "fail", section, seq: n, reason: reasonOf(asHostError(e)) });
        later(FAILED_MS, () => dispatch({ type: "settle", section, seq: n }));
      },
    );
  };
  return { marks, run };
}

export function SettingsView({ page: routePage, row: routeRow }: SettingsViewProps) {
  const settings = useSettings();
  const status = useStatus();
  const usage = useUsage();
  const agents = useAgents();
  const boards = useBoards();
  const sessions = useSessions();
  const updates = useUpdates();
  const { host } = useConn();
  const remote = host.kind === "remote";
  const { marks, run } = useSaver();
  const chrome = useLong(LONG.chrome);
  const level = useLevel();
  const [query, setQuery] = useState("");
  /** The page a link or a search opened in Advanced from Basic (`SHOWING ADVANCED SETTINGS`). */
  const [notice, setNotice] = useState<SettingsPageId | null>(null);
  const [hidden] = useState<Hidden>(createHidden);
  const searchRef = useRef<HTMLInputElement>(null);
  const pageRef = useRef<HTMLDivElement>(null);
  const titleRef = useRef<HTMLHeadingElement>(null);
  // Round 7: the answer mode, for a hit on a row shown only in Automatic (read when it lands).
  const answersRef = useRef<AnswerMode | null>(null);
  const answersNow = settings.status === "ready" ? settings.value.answers : null;
  useEffect(() => {
    answersRef.current = answersNow;
  }, [answersNow]);

  // A link from elsewhere to an Advanced page or row while in Basic: Advanced, at once.
  const forcing = routePage !== undefined && level === "basic" && needsAdvanced(routePage, routeRow);
  if (forcing && notice !== routePage) setNotice(routePage);
  const advanced = level === "advanced" || forcing;
  const shownLevel: Level = advanced ? "advanced" : "basic";
  useEffect(() => {
    if (forcing) setLevel("advanced");
  }, [forcing]);

  const remembered = lastPage && shown(shownLevel, pageDef(lastPage).level) ? lastPage : null;
  const page: SettingsPageId = routePage ?? remembered ?? FIRST_PAGE;
  const def = pageDef(page);
  useEffect(() => {
    lastPage = page;
    // The hint under Answers lasts while its page is open.
    if (whenHint() !== page) setWhenHint(null);
  }, [page]);

  // `Ctrl+F` (`⌘F` on a Mac; either works everywhere) finds a setting while Settings is the open view (the leaving view is still drawn
  // for a moment: it checks the route, so the shortcut never stays taken anywhere else).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || e.key.toLowerCase() !== "f") return;
      if (parseHash(window.location.hash).view !== "settings") return;
      const input = searchRef.current;
      if (!input) return;
      e.preventDefault();
      input.focus();
      input.select();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // A row named by the route: bring it into view once it is drawn (a block may still be loading),
  // mark it for a moment, move focus to it, then drop the row from the route.
  useEffect(() => {
    if (!routePage || !routeRow) return;
    let tries = 0;
    let frame = 0;
    const find = () => {
      // Settings was left meanwhile (this view is the one fading out): leave the route alone.
      if (parseHash(window.location.hash).view !== "settings") return;
      // Round 7: a row drawn only in Automatic, while Answers is Ask me, lands on Answers.
      const land = landing(routePage, routeRow, answersRef.current);
      setWhenHint(land.hint ? routePage : null);
      const el = pageRef.current?.querySelector<HTMLElement>(`[data-row="${CSS.escape(land.row)}"]`);
      if (!el && ++tries < 120) {
        frame = requestAnimationFrame(find);
        return;
      }
      if (el) {
        el.scrollIntoView({ block: "center", behavior: prefersReducedMotion() ? "auto" : "smooth" });
        // The highlight outlives this effect (the route moves on at once); on a row gone with its
        // page, removing it is harmless.
        el.setAttribute("data-flash", "");
        window.setTimeout(() => el.removeAttribute("data-flash"), FLASH_MS);
        focusIn(el);
      }
      navigate({ view: "settings", page: routePage }, "replace");
    };
    frame = requestAnimationFrame(find);
    return () => cancelAnimationFrame(frame);
  }, [routePage, routeRow]);

  const open = (to: SettingsPageId, row?: string) => {
    if (level === "basic" && needsAdvanced(to, row)) {
      setLevel("advanced");
      setNotice(to);
    } else if (to !== page || !row) {
      setNotice(null);
    }
    navigate(row ? { view: "settings", page: to, row } : { view: "settings", page: to }, "replace");
  };

  const switchLevel = (next: Level) => {
    setNotice(null);
    // Leave an Advanced page before Basic is in force, so no render sees Basic on it (which
    // would read as a link asking for Advanced).
    const to = pageAfterSwitch(page, next);
    if (to !== page) navigate({ view: "settings", page: to }, "replace");
    setLevel(next);
  };

  const s = settings.status === "ready" ? settings.value : null;
  const st = status.status === "ready" ? status.value : null;
  const dots = attentionPages({
    status: st,
    settings: s,
    agents: agents.status === "ready" ? agents.value : null,
    boards: boards.status === "ready" ? boards.value : null,
    sessions: sessions.status === "ready" ? sessions.value : null,
    update: aboutNeedsAttention(updates.view, updates.dismissed),
  });

  const kit: Kit | null = s
    ? {
        s,
        st,
        usage: usage.status === "ready" ? usage.value : null,
        remote,
        marks,
        run,
        // A paired PC never sends a browser-agent change (H2: the host PC's own window sets it).
        save: (section: SectionId, next: Settings) => run(section, () => saveSettings(keepBrowserAgent(next, s, remote))),
        prefs: (section: SectionId, patch: Partial<Settings["preferences"]>) => run(section, () => saveSettings({ ...s, preferences: { ...s.preferences, ...patch } })),
        chrome,
      }
    : null;

  return (
    <Stage fig="05" figLabel="SETTINGS" layout="rail-sheet" className={styles.stage}>
      <div className={styles.frame}>
        <Rail
          title={remote ? host.name : "This PC"}
          level={shownLevel}
          page={page}
          dots={dots}
          query={query}
          searchRef={searchRef}
          onQuery={setQuery}
          onOpen={open}
          onLevel={switchLevel}
        />
        <div key={page} ref={pageRef} className={styles.page}>
          <section className={styles.column} aria-labelledby="settings-page-title">
            <header className={styles.top}>
              <h1 id="settings-page-title" ref={titleRef} className={styles.title} tabIndex={-1}>
                {def.title}
              </h1>
              <p className={styles.sentence}>{def.sentence}</p>
              {notice === page && advanced && (
                <p className={styles.notice} role="status">
                  SHOWING ADVANCED SETTINGS
                </p>
              )}
            </header>
            {kit ? (
              <LevelProvider advanced={advanced} hidden={hidden}>
                <PageBody page={page} kit={kit} />
              </LevelProvider>
            ) : (
              <p className={styles.loading}>{settings.status === "failed" ? settings.error : "LOADING"}</p>
            )}
            {kit && !advanced && (
              <MoreLine
                hidden={hidden}
                onShow={() => {
                  switchLevel("advanced");
                  titleRef.current?.focus({ preventScroll: true });
                }}
              />
            )}
          </section>
        </div>
      </div>
    </Stage>
  );
}

/** `4 MORE IN ADVANCED · 1 CHANGED` and `Show`, at the foot of a page that hides rows in Basic. */
function MoreLine({ hidden, onShow }: { hidden: Hidden; onShow: () => void }) {
  const line = moreLine(useHiddenSummary(hidden));
  if (!line) return null;
  return (
    <p className={styles.more}>
      <span>{line}</span>
      <button type="button" className={styles.show} onClick={onShow}>
        Show
      </button>
    </p>
  );
}

/** Focus a row brought into view: the row itself when it takes focus, else its first control. */
function focusIn(el: HTMLElement) {
  const target = el.hasAttribute("tabindex")
    ? el
    : el.querySelector<HTMLElement>("button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), summary, [tabindex]:not([tabindex='-1'])");
  target?.focus({ preventScroll: true });
}
