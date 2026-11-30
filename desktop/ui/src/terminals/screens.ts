// One xterm.js screen per session, kept for the life of the page (outside React): switching
// tabs or views moves the screen's element, it never re-attaches, so scroll position and
// selection stay and nothing is replayed. A screen attaches once (`attachTerminal`); the Rust
// side re-attaches by itself after a reconnect and sends `reset` then the whole scrollback.
//
// Never logs what the screen shows or what is typed.

import { FitAddon } from "@xterm/addon-fit";
// Its one write to Object.prototype.toString is made safe at build time (xterm-freeze.ts).
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { attachTerminal, termInput, termResize } from "../host/actions";
import { boot } from "../host/boot";
import { onHostEvent } from "../host/store";
import { asHostError, type TermChunk, type Unsubscribe } from "../host/transport";
import { copyText } from "./clipboard";
import { InputQueue } from "./input-queue";
import { binaryBytes, encodePaste, isTerminalReport, keyVerdict, textBytes } from "./keys";
import { readTheme } from "./palette";
import styles from "./terminals.module.css";

/** `term.resize` waits this long after the last change (window drags resize every frame). */
const RESIZE_DEBOUNCE_MS = 150;
const FONT = '"Geist Mono", ui-monospace, SFMono-Regular, Consolas, monospace';
const FONT_SIZE = 13;

export type ScreenPhase = "idle" | "attaching" | "ready" | "failed";

export type ScreenSnapshot = {
  phase: ScreenPhase;
  /** Why the attach failed (shown once, with `Try again`). */
  error: string | null;
  /** From `term.closed`; `undefined` while unknown (a session that ended before the host started). */
  exitCode: number | null | undefined;
};

/** Exit codes heard before a screen existed. */
const exits = new Map<string, number | null>();

class Screen {
  readonly id: string;
  readonly host: HTMLDivElement;
  private readonly term: Terminal;
  private readonly fit = new FitAddon();
  private readonly queue: InputQueue;
  private alive: boolean;
  private opened = false;
  private disposed = false;
  private detach: Unsubscribe | null = null;
  private attachRun = 0;
  private keyActive = false;
  private writes = 0;
  private resizeTimer = 0;
  private sentSize: { cols: number; rows: number } | null = null;
  private observer: ResizeObserver | null = null;
  private fitFrame = 0;
  private snap: ScreenSnapshot;
  private readonly listeners = new Set<() => void>();

  constructor(id: string, alive: boolean) {
    this.id = id;
    this.alive = alive;
    this.snap = { phase: "idle", error: null, exitCode: exits.has(id) ? exits.get(id) : undefined };
    this.host = document.createElement("div");
    this.host.className = styles.host;
    this.term = new Terminal({
      fontFamily: FONT,
      fontSize: FONT_SIZE,
      lineHeight: 1.25,
      fontWeight: "400",
      fontWeightBold: "600",
      cursorStyle: "block",
      cursorBlink: false,
      cursorInactiveStyle: "outline",
      scrollback: 5000,
      theme: readTheme(),
      minimumContrastRatio: 4.5,
      drawBoldTextInBrightColors: true,
      rightClickSelectsWord: false,
      disableStdin: !alive,
      // ConPTY on Windows 10 2004+ / 11: rows grown on resize come back from the scrollback.
      windowsPty: { backend: "conpty", buildNumber: 21376 },
    });
    this.term.loadAddon(this.fit);
    this.queue = new InputQueue((bytes) => termInput(this.id, bytes));

    this.term.attachCustomKeyEventHandler((e) => {
      if (e.type === "keydown") {
        // Data xterm emits while handling this key is the user's, not an answer to the output.
        this.keyActive = true;
        queueMicrotask(() => {
          this.keyActive = false;
        });
      }
      const verdict = keyVerdict(e, boot.platform, this.term.hasSelection());
      if (verdict === "copy") {
        e.preventDefault();
        const text = this.term.getSelection();
        if (text) void copyText(text).then(() => this.term.focus());
        return false;
      }
      // The web view pastes; the `paste` listener below reads it.
      if (verdict === "paste") return false;
      return true;
    });
    this.term.onData((data) => {
      if (!this.keyActive && isTerminalReport(data)) return;
      if (this.alive) this.queue.push(textBytes(data));
    });
    this.term.onBinary((data) => {
      if (this.alive) this.queue.push(binaryBytes(data));
    });
    this.term.onResize(({ cols, rows }) => this.scheduleResize(cols, rows));

    // Paste: read the clipboard text from the event (no clipboard permission needed), bracket
    // it when the program asked, and send it in order with the keys.
    this.host.addEventListener(
      "paste",
      (e) => {
        e.preventDefault();
        e.stopImmediatePropagation();
        const text = e.clipboardData?.getData("text/plain") ?? "";
        if (!text || !this.alive) return;
        this.queue.push(textBytes(encodePaste(text, this.term.modes.bracketedPasteMode)));
        this.term.scrollToBottom();
      },
      true,
    );
    // The window's own shortcuts (Esc closes things, arrows move lists) never see the
    // terminal's keys.
    this.host.addEventListener("keydown", (e) => e.stopPropagation());
    this.host.addEventListener("contextmenu", (e) => e.preventDefault());
  }

  /* ---------------- React subscription ---------------- */

  subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => {
      this.listeners.delete(fn);
    };
  };

  getSnapshot = (): ScreenSnapshot => this.snap;

  private set(patch: Partial<ScreenSnapshot>) {
    this.snap = { ...this.snap, ...patch };
    this.listeners.forEach((fn) => fn());
  }

  /* ---------------- placement ---------------- */

  get size(): { cols: number; rows: number } {
    return { cols: this.term.cols, rows: this.term.rows };
  }

  /** Show the screen in `container` (moving it from wherever it was). */
  mount(container: HTMLElement): () => void {
    container.appendChild(this.host);
    this.observer?.disconnect();
    this.observer = new ResizeObserver(() => this.refit());
    this.observer.observe(container);
    if (!this.opened) {
      this.opened = true;
      void this.openWhenFontsReady();
    } else {
      this.refit();
    }
    return () => {
      this.observer?.disconnect();
      this.observer = null;
      cancelAnimationFrame(this.fitFrame);
      if (this.host.parentElement === container) container.removeChild(this.host);
    };
  }

  focus(): void {
    if (this.opened) this.term.focus();
  }

  private async openWhenFontsReady() {
    try {
      await Promise.all([document.fonts.load(`${FONT_SIZE}px "Geist Mono"`), document.fonts.load(`600 ${FONT_SIZE}px "Geist Mono"`)]);
    } catch {
      // A missing font falls back to the next family; the screen still works.
    }
    if (this.disposed) return;
    this.term.open(this.host);
    this.fitNow();
    if (this.alive) this.term.focus();
    void this.attach();
  }

  private refit() {
    cancelAnimationFrame(this.fitFrame);
    this.fitFrame = requestAnimationFrame(() => this.fitNow());
  }

  private fitNow() {
    if (this.disposed || !this.host.isConnected || this.host.clientWidth === 0 || this.host.clientHeight === 0) return;
    this.fit.fit();
  }

  private scheduleResize(cols: number, rows: number) {
    window.clearTimeout(this.resizeTimer);
    this.resizeTimer = window.setTimeout(() => this.sendSize(cols, rows), RESIZE_DEBOUNCE_MS);
  }

  private sendSize(cols: number, rows: number) {
    if (!this.alive || this.snap.phase !== "ready") return;
    if (this.sentSize && this.sentSize.cols === cols && this.sentSize.rows === rows) return;
    this.sentSize = { cols, rows };
    termResize(this.id, cols, rows).catch(() => {
      this.sentSize = null;
    });
  }

  /* ---------------- the stream ---------------- */

  async attach(): Promise<void> {
    const run = ++this.attachRun;
    this.detach?.();
    this.detach = null;
    this.set({ phase: "attaching", error: null });
    try {
      const r = await attachTerminal(this.id, this.onChunk);
      if (this.disposed || run !== this.attachRun) {
        r.detach();
        return;
      }
      this.detach = r.detach;
      this.set({ phase: "ready", error: null });
      const s = r.attach.session;
      this.setAlive(s.alive);
      this.sentSize = { cols: s.cols, rows: s.rows };
      this.sendSize(this.term.cols, this.term.rows);
    } catch (e) {
      if (this.disposed || run !== this.attachRun) return;
      this.set({ phase: "failed", error: asHostError(e).message });
    }
  }

  private onChunk = (chunk: TermChunk) => {
    if (this.disposed) return;
    // Output arriving proves the channel works (the Rust side re-attached after a reconnect).
    if (this.snap.phase === "failed") this.set({ phase: "ready", error: null });
    if (chunk.kind === "reset") {
      this.term.reset();
      return;
    }
    this.writes += 1;
    this.term.write(chunk.bytes, () => {
      this.writes -= 1;
      if (this.writes === 0 && !this.alive) this.hideCursor();
    });
  };

  /* ---------------- life ---------------- */

  setAlive(alive: boolean): void {
    if (this.alive === alive) return;
    this.alive = alive;
    this.term.options.disableStdin = !alive;
    if (!alive) {
      this.queue.close();
      this.hideCursor();
    }
  }

  setExit(code: number | null): void {
    this.set({ exitCode: code });
    this.setAlive(false);
  }

  /** An ended screen is read-only: no cursor. A local write, never sent to the host. */
  private hideCursor() {
    this.term.write("\x1b[?25l");
  }

  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.attachRun += 1;
    window.clearTimeout(this.resizeTimer);
    cancelAnimationFrame(this.fitFrame);
    this.observer?.disconnect();
    this.queue.close();
    this.detach?.();
    this.detach = null;
    this.term.dispose();
    this.host.remove();
    this.listeners.clear();
  }
}

export type { Screen };

const screens = new Map<string, Screen>();
let listening = false;
let lastMounted: Screen | null = null;

function listen() {
  if (listening) return;
  listening = true;
  onHostEvent((env) => {
    if (env.event.type !== "term.closed") return;
    const { sessionId, exitCode } = env.event.data;
    exits.set(sessionId, exitCode);
    screens.get(sessionId)?.setExit(exitCode);
  });
}

/** The screen for a session, made on first use. */
export function screenFor(id: string, alive: boolean): Screen {
  listen();
  let s = screens.get(id);
  if (!s) {
    s = new Screen(id, alive);
    screens.set(id, s);
  } else {
    s.setAlive(alive);
  }
  lastMounted = s;
  return s;
}

/** Drop the screens of sessions the host no longer lists. */
export function pruneScreens(keep: ReadonlySet<string>): void {
  for (const [id, s] of screens) {
    if (keep.has(id)) continue;
    s.dispose();
    screens.delete(id);
    if (lastMounted === s) lastMounted = null;
  }
}

/** Forget one screen now (its tab was closed). */
export function dropScreen(id: string): void {
  const s = screens.get(id);
  if (!s) return;
  s.dispose();
  screens.delete(id);
  if (lastMounted === s) lastMounted = null;
}

/** The size a new terminal should open at: the screen last shown, else a sensible default. */
export function newScreenSize(): { cols: number; rows: number } {
  const s = lastMounted?.size;
  return s && s.cols > 10 && s.rows > 4 ? s : { cols: 120, rows: 32 };
}

/** The exit code a session ended with, when known. */
export function exitOf(id: string): number | null | undefined {
  return exits.has(id) ? exits.get(id) : undefined;
}
