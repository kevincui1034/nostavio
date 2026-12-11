/*
 * Launch pad (curated-jobs spec §5, window spec §7). Forked from the website; owned by area 1
 * (Deck live). One glass card: paste a job link (one or several), or pick from the host's ranked
 * roles.
 *
 * - Rows: four fit bars, role, `company · place`, age, any hard flag (`WRONG COUNTRY`,
 *   `CLEARANCE`; the role can still be added), the board (`GREENHOUSE`, `LEVER`, `ASHBY`), and
 *   `+`, or `ADDED` once the role is on the chart. Selecting a row (click, or focus and Enter;
 *   hover only tints) opens it under itself: up to three reasons and the missing skills. One
 *   row is open at a time.
 * - `See all` grows the card (wider, at most 70vh, inner scroll) into the full list: paging
 *   (`1–30 OF 212`), a check box per role and `Launch 3` for the ticked ones on the page. Past
 *   60 roles (`SEE_ALL_MAX`) it goes to the Jobs page instead, which can search them.
 * - Footer: `FROM 24 BOARDS · UPDATED 2H AGO` and `Refresh` (`REFRESHING` with a spinning arc
 *   while the feed runs; the list keeps its content). Round 4 correction: the age ticks with the
 *   clock and follows `roles.updated`; `REFRESHING` lasts until the host's sweep is through, not
 *   a fixed 20 s; a quiet `RANKING` sits beside `UPDATED …` while the host re-ranks
 *   (host/ranking.ts). Loading: three skeleton rows. Empty: `NO ROLES YET`.
 *   Failed: `COULD NOT LOAD` and `Try again`.
 * - `first-run`: centred over the empty chart. The first launch hands over (900 ms): a dart
 *   flies to the new marker while a ghost of the card shrinks onto the dock and the rail slides
 *   in. The card is measured and copied when the launch is pressed, because the host's answer
 *   puts a flight on the chart and the shell unmounts the pad in the same moment.
 * - `overlay`: a modal dialog from the dock's roles chip. Focus moves in and is trapped; the
 *   shell owns Esc / scrim close and returns focus to the chip. A ghost plays the exit.
 */

import { useEffect, useId, useLayoutEffect, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { loadRoles } from "../host/actions";
import type { RejectedLink } from "../host/gen";
import { useRanking } from "../host/ranking";
import { agoWords, useNow } from "../host/time";
import { Icon, cx } from "../theme/parts";
import { messageMs } from "../theme/marks";
import type { LaunchPadProps } from "./contracts";
import { PAGE_SIZE, padRoles, pageCount, pageLabel, seeAllOpensJobs, useRolesPage, useTaken, type PadRole } from "./launch-pad-data";
import { launchFlights, originOf, reducedMotion, type Point } from "./launch-flight";
import { messageOf, splitLinks } from "./manifest-links";
import { navigate } from "../shell/router";
import styles from "./launch-pad.module.css";

const TOP = 3;
const HAND_OVER_MS = 900;
const EXIT_MS = 260;
const GROW_MS = 420;
const TILT = 2; // degrees, at most

type Message = { text: string; details?: RejectedLink[] };

const FOCUSABLE = 'a[href], button:not([disabled]), textarea:not([disabled]), input:not([disabled]), [tabindex]:not([tabindex="-1"])';

/* ------------------------------------------------------------------ */
/* Ghosts: the hand-over and the overlay's exit                        */
/* ------------------------------------------------------------------ */

/** A fixed, inert layer in <body> (the surface tokens live on :root). */
function ghostLayer(): HTMLDivElement {
  const layer = document.createElement("div");
  layer.className = styles.ghostLayer;
  layer.setAttribute("aria-hidden", "true");
  layer.inert = true;
  document.body.append(layer);
  return layer;
}

/** A static copy of `el` pinned at `rect`, without ids, focus or motion of its own. */
function pinnedClone(el: HTMLElement, rect: DOMRect): HTMLElement {
  const clone = el.cloneNode(true) as HTMLElement;
  clone.removeAttribute("id");
  clone.querySelectorAll("[id]").forEach((node) => node.removeAttribute("id"));
  Object.assign(clone.style, {
    position: "fixed",
    left: `${rect.left}px`,
    top: `${rect.top}px`,
    width: `${rect.width}px`,
    height: `${rect.height}px`,
    margin: "0",
    animation: "none",
  });
  return clone;
}

type Box = { left: number; top: number; right: number; bottom: number };

function insetClip(r: Box, radius: number) {
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  return `inset(${r.top}px ${vw - r.right}px ${vh - r.bottom}px ${r.left}px round ${radius}px)`;
}

/**
 * Where an element will rest once its ancestors' transitions settle: its live rect minus the
 * translations its ancestors carry right now (the rail slides in with a transform).
 */
function settledRect(selector: string): Box | null {
  const el = document.querySelector(selector);
  if (!el) return null;
  const r = el.getBoundingClientRect();
  if (r.width === 0 || r.height === 0) return null;
  let dx = 0;
  let dy = 0;
  for (let a = el.parentElement; a; a = a.parentElement) {
    const t = getComputedStyle(a).transform;
    if (t && t !== "none") {
      const m = new DOMMatrixReadOnly(t);
      dx += m.m41;
      dy += m.m42;
    }
  }
  return { left: r.left - dx, top: r.top - dy, right: r.right - dx, bottom: r.bottom - dy };
}

/** The first-run card as it was when the launch was pressed. */
type Snapshot = { card: DOMRect; pill: DOMRect; cardRadius: number; pillRadius: number; content: HTMLElement };

function snapshot(card: HTMLElement, pill: HTMLElement): Snapshot {
  const cardRect = card.getBoundingClientRect();
  const pillRect = pill.getBoundingClientRect();
  const content = pinnedClone(card, cardRect);
  content.dataset.ghost = "";
  return {
    card: cardRect,
    pill: pillRect,
    cardRadius: parseFloat(getComputedStyle(card).borderTopLeftRadius) || 22,
    pillRadius: Math.min(pillRect.height / 2, parseFloat(getComputedStyle(pill).borderTopLeftRadius) || 28),
    content,
  };
}

/**
 * First-run hand-over: the card shrinks onto the dock and its ink pill lands on the dock's pill.
 * Built from pieces laid exactly over where the card was, so the swap with the real card is
 * seamless: the card's content (fading out), a glass frame and an ink pill (clip-path morphs
 * onto the dock row and the dock pill), and the card's long shadow (fading out). WAAPI, one
 * 900 ms move.
 */
function handOver(s: Snapshot) {
  const { card: cardRect, pill: pillRect, cardRadius, pillRadius, content } = s;
  const layer = ghostLayer();
  const shadow = document.createElement("div");
  shadow.className = styles.ghostShadow;
  Object.assign(shadow.style, {
    left: `${cardRect.left}px`,
    top: `${cardRect.top}px`,
    width: `${cardRect.width}px`,
    height: `${cardRect.height}px`,
    borderRadius: `${cardRadius}px`,
  });
  const frame = document.createElement("div");
  frame.className = styles.ghostFrame;
  frame.style.clipPath = insetClip(cardRect, cardRadius);
  const ink = document.createElement("div");
  ink.className = styles.ghostInk;
  ink.style.clipPath = insetClip(pillRect, pillRadius);
  layer.append(shadow, frame, ink, content);

  // Two frames: the shell has committed (the card is gone, the dock exists, the rail has begun
  // to slide), so the dock's resting place can be measured.
  requestAnimationFrame(() =>
    requestAnimationFrame(() => {
      const row = settledRect("[data-dock-row]");
      const dock = settledRect("[data-dock-pill]");
      const move = { duration: HAND_OVER_MS, easing: "cubic-bezier(0.5, 0, 0.15, 1)", fill: "forwards" as const };
      const fade = { duration: HAND_OVER_MS, easing: "linear", fill: "forwards" as const };
      const runs: Animation[] = [
        content.animate(
          [
            { opacity: 1, transform: "scale(1)" },
            { opacity: 0, transform: "scale(0.97)", offset: 0.26 },
            { opacity: 0, transform: "scale(0.97)" },
          ],
          { ...fade, easing: "ease-out" },
        ),
      ];
      if (row && dock) {
        // The long shadow travels with the frame (transform only) and lets go early.
        const sx = (row.right - row.left) / cardRect.width;
        const sy = (row.bottom - row.top) / cardRect.height;
        const toShadow = `translate(${row.left - cardRect.left}px, ${row.top - cardRect.top}px) scale(${sx}, ${sy})`;
        runs.push(
          shadow.animate([{ transform: "none" }, { transform: toShadow }], move),
          shadow.animate([{ opacity: 1 }, { opacity: 0, offset: 0.35 }, { opacity: 0 }], fade),
          frame.animate([{ clipPath: insetClip(cardRect, cardRadius) }, { clipPath: insetClip(row, (row.bottom - row.top) / 2) }], move),
          frame.animate([{ opacity: 1 }, { opacity: 1, offset: 0.45 }, { opacity: 0, offset: 0.9 }, { opacity: 0 }], fade),
          ink.animate([{ clipPath: insetClip(pillRect, pillRadius) }, { clipPath: insetClip(dock, (dock.bottom - dock.top) / 2) }], move),
          ink.animate([{ opacity: 1 }, { opacity: 1, offset: 0.84 }, { opacity: 0 }], fade),
        );
      } else {
        // No dock to land on: the surfaces simply fade.
        runs.push(
          shadow.animate([{ opacity: 1 }, { opacity: 0 }], { ...fade, duration: 360 }),
          frame.animate([{ opacity: 1 }, { opacity: 0 }], { ...fade, duration: 360 }),
          ink.animate([{ opacity: 1 }, { opacity: 0 }], { ...fade, duration: 360 }),
        );
      }
      Promise.allSettled(runs.map((a) => a.finished)).then(() => layer.remove());
    }),
  );
}

/** Overlay exit: a copy of the dialog fades and settles back to .96 (the reverse of its entrance). */
function exitGhost(el: HTMLElement, rect: DOMRect) {
  const layer = ghostLayer();
  const clone = pinnedClone(el, rect);
  layer.append(clone);
  clone
    .animate(
      [
        { opacity: 1, transform: "scale(1)" },
        { opacity: 0, transform: "scale(0.96)" },
      ],
      { duration: EXIT_MS, easing: "cubic-bezier(0.22, 1, 0.36, 1)", fill: "forwards" },
    )
    .finished.finally(() => layer.remove());
}

/* ------------------------------------------------------------------ */
/* Pieces                                                             */
/* ------------------------------------------------------------------ */

function FitGlyph({ fit }: { fit: PadRole["fit"] }) {
  return (
    <span className={styles.fit} role="img" aria-label={`Fit ${fit} of 4`}>
      {[1, 2, 3, 4].map((i) => (
        <i key={i} data-on={i <= fit ? "" : undefined} />
      ))}
    </span>
  );
}

function Spinner() {
  return (
    <svg className={styles.spinner} width="12" height="12" viewBox="0 0 12 12" aria-hidden="true" focusable="false">
      <circle cx="6" cy="6" r="4.75" />
      <path d="M6 1.25a4.75 4.75 0 0 1 4.75 4.75" />
    </svg>
  );
}

function SkeletonRow() {
  return (
    <li className={cx(styles.item, styles.skeleton)} aria-hidden="true">
      <span className={styles.row}>
        <span className={styles.skFit} />
        <span className={styles.skText}>
          <i />
          <i />
        </span>
        <span className={styles.skTag} />
      </span>
    </li>
  );
}

type RowProps = {
  job: PadRole;
  detailId: string;
  select: boolean;
  checked: boolean;
  open: boolean;
  leaving: boolean;
  onOpen: (id: string) => void;
  onLaunch: (job: PadRole, origin: HTMLElement) => void;
  onToggle: (job: PadRole) => void;
  onLeft: (id: string) => void;
};

function JobRow({ job, detailId, select, checked, open, leaving, onOpen, onLaunch, onToggle, onLeft }: RowProps) {
  const where = [job.company, job.location].filter(Boolean).join(" · ");
  const hasDetail = job.reasons.length > 0 || job.missing.length > 0;
  return (
    <li
      className={styles.item}
      data-job={job.id}
      data-open={open ? "" : undefined}
      data-added={job.added ? "" : undefined}
      data-leaving={leaving ? "" : undefined}
      inert={leaving}
      onAnimationEnd={(event) => {
        if (leaving && event.target === event.currentTarget) onLeft(job.id);
      }}
    >
      <div className={cx(styles.row, select && styles.selectRow)}>
        {select &&
          (job.added ? (
            <span className={styles.checkGap} aria-hidden="true" />
          ) : (
            <label className={styles.checkCell}>
              <input
                type="checkbox"
                className={styles.checkInput}
                checked={checked}
                onChange={() => onToggle(job)}
                aria-label={`Select ${job.title} at ${job.company || "this company"}`}
              />
              <span className={styles.check} data-origin="" aria-hidden="true">
                <Icon name="check" size={12} />
              </span>
            </label>
          ))}
        <button
          type="button"
          className={styles.body}
          aria-expanded={hasDetail ? open : undefined}
          aria-controls={hasDetail ? detailId : undefined}
          onClick={() => onOpen(job.id)}
        >
          <FitGlyph fit={job.fit} />
          <span className={styles.text}>
            <span className={styles.title}>{job.title}</span>
            <span className={styles.where}>{where}</span>
          </span>
          <span className={styles.meta}>
            {job.postedAgo && <span className={styles.age}>{job.postedAgo}</span>}
            {job.hardFlags.map((f) => (
              <span key={f} className={styles.tag} data-kind="flag">
                {f}
              </span>
            ))}
            <span className={styles.tag} data-kind="board">
              {job.board}
            </span>
          </span>
        </button>
        {job.added ? (
          <span className={styles.added}>
            <Icon name="check" size={12} />
            ADDED
          </span>
        ) : (
          <button
            type="button"
            className={styles.launch}
            aria-label={`Add ${job.title} at ${job.company || "this company"}`}
            onClick={(event) => onLaunch(job, event.currentTarget)}
          >
            <span className={styles.launchDisc} data-origin="">
              <Icon name="plus" size={15} />
            </span>
          </button>
        )}
      </div>
      {hasDetail && (
        <div id={detailId} className={styles.detail} aria-hidden={!open}>
          <div className={styles.detailInner}>
            {job.reasons.length > 0 && (
              <span className={styles.chips}>
                {job.reasons.slice(0, 3).map((reason) => (
                  <span key={reason} className={styles.reason}>
                    {reason}
                  </span>
                ))}
              </span>
            )}
            {job.missing.length > 0 && (
              <span className={styles.chips}>
                <span className={styles.missingLabel}>MISSING</span>
                {job.missing.map((skill) => (
                  <span key={skill} className={cx(styles.reason, styles.missing)}>
                    {skill}
                  </span>
                ))}
              </span>
            )}
          </div>
        </div>
      )}
    </li>
  );
}

/* ------------------------------------------------------------------ */
/* Launch pad                                                         */
/* ------------------------------------------------------------------ */

export function LaunchPad({ variant, search, onLaunchLinks, onLaunchRoles, onRefresh, onClose }: LaunchPadProps) {
  const uid = useId();
  const overlay = variant === "overlay";

  const [value, setValue] = useState("");
  const [message, setMessage] = useState<Message | null>(null);
  const [all, setAll] = useState(false);
  const [page, setPage] = useState(0);
  const [selected, setSelected] = useState<string[]>([]);
  const [openId, setOpenId] = useState<string | null>(null);
  const [leaving, setLeaving] = useState<{ job: PadRole; index: number }[]>([]);
  const [retrying, setRetrying] = useState(false);
  const [busy, setBusy] = useState(false);

  const frameRef = useRef<HTMLElement>(null);
  const cardRef = useRef<HTMLDivElement>(null);
  const formRef = useRef<HTMLFormElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const goRef = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLUListElement>(null);
  const timer = useRef<number | undefined>(undefined);

  const [attempt, setAttempt] = useState(0);
  const taken = useTaken();
  const full = useRolesPage(page, all, attempt);
  // The age (`UPDATED 5M AGO`) keeps up with the clock, not only with the next render.
  const now = useNow(30_000);
  const rank = useRanking();

  const status = search.status;
  const running = rank.refreshing;

  // Rows on show. Compact: the top three not yet on the chart, plus rows that just launched
  // collapsing in place. See all: the page as the host ranks it, added ones marked.
  const compact: PadRole[] = search.roles.slice(0, TOP).map((r) => ({ ...r, added: false }));
  const fullRows = padRoles(full.value, taken, now);
  const visible = all ? fullRows : compact;
  const rows = visible.map((job) => ({ job, leaving: false }));
  if (!all) {
    for (const gone of [...leaving].sort((a, b) => a.index - b.index)) {
      if (rows.some((r) => r.job.id === gone.job.id)) continue;
      rows.splice(Math.min(gone.index, rows.length), 0, { job: gone.job, leaving: true });
    }
  }
  const picked = selected.filter((id) => fullRows.some((j) => j.id === id && !j.added));
  const total = all ? (full.value?.total ?? 0) : search.total;
  const pages = pageCount(full.value?.total ?? 0, PAGE_SIZE);

  const loading = status === "loading" || (all && full.status === "loading" && !full.stale);
  const failed = all ? full.status === "failed" && !full.value : status === "failed";
  const nothing = !loading && !failed && (all ? fullRows.length === 0 : search.total === 0 && search.roles.length === 0);
  const allOnChart = !all && !loading && !failed && !nothing && compact.length === 0 && leaving.length === 0;
  const skeletons = loading ? Math.max(0, TOP - rows.length) : 0;

  // Status changes are announced once each.
  const statusText = loading ? "Loading roles" : failed ? "Could not load roles" : nothing ? "No roles yet" : `${total} ${total === 1 ? "role" : "roles"}`;
  const [said, setSaid] = useState({ key: `${loading}${failed}${nothing}`, text: statusText });
  if (said.key !== `${loading}${failed}${nothing}`) setSaid({ key: `${loading}${failed}${nothing}`, text: statusText });

  useEffect(
    () => () => {
      window.clearTimeout(timer.current);
    },
    [],
  );

  // Overlay: focus the link field when it opens.
  useEffect(() => {
    if (overlay) inputRef.current?.focus({ preventScroll: true });
  }, [overlay]);

  // Overlay exit: the shell unmounts the pad at once, so a ghost plays the way out. Layout
  // cleanup still sees the element in the DOM; a StrictMode re-run keeps it connected (skipped).
  useLayoutEffect(() => {
    const frame = frameRef.current;
    if (!overlay || !frame) return;
    return () => {
      if (reducedMotion()) return;
      const rect = frame.getBoundingClientRect();
      queueMicrotask(() => {
        if (!frame.isConnected && rect.width > 0) exitGhost(frame, rect);
      });
    };
  }, [overlay]);

  // Tilt ≤2° toward the pointer (mouse only), eased; off under reduced motion.
  useEffect(() => {
    const card = cardRef.current;
    if (!card || reducedMotion()) return;
    let frame = 0;
    let x = 0;
    let y = 0;
    let tx = 0;
    let ty = 0;
    const loop = () => {
      x += (tx - x) * 0.08;
      y += (ty - y) * 0.08;
      card.style.setProperty("--ry", `${(x * TILT).toFixed(3)}deg`);
      card.style.setProperty("--rx", `${(-y * TILT).toFixed(3)}deg`);
      frame = Math.abs(tx - x) + Math.abs(ty - y) > 0.002 ? requestAnimationFrame(loop) : 0;
    };
    const kick = () => {
      if (!frame) frame = requestAnimationFrame(loop);
    };
    const onMove = (event: PointerEvent) => {
      if (event.pointerType !== "mouse") return;
      const r = card.getBoundingClientRect();
      tx = Math.max(-1, Math.min(1, (event.clientX - (r.left + r.width / 2)) / (window.innerWidth / 2)));
      ty = Math.max(-1, Math.min(1, (event.clientY - (r.top + r.height / 2)) / (window.innerHeight / 2)));
      kick();
    };
    const onLeave = () => {
      tx = 0;
      ty = 0;
      kick();
    };
    window.addEventListener("pointermove", onMove, { passive: true });
    document.documentElement.addEventListener("pointerleave", onLeave);
    return () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("pointermove", onMove);
      document.documentElement.removeEventListener("pointerleave", onLeave);
    };
  }, []);

  // `See all` / `Show fewer`: the card grows (taller and wider) or shrinks instead of jumping.
  const shape = useRef<{ all: boolean; width: number; height: number }>({ all, width: 0, height: 0 });
  useLayoutEffect(() => {
    const card = cardRef.current;
    const frame = frameRef.current;
    if (!card || !frame) return;
    const height = card.offsetHeight;
    const width = frame.offsetWidth;
    const before = shape.current;
    if (before.all !== all && before.height > 0 && !reducedMotion()) {
      const easing = "cubic-bezier(0.22, 1, 0.36, 1)";
      card.style.overflow = "clip";
      const runs = [card.animate([{ height: `${before.height}px` }, { height: `${height}px` }], { duration: GROW_MS, easing })];
      if (before.width > 0 && before.width !== width) {
        runs.push(frame.animate([{ width: `${before.width}px` }, { width: `${width}px` }], { duration: GROW_MS, easing }));
      }
      Promise.allSettled(runs.map((a) => a.finished)).then(() => {
        card.style.overflow = "";
      });
    }
    shape.current = { all, width, height };
  });

  // Rows arriving fade and slide in; rows that change place glide there (FLIP). Rows present
  // when the pad opens (or a new page) just sit there.
  const placed = useRef<{ order: string; tops: Map<string, number>; ready: boolean; view: string }>({
    order: "",
    tops: new Map(),
    ready: false,
    view: "",
  });
  const view = `${all}:${page}`;
  useLayoutEffect(() => {
    const list = listRef.current;
    const memo = placed.current;
    if (!list) {
      memo.order = "";
      return;
    }
    const still = reducedMotion() || memo.view !== view;
    const items = Array.from(list.querySelectorAll<HTMLElement>("[data-job]"));
    const order = items
      .filter((li) => li.dataset.leaving === undefined)
      .map((li) => li.dataset.job)
      .join("|");
    const tops = new Map<string, number>();
    items.forEach((li, i) => {
      const id = li.dataset.job ?? "";
      const top = li.offsetTop;
      tops.set(id, top);
      if (still || order === memo.order) return;
      const before = memo.tops.get(id);
      if (before === undefined) {
        if (memo.ready && li.dataset.leaving === undefined) {
          li.animate(
            [
              { opacity: 0, transform: "translateY(10px)" },
              { opacity: 1, transform: "none" },
            ],
            { duration: 420, delay: Math.min(i, 6) * 40, easing: "cubic-bezier(0.22, 1, 0.36, 1)", fill: "backwards" },
          );
        }
      } else if (before !== top && !li.dataset.open) {
        li.animate([{ transform: `translateY(${before - top}px)` }, { transform: "none" }], {
          duration: 460,
          easing: "cubic-bezier(0.22, 1, 0.36, 1)",
        });
      }
    });
    memo.order = order;
    memo.tops = tops;
    memo.ready = true;
    memo.view = view;
  });

  const hideIn = (ms: number) => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setMessage(null), ms);
  };

  const say = (next: Message | null) => {
    window.clearTimeout(timer.current);
    setMessage(next);
    if (next) settle(next);
  };

  /** Start (again) the time `m` stays; refused links stay until replaced or the field is edited. */
  const settle = (m: Message) => {
    const ms = messageMs(m);
    if (ms !== null) hideIn(ms);
  };

  const shake = () => {
    if (reducedMotion()) return;
    formRef.current?.animate(
      [
        { transform: "translateX(0)" },
        { transform: "translateX(-7px)" },
        { transform: "translateX(6px)" },
        { transform: "translateX(-4px)" },
        { transform: "translateX(2px)" },
        { transform: "translateX(0)" },
      ],
      { duration: 440, easing: "cubic-bezier(0.22, 1, 0.36, 1)" },
    );
  };

  /** Measured when pressed: the first-run card goes away as the host's answer lands. */
  const prepare = (origins: (Element | null)[]) => {
    const card = cardRef.current;
    const pill = formRef.current;
    const snap = variant === "first-run" && card && pill && !reducedMotion() ? snapshot(card, pill) : null;
    return { snap, points: origins.map((o) => originOf(o ?? goRef.current)) };
  };

  /** After a successful launch: darts from where it was pressed; the first run hands over. */
  const takeOff = (ids: string[], prep: { snap: Snapshot | null; points: (Point | null)[] }) => {
    if (prep.snap) handOver(prep.snap);
    launchFlights(ids.map((id, i) => ({ id, origin: prep.points[i] ?? prep.points[0] ?? null })));
  };

  const collapse = (gone: PadRole[]) => {
    if (variant === "first-run" || all || gone.length === 0) return;
    setLeaving((list) => [...list, ...gone.map((job) => ({ job, index: Math.max(0, rows.findIndex((r) => r.job.id === job.id)) }))]);
  };

  const launchJobs = async (jobs: PadRole[], origins: (Element | null)[]) => {
    if (jobs.length === 0 || busy) return;
    const prep = prepare(origins);
    setBusy(true);
    const result = await onLaunchRoles(jobs);
    setBusy(false);
    const text = messageOf(result);
    say(text ? { text, ...(result.rejected?.length ? { details: result.rejected } : {}) } : null);
    if (result.ok) {
      takeOff(result.ids, prep);
      setSelected([]);
    }
    if (result.ok || result.reason === "duplicate") collapse(jobs);
  };

  const launchOne = (job: PadRole, origin: HTMLElement) => void launchJobs([job], [origin.querySelector("[data-origin]") ?? origin]);

  /** Darts leave from each ticked box still in view; boxes scrolled away hand over to the button. */
  const launchPicked = (button: HTMLElement) => {
    const chosen = fullRows.filter((j) => picked.includes(j.id));
    const view = listRef.current?.parentElement?.getBoundingClientRect();
    const origins = chosen.map((job) => {
      const box = listRef.current?.querySelector(`[data-job="${CSS.escape(job.id)}"] [data-origin]`);
      const r = box?.getBoundingClientRect();
      const inView = r && view && r.top >= view.top && r.bottom <= view.bottom;
      return inView ? (box ?? button) : button;
    });
    void launchJobs(chosen, origins);
  };

  const toggle = (job: PadRole) => setSelected((list) => (list.includes(job.id) ? list.filter((id) => id !== job.id) : [...list, job.id]));

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    inputRef.current?.focus();
    const links = splitLinks(value);
    if (links.length === 0 || busy) return;
    const prep = prepare([goRef.current]);
    setBusy(true);
    const result = await onLaunchLinks(links);
    setBusy(false);
    const text = messageOf(result);
    say(text ? { text, ...(result.rejected?.length ? { details: result.rejected } : {}) } : null);
    if (result.ok) {
      setValue((result.rejected ?? []).map((r) => r.link).join("\n"));
      takeOff(result.ids, prep);
    }
    if (!result.ok && result.reason === "invalid") shake();
  };

  const refresh = () => {
    if (running) return;
    onRefresh();
  };

  const retry = () => {
    if (retrying) return;
    setRetrying(true);
    loadRoles(0, PAGE_SIZE)
      .catch(() => undefined)
      .finally(() => setRetrying(false));
  };

  const goTo = (next: number) => {
    setPage(Math.max(0, Math.min(pages - 1, next)));
    setSelected([]);
    setOpenId(null);
    listRef.current?.closest<HTMLElement>(`.${styles.listWrap}`)?.scrollTo({ top: 0 });
  };

  const seeAll = (on: boolean) => {
    setAll(on);
    setPage(0);
    setSelected([]);
    setOpenId(null);
    setLeaving([]);
  };

  // Overlay: Tab stays inside the dialog.
  const trap = (event: KeyboardEvent<HTMLElement>) => {
    if (!overlay || event.key !== "Tab") return;
    const nodes = Array.from(event.currentTarget.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
      (node) => node.offsetParent !== null || node === document.activeElement,
    );
    if (nodes.length === 0) return;
    const first = nodes[0];
    const last = nodes[nodes.length - 1];
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first.focus();
    }
  };

  const titleId = `${uid}-title`;
  const fieldId = `${uid}-link`;
  const refusedId = `${uid}-refused`;
  const lines = Math.min(3, Math.max(1, value.split("\n").length));
  const boards = `FROM ${search.boards} ${search.boards === 1 ? "BOARD" : "BOARDS"}`;
  const updated = search.updatedAt ? `UPDATED ${agoWords(search.updatedAt, now)}` : null;
  // While the host re-ranks, `RANKING` takes the boards count's room (the card is narrow).
  const footLine = loading ? "READING THE BOARDS" : rank.ranking ? (updated ?? boards) : updated ? `${boards} · ${updated}` : boards;

  // While the sweep runs the button stays (focus stays on it) and reads `REFRESHING`.
  const refreshButton = (
    <button
      type="button"
      className={cx(styles.textButton, running && styles.refreshing)}
      onClick={refresh}
      aria-busy={running || undefined}
      aria-disabled={running || undefined}
      disabled={loading && !running}
    >
      {running && <Spinner />}
      {running ? "REFRESHING" : "Refresh"}
    </button>
  );

  return (
    <section
      ref={frameRef}
      className={styles.frame}
      data-variant={variant}
      data-all={all ? "" : undefined}
      role={overlay ? "dialog" : "region"}
      aria-modal={overlay ? true : undefined}
      aria-labelledby={titleId}
      onKeyDown={trap}
    >
      <div ref={cardRef} className={styles.card} data-all={all ? "" : undefined}>
        <header className={styles.head}>
          <h2 id={titleId} className={styles.eyebrow}>
            <span className={styles.eyebrowDot} aria-hidden="true" />
            {overlay ? "ADD A FLIGHT" : "YOUR FIRST FLIGHT"}
          </h2>
          <span className={styles.headEnd}>
            {all && (
              <button type="button" className={styles.textButton} aria-expanded onClick={() => seeAll(false)}>
                Show fewer
              </button>
            )}
            {overlay && onClose && (
              <button type="button" className={styles.close} aria-label="Close" onClick={onClose}>
                <Icon name="cross" size={14} />
              </button>
            )}
          </span>
        </header>

        <form ref={formRef} className={styles.pill} onSubmit={(event) => void submit(event)} noValidate data-lines={lines}>
          <span className={styles.plus} aria-hidden="true">
            <Icon name="plus" size={16} />
          </span>
          <label htmlFor={fieldId} className={styles.hidden}>
            Job link, or several
          </label>
          <textarea
            ref={inputRef}
            id={fieldId}
            className={styles.input}
            rows={lines}
            value={value}
            placeholder="Paste a job link"
            inputMode="url"
            enterKeyHint="go"
            autoComplete="off"
            autoCapitalize="off"
            autoCorrect="off"
            spellCheck={false}
            aria-invalid={message?.text === "NOT A LINK" ? true : undefined}
            onChange={(event) => {
              setValue(event.target.value);
              // The refused links are being fixed: their message has done its work.
              if (message?.details?.length) say(null);
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
                event.preventDefault();
                event.currentTarget.form?.requestSubmit();
              }
            }}
          />
          <button ref={goRef} type="submit" className={styles.go} aria-label="Launch" aria-busy={busy || undefined}>
            <Icon name="arrow" size={15} />
          </button>
          <p
            className={styles.message}
            role="status"
            data-on={message ? "" : undefined}
            data-details={message?.details?.length ? "" : undefined}
            onPointerEnter={() => window.clearTimeout(timer.current)}
            onPointerLeave={() => message && settle(message)}
          >
            {message?.details?.length ? (
              <span className={styles.why} tabIndex={0} aria-describedby={refusedId}>
                {message.text}
                <span className={styles.whyMark} aria-hidden="true">
                  ?
                </span>
              </span>
            ) : (
              message?.text
            )}
          </p>
          {message?.details?.length ? (
            <ul id={refusedId} role="tooltip" className={styles.refused}>
              {message.details.map((r) => (
                <li key={r.link}>
                  <span className={styles.refusedLink}>{r.link}</span>
                  <span className={styles.refusedWhy}>{r.reason}</span>
                </li>
              ))}
            </ul>
          ) : null}
        </form>

        <div className={styles.or}>
          <span className={styles.orWord}>{all ? "YOUR ROLES" : "OR PICK FROM YOUR ROLES"}</span>
          {all && full.value && (
            <span className={styles.pager}>
              <span className={styles.pageLabel}>{pageLabel(page, PAGE_SIZE, fullRows.length, full.value.total)}</span>
              <button type="button" className={styles.pageButton} aria-label="Previous page" disabled={page === 0} onClick={() => goTo(page - 1)}>
                <Icon name="arrow" size={13} className={styles.back} />
              </button>
              <button type="button" className={styles.pageButton} aria-label="Next page" disabled={page >= pages - 1} onClick={() => goTo(page + 1)}>
                <Icon name="arrow" size={13} />
              </button>
            </span>
          )}
        </div>

        {failed ? (
          <div className={styles.state}>
            <p className={styles.stateLine}>COULD NOT LOAD</p>
            <button type="button" className={styles.textButton} onClick={all && page > 0 ? () => setAttempt((n) => n + 1) : retry} aria-busy={retrying || undefined}>
              {retrying && <Spinner />}
              Try again
            </button>
          </div>
        ) : nothing ? (
          <div className={styles.state}>
            <p className={styles.stateLine}>NO ROLES YET</p>
            {refreshButton}
          </div>
        ) : (
          <>
            {allOnChart ? (
              <div className={styles.state}>
                <p className={styles.stateLine}>ALL ON CHART</p>
              </div>
            ) : (
              <div className={styles.listWrap}>
                <ul
                  ref={listRef}
                  className={styles.list}
                  aria-label="Your roles"
                  aria-busy={loading || full.stale || undefined}
                  data-stale={full.stale && all ? "" : undefined}
                >
                  {rows.map(({ job, leaving: gone }) => (
                    <JobRow
                      key={job.id}
                      job={job}
                      detailId={`${uid}-why-${job.id.replace(/[^\w-]/g, "")}`}
                      select={all}
                      checked={picked.includes(job.id)}
                      open={openId === job.id}
                      leaving={gone}
                      onOpen={(id) => setOpenId((o) => (o === id ? null : id))}
                      onLaunch={launchOne}
                      onToggle={toggle}
                      onLeft={(id) => setLeaving((list) => list.filter((l) => l.job.id !== id))}
                    />
                  ))}
                  {Array.from({ length: skeletons }, (_, i) => (
                    <SkeletonRow key={`skeleton-${i}`} />
                  ))}
                </ul>
              </div>
            )}

            <footer className={styles.foot}>
              <span className={styles.footLine}>
                {loading && <Spinner />}
                {footLine}
                {rank.ranking && !loading && (
                  <span className={styles.footRank} role="status">
                    RANKING
                  </span>
                )}
              </span>
              <span className={styles.footEnd}>
                {refreshButton}
                {/* Round 3 (area F): the whole catalog on the Jobs page. */}
                <a
                  href="#/jobs"
                  className={styles.textButton}
                  onClick={(event) => {
                    event.preventDefault();
                    navigate({ view: "jobs", key: null });
                  }}
                >
                  All jobs <span aria-hidden="true">→</span>
                </a>
                {all ? (
                  <button type="button" className={styles.batch} disabled={picked.length === 0 || busy} onClick={(event) => launchPicked(event.currentTarget)}>
                    {picked.length > 0 ? `Launch ${picked.length}` : "Launch"}
                    <span className={styles.batchArrow} aria-hidden="true">
                      <Icon name="arrow" size={14} />
                    </span>
                  </button>
                ) : (
                  (full.value?.total ?? 0) > TOP &&
                  !loading && (
                    // A catalog of thousands is not listed here: the Jobs page searches it.
                    seeAllOpensJobs(full.value?.total ?? search.total) ? (
                      <a
                        href="#/jobs"
                        className={styles.textButton}
                        onClick={(event) => {
                          event.preventDefault();
                          navigate({ view: "jobs", key: null });
                        }}
                      >
                        See all <span aria-hidden="true">→</span>
                      </a>
                    ) : (
                      <button type="button" className={styles.textButton} aria-expanded={false} onClick={() => seeAll(true)}>
                        See all <span aria-hidden="true">→</span>
                      </button>
                    )
                  )
                )}
              </span>
            </footer>
          </>
        )}

        <p className={styles.hidden} role="status">
          {said.text}
        </p>
      </div>
    </section>
  );
}
