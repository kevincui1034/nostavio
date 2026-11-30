import { describe, expect, it } from "vitest";
import type { TabInput } from "../host/gen";
import { LatestOnly, frameMessage, parseFrameMessage } from "./frames";
import { backingSize, fitRect, pageScale, placeRect, toPage, wheelPixels } from "./geometry";
import { forHost, keyDownInput, keyUpInput, mouseButton, type KeyEventLike } from "./input";
import { InputSender } from "./sender";

const tick = () => new Promise((r) => setTimeout(r, 0));

describe("coordinate mapping", () => {
  const page = { w: 1280, h: 800 };

  it("letterboxes a wide window (bars left and right)", () => {
    const r = fitRect(page, { w: 2000, h: 800 }, 0);
    expect(r).toEqual({ x: 360, y: 0, w: 1280, h: 800 });
    expect(toPage(360, 0, r, page)).toEqual({ x: 0, y: 0 });
    expect(toPage(1640, 800, r, page)).toEqual({ x: 1280, y: 800 });
    expect(toPage(1000, 400, r, page)).toEqual({ x: 640, y: 400 });
    // In the bars: nothing, unless a drag clamps it to the edge.
    expect(toPage(100, 400, r, page)).toBeNull();
    expect(toPage(100, 400, r, page, true)).toEqual({ x: 0, y: 400 });
  });

  it("letterboxes a tall window (bars above and below) and scales down", () => {
    const r = fitRect(page, { w: 640, h: 1000 }, 0);
    expect(r).toEqual({ x: 0, y: 300, w: 640, h: 400 });
    expect(toPage(320, 500, r, page)).toEqual({ x: 640, y: 400 });
    expect(toPage(64, 340, r, page)).toEqual({ x: 128, y: 80 });
    expect(toPage(320, 250, r, page)).toBeNull();
  });

  it("keeps the padding around the page and centres it", () => {
    const r = fitRect(page, { w: 1328, h: 848 }, 24);
    expect(r).toEqual({ x: 24, y: 24, w: 1280, h: 800 });
  });

  it("does not depend on the device pixel ratio", () => {
    const box = { w: 1000, h: 700 };
    const r = fitRect(page, box, 24);
    for (const dpr of [1, 1.25, 1.5, 2]) {
      const back = backingSize(box, dpr);
      // A click on a device pixel of the backing store, converted to CSS pixels the way the
      // browser reports clientX, maps to the same page point at any ratio.
      const devX = (r.x + r.w / 4) * (back.w / box.w);
      const devY = (r.y + r.h / 2) * (back.h / box.h);
      const p = toPage(devX / (back.w / box.w), devY / (back.h / box.h), r, page);
      expect(p?.x).toBeCloseTo(320, 1);
      expect(p?.y).toBeCloseTo(400, 1);
    }
    expect(backingSize({ w: 101, h: 51 }, 1.5)).toEqual({ w: 152, h: 77 });
    expect(backingSize({ w: 100, h: 50 }, Number.NaN)).toEqual({ w: 100, h: 50 });
  });

  it("draws the tab's 1280 x 720 page at 1:1 in the window's default size, on whole device pixels", () => {
    const tab = { w: 1280, h: 720 };
    // The default takeover window (1296 x 800) less its 64px bar, an 8px margin.
    const box = { w: 1296, h: 736 };
    for (const dpr of [1, 1.25, 1.5, 2]) {
      const r = placeRect(tab, box, 8, dpr);
      expect(pageScale(r, tab)).toBe(1);
      expect(Number.isInteger(r.x * dpr) && Number.isInteger(r.y * dpr)).toBe(true);
    }
  });

  it("maps a click back to the exact page point at every window size and scale", () => {
    const tab = { w: 1280, h: 720 };
    // A small control (a radio button) on the page, and the corners.
    const targets = [
      { x: 0, y: 0 },
      { x: 211.5, y: 347.25 },
      { x: 1279, y: 719 },
      { x: 640, y: 360 },
    ];
    const boxes = [
      { w: 1296, h: 736 },
      { w: 1280, h: 736 },
      { w: 1920, h: 1016 },
      { w: 2544, h: 1376 },
      { w: 640, h: 416 },
      { w: 1003, h: 777 },
    ];
    for (const box of boxes) {
      for (const dpr of [1, 1.25, 1.5, 1.75, 2]) {
        const r = placeRect(tab, box, 8, dpr);
        // Inside the box, the page's shape kept.
        expect(r.x).toBeGreaterThanOrEqual(0);
        expect(r.y).toBeGreaterThanOrEqual(0);
        expect(r.x + r.w).toBeLessThanOrEqual(box.w + 1e-9);
        expect(r.y + r.h).toBeLessThanOrEqual(box.h + 1e-9);
        expect(r.w / r.h).toBeCloseTo(tab.w / tab.h, 9);
        for (const t of targets) {
          // Where the page point is drawn, as the browser reports the click (`clientX` less the
          // canvas's left), rounded to the device pixel the pointer sits on.
          const s = pageScale(r, tab);
          const cx = Math.round((r.x + t.x * s) * dpr) / dpr;
          const cy = Math.round((r.y + t.y * s) * dpr) / dpr;
          const p = toPage(cx, cy, r, tab);
          expect(p).not.toBeNull();
          // Within half a device pixel of the window, in page pixels.
          const tol = 0.5 / dpr / s + 0.01;
          expect(Math.abs((p?.x ?? -1) - t.x)).toBeLessThanOrEqual(tol);
          expect(Math.abs((p?.y ?? -1) - t.y)).toBeLessThanOrEqual(tol);
        }
      }
    }
  });

  it("wheel deltas become pixels", () => {
    expect(wheelPixels({ deltaX: 0, deltaY: 120, deltaMode: 0 }, 800)).toEqual({ dx: 0, dy: 120 });
    expect(wheelPixels({ deltaX: 1, deltaY: 3, deltaMode: 1 }, 800)).toEqual({ dx: 16, dy: 48 });
    expect(wheelPixels({ deltaX: 0, deltaY: 1, deltaMode: 2 }, 800)).toEqual({ dx: 0, dy: 800 });
  });
});

describe("frame messages", () => {
  it("parse the 16-byte header the Rust side writes, then the JPEG", () => {
    const jpeg = Uint8Array.from([0xff, 0xd8, 0xff, 0xe0, 1, 2, 3]);
    const msg = frameMessage(1280, 800, 2 ** 40 + 7, jpeg);
    // width, height, seq: little-endian
    expect([...msg.subarray(0, 8)]).toEqual([0x00, 0x05, 0, 0, 0x20, 0x03, 0, 0]);
    const f = parseFrameMessage(msg);
    expect(f?.width).toBe(1280);
    expect(f?.height).toBe(800);
    expect(f?.seq).toBe(2 ** 40 + 7);
    expect([...(f?.jpeg ?? [])]).toEqual([...jpeg]);
  });

  it("read a message that is a view into a larger buffer", () => {
    const msg = frameMessage(10, 20, 3, Uint8Array.from([9]));
    const big = new Uint8Array(msg.length + 5);
    big.set(msg, 5);
    const f = parseFrameMessage(big.subarray(5));
    expect(f).toMatchObject({ width: 10, height: 20, seq: 3 });
    expect([...(f?.jpeg ?? [])]).toEqual([9]);
  });

  it("reject a message shorter than the header", () => {
    expect(parseFrameMessage(new Uint8Array(15))).toBeNull();
  });
});

describe("newest frame only", () => {
  it("never queues more than one and drops older frames", async () => {
    const done: number[] = [];
    let release: () => void = () => {};
    const lo = new LatestOnly<{ seq: number }>(
      (f) =>
        new Promise<void>((ok) => {
          release = () => {
            done.push(f.seq);
            ok();
          };
        }),
    );
    lo.push({ seq: 1 });
    lo.push({ seq: 2 });
    lo.push({ seq: 3 });
    lo.push({ seq: 4 });
    lo.push({ seq: 3 }); // stale
    release();
    await tick();
    release();
    await tick();
    expect(done).toEqual([1, 4]);
    // A restarted screencast counts from 1 again.
    lo.push({ seq: 1 });
    release();
    await tick();
    expect(done).toEqual([1, 4, 1]);
    lo.stop();
    lo.push({ seq: 2 });
    await tick();
    expect(done).toEqual([1, 4, 1]);
  });
});

describe("takeover input", () => {
  /** A host stand-in: requests finish when the test says so. */
  function host() {
    const got: TabInput[] = [];
    const waiting: (() => void)[] = [];
    const send = (i: TabInput) =>
      new Promise<void>((ok) => {
        got.push(i);
        waiting.push(ok);
      });
    const settle = async () => {
      waiting.shift()?.();
      await tick();
    };
    return { got, send, settle };
  }
  const none = { shift: false, ctrl: false, alt: false, meta: false };

  it("sends one at a time, in order, merging moves that wait", async () => {
    const h = host();
    const s = new InputSender(h.send);
    s.push({ kind: "mouseDown", x: 1, y: 1, button: "left", clicks: 1, ...none });
    s.push({ kind: "mouseMove", x: 2, y: 2, ...none });
    s.push({ kind: "mouseMove", x: 3, y: 3, ...none });
    s.push({ kind: "mouseUp", x: 3, y: 3, button: "left", ...none });
    s.push({ kind: "text", text: "a" });
    expect(h.got).toHaveLength(1);
    for (let i = 0; i < 4; i++) await h.settle();
    expect(h.got.map((i) => i.kind)).toEqual(["mouseDown", "mouseMove", "mouseUp", "text"]);
    expect(h.got[1]).toMatchObject({ x: 3, y: 3 });
  });

  it("sends nothing after hand back, not even what waited behind a request in flight", async () => {
    const h = host();
    const s = new InputSender(h.send);
    s.push({ kind: "text", text: "a" });
    s.push({ kind: "text", text: "b" });
    s.push({ kind: "key", key: "Enter", down: true, ...none });
    s.close();
    await h.settle();
    s.push({ kind: "text", text: "c" });
    s.resume();
    s.push({ kind: "text", text: "d" });
    await h.settle();
    await h.settle();
    expect(h.got).toEqual([{ kind: "text", text: "a" }]);
    expect(s.isClosed).toBe(true);
  });

  it("holds input back while the connection is lost, then carries on", async () => {
    const h = host();
    const s = new InputSender(h.send);
    s.pause();
    s.push({ kind: "text", text: "lost" });
    await h.settle();
    expect(h.got).toEqual([]);
    s.resume();
    s.push({ kind: "text", text: "back" });
    await h.settle();
    expect(h.got).toEqual([{ kind: "text", text: "back" }]);
  });

  const k = (key: string, more: Partial<KeyEventLike> = {}): KeyEventLike => ({
    key,
    code: "",
    isComposing: false,
    shiftKey: false,
    ctrlKey: false,
    altKey: false,
    metaKey: false,
    ...more,
  });

  it("maps keys: text, command keys with modifiers, nothing for a modifier alone", () => {
    expect(keyDownInput(k("a"))).toEqual({ kind: "text", text: "a" });
    expect(keyDownInput(k("A", { shiftKey: true }))).toEqual({ kind: "text", text: "A" });
    expect(keyDownInput(k(" "))).toEqual({ kind: "text", text: " " });
    expect(keyDownInput(k("é"))).toEqual({ kind: "text", text: "é" });
    // AltGr (Ctrl+Alt) characters are text.
    expect(keyDownInput(k("@", { ctrlKey: true, altKey: true }))).toEqual({ kind: "text", text: "@" });
    expect(keyDownInput(k("a", { ctrlKey: true }))).toEqual({ kind: "key", key: "a", down: true, shift: false, ctrl: true, alt: false, meta: false });
    expect(keyDownInput(k("Enter"))).toMatchObject({ kind: "key", key: "Enter", down: true });
    expect(keyDownInput(k("Tab", { shiftKey: true }))).toMatchObject({ kind: "key", key: "Tab", shift: true });
    expect(keyDownInput(k("ArrowLeft", { altKey: true }))).toMatchObject({ kind: "key", key: "ArrowLeft", alt: true });
    expect(keyDownInput(k("F5"))).toMatchObject({ kind: "key", key: "F5" });
    expect(keyDownInput(k("Shift", { shiftKey: true }))).toBeNull();
    expect(keyDownInput(k("Control", { ctrlKey: true }))).toBeNull();
    expect(keyDownInput(k("a", { isComposing: true }))).toBeNull();
    expect(keyDownInput(k("Dead"))).toBeNull();
    expect(keyUpInput(k("Enter"))).toMatchObject({ kind: "key", key: "Enter", down: false });
    expect([0, 1, 2, 3].map(mouseButton)).toEqual(["left", "middle", "right", null]);
  });
});

describe("editing shortcuts across systems", () => {
  const k = (key: string, m: Partial<{ shift: boolean; ctrl: boolean; alt: boolean; meta: boolean }>, down = true): TabInput => ({
    kind: "key",
    key,
    down,
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
    ...m,
  });

  it("Ctrl+C typed on Windows goes as Cmd+C to a Mac's Chrome, and back", () => {
    expect(forHost(k("c", { ctrl: true }), "windows", "macos")).toEqual(k("c", { meta: true }));
    expect(forHost(k("v", { meta: true }), "macos", "windows")).toEqual(k("v", { ctrl: true }));
    expect(forHost(k("v", { meta: true }), "macos", "linux")).toEqual(k("v", { ctrl: true }));
    // Redo with Shift, and the matching release.
    expect(forHost(k("Z", { ctrl: true, shift: true }), "windows", "macos")).toEqual(k("Z", { meta: true, shift: true }));
    expect(forHost(k("a", { meta: true }, false), "macos", "windows")).toEqual(k("a", { ctrl: true }, false));
  });

  it("the same system, or an unknown host's, sends the keys as pressed", () => {
    for (const input of [k("c", { ctrl: true }), k("c", { meta: true })]) {
      expect(forHost(input, "windows", "windows")).toEqual(input);
      expect(forHost(input, "windows", "linux")).toEqual(input);
      expect(forHost(input, "macos", "macos")).toEqual(input);
      expect(forHost(input, "macos", null)).toEqual(input);
      expect(forHost(input, "windows", null)).toEqual(input);
    }
  });

  it("only the editing shortcuts with the sender's own modifier change", () => {
    const keep = [
      k("f", { ctrl: true }), // find: not an editing shortcut
      k("ArrowLeft", { ctrl: true }),
      k("c", { ctrl: true, alt: true }), // AltGr and Ctrl+Alt combinations
      k("c", { meta: true }), // already Cmd: a Windows keyboard's Windows key
      k("c", { ctrl: true, meta: true }),
      k("c", {}),
    ];
    for (const input of keep) expect(forHost(input, "windows", "macos")).toEqual(input);
    expect(forHost(k("c", { ctrl: true }), "macos", "windows")).toEqual(k("c", { ctrl: true }));
    const text: TabInput = { kind: "text", text: "c" };
    expect(forHost(text, "windows", "macos")).toBe(text);
  });
});
