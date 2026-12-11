// The shell (design spec section 6): the sky canvas and grain, the 64px top bar, the views with
// their transition, and the approach chart as a backdrop behind every view but the deck.
// `[data-flightdeck]` is on the root (a DOM hook; the chart's `--spin` goes to the top bar's
// `[data-spin-sink]`, never the root, so a frame never restyles the whole window). Shared (shell/* except hosts*): other areas may add, not change.

import { useEffect, useRef, useState, type ReactNode } from "react";
import { BankView } from "../bank/bank";
import { BoardingView } from "../boarding/boarding";
import { ChatView } from "../chat/chat";
import { useAgents } from "../host/actions-chat";
import { Flightdeck } from "../deck/flightdeck";
import { DevicesView } from "../devices/devices";
import { HomeView } from "../home/home";
import { firstRouteRedirect, markLandingDecided } from "../home/landing";
import { useRecordPlaces } from "../home/remember";
import { ImportView } from "../import/import";
import { JobsView } from "../jobs/jobs";
import { useKeepInterrupted } from "../host/interrupted-marks";
import { useStatus } from "../host/store";
import { SettingsView } from "../settings/settings";
import { TerminalsView } from "../terminals/terminals";
import { Backdrop } from "./backdrop";
import { ErrorBoundary } from "./error-boundary";
import { NoticeBar } from "./notice";
import { navigate, type Route, type ViewName } from "./router";
import { TopBar } from "./top-bar";
import { UpdateCard } from "./update-card";
import styles from "./shell.module.css";

const LEAVE_MS = 180;

function renderView(route: Route): ReactNode {
  switch (route.view) {
    case "home":
      return <HomeView />;
    case "deck":
      return <Flightdeck appId={route.appId} sheet={route.sheet ?? null} />;
    case "jobs":
      return <JobsView jobKey={route.key} />;
    case "bank":
      return <BankView sheet={route.sheet} />;
    case "chat":
      return <ChatView chatId={route.chatId} />;
    case "terminals":
      return <TerminalsView sessionId={route.sessionId} />;
    case "devices":
      return <DevicesView />;
    case "settings":
      return <SettingsView page={route.page} row={route.row} />;
    case "boarding":
      return <BoardingView />;
    case "import":
      return <ImportView />;
    case "takeover":
      return null;
  }
}

type Shown = { key: ViewName; route: Route };

/**
 * The current view rises in (260ms); the one leaving fades and sinks 12px (180ms). Both keep
 * their React identity (keyed by view name), so nothing remounts mid-change.
 *
 * Focus, the same for every view: a view that takes focus itself (the dossier's heading, the
 * terminal's screen) keeps it; otherwise, when focus was left behind (on the page, or inside the
 * view going out, which is inert), it moves to the incoming view. A change made from the top bar
 * keeps focus on the top bar.
 */
function ViewHost({ route }: { route: Route }) {
  const [shown, setShown] = useState<Shown>({ key: route.view, route });
  const [leaving, setLeaving] = useState<Shown | null>(null);
  const current = useRef<HTMLDivElement>(null);
  if (shown.key !== route.view) {
    setLeaving(shown);
    setShown({ key: route.view, route });
  } else if (shown.route !== route) {
    setShown({ key: route.view, route });
  }

  useEffect(() => {
    if (!leaving) return;
    const timer = window.setTimeout(() => setLeaving(null), LEAVE_MS);
    return () => window.clearTimeout(timer);
  }, [leaving]);

  const first = useRef(true);
  useEffect(() => {
    if (first.current) {
      first.current = false;
      return;
    }
    // After the incoming view's own effects (which may focus something of their own).
    const frame = requestAnimationFrame(() => {
      const view = current.current;
      const at = document.activeElement;
      if (!view || (at && view.contains(at))) return;
      const stranded = !at || at === document.body || at.closest("[inert]") !== null;
      if (stranded) view.focus({ preventScroll: true });
    });
    return () => cancelAnimationFrame(frame);
  }, [shown.key]);

  const views = leaving && leaving.key !== shown.key ? [leaving, shown] : [shown];
  return (
    <>
      {views.map((v) => {
        const out = v !== shown;
        return (
          <div
            key={v.key}
            ref={out ? undefined : current}
            className={styles.view}
            data-view={v.key}
            data-leaving={out || undefined}
            tabIndex={-1}
            inert={out}
            aria-hidden={out || undefined}
          >
            {/* A view that throws while drawing shows its own message; the rest of the window goes on. */}
            <ErrorBoundary scope="view" view={v.key}>
              {renderView(v.route)}
            </ErrorBoundary>
          </div>
        );
      })}
    </>
  );
}

/**
 * The first route (once per session): the window lands on Home (`#/home`, or no hash); a host
 * whose first run is not done goes on to boarding instead (home/landing.ts).
 */
function useBoardingRedirect(route: Route) {
  const status = useStatus();
  const agents = useAgents();
  const sent = useRef(false);
  useEffect(() => {
    if (sent.current || status.status !== "ready" || agents.status === "loading") return;
    sent.current = true;
    markLandingDecided();
    const next = firstRouteRedirect(route, status.value, agents.status === "ready" ? agents.value : null);
    if (next) navigate(next, "replace");
  }, [status, agents, route]);
}

export function Shell({ route }: { route: Route }) {
  useBoardingRedirect(route);
  // Home's memory: the last place with an object and the last time here, per host.
  useRecordPlaces(route);
  // The marks an update left on interrupted applications: dropped as they clear or expire.
  useKeepInterrupted();
  const deck = route.view === "deck";
  return (
    <div className={styles.root} data-flightdeck="">
      <TopBar route={route} />
      <div className={styles.body}>
        <Backdrop on={!deck} />
        <ViewHost route={route} />
      </div>
      {/* This window's update, bottom right, over every view (not modal; update-card.tsx). */}
      <UpdateCard route={route} />
      {/* Something went wrong where the page has no line of its own, bottom left (notice.tsx). */}
      <NoticeBar view={route.view} />
    </div>
  );
}
