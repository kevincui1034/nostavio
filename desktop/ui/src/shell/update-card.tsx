// The update card: bottom right of the main window, over every view, never modal (the page
// behind stays usable and focus stays where it was). It comes up once per version per app start
// when a check finds a newer version (with `Automatic updates` on: when the download is through),
// never during boarding, never in the takeover window (the shell is not mounted there), and in
// the demo only when the `update` flag asks. `Update` downloads and installs from here; the card
// and Settings › About read the same state (`host/updates.ts`), so either shows the other's
// progress. `×` or Esc (focus inside) closes it until the next start; the top bar's chip and the
// About dot stay. Words: `settings/updates.logic.ts` (`cardOffer`, `cardDisplay`). When
// applications wait on the user, `Update` and `Restart to update` first show the warning (their
// names, `Later`, `Update anyway`; `settings/interrupted.logic.ts`), and focus moves to `Later`.

import { useEffect, useRef, type KeyboardEvent } from "react";
import { useApps, useConn } from "../host/store";
import { cancelUpdate, closeUpdateCard, downloadAndInstall, installUpdate, retryUpdate, updateAnyway, updateLater, useUpdates } from "../host/updates";
import { waitingHere, warningWords } from "../settings/interrupted.logic";
import { cardDisplay, cardOffer, runningHere, type UpdateAction } from "../settings/updates.logic";
import { Icon, cx } from "../theme/parts";
import { navigate, type Route } from "./router";
import styles from "./update-card.module.css";

const RUN: Partial<Record<UpdateAction, () => void>> = {
  download: () => void downloadAndInstall("card"),
  cancel: () => void cancelUpdate(),
  install: () => void installUpdate("card"),
  retry: () => void retryUpdate(),
  anyway: () => void updateAnyway(),
  later: updateLater,
};

export function UpdateCard({ route }: { route: Route }) {
  const { view, card, cardAllowed, installError, warning } = useUpdates();
  const apps = useApps();
  const { host } = useConn();
  const laterRef = useRef<HTMLButtonElement>(null);
  const offer = cardOffer(card, view, { allowed: cardAllowed, boarding: route.view === "boarding" });
  const list = apps.status === "ready" ? apps.value : null;
  const warn = warning ? warningWords(warning.listed ?? waitingHere(list, host)) : null;
  const d = offer && view ? cardDisplay(view, offer, runningHere(list, host), installError, warn) : null;

  // The warning asked for here: focus goes to its safe answer.
  const asked = Boolean(d?.warning) && warning?.origin === "card";
  useEffect(() => {
    if (asked) laterRef.current?.focus({ preventScroll: true });
  }, [asked]);

  if (!offer || !view || !d) return null;

  const close = () => {
    const inside = Boolean(document.activeElement?.closest("[data-update-card]"));
    closeUpdateCard(offer.version);
    // Focus was in the card: leave it on the chip, which still points at the update.
    if (inside) requestAnimationFrame(() => document.querySelector<HTMLElement>("[data-update-chip]")?.focus({ preventScroll: true }));
  };
  const onKey = (e: KeyboardEvent<HTMLElement>) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    close();
  };

  return (
    <section className={styles.card} data-update-card="" data-on-view={route.view} role="status" aria-live="polite" aria-label="Update" onKeyDown={onKey}>
      <div className={styles.head}>
        <p className={styles.title}>{d.title}</p>
        <button type="button" className={styles.close} aria-label="Close" onClick={close}>
          <Icon name="cross" size={12} />
        </button>
      </div>
      {d.line && <p className={styles.line}>{d.line}</p>}
      {d.progress !== null && (
        <div className={styles.track} role="progressbar" aria-label="Download" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(d.progress * 100)}>
          <span className={styles.fill} style={{ transform: `scaleX(${d.progress})` }} />
        </div>
      )}
      {d.status && <p className={cx(styles.status, d.tone === "fail" && styles.fail)}>{d.status}</p>}
      {d.warning && (
        <div className={styles.warning} data-update-warning="">
          <p className={styles.blocked}>{d.warning.sentence}</p>
          <ul className={styles.names}>
            {d.warning.names.map((n, i) => (
              <li key={i}>{n}</li>
            ))}
            {d.warning.more && <li className={styles.more}>{d.warning.more}</li>}
          </ul>
        </div>
      )}
      {d.blocked && <p className={styles.blocked}>{d.blocked}</p>}
      <div className={styles.actions}>
        <button type="button" className={styles.link} onClick={() => navigate({ view: "settings", page: "about", row: "updates" })}>
          What&rsquo;s new
        </button>
        <span className={styles.end}>
          {d.secondary && (
            <button ref={laterRef} type="button" className={styles.link} onClick={RUN[d.secondary.id]}>
              {d.secondary.label}
            </button>
          )}
          {d.primary && (
            <button type="button" className={styles.primary} disabled={d.primary.disabled} onClick={RUN[d.primary.id]}>
              {d.primary.label}
            </button>
          )}
        </span>
      </div>
    </section>
  );
}
