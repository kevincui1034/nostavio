import { describe, expect, it } from "vitest";
import {
  AUTO_KEY,
  NO_CARD,
  aboutNeedsAttention,
  cardDisplay,
  cardOffer,
  closeCard,
  nextCard,
  checkedAgo,
  chipLabel,
  display,
  noteParts,
  percentOf,
  readAutomatic,
  runningHere,
  runningSentence,
  shouldAutoDownload,
  writeAutomatic,
  type Offer,
  type UpdatePhase,
  type UpdateView,
} from "./updates.logic";

const NOW = Date.parse("2026-11-26T12:00:00Z");
const offer: Offer = { version: "0.3.2", notes: "Faster.\nSee https://nostavio.example/r.", date: null };
const view = (phase: UpdatePhase, checkedAt: number | null = NOW - 2 * 60_000): UpdateView => ({ current: "0.3.1", checkedAt, ...phase });
const show = (phase: UpdatePhase, more: Partial<Parameters<typeof display>[0]> = {}) =>
  display({ view: view(phase), running: 0, dismissed: null, installError: null, now: NOW, ...more });
const buttons = (d: ReturnType<typeof display>) => d.buttons.map((b) => `${b.label}${b.disabled ? " (off)" : ""}`);

describe("the status row", () => {
  it("says each state in plain words, with the buttons it needs", () => {
    const up = show({ state: "upToDate" });
    expect([up.line, up.mono]).toEqual(["Up to date", "CHECKED 2 MIN AGO"]);
    expect(buttons(up)).toEqual(["Check for updates"]);

    expect(show({ state: "checking" }).line).toBe("Checking");
    expect(buttons(show({ state: "checking" }))).toEqual(["Check for updates (off)"]);

    const available = show({ state: "available", offer });
    expect(available.line).toBe("0.3.2 is available");
    expect(buttons(available)).toEqual(["Download and install", "Later"]);
    expect(available.offer).toBe(offer);

    const half = show({ state: "downloading", offer, received: 42, total: 100 });
    expect([half.line, half.progress]).toEqual(["Downloading 42%", 0.42]);
    // A download can be stopped: the update is then offered again.
    expect(buttons(half)).toEqual(["Cancel"]);

    const ready = show({ state: "ready", offer });
    expect([ready.line, ready.mono]).toEqual(["0.3.2 is ready", "RESTART TO UPDATE"]);
    expect(buttons(ready)).toEqual(["Restart to update", "Later"]);

    const none = show({ state: "noInfo" });
    expect([none.line, none.tone]).toEqual(["No update information yet", "quiet"]);
    expect(buttons(none)).toEqual(["Check for updates"]);

    const failed = show({ state: "failed", sentence: "The download did not finish. Check the connection and try again.", retry: "download", offer });
    expect([failed.line, failed.tone]).toEqual(["The download did not finish. Check the connection and try again.", "fail"]);
    expect(buttons(failed)).toEqual(["Try again"]);

    const off = show({ state: "notInstalled" });
    expect(off.line).toBe("Updates are for the installed app");
    expect(off.buttons).toEqual([]);
  });

  it("shows the size, not a percent, when the download's size is unknown", () => {
    const d = show({ state: "downloading", offer, received: 18_400_000, total: null });
    expect([d.line, d.mono, d.progress]).toEqual(["Downloading", "18.4 MB", null]);
    expect(show({ state: "downloading", offer, received: 0, total: null }).mono).toBeNull();
    expect(percentOf(5, 0)).toBeNull();
    expect(percentOf(150, 100)).toBe(100);
  });

  it("will not install while applications run on this PC, and says why", () => {
    const ready = show({ state: "ready", offer }, { running: 2 });
    expect(buttons(ready)).toEqual(["Restart to update (off)", "Later"]);
    expect(ready.blocked).toBe("2 applications are running. Install when they finish.");
    const available = show({ state: "available", offer }, { running: 1 });
    expect(buttons(available)).toEqual(["Download and install (off)", "Later"]);
    expect(available.blocked).toBe("1 application is running. Install when it finishes.");
    // The shell's own refusal (it asked this PC's host) shows the same way.
    expect(show({ state: "ready", offer }, { installError: runningSentence(3) }).blocked).toBe("3 applications are running. Install when they finish.");
  });

  it("drops Later once used, and the chip and the dot with it", () => {
    expect(buttons(show({ state: "available", offer }, { dismissed: "0.3.2" }))).toEqual(["Download and install"]);
    expect(chipLabel(view({ state: "available", offer }), null)).toBe("UPDATE 0.3.2");
    expect(chipLabel(view({ state: "ready", offer }), "0.3.2")).toBeNull();
    // A newer version than the one put aside is offered again.
    expect(chipLabel(view({ state: "available", offer: { ...offer, version: "0.3.3" } }), "0.3.2")).toBe("UPDATE 0.3.3");
  });

  it("puts the dot on About for an update available or ready, and nothing else nags", () => {
    expect(aboutNeedsAttention(view({ state: "available", offer }), null)).toBe(true);
    expect(aboutNeedsAttention(view({ state: "ready", offer }), null)).toBe(true);
    expect(aboutNeedsAttention(view({ state: "downloading", offer, received: 1, total: 2 }), null)).toBe(false);
    for (const p of [{ state: "upToDate" }, { state: "noInfo" }, { state: "notInstalled" }, { state: "checking" }] as UpdatePhase[]) {
      expect(aboutNeedsAttention(view(p), null)).toBe(false);
      expect(chipLabel(view(p), null)).toBeNull();
    }
    expect(chipLabel(view({ state: "failed", sentence: "x", retry: "check", offer: null }), null)).toBeNull();
    expect(aboutNeedsAttention(null, null)).toBe(false);
  });

  it("words how long ago the last check was", () => {
    expect(checkedAgo(NOW - 5_000, NOW)).toBe("JUST NOW");
    expect(checkedAgo(NOW - 2 * 60_000, NOW)).toBe("2 MIN AGO");
    expect(checkedAgo(NOW - 3 * 3_600_000, NOW)).toBe("3 H AGO");
    expect(checkedAgo(NOW - 2 * 86_400_000, NOW)).toBe("2 D AGO");
    expect(show({ state: "upToDate" }, { view: view({ state: "upToDate" }, null) }).mono).toBeNull();
  });

  it("keeps the copy plain: no em dash anywhere", () => {
    const phases: UpdatePhase[] = [
      { state: "notInstalled" },
      { state: "idle" },
      { state: "checking" },
      { state: "upToDate" },
      { state: "noInfo" },
      { state: "available", offer },
      { state: "downloading", offer, received: 1, total: 4 },
      { state: "ready", offer },
      { state: "installing", offer },
    ];
    for (const p of phases) {
      const d = show(p, { running: 2 });
      expect(`${d.line} ${d.mono ?? ""} ${d.blocked ?? ""} ${d.buttons.map((b) => b.label).join(" ")}`).not.toMatch(/—/);
    }
  });
});

describe("the update card", () => {
  const here = { allowed: true, boarding: false };
  const newer = { ...offer, version: "0.3.3" };

  it("comes up once per version per app start, and stays closed once closed", () => {
    let s = nextCard(NO_CARD, view({ state: "upToDate" }), false);
    expect(cardOffer(s, view({ state: "upToDate" }), here)).toBeNull();
    s = nextCard(s, view({ state: "available", offer }), false);
    expect(cardOffer(s, view({ state: "available", offer }), here)).toBe(offer);
    // The same session, the same version, a later check: still the one card, no second.
    expect(nextCard(s, view({ state: "available", offer }), false)).toBe(s);
    s = closeCard(s, "0.3.2");
    // Closed: a 6-hour check offering the same version again does not bring it back.
    s = nextCard(s, view({ state: "available", offer }), false);
    expect(cardOffer(s, view({ state: "available", offer }), here)).toBeNull();
    // A newer version found later in the session does.
    s = nextCard(s, view({ state: "available", offer: newer }), false);
    expect(cardOffer(s, view({ state: "available", offer: newer }), here)).toBe(newer);
    // The next app start begins from nothing: shown again while the update is available.
    expect(cardOffer(nextCard(NO_CARD, view({ state: "available", offer }), false), view({ state: "available", offer }), here)).toBe(offer);
  });

  it("follows the update through download, ready and failure, wherever it was started", () => {
    const s = nextCard(NO_CARD, view({ state: "available", offer }), false);
    for (const p of [
      { state: "downloading", offer, received: 1, total: 2 },
      { state: "ready", offer },
      { state: "installing", offer },
      { state: "failed", sentence: "x", retry: "download", offer },
    ] as UpdatePhase[]) {
      expect(cardOffer(nextCard(s, view(p), false), view(p), here)).toBe(offer);
    }
    // A failed check carries no offer: nothing to show.
    expect(cardOffer(s, view({ state: "failed", sentence: "x", retry: "check", offer: null }), here)).toBeNull();
  });

  it("with Automatic updates on, comes up only when the download is through", () => {
    let s = nextCard(NO_CARD, view({ state: "available", offer }), true);
    s = nextCard(s, view({ state: "downloading", offer, received: 1, total: 2 }), true);
    expect(s.shownFor).toBeNull();
    s = nextCard(s, view({ state: "ready", offer }), true);
    expect(cardOffer(s, view({ state: "ready", offer }), here)).toBe(offer);
    expect(cardDisplay(view({ state: "ready", offer }), offer, 0, null).title).toBe("Nostavio 0.3.2 is ready");
  });

  it("never shows during boarding or where it is not allowed (the demo without a flag)", () => {
    const s = nextCard(NO_CARD, view({ state: "available", offer }), false);
    expect(cardOffer(s, view({ state: "available", offer }), { allowed: true, boarding: true })).toBeNull();
    expect(cardOffer(s, view({ state: "available", offer }), { allowed: false, boarding: false })).toBeNull();
  });

  it("words each state, and waits for running applications", () => {
    const v = { ...view({ state: "available", offer }), current: "0.3.1" };
    const a = cardDisplay(v, offer, 0, null);
    expect([a.title, a.line, a.primary?.label, a.primary?.disabled]).toEqual(["Nostavio 0.3.2 is available", "You have 0.3.1.", "Update", false]);
    const blocked = cardDisplay(v, offer, 2, null);
    expect([blocked.primary?.disabled, blocked.blocked]).toEqual([true, "2 applications are running. Install when they finish."]);
    const dl = cardDisplay(view({ state: "downloading", offer, received: 42, total: 100 }), offer, 0, null);
    expect([dl.status, dl.progress, dl.primary, dl.secondary?.label]).toEqual(["Downloading 42%", 0.42, null, "Cancel"]);
    const ready = cardDisplay(view({ state: "ready", offer }), offer, 1, null);
    expect([ready.status, ready.primary?.label, ready.primary?.disabled, ready.blocked]).toEqual(["Ready", "Restart to update", true, "1 application is running. Install when it finishes."]);
    const failed = cardDisplay(view({ state: "failed", sentence: "The download did not finish. Check the connection and try again.", retry: "download", offer }), offer, 0, null);
    expect([failed.status, failed.primary?.label, failed.tone]).toEqual(["The download did not finish. Check the connection and try again.", "Try again", "fail"]);
  });
});

describe("running applications", () => {
  const apps = [{ status: "working" }, { status: "submitting" }, { status: "needsYou" }, { status: "queued" }, { status: "readyToSubmit" }] as const;
  it("counts working and submitting on this PC only", () => {
    expect(runningHere(apps, { kind: "local" })).toBe(2);
    expect(runningHere(apps, { kind: "remote", id: "d", name: "Studio PC", addr: "100.64.0.2:7420" })).toBe(0);
    expect(runningHere(null, { kind: "local" })).toBe(0);
  });
});

describe("release notes", () => {
  it("are text with https links only", () => {
    expect(noteParts("Faster.\nSee https://nostavio.example/r.")).toEqual([
      { kind: "text", text: "Faster.\nSee " },
      { kind: "link", text: "https://nostavio.example/r", url: "https://nostavio.example/r" },
      { kind: "text", text: "." },
    ]);
    expect(noteParts("Old: http://nostavio.example/x and javascript:alert(1)")).toEqual([{ kind: "text", text: "Old: http://nostavio.example/x and javascript:alert(1)" }]);
    expect(noteParts("<img src=x onerror=alert(1)>")).toEqual([{ kind: "text", text: "<img src=x onerror=alert(1)>" }]);
    expect(noteParts("(https://a.example/b)")).toEqual([
      { kind: "text", text: "(" },
      { kind: "link", text: "https://a.example/b", url: "https://a.example/b" },
      { kind: "text", text: ")" },
    ]);
    expect(noteParts("")).toEqual([]);
  });

  it("are capped", () => {
    const parts = noteParts("a".repeat(5000));
    const total = parts.map((p) => p.text).join("");
    expect(total.length).toBe(2000);
    expect(total.endsWith("…")).toBe(true);
  });
});

describe("Automatic updates", () => {
  const store = () => {
    const m = new Map<string, string>();
    return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), m };
  };

  it("is off by default and kept on this PC", () => {
    const s = store();
    expect(readAutomatic(() => s)).toBe(false);
    expect(writeAutomatic(() => s, true)).toBe(true);
    expect(s.m.get(AUTO_KEY)).toBe("on");
    expect(readAutomatic(() => s)).toBe(true);
    writeAutomatic(() => s, false);
    expect(readAutomatic(() => s)).toBe(false);
  });

  it("is off when storage cannot be read", () => {
    const broken = () => {
      throw new Error("blocked");
    };
    expect(readAutomatic(broken)).toBe(false);
    expect(writeAutomatic(broken, true)).toBe(false);
    expect(readAutomatic(() => null)).toBe(false);
  });

  it("starts a download by itself once per version, and only when on", () => {
    const v = view({ state: "available", offer });
    expect(shouldAutoDownload(v, true, null)).toBe(true);
    expect(shouldAutoDownload(v, false, null)).toBe(false);
    expect(shouldAutoDownload(v, true, "0.3.2")).toBe(false);
    expect(shouldAutoDownload(view({ state: "ready", offer }), true, null)).toBe(false);
  });
});
