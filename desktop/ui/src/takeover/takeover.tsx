// Takeover (design spec section 12): its own window per application. A 64px bar (citron dot,
// `YOU HAVE CONTROL · AUTOMATION PAUSED`, company and role, the ink pill `Hand back`), then the
// tab's frames on a canvas letterboxed on the sky. Pointer, wheel and keys go to the page in
// its CSS pixels (geometry.ts, input.ts), one request at a time (sender.ts).
//
// Hand back stops input first, then `tab.takeover_end`, then closes the window; closing the
// window by its title bar also hands back (the Rust side sends `tab.takeover_end` when the
// window is destroyed) and the page sends nothing after. States: connecting, in use on another
// device, no tab open, connection lost (input held back, control taken again when it returns),
// tab closed by the host.
//
// No tab open (an update closed it, or the host never opened one): when the application waits
// on a step done in the tab (a sign-in, a CAPTCHA, a page dialog), `Open the page again` answers
// it (`deck/needs/reopen.logic.ts`); the host opens the form again and asks again with a live
// tab, and control is taken as soon as it does. The refusal is also told to the main window
// (`no-tab.ts`), whose need cards then offer the same button.
//
// Round 4 (D16): the window is frameless. Its bar is the drag region (a double click toggles
// maximise; `Hand back` stays a button) and ends with minimise, maximise or restore and close,
// where close hands back first, like `Hand back`. On macOS the system's traffic lights sit at
// the bar's left instead (its close hands back through the window's destroy) and the bar leaves
// them room.
//
// Never logs frames or input.

import { useCallback, useEffect, useRef, useState, type KeyboardEvent, type MouseEvent as ReactMouseEvent } from "react";
import { answerNeed, tabInput, takeoverEnd, takeoverFrames, takeoverStart } from "../host/actions";
import { REOPEN_LABEL, isTabStep, reopenNeeds } from "../deck/needs/reopen.logic";
import { boot } from "../host/boot";
import type { TabInput } from "../host/gen";
import { useApp, useConn, useStatus } from "../host/store";
import { asHostError, type TabFrame } from "../host/transport";
import { InkPill, cx } from "../theme/parts";
import { WindowControls, dragRegion, frameAttr } from "../theme/window-controls";
import type { TakeoverViewProps } from "./contracts";
import { LatestOnly } from "./frames";
import { noteNoTab } from "./no-tab";
import { backingSize, placeRect, toPage, wheelPixels, type Rect, type Size } from "./geometry";
import { forHost, keyDownInput, keyUpInput, mods, mouseButton } from "./input";
import { InputSender } from "./sender";
import styles from "./takeover.module.css";

type Phase =
  | { kind: "starting" }
  | { kind: "active" }
  | { kind: "lost" }
  | { kind: "inuse"; device: string }
  | { kind: "notab" }
  /** `Open the page again` was sent: waiting for the page to ask again (then control is taken). */
  | { kind: "reopening" }
  | { kind: "closed" }
  | { kind: "failed"; message: string }
  | { kind: "ended" };

/**
 * Space left around the page on the sky (CSS pixels). Small, so the page fills the window: at
 * the window's default size (`nv-shell` `TAKEOVER_SIZE`) the tab's 1280 x 720 page is drawn at
 * 1:1, its text as large as in a browser.
 */
const PAD = 8;

/** One run of the page: made when the view mounts, dropped when it unmounts. */
type Session = {
  sender: InputSender;
  frames: LatestOnly<TabFrame> | null;
  unsubscribe: (() => void) | null;
  handedBack: boolean;
  gone: boolean;
  /** A `tab.takeover_start` was sent (control is taken again after a lost connection). */
  started: boolean;
};

/** `#152d3b` and an alpha to `rgba(...)` (canvas shadows take a plain colour). */
function withAlpha(hex: string, alpha: number): string {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return `rgba(0, 0, 0, ${alpha})`;
  const n = parseInt(m[1], 16);
  return `rgba(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}, ${alpha})`;
}

async function closeWindow(): Promise<void> {
  if (boot.tauri) {
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().close();
      return;
    } catch {
      // Fall through to the page's own close.
    }
  }
  window.close();
}

/** The host refused because another device holds the tab; `null` for any other refusal. */
function classify(e: unknown): Phase {
  const err = asHostError(e);
  if (err.inUseBy) return { kind: "inuse", device: err.inUseBy };
  if (err.code === "conflict" && /no open tab/i.test(err.message)) return { kind: "notab" };
  return { kind: "failed", message: err.message };
}

export function TakeoverView({ appId }: TakeoverViewProps) {
  const app = useApp(appId);
  const status = useStatus();
  const { conn, host } = useConn();
  // The host's system: this PC's own when the host is here; unknown for a paired PC.
  const hostPlatform = host.kind === "local" ? boot.platform : null;
  const live = conn.state === "connected" || conn.state === "demo";

  const [phase, setPhase] = useState<Phase>({ kind: "starting" });
  const [hasFrame, setHasFrame] = useState(false);
  const phaseRef = useRef<Phase>(phase);
  const session = useRef<Session | null>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const bitmap = useRef<ImageBitmap | null>(null);
  const page = useRef<Size>({ w: 1280, h: 720 });
  const drawn = useRef<Rect>({ x: 0, y: 0, w: 0, h: 0 });
  const moveFrame = useRef(0);
  const pendingMove = useRef<TabInput | null>(null);
  const pressed = useRef<{ button: "left" | "middle" | "right"; x: number; y: number } | null>(null);
  const keysDown = useRef(new Map<string, KeyboardEvent<HTMLCanvasElement>["nativeEvent"]>());
  const lastStatus = useRef<string | null>(null);
  const appRef = useRef(app);
  useEffect(() => {
    appRef.current = app;
  });
  /** Needs `Open the page again` answered (the ones raised after it come with a live tab). */
  const [answered, setAnswered] = useState<readonly string[]>([]);
  const [reopenError, setReopenError] = useState<string | null>(null);

  const go = useCallback((next: Phase) => {
    phaseRef.current = next;
    setPhase(next);
  }, []);

  /* ---------------- drawing ---------------- */

  const paint = useCallback(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const box = { w: canvas.clientWidth, h: canvas.clientHeight };
    if (box.w === 0 || box.h === 0) return;
    const dpr = window.devicePixelRatio || 1;
    const back = backingSize(box, dpr);
    if (canvas.width !== back.w || canvas.height !== back.h) {
      canvas.width = back.w;
      canvas.height = back.h;
    }
    const g = canvas.getContext("2d");
    if (!g) return;
    g.setTransform(1, 0, 0, 1, 0, 0);
    g.clearRect(0, 0, back.w, back.h);
    const r = placeRect(page.current, box, PAD, dpr);
    drawn.current = r;
    const bmp = bitmap.current;
    if (!bmp) return;
    g.setTransform(back.w / box.w, 0, 0, back.h / box.h, 0, 0);
    const css = getComputedStyle(canvas);
    const ink = css.getPropertyValue("--ink");
    g.save();
    g.shadowColor = withAlpha(ink, 0.32);
    g.shadowBlur = 44;
    g.shadowOffsetY = 22;
    g.fillStyle = css.getPropertyValue("--paper").trim() || "white";
    g.fillRect(r.x, r.y, r.w, r.h);
    g.restore();
    g.imageSmoothingEnabled = true;
    g.imageSmoothingQuality = "high";
    g.drawImage(bmp, r.x, r.y, r.w, r.h);
    g.strokeStyle = withAlpha(ink, 0.18);
    g.lineWidth = 1;
    g.strokeRect(Math.round(r.x) + 0.5, Math.round(r.y) + 0.5, Math.round(r.w) - 1, Math.round(r.h) - 1);
  }, []);

  const drawFrame = useCallback(
    async (f: TabFrame) => {
      const bmp = await createImageBitmap(new Blob([f.jpeg as Uint8Array<ArrayBuffer>], { type: "image/jpeg" }));
      const s = session.current;
      if (!s || s.gone || s.handedBack) {
        bmp.close();
        return;
      }
      const prev = bitmap.current;
      bitmap.current = bmp;
      prev?.close();
      if (f.width > 0 && f.height > 0) page.current = { w: f.width, h: f.height };
      paint();
      setHasFrame(true);
    },
    [paint],
  );

  /* ---------------- control ---------------- */

  const start = useCallback(async () => {
    const s = session.current;
    if (!s || s.handedBack || s.gone) return;
    s.started = true;
    // The phase stays as it is (starting, lost, failed) until the host answers.
    s.sender.pause();
    try {
      const info = await takeoverStart(appId);
      if (s.gone || s.handedBack) {
        // Closed while starting: give control straight back.
        if (s.handedBack) void takeoverEnd(appId).catch(() => {});
        return;
      }
      if (info.width > 0 && info.height > 0) page.current = { w: info.width, h: info.height };
      // A fresh subscription each time: a restarted screencast counts its frames from 1.
      s.unsubscribe?.();
      s.frames?.stop();
      const frames = new LatestOnly<TabFrame>(drawFrame);
      s.frames = frames;
      const off = await takeoverFrames(appId, (f) => frames.push(f));
      if (s.gone || s.handedBack) {
        off();
        return;
      }
      s.unsubscribe = off;
      s.sender.resume();
      go({ kind: "active" });
      canvasRef.current?.focus();
    } catch (e) {
      if (s.gone || s.handedBack) return;
      const next = classify(e);
      go(next);
      // The main window's need cards offer `Open the page again` for these needs too.
      if (next.kind === "notab") noteNoTab(appId, reopenNeeds(appRef.current?.needs ?? []).map((n) => n.id));
    }
  }, [appId, drawFrame, go]);

  // One session per mount; everything stops on the way out.
  useEffect(() => {
    const s: Session = {
      sender: new InputSender((input) => tabInput(appId, input)),
      frames: null,
      unsubscribe: null,
      handedBack: false,
      gone: false,
      started: false,
    };
    session.current = s;
    const onHide = () => s.sender.close();
    window.addEventListener("pagehide", onHide);
    return () => {
      window.removeEventListener("pagehide", onHide);
      s.gone = true;
      s.sender.close();
      s.frames?.stop();
      s.unsubscribe?.();
      cancelAnimationFrame(moveFrame.current);
      if (session.current === s) session.current = null;
    };
  }, [appId, start]);

  // Take control once the host is reachable. Connection lost: hold input back (automation
  // stays paused on the host); back: take control again. Started on the next task, so a
  // mount React undoes at once (its strict double mount) never starts.
  useEffect(() => {
    const s = session.current;
    if (!s) return;
    const p = phaseRef.current.kind;
    if (!live) {
      if (p === "active" || (p === "starting" && s.started)) {
        s.sender.pause();
        go({ kind: "lost" });
      }
      return;
    }
    if (!s.started || p === "lost") {
      const kick = window.setTimeout(() => void start(), 0);
      return () => window.clearTimeout(kick);
    }
  }, [live, go, start]);

  // The host closed the tab (the application stops with it): its status turns to stopped.
  const appStatus = app?.status ?? null;
  useEffect(() => {
    const before = lastStatus.current;
    lastStatus.current = appStatus;
    const p = phaseRef.current.kind;
    if ((p === "active" || p === "lost") && appStatus === "stopped" && before !== null && before !== "stopped") {
      session.current?.sender.close();
      session.current?.frames?.stop();
      go({ kind: "closed" });
    }
  }, [appStatus, go]);

  // Redraw on resize.
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    let frame = 0;
    const ro = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(paint);
    });
    ro.observe(canvas);
    return () => {
      ro.disconnect();
      cancelAnimationFrame(frame);
    };
  }, [paint]);

  // Free the last frame when the window goes.
  useEffect(
    () => () => {
      bitmap.current?.close();
      bitmap.current = null;
    },
    [],
  );

  /* ---------------- input ---------------- */

  const send = useCallback((input: TabInput) => {
    const s = session.current;
    if (!s || s.handedBack || phaseRef.current.kind !== "active") return;
    s.sender.push(input);
  }, []);

  const flushMove = useCallback(() => {
    cancelAnimationFrame(moveFrame.current);
    moveFrame.current = 0;
    const m = pendingMove.current;
    pendingMove.current = null;
    if (m) send(m);
  }, [send]);

  const point = useCallback((e: { clientX: number; clientY: number }, clamp: boolean) => {
    const canvas = canvasRef.current;
    if (!canvas) return null;
    const r = canvas.getBoundingClientRect();
    return toPage(e.clientX - r.left, e.clientY - r.top, drawn.current, page.current, clamp);
  }, []);

  const onMove = useCallback(
    (e: MouseEvent) => {
      const p = point(e, pressed.current !== null);
      if (!p) return;
      pendingMove.current = { kind: "mouseMove", ...p, ...mods(e) };
      if (!moveFrame.current) {
        moveFrame.current = requestAnimationFrame(() => {
          moveFrame.current = 0;
          flushMove();
        });
      }
    },
    [point, flushMove],
  );

  const onUp = useCallback(
    (e: MouseEvent) => {
      const held = pressed.current;
      if (!held || mouseButton(e.button) !== held.button) return;
      pressed.current = null;
      const p = point(e, true) ?? { x: held.x, y: held.y };
      flushMove();
      send({ kind: "mouseUp", ...p, button: held.button, ...mods(e) });
    },
    [point, flushMove, send],
  );

  // Moves and releases are followed on the window, so a drag that leaves the page still ends.
  useEffect(() => {
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
  }, [onMove, onUp]);

  // Wheel needs a non-passive listener to keep the window from scrolling.
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const p = point(e, false);
      if (!p) return;
      flushMove();
      send({ kind: "wheel", ...p, ...wheelPixels(e, page.current.h), ...mods(e) });
    };
    canvas.addEventListener("wheel", onWheel, { passive: false });
    return () => canvas.removeEventListener("wheel", onWheel);
  }, [point, flushMove, send]);

  const onDown = (e: ReactMouseEvent<HTMLCanvasElement>) => {
    const button = mouseButton(e.button);
    e.preventDefault();
    canvasRef.current?.focus();
    if (!button) return;
    const p = point(e, false);
    if (!p) return;
    pressed.current = { button, ...p };
    flushMove();
    send({ kind: "mouseDown", ...p, button, clicks: Math.min(3, Math.max(1, e.detail)), ...mods(e) });
  };

  const onKeyDown = (e: KeyboardEvent<HTMLCanvasElement>) => {
    // The page gets every key; the window's own shortcuts (reload, find, print) never run.
    e.preventDefault();
    e.stopPropagation();
    const typed = keyDownInput(e.nativeEvent);
    if (!typed) return;
    const input = forHost(typed, boot.platform, hostPlatform);
    if (input.kind === "key") keysDown.current.set(e.code || e.key, e.nativeEvent);
    flushMove();
    send(input);
  };

  const onKeyUp = (e: KeyboardEvent<HTMLCanvasElement>) => {
    e.preventDefault();
    e.stopPropagation();
    const id = e.code || e.key;
    if (!keysDown.current.has(id)) return;
    keysDown.current.delete(id);
    send(forHost(keyUpInput(e.nativeEvent), boot.platform, hostPlatform));
  };

  // Focus left mid-press: release what the page thinks is still held.
  const onBlur = () => {
    keysDown.current.forEach((ev) => send({ kind: "key", key: ev.key, down: false, shift: false, ctrl: false, alt: false, meta: false }));
    keysDown.current.clear();
    const held = pressed.current;
    if (held) {
      pressed.current = null;
      send({ kind: "mouseUp", x: held.x, y: held.y, button: held.button, shift: false, ctrl: false, alt: false, meta: false });
    }
  };

  /* ---------------- open the page again ---------------- */

  const reopenPage = async () => {
    const list = reopenNeeds(appRef.current?.needs ?? []);
    if (list.length === 0) return;
    setReopenError(null);
    setAnswered((a) => [...a, ...list.map((n) => n.id)]);
    go({ kind: "reopening" });
    try {
      for (const n of list) await answerNeed(appId, n.id, n.value);
    } catch (e) {
      setReopenError(asHostError(e).message);
      go({ kind: "notab" });
    }
  };

  // The page asks again (a new sign-in or CAPTCHA, now with a live tab): take control.
  const asksAgain = (app?.needs ?? []).some((n) => isTabStep(n.kind) && !answered.includes(n.id));
  useEffect(() => {
    if (phase.kind !== "reopening" || !asksAgain) return;
    const kick = window.setTimeout(() => {
      go({ kind: "starting" });
      void start();
    }, 0);
    return () => window.clearTimeout(kick);
  }, [phase.kind, asksAgain, go, start]);

  /* ---------------- hand back ---------------- */

  const handBack = async () => {
    const s = session.current;
    if (s && !s.handedBack) {
      // Input stops first: nothing queued or in flight is sent after this line.
      s.handedBack = true;
      s.sender.close();
      cancelAnimationFrame(moveFrame.current);
      pendingMove.current = null;
      s.frames?.stop();
      s.unsubscribe?.();
      s.unsubscribe = null;
      go({ kind: "ended" });
      try {
        await takeoverEnd(appId);
      } catch {
        // The window's Rust side sends it again when the window closes.
      }
    }
    await closeWindow();
  };

  const close = () => {
    const s = session.current;
    if (s) {
      s.handedBack = true;
      s.sender.close();
    }
    void closeWindow();
  };

  /* ---------------- render ---------------- */

  const inControl = phase.kind === "active" || phase.kind === "lost" || phase.kind === "starting";
  const hostName = status.status === "ready" ? status.value.hostName : null;
  const device = phase.kind === "inuse" ? (hostName && phase.device === hostName ? "THIS PC" : phase.device.toUpperCase()) : "";

  const label =
    phase.kind === "active"
      ? "YOU HAVE CONTROL · AUTOMATION PAUSED"
      : phase.kind === "lost"
        ? "CONNECTION LOST · STILL PAUSED"
        : null;

  let center: { mono: string; line?: string; retry?: boolean } | null = null;
  if (phase.kind === "starting" && !hasFrame) center = { mono: "CONNECTING" };
  else if (phase.kind === "inuse") center = { mono: `IN USE ON ${device}`, line: "Hand it back there first." };
  else if (phase.kind === "notab") center = { mono: "NO TAB OPEN", line: reopenError ?? "Nothing to take over yet." };
  else if (phase.kind === "reopening") center = { mono: "OPENING THE PAGE AGAIN", line: "You take over here when the page asks for you." };
  else if (phase.kind === "closed") center = { mono: "TAB CLOSED", line: "The application stopped with it." };
  else if (phase.kind === "failed") center = { mono: "COULD NOT TAKE OVER", line: phase.message, retry: true };
  else if (phase.kind === "ended") center = { mono: "HANDED BACK" };
  // A step done in the tab is waiting: the page is opened again from here.
  const canReopen = phase.kind === "notab" && reopenNeeds(app?.needs ?? []).length > 0;

  const showCanvas = hasFrame && (phase.kind === "active" || phase.kind === "lost" || phase.kind === "starting");

  return (
    <div className={styles.root} onContextMenu={(e) => e.preventDefault()}>
      <header className={styles.bar} {...frameAttr()} {...dragRegion()}>
        <span className={cx(styles.dot, (!inControl || phase.kind === "starting") && styles.dotIdle, phase.kind === "lost" && styles.dotLost)} aria-hidden="true" />
        {label && (
          <p className={styles.mono} role="status">
            {label}
          </p>
        )}
        <p className={styles.what}>
          <span>{app?.company ?? ""}</span>
          {app?.role && <span className={styles.role}> · {app.role}</span>}
        </p>
        <span className={styles.spacer} />
        {inControl && <InkPill onClick={() => void handBack()}>Hand back</InkPill>}
        {/* Round 4 (D16): the frameless window's own controls; close hands back first. */}
        <WindowControls onClose={() => void handBack()} />
      </header>
      <main className={styles.stage}>
        <canvas
          ref={canvasRef}
          className={cx(styles.canvas, !showCanvas && styles.canvasHidden, phase.kind === "lost" && styles.canvasLost)}
          tabIndex={phase.kind === "active" ? 0 : -1}
          aria-label={`${app?.company ?? "The application"}'s tab. Keys and clicks go to the page.`}
          onMouseDown={onDown}
          onAuxClick={(e) => e.preventDefault()}
          onKeyDown={onKeyDown}
          onKeyUp={onKeyUp}
          onBlur={onBlur}
        />
        {center && (
          <div className={styles.center} role={phase.kind === "starting" || phase.kind === "reopening" ? "status" : "alert"}>
            {(phase.kind === "starting" || phase.kind === "reopening") && <span className={styles.arc} aria-hidden="true" />}
            <p className={styles.centerMono}>{center.mono}</p>
            {center.line && <p className={styles.centerLine}>{center.line}</p>}
            {phase.kind !== "starting" && phase.kind !== "ended" && (
              <div className={styles.actions}>
                {canReopen && (
                  <button type="button" className={styles.ghost} data-reopen="" onClick={() => void reopenPage()}>
                    {REOPEN_LABEL}
                  </button>
                )}
                {center.retry && (
                  <button
                    type="button"
                    className={styles.ghost}
                    onClick={() => {
                      go({ kind: "starting" });
                      void start();
                    }}
                  >
                    Try again
                  </button>
                )}
                <button type="button" className={styles.ghost} onClick={close}>
                  Close
                </button>
              </div>
            )}
          </div>
        )}
      </main>
    </div>
  );
}
