// The 64px top bar: compass mark (its needle turns with the chart's `--spin`, written on its
// `[data-spin-sink]`) and NOSTAVIO at
// left; mono navigation with a sliding cobalt underline, then the host chip at right. Round 4
// (D16): inside the frameless Tauri window the bar is the window's drag region (a double click
// toggles maximise; the links, the chip and its popover stay clickable) and ends with the three
// window controls, flush with the window's right edge. On macOS (port phase A2) the system's
// traffic lights sit at the left instead: the bar starts after `--traffic-lights-inset` and
// draws no controls (`data-frame="native"`); the whole bar stays the drag region.

import { useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { useConn } from "../host/store";
import { useUpdates } from "../host/updates";
import { chipLabel } from "../settings/updates.logic";
import { CompassMark, cx } from "../theme/parts";
import { WindowControls, dragRegion, frameAttr } from "../theme/window-controls";
import { HostSwitcher } from "./hosts";
import { hostLabel, type HostLabel } from "./hosts-model";
import { NAV, navigate, type Route } from "./router";
import styles from "./top-bar.module.css";

/** The chip's words for the connection (pure: shell/hosts-model.ts `hostLabel`). */
export function useHostLabel(): HostLabel {
  return hostLabel(useConn());
}

export function TopBar({ route }: { route: Route }) {
  const navRef = useRef<HTMLElement>(null);
  const active = NAV.findIndex((n) => n.view === route.view);
  const [under, setUnder] = useState<{ x: number; w: number } | null>(null);
  const [open, setOpen] = useState(false);
  const chipRef = useRef<HTMLButtonElement>(null);
  const label = useHostLabel();

  // The underline slides to the active item (measured; it fades out off the nav's views).
  useLayoutEffect(() => {
    const nav = navRef.current;
    if (!nav) return;
    const measure = () => {
      const item = active >= 0 ? nav.querySelectorAll<HTMLElement>("[data-nav]")[active] : null;
      setUnder((prev) => {
        if (!item) return prev;
        const next = { x: item.offsetLeft, w: item.offsetWidth };
        return prev && prev.x === next.x && prev.w === next.w ? prev : next;
      });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(nav);
    return () => observer.disconnect();
  }, [active]);

  return (
    <header className={styles.bar} {...frameAttr()} {...dragRegion()}>
      <a href="#/deck" className={styles.wordmark} onClick={(e) => (e.preventDefault(), navigate({ view: "deck", appId: null }))}>
        {/* The chart writes `--spin` here (deck/chart.tsx), and only here. */}
        <span className={styles.compass} data-spin-sink="">
          <CompassMark size={22} needleStyle={{ transform: "rotate(var(--spin, 0deg))" }} />
        </span>
        <span>Nostavio</span>
      </a>

      <div className={styles.end}>
        <nav ref={navRef} className={styles.nav} aria-label="Views">
          {NAV.map((n, i) => (
            <a
              key={n.view}
              data-nav=""
              href={`#/${n.view}`}
              className={styles.navItem}
              aria-current={i === active ? "page" : undefined}
              onClick={(e) => {
                e.preventDefault();
                if (route.view === n.view && n.view !== "deck") return;
                navigate(
                  n.view === "deck"
                    ? { view: "deck", appId: null }
                    : n.view === "jobs"
                      ? { view: "jobs", key: null }
                      : n.view === "bank"
                        ? { view: "bank", sheet: null }
                        : n.view === "chat"
                          ? { view: "chat", chatId: null }
                          : n.view === "terminals"
                            ? { view: "terminals", sessionId: null }
                            : { view: n.view },
                );
              }}
            >
              {n.label}
            </a>
          ))}
          <span
            className={styles.underline}
            data-on={active >= 0 && under ? "" : undefined}
            style={under ? ({ "--x": `${under.x}px`, "--w": `${under.w}px` } as CSSProperties) : undefined}
            aria-hidden="true"
          />
        </nav>

        <UpdateChip />

        <div className={styles.hostWrap} data-tauri-drag-region="false">
          <button
            ref={chipRef}
            type="button"
            className={cx(styles.chip, open && styles.chipOpen)}
            aria-haspopup="dialog"
            aria-expanded={open}
            onClick={() => setOpen((o) => !o)}
          >
            <span className={styles.dot} data-live={label.live || undefined} data-revoked={label.revoked || undefined} aria-hidden="true" />
            <span>{label.name}</span>
            {label.mode && <span className={styles.mode}>· {label.mode}</span>}
          </button>
          {open && (
            <HostSwitcher
              onClose={() => {
                setOpen(false);
                chipRef.current?.focus();
              }}
            />
          )}
        </div>
        <WindowControls />
      </div>
    </header>
  );
}

/** `UPDATE 0.3.2`: one quiet chip while this window's update is offered; opens Settings › About. */
function UpdateChip() {
  const { view, dismissed } = useUpdates();
  const label = chipLabel(view, dismissed);
  if (!label) return null;
  return (
    <button
      type="button"
      className={styles.chip}
      data-update-chip=""
      data-tauri-drag-region="false"
      onClick={() => navigate({ view: "settings", page: "about", row: "updates" })}
    >
      {label}
    </button>
  );
}
