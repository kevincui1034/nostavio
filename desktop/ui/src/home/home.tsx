// Home (`plans/nostavio-home.md`): where a returning user lands, to get back into what they were
// doing. One paper sheet under `FIG. 00 · HOME`: the state as a serif line (`3 things need
// you.`) over the day and `LAST HERE 2 DAYS AGO`; then, each only when it has something, the
// pick-up card, Needs you, In flight; at 1280px and wider a narrower right column holds While
// you were away and Start something (always there, last). A quiet day is short: the sheet
// takes its content's height. While the data is not in, skeleton lines hold the header's and
// the first rows' places (never a flash of `Nothing needs you.`). The update card (bottom
// right) never covers the sheet: while it shows, the sheet stands beside it.

import { useEffect, useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react";
import { localDay } from "../deck/sheets/track.logic";
import { openChat, useAgents } from "../host/actions-chat";
import type { Chat, ChatItem } from "../host/gen";
import { useApps, useBank, useBoards, useChats, useConn, useDeckApps, useSettings, useStatus, useStore, useTrackingAll } from "../host/store";
import { useNow } from "../host/time";
import { useUpdates } from "../host/updates";
import { useSession as useImportSession } from "../import/session";
import { cardOffer } from "../settings/updates.logic";
import { Stage } from "../shell/stage";
import { awayLines, lastHereWords } from "./away.logic";
import { blockerOf, blocksOf, dayWords, firstNameOf, stateLine } from "./blocks.logic";
import { inFlightOf } from "./flight.logic";
import { needsOf, shownNeeds } from "./needs.logic";
import { pickUpOf } from "./pickup.logic";
import { firstRouteRedirect, landingDecided } from "./landing";
import { useHostKey, useHostSession, useRememberedPlace } from "./remember";
import { AwayBlock, InFlightBlock, NeedsBlock, PickUpCard } from "./sections";
import { StartBlock } from "./start";
import { Strip } from "./strip";
import { stripOf } from "./strip.logic";
import { useHomeJobs } from "./use-home-jobs";
import styles from "./home.module.css";

/** Air between the sheet and the update card. */
const CARD_GAP = 24;
/** Narrower than this, the sheet keeps its place and ends above the card instead. */
const MIN_BESIDE = 520;

/**
 * Keep the sheet clear of the update card while it shows: the sheet moves to the left and
 * narrows to end before the card (`--home-max-w`, `--home-align`), or, when that would leave too
 * little room, ends above it (`--home-reserve`). Written on the stage as custom properties
 * (home.module.css reads them); measured again when the window or the card changes size.
 */
function useClearOfCard(rootRef: RefObject<HTMLElement | null>): void {
  const { view, card, cardAllowed } = useUpdates();
  const showing = cardOffer(card, view, { allowed: cardAllowed, boarding: false }) !== null;
  useLayoutEffect(() => {
    const stage = rootRef.current?.closest<HTMLElement>("[data-layout]");
    if (!stage) return;
    const clear = () => {
      stage.style.removeProperty("--home-max-w");
      stage.style.removeProperty("--home-align");
      stage.style.removeProperty("--home-reserve");
    };
    const el = showing ? document.querySelector<HTMLElement>("[data-update-card]") : null;
    if (!el) {
      clear();
      return;
    }
    const place = () => {
      const pad = parseFloat(getComputedStyle(stage).paddingLeft) || 0;
      const contentLeft = stage.getBoundingClientRect().left + pad;
      const c = el.getBoundingClientRect();
      const beside = c.left - CARD_GAP - contentLeft;
      clear();
      if (beside >= MIN_BESIDE) {
        stage.style.setProperty("--home-max-w", `${Math.floor(beside)}px`);
        stage.style.setProperty("--home-align", "start");
      } else {
        stage.style.setProperty("--home-reserve", `${Math.ceil(window.innerHeight - c.top + CARD_GAP)}px`);
      }
    };
    place();
    const observer = new ResizeObserver(place);
    observer.observe(el);
    window.addEventListener("resize", place);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", place);
      clear();
    };
  }, [showing, rootRef]);
}

/**
 * Chats waiting on the user whose items are not in yet: read once each (`chat.get`, as the chat
 * view does), so the row can say whether a permission card or a question waits. `pending`
 * while those reads run (Home's skeleton holds); a read that fails leaves the plain words.
 */
function useWaitingChats(live: boolean, chats: readonly Chat[] | null, items: Readonly<Record<string, readonly ChatItem[]>>): { pending: boolean } {
  const asked = useRef(new Map<string, "asking" | "done">());
  const [, bump] = useState(0);
  const missing = (chats ?? []).filter((c) => c.state.kind === "needsYou" && !items[c.id]).map((c) => c.id);
  const key = missing.join("|");
  useEffect(() => {
    if (!live || !key) return;
    for (const id of key.split("|")) {
      if (asked.current.has(id)) continue;
      asked.current.set(id, "asking");
      openChat(id)
        .catch(() => undefined)
        .finally(() => {
          asked.current.set(id, "done");
          bump((n) => n + 1);
        });
    }
  }, [live, key]);
  // eslint-disable-next-line react-hooks/refs -- read for the skeleton only; a bump re-renders when a read ends
  return { pending: live && missing.some((id) => asked.current.get(id) !== "done") };
}

export function HomeView() {
  const hostKey = useHostKey();
  const session = useHostSession(hostKey);
  const place = useRememberedPlace(hostKey);
  const { conn, host } = useConn();
  const remote = host.kind === "remote";
  const live = conn.state === "connected" || conn.state === "demo";

  const status = useStatus();
  const agents = useAgents();
  const appsLoad = useApps();
  const apps = useDeckApps();
  const tracking = useTrackingAll();
  const chats = useChats();
  const bank = useBank();
  const boards = useBoards();
  const settings = useSettings();
  const imp = useImportSession();
  const now = useNow(30_000);
  const chatItems = useStore((s) => s.chatItems);
  const chatList = chats.status === "ready" ? chats.value : null;
  const waitingChats = useWaitingChats(live, chatList, chatItems);

  const reviewRows = imp.phase === "review" && imp.review ? imp.review.rows.length : null;
  const reviewSince = imp.since;
  const importReview = useMemo(() => (reviewRows === null ? null : { rows: reviewRows, since: reviewSince }), [reviewRows, reviewSince]);
  const previous = session?.previous ?? null;
  const jobs = useHomeJobs(live, previous !== null, place?.kind === "job" ? place.key : null);

  const st = status.status === "ready" ? status.value : null;
  const agentList = agents.status === "ready" ? agents.value : null;
  const appsReady = appsLoad.status === "ready";
  const rows = tracking.status === "ready" ? tracking.value : null;
  const today = localDay(now);

  const needs = useMemo(
    () =>
      needsOf({
        apps,
        tracking: rows,
        importReview,
        today,
        now,
        noReplySetting: settings.status === "ready" ? settings.value.tracking.noReplyDays : null,
        chats: chatList,
        chatItems,
      }),
    [apps, rows, importReview, today, now, settings, chatList, chatItems],
  );

  const pickRaw = pickUpOf(place, {
    apps: appsReady ? apps : null,
    chats: chats.status === "ready" ? chats.value : chats.status === "failed" ? [] : null,
    job: jobs.job,
    importReview,
    now,
  });
  // Not reachable: nothing to check it against, so no card (rather than a wait that never ends).
  const pick = pickRaw === undefined && !live ? null : pickRaw;

  const flight = useMemo(() => inFlightOf(apps), [apps]);
  const paused = st?.queue.paused ?? false;
  const away = useMemo(
    () =>
      session && appsLoad.status === "ready"
        ? awayLines({
            previous: session.previous,
            start: session.start,
            apps: appsLoad.value,
            boards: boards.status === "ready" ? boards.value : null,
            jobs: jobs.newest ?? null,
            now,
          })
        : [],
    [session, appsLoad, boards, jobs.newest, now],
  );
  const strip = useMemo(() => stripOf(appsReady ? apps : [], rows ?? [], now), [apps, appsReady, rows, now]);

  // A first run is about to be sent on to boarding: not a frame of Home before it.
  const toBoarding = !landingDecided() && st !== null && agents.status !== "loading" && firstRouteRedirect({ view: "home" }, st, agentList) !== null;
  // Everything the first paint decides on: no block may appear or vanish once it is shown.
  const waiting =
    toBoarding ||
    chats.status === "loading" ||
    !session ||
    status.status === "loading" ||
    appsLoad.status === "loading" ||
    agents.status === "loading" ||
    tracking.status === "loading" ||
    pick === undefined ||
    waitingChats.pending ||
    (live && previous !== null && jobs.newest === undefined);
  // Once this host's page has settled it never goes back to the skeleton (a read that starts
  // later, such as a waiting chat's, must not fold the page back to one column).
  const [settledFor, setSettledFor] = useState<string | null>(null);
  if (!waiting && hostKey !== null && settledFor !== hostKey) setSettledFor(hostKey);
  const loading = waiting && (settledFor === null || settledFor !== hostKey);
  const blocks = blocksOf({
    loading,
    pickUp: Boolean(pick),
    needs: needs.rows.length,
    running: flight.total,
    paused,
    away: away.length,
    strip: strip.some((d) => d.sent > 0 || d.followUp),
  });
  // The quiet layout (one column, the narrow sheet) while loading and when nothing needs the
  // left column; the sheet widens with a short transition when the data needs two.
  const leftColumn = blocks.pickUp || blocks.needs || blocks.inFlight;
  const oneColumn = loading || !leftColumn;
  const { shown, more } = shownNeeds(needs.rows, pick?.key ?? null, needs.deck);
  const blocker = loading ? null : blockerOf(st, agentList);
  const name = bank.status === "ready" ? firstNameOf(bank.value.view.identity.name) : null;

  const connWord =
    conn.state === "offline"
      ? "HOST NOT RUNNING"
      : conn.state === "reconnecting"
        ? "RECONNECTING"
        : conn.state === "connecting"
          ? "CONNECTING"
          : appsLoad.status === "failed"
            ? "COULD NOT LOAD"
            : null;
  const date = [dayWords(now), lastHereWords(previous, session?.start ?? now)].filter(Boolean).join(" · ");

  // Keep the sheet clear of the update card.
  const rootRef = useRef<HTMLDivElement>(null);
  useClearOfCard(rootRef);

  return (
    <Stage fig="00" figLabel="HOME" layout="rail-sheet" className={styles.stage}>
      <div ref={rootRef} className={styles.scroll} aria-busy={loading || undefined} data-home="">
        <div className={styles.page} data-cols={oneColumn ? "1" : undefined}>
          <header className={styles.top}>
            <p className={styles.date}>{date}</p>
            {loading ? (
              <h1 className={styles.state}>
                <span className={styles.skeletonTitle} aria-hidden="true" />
                <span className="sr-only">Loading</span>
              </h1>
            ) : (
              <h1 className={styles.state}>{stateLine(needs.count, flight.total, name)}</h1>
            )}
            {connWord && <p className={styles.conn}>{connWord}</p>}
          </header>

          <div className={styles.main} hidden={!loading && !leftColumn}>
            {loading && <Skeleton />}
            {blocks.pickUp && pick && <PickUpCard pick={pick} now={now} />}
            {blocks.needs && <NeedsBlock rows={shown} more={more} now={now} />}
            {blocks.inFlight && (
              <InFlightBlock
                apps={flight.shown}
                total={flight.total}
                paused={
                  paused ? (
                    <p className={styles.paused}>
                      <span className={styles.pausedWord}>QUEUE PAUSED</span>
                      <span>Nothing new starts on {remote ? "that PC" : "this PC"} while it is paused.</span>
                    </p>
                  ) : null
                }
              />
            )}
          </div>

          <div className={styles.side}>
            {blocks.away && <AwayBlock lines={away} />}
            <StartBlock blocker={blocker} remote={remote} matches={jobs.matches} />
            {blocks.strip && <Strip days={strip} />}
          </div>
        </div>
      </div>
    </Stage>
  );
}

/** Three rows' worth of quiet lines where the blocks will be. */
function Skeleton() {
  return (
    <div className={styles.skeleton} aria-hidden="true">
      <span className={styles.skHead} />
      {[0, 1, 2].map((i) => (
        <span key={i} className={styles.skRow}>
          <i />
          <i data-short="" />
        </span>
      ))}
    </div>
  );
}
