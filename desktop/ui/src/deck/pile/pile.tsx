// The pile: paper sheets stacked in real CSS 3D, each with a folder tab, any number of them
// (extracted from the website's dossier deck). The dossier uses it with PROOF · RESUME ·
// ANSWERS · LOG; the Bank with its six sheets. Shared (deck/pile): additive edits only.
//
// - Slots: sheet k (0 = front) rests at translate3d(0, -k·rise, -k·depth) (40px / 120px by
//   default; the parent may set --rise, --depth, --head, --tab-h, --sheet-h).
// - Shuffle: the chosen sheet glides forward (720ms); the one leaving the front lifts up and
//   over (WAAPI, 760ms). Entrance: the sheets fly up, back sheet first (key the pile to replay).
// - Tabs sit on the sheets' top edges, spaced by their measured widths so all stay visible;
//   they form a tablist (arrow keys, Home/End; Enter/Space selects). A click on a peeking sheet
//   selects it too.
// - Back sheets show their tab and a blank edge only: their bodies stay mounted but hidden
//   (pile.module.css; the sheet leaving the front keeps its content until its shuffle ends).
// - 3D rule: nothing between .deck (perspective) and .slot carries overflow, opacity, filter,
//   mask, clip-path or isolation. Each .paper clips itself.

import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent } from "react";
import { cx } from "../../theme/parts";
import type { PileProps } from "./contracts";
import styles from "./pile.module.css";
import { EASE_OUT } from "../../theme/motion";

export type { PileProps, PileSheet } from "./contracts";

const REDUCED = "(prefers-reduced-motion: reduce)";
/** Space between neighbouring tabs. */
const TAB_GAP = 30;
const TAB_START = 20;

const flatScale = (k: number) => Math.max(0.8, 1 - 0.045 * k);

function bringForward(order: string[], id: string): string[] {
  return order[0] === id ? order : [id, ...order.filter((s) => s !== id)];
}

/** Keep the order in step with the sheet list (new ones at the back, gone ones dropped). */
function reconcile(order: string[], ids: string[]): string[] {
  const kept = order.filter((id) => ids.includes(id));
  const added = ids.filter((id) => !kept.includes(id));
  return added.length === 0 && kept.length === order.length ? order : [...kept, ...added];
}

export function Pile({ sheets, front, onFront, initialOrder, label = "Sheets", className }: PileProps) {
  const uid = useId();
  const ids = sheets.map((s) => s.id);
  const deckRef = useRef<HTMLDivElement>(null);
  const pileRef = useRef<HTMLDivElement>(null);
  const slots = useRef<Record<string, HTMLDivElement | null>>({});
  const tabs = useRef<Record<string, HTMLButtonElement | null>>({});

  // Order (front first). Follows `front`; adjusted during render when it changes.
  const [order, setOrder] = useState<string[]>(() =>
    reconcile(initialOrder ? bringForward(initialOrder, front) : bringForward(ids, front), ids),
  );
  const synced = reconcile(order[0] === front ? order : bringForward(order, front), ids);
  if (synced !== order) setOrder(synced);
  const prevOrder = useRef(synced);
  // The entrance stagger is fixed at mount: back sheet first.
  const [enterOrder] = useState(synced);

  const tabId = (id: string) => `${uid}-tab-${id}`;
  const panelId = (id: string) => `${uid}-panel-${id}`;

  // Tabs spaced by their own widths, measured and written (as --tab-x) before paint.
  const labels = sheets.map((s) => `${s.id}:${s.label}${s.count ?? ""}`).join("|");
  useLayoutEffect(() => {
    // The parent may tighten the gap (`--tab-gap`, px): the Bank's six tabs need it.
    const pile = pileRef.current;
    const gapVar = pile ? parseFloat(getComputedStyle(pile).getPropertyValue("--tab-gap")) : NaN;
    const gap = Number.isFinite(gapVar) ? gapVar : TAB_GAP;
    let x = TAB_START;
    for (const id of labels.split("|").map((l) => l.slice(0, l.indexOf(":")))) {
      slots.current[id]?.style.setProperty("--tab-x", `${x}px`);
      x += (tabs.current[id]?.offsetWidth ?? 80) + gap;
    }
  }, [labels]);

  // Shuffle: each moved sheet animates from where it is now to its new slot.
  useLayoutEffect(() => {
    const prev = prevOrder.current;
    prevOrder.current = synced;
    // A sheet going to the back shows its top edge again (its head, not wherever it was read to).
    if (prev !== synced && prev[0] !== synced[0]) {
      slots.current[prev[0]]?.querySelector<HTMLElement>("[data-sheet-body]")?.scrollTo({ top: 0 });
    }
    if (prev === synced || window.matchMedia(REDUCED).matches) return;
    const pile = pileRef.current;
    if (!pile) return;

    const vars = getComputedStyle(pile);
    const rise = parseFloat(vars.getPropertyValue("--rise")) || 40;
    const depth = parseFloat(vars.getPropertyValue("--depth")) || 120;
    const s = rise / 40;
    const flat = vars.getPropertyValue("--flat").trim() === "1";
    const rest = (k: number) =>
      flat
        ? `translate(0px, ${-k * rise}px) scale(${flatScale(k)})`
        : `translate3d(0px, ${-k * rise}px, ${-k * depth}px)`;
    const lift = flat
      ? `translate(0px, ${-150 * s}px) scale(0.985) rotate(-1.5deg)`
      : `translate3d(0px, ${-150 * s}px, ${-60 * s}px) rotateX(10deg)`;

    for (const id of synced) {
      const el = slots.current[id];
      const from = prev.indexOf(id);
      const to = synced.indexOf(id);
      if (!el || from === to || from < 0) continue;

      const running = el.getAnimations().filter((a) => !(a instanceof CSSTransition));
      const start = running.length > 0 ? getComputedStyle(el).transform : rest(from);
      running.forEach((a) => a.cancel());

      if (from === 0) {
        el.animate(
          [
            { transform: start, easing: "cubic-bezier(0.3, 0.7, 0.4, 1)" },
            { transform: lift, offset: 0.45, easing: "cubic-bezier(0.45, 0, 0.2, 1)" },
            { transform: rest(to) },
          ],
          { duration: 760, easing: "linear" },
        );
        if (flat) {
          const z = String(synced.length - to);
          el.animate(
            [{ zIndex: "50" }, { zIndex: "50", offset: 0.45 }, { zIndex: z, offset: 0.45 }, { zIndex: z }],
            { duration: 760, easing: "linear" },
          );
        }
      } else {
        el.animate([{ transform: start }, { transform: rest(to) }], { duration: 720, easing: EASE_OUT });
      }
    }
  }, [synced]);

  // Pointer tilt: the pile leans toward the pointer (≤2.5° each axis), eased per frame.
  useEffect(() => {
    const deck = deckRef.current;
    const pile = pileRef.current;
    if (!deck || !pile) return;
    const reduce = window.matchMedia(REDUCED);
    const target = { x: 0, y: 0 };
    const current = { x: 0, y: 0 };
    let frame = 0;

    const render = () => {
      frame = 0;
      current.x += (target.x - current.x) * 0.08;
      current.y += (target.y - current.y) * 0.08;
      pile.style.setProperty("--tx", current.x.toFixed(4));
      pile.style.setProperty("--ty", current.y.toFixed(4));
      if (Math.abs(target.x - current.x) > 0.001 || Math.abs(target.y - current.y) > 0.001) {
        frame = requestAnimationFrame(render);
      }
    };
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(render);
    };
    const clamp = (v: number) => Math.max(-1, Math.min(1, v));

    const onMove = (event: PointerEvent) => {
      if (reduce.matches || event.pointerType !== "mouse") return;
      const r = deck.getBoundingClientRect();
      target.x = clamp((event.clientX - (r.left + r.width / 2)) / r.width);
      target.y = clamp((event.clientY - (r.top + r.height / 2)) / r.height);
      schedule();
    };
    const onLeave = () => {
      target.x = 0;
      target.y = 0;
      schedule();
    };

    window.addEventListener("pointermove", onMove, { passive: true });
    document.documentElement.addEventListener("pointerleave", onLeave);
    return () => {
      window.removeEventListener("pointermove", onMove);
      document.documentElement.removeEventListener("pointerleave", onLeave);
      if (frame) cancelAnimationFrame(frame);
    };
  }, []);

  const onTabKey = (event: KeyboardEvent<HTMLButtonElement>, id: string) => {
    const i = ids.indexOf(id);
    let next = -1;
    if (event.key === "ArrowRight" || event.key === "ArrowDown") next = (i + 1) % ids.length;
    else if (event.key === "ArrowLeft" || event.key === "ArrowUp") next = (i + ids.length - 1) % ids.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = ids.length - 1;
    if (next < 0) return;
    event.preventDefault();
    tabs.current[ids[next]]?.focus();
  };

  return (
    <div ref={deckRef} className={cx(styles.deck, className)}>
      {/* The tabs live on their sheets; the tablist owns them for assistive tech. */}
      <div role="tablist" aria-label={label} aria-owns={ids.map(tabId).join(" ")} />
      <div ref={pileRef} className={styles.pile} style={{ "--n": sheets.length } as CSSProperties}>
        {sheets.map((sheet, i) => {
          const k = Math.max(0, synced.indexOf(sheet.id));
          const isFront = k === 0;
          return (
            <div
              key={sheet.id}
              ref={(el) => {
                slots.current[sheet.id] = el;
              }}
              className={styles.slot}
              data-sheet={sheet.id}
              data-k={Math.min(k, 5)}
              data-front={isFront || undefined}
              style={
                {
                  "--k": k,
                  "--i": i,
                  "--s": flatScale(k),
                  "--z": sheets.length - k,
                  "--enter": `${(sheets.length - 1 - Math.max(0, enterOrder.indexOf(sheet.id))) * 90}ms`,
                } as CSSProperties
              }
            >
              <button
                ref={(el) => {
                  tabs.current[sheet.id] = el;
                }}
                type="button"
                role="tab"
                id={tabId(sheet.id)}
                aria-selected={isFront}
                aria-controls={panelId(sheet.id)}
                tabIndex={isFront ? 0 : -1}
                className={styles.tab}
                onClick={() => onFront(sheet.id)}
                onKeyDown={(event) => onTabKey(event, sheet.id)}
              >
                <span>{sheet.label}</span>
                {sheet.count !== undefined && <span className={styles.tabCount}>{sheet.count}</span>}
              </button>
              <div
                role="tabpanel"
                id={panelId(sheet.id)}
                aria-labelledby={tabId(sheet.id)}
                className={styles.paper}
                onClick={isFront ? undefined : () => onFront(sheet.id)}
              >
                <div className={styles.body} data-sheet-body="" inert={!isFront}>
                  {sheet.node}
                </div>
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
