// A job's actions (spec §6.2): the ink pill `Launch` (adds it to the deck, then a dart flies to
// DECK in the top bar and the pill becomes `ON DECK →`, a link to the application), `Save` /
// `Saved`, `Hide` (asked once, then back to the list), `OPEN POSTING ↗`. Round 5: the host refuses a
// job applied to before once (`RejectedLink.appliedBefore`, its sentence ending `Launch it again
// to apply anyway.`); the window then asks inline, in place of the pill, with the host's
// sentence, `Launch again` (launches it again) and `Not now` (actions-bar.logic.ts
// `launchOutcome`). Keys while the detail is open: `s` saves, `h` asks to hide (unless
// something else took the key).

import { useEffect, useEffectEvent, useRef, useState } from "react";
import { launchJobs, openUrl } from "../host/actions";
import type { JobDetail } from "../host/gen";
import { asHostError } from "../host/transport";
import { hrefOf, navigate } from "../shell/router";
import { useConfirmOnce } from "../theme/confirm";
import { Icon, InkPill } from "../theme/parts";
import { launchOutcome } from "./actions-bar.logic";
import { flyToDeck } from "./launch-dart";
import type { JobsCache } from "./use-jobs";
import styles from "./actions-bar.module.css";

/** A key press meant for the page, not typed into a field. */
export function isPlainKey(event: KeyboardEvent): boolean {
  if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return false;
  const t = event.target as HTMLElement | null;
  if (!t) return true;
  return !(t.closest("input, textarea, select, [contenteditable='true']") || t.isContentEditable);
}

export function ActionsBar({ detail, cache, onHidden }: { detail: JobDetail; cache: JobsCache; onHidden: () => void }) {
  const card = detail.card;
  const confirm = useConfirmOnce<"hide" | "launch">();
  const asking = confirm.asking === "hide";
  const askingLaunch = confirm.asking === "launch";
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [launched, setLaunched] = useState<string | null>(null);
  /** The host's applied-before sentence, while its question is open. */
  const [asked, setAsked] = useState<string | null>(null);
  const pillRef = useRef<HTMLSpanElement>(null);
  const appId = launched ?? card.applicationId ?? detail.application?.id ?? null;
  const hidden = card.state === "hidden";
  const saved = card.saved;

  const fail = (e: unknown) => setError(asHostError(e).message);

  const toggleSave = () => {
    setError(null);
    void cache.mark([card.key], saved ? "unsave" : "save").catch(fail);
  };

  const hide = () => {
    setError(null);
    confirm.cancel();
    void cache.mark([card.key], "hide").then(onHidden, fail);
  };

  const unhide = () => {
    setError(null);
    void cache.mark([card.key], "unhide").catch(fail);
  };

  /** `Launch` (`again`: the person said yes to the host's applied-before question). */
  const launch = async (again = false) => {
    if (busy || appId) return;
    confirm.cancel();
    setBusy(true);
    setError(null);
    try {
      const out = launchOutcome(await launchJobs([card.key], "jobs"), again);
      if (out.kind === "launched") {
        setAsked(null);
        if (out.added) flyToDeck(pillRef.current?.querySelector("[aria-hidden='true']") ?? pillRef.current);
        setLaunched(out.app.id);
        cache.reconcile([{ ...card, state: card.state === "applied" ? "applied" : "added", applicationId: out.app.id }]);
        cache.refreshDetail(card.key);
      } else if (out.kind === "ask") {
        setAsked(out.reason);
        confirm.ask("launch");
      } else if (out.kind === "refused") {
        setAsked(null);
        setError(out.reason);
      }
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  // `s` saves, `h` asks to hide.
  const onKey = useEffectEvent((event: KeyboardEvent) => {
    if (!isPlainKey(event)) return;
    if (event.key === "s") {
      event.preventDefault();
      toggleSave();
    } else if (event.key === "h" && !hidden && !asking) {
      event.preventDefault();
      confirm.ask("hide");
    }
  });
  useEffect(() => {
    const handler = (event: KeyboardEvent) => onKey(event);
    document.addEventListener("keydown", handler);
    return () => document.removeEventListener("keydown", handler);
  }, []);

  return (
    <div className={styles.root}>
      <div className={styles.primary}>
        {appId ? (
          <a
            className={styles.deck}
            href={hrefOf({ view: "deck", appId })}
            onClick={(event) => {
              event.preventDefault();
              navigate({ view: "deck", appId });
            }}
          >
            <span>ON DECK</span>
            <span className={styles.deckArrow} aria-hidden="true">
              <Icon name="arrow" size={14} />
            </span>
          </a>
        ) : (
          <span ref={pillRef} className={styles.pillWrap}>
            {askingLaunch ? (
              <span className={styles.again} aria-label={asked ?? "You applied here before. Launch again?"} {...confirm.group}>
                <span className={styles.againWord}>{asked ?? "You applied here before. Launch again?"}</span>
                <span className={styles.againActions}>
                  <InkPill onClick={() => void launch(true)} aria-busy={busy || undefined} disabled={busy}>
                    Launch again
                  </InkPill>
                  <button type="button" className={styles.link} {...confirm.safe("launch")} onClick={confirm.cancel}>
                    Not now
                  </button>
                </span>
              </span>
            ) : (
              <InkPill {...confirm.trigger("launch")} onClick={() => void launch()} aria-busy={busy || undefined} disabled={busy}>
                Launch
              </InkPill>
            )}
          </span>
        )}
      </div>
      <p className={styles.links}>
        {asking ? (
          <span className={styles.ask} aria-label="Hide this job?" {...confirm.group}>
            <span className={styles.askWord}>Hide?</span>
            <button type="button" className={styles.link} onClick={hide}>
              Yes
            </button>
            <button type="button" className={styles.link} {...confirm.safe("hide")} onClick={confirm.cancel}>
              No
            </button>
          </span>
        ) : (
          <>
            <button type="button" className={styles.link} aria-pressed={saved} onClick={toggleSave} data-on={saved ? "" : undefined}>
              {saved && <Icon name="check" size={12} />}
              {saved ? "Saved" : "Save"}
            </button>
            {hidden ? (
              <button type="button" className={styles.link} onClick={unhide}>
                Unhide
              </button>
            ) : (
              <button type="button" className={styles.link} {...confirm.trigger("hide")} onClick={() => confirm.ask("hide")}>
                Hide
              </button>
            )}
            <a
              className={styles.link}
              href={detail.url}
              onClick={(event) => {
                event.preventDefault();
                void openUrl(detail.url).catch(fail);
              }}
            >
              Open posting
              <Icon name="arrowUpRight" size={13} className={styles.up} />
            </a>
          </>
        )}
      </p>
      {error && (
        <p className={styles.error} role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
