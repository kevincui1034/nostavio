// The shared ambient clock (design spec section 16, performance). Every looping ambient animation
// in the window (the planes' bob and shadow, the needs-you pings, the running trails, the comets,
// the glyph halos and status pulses) advances AMBIENT_FPS times a second, together, in one frame,
// whatever the display's refresh rate. Pointer-driven motion (drag, inertia, parallax, tweens)
// keeps its own requestAnimationFrame loop at the display's rate.
//
// How an ambient animation is declared: in CSS as usual, with its keyframes named `ambient…`
// (CSS Modules keep the name inside the hashed one), and `animation-play-state: paused` inside
// `@media (prefers-reduced-motion: no-preference)`. Paused, the browser neither runs it on the
// compositor at 240 Hz nor services it every frame; each tick this clock sets its currentTime to
// the document timeline's time, so its keyframes, easing, delays and phase stay exactly as
// written. Under reduced motion nothing is paused and the CSS reduced-motion rules apply as before.
//
// An animation under `[data-ambient="off"]` is left where it is (still): the chart in backdrop,
// a marker dimmed by the filter or past the busy-chart limit. One inside `[data-ambient-cull]`
// holds still while it is scrolled out of view.
//
// The clock stops while the window is hidden, minimised or not focused, and while nothing is
// registered: an idle window costs nothing.

/** Ambient frames per second. */
export const AMBIENT_FPS = 30;
export const AMBIENT_FRAME_MS = 1000 / AMBIENT_FPS;
/** The clock's timer fires this much early and lets the next display frame land the tick. */
const VSYNC_SLACK_MS = 4;
/** How often the list of ambient animations is re-read even when nobody says it changed. */
const REFRESH_MS = 500;
const AMBIENT_NAME = /ambient/i;

/**
 * Milliseconds to wait (at `now`) before asking for the frame that carries the next tick, given
 * the last tick's time: aims a little before `last + frameMs` so the following display frame lands
 * the tick on time. Never negative, never more than one frame.
 */
export function ambientDelay(now: number, last: number, frameMs = AMBIENT_FRAME_MS, slack = VSYNC_SLACK_MS): number {
  if (!Number.isFinite(last)) return 0;
  return Math.max(0, Math.min(frameMs, last + frameMs - slack - now));
}

/**
 * Whether a display frame at `now` should carry a tick. A frame's timestamp is its start, which
 * can be a few ms before the timer that asked for it fired: anything past half a period counts,
 * so a tick never waits a whole extra frame (and a stray early frame never ticks twice).
 */
export function ambientDue(now: number, last: number, frameMs = AMBIENT_FRAME_MS): boolean {
  return !Number.isFinite(last) || now - last >= frameMs / 2;
}

type Tick = (now: number) => void;

const subs = new Set<Tick>();
let anims: Animation[] = [];
let stale = true;
let lastRefresh = -Infinity;
let last = -Infinity;
let timer = 0;
let raf = 0;
let focused = true;
let wired = false;

const hasDom = () => typeof document !== "undefined" && typeof window !== "undefined";
const active = () => document.visibilityState === "visible" && focused;

/*
 * Inside a `[data-ambient-cull]` scroller (the manifest's long list) an animation scrolled out of
 * view holds still: an IntersectionObserver watches those targets only.
 */
let io: IntersectionObserver | null = null;
const watched = new Set<Element>();
const unseen = new WeakSet<Element>();

function watch(el: Element) {
  if (watched.has(el) || typeof IntersectionObserver !== "function") return;
  io ??= new IntersectionObserver((entries) => {
    for (const e of entries) {
      if (e.isIntersecting) unseen.delete(e.target);
      else unseen.add(e.target);
    }
    stale = true;
    arm();
  });
  watched.add(el);
  io.observe(el);
}

function collect(): Animation[] {
  if (typeof document.getAnimations !== "function") return [];
  for (const el of watched) {
    if (!el.isConnected) {
      io?.unobserve(el);
      watched.delete(el);
    }
  }
  const out: Animation[] = [];
  for (const a of document.getAnimations()) {
    if (!(a instanceof CSSAnimation) || a.playState !== "paused" || !AMBIENT_NAME.test(a.animationName)) continue;
    const target = (a.effect as KeyframeEffect | null)?.target;
    if (!target || target.closest('[data-ambient="off"]')) continue;
    if (target.closest("[data-ambient-cull]")) {
      watch(target);
      if (unseen.has(target)) continue;
    }
    out.push(a);
  }
  return out;
}

function tick(now: number) {
  raf = 0;
  if (!active()) return;
  if (stale || now - lastRefresh >= REFRESH_MS) {
    anims = collect();
    stale = false;
    lastRefresh = now;
  }
  last = now;
  // Set only: reading a CSS animation's state (playState, currentTime) flushes style, once per
  // animation after each write (6 ms a tick for 150 of them). A cancelled one is never in the
  // list: a cancel marks it stale (`animationcancel`), and it is re-read before this loop.
  for (const a of anims) a.currentTime = now;
  for (const fn of subs) fn(now);
  arm();
}

function arm() {
  if (timer || raf || !active() || (subs.size === 0 && anims.length === 0 && !stale)) return;
  const wait = ambientDelay(performance.now(), last);
  const ask = () => {
    timer = 0;
    raf = requestAnimationFrame((now) => (ambientDue(now, last) ? tick(now) : ((raf = 0), arm())));
  };
  if (wait <= 0) ask();
  else timer = window.setTimeout(ask, wait);
}

function halt() {
  window.clearTimeout(timer);
  timer = 0;
  if (raf) cancelAnimationFrame(raf);
  raf = 0;
}

function wire() {
  if (wired || !hasDom()) return;
  wired = true;
  focused = document.hasFocus();
  const wake = () => {
    if (active()) {
      stale = true;
      arm();
    } else halt();
  };
  window.addEventListener("focus", () => {
    focused = true;
    wake();
  });
  window.addEventListener("blur", () => {
    focused = false;
    wake();
  });
  document.addEventListener("visibilitychange", wake);
  window.matchMedia("(prefers-reduced-motion: reduce)").addEventListener("change", wake);
  // A new ambient animation (a plane started flying, a needs-you glyph mounted) announces
  // itself (paused animations fire `animationstart` too), and so does one whose rule stopped
  // applying: setting the time of a cancelled CSS animation would bring it back to life.
  const changed = (event: AnimationEvent) => {
    if (AMBIENT_NAME.test(event.animationName)) {
      stale = true;
      arm();
    }
  };
  document.addEventListener("animationstart", changed, true);
  document.addEventListener("animationcancel", changed, true);
}

/** Starts listening for ambient animations (once, at boot). */
export function startAmbientClock(): void {
  if (!hasDom()) return;
  wire();
  stale = true;
  arm();
}

/**
 * Something on the page added, removed or changed ambient animations (a commit, a status change):
 * re-read them on the next tick, and start the clock if it was idle.
 */
export function refreshAmbient(): void {
  if (!hasDom()) return;
  wire();
  stale = true;
  arm();
}

/**
 * Calls `fn` on every ambient tick (inside a display frame, after the ambient animations moved)
 * until the returned function is called. For slow JS motion that should share the ambient frames,
 * like the chart's idle spin.
 */
export function onAmbientTick(fn: Tick): () => void {
  if (!hasDom()) return () => {};
  wire();
  subs.add(fn);
  arm();
  return () => {
    subs.delete(fn);
  };
}

/** Whether ambient motion may run now (window visible and focused). */
export function ambientActive(): boolean {
  if (!hasDom()) return false;
  wire();
  return active();
}
