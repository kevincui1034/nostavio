// Applications an update interrupts: what counts as waiting (the deck's own rule), the warning's
// words, what is recorded, per host, in a storage that may throw, and when a mark clears.

import { describe, expect, it } from "vitest";
import type { Application, Need, NeedKind } from "../host/gen";
import { deckApps, hostApps, NOW } from "../home/test-fixtures";
import { needsOf } from "../home/needs.logic";
import {
  MARK_LINE,
  MARK_MS,
  MARK_TAG,
  fromRefusal,
  interruptedKey,
  interruptedOf,
  isWaiting,
  localHostKey,
  markFor,
  marksOf,
  nameOf,
  needsWarning,
  parseInterrupted,
  readInterrupted,
  waitingHere,
  waitingNames,
  waitingSentence,
  warningWords,
  writeInterrupted,
  type Interrupted,
  type InterruptedStorage,
  type WaitingApp,
} from "./interrupted.logic";

const LOCAL = { kind: "local" } as const;
const REMOTE = { kind: "remote", id: "dev-studio", name: "Studio PC", addr: "100.64.0.2:7420" } as const;

const iso = (ms: number) => new Date(ms).toISOString().replace(/\.\d{3}Z$/, "Z");

function need(kind: NeedKind, created = NOW - 60 * 60_000): Need {
  return { id: `need-${kind}-${created}`, kind, prompt: "", fieldLabel: null, options: [], created: iso(created), versionId: null, required: false };
}

type Live = Pick<Application, "id" | "status" | "needs" | "wizard" | "grantId">;
const live = (id: string, status: Application["status"], needs: Need[] = [], extra: Partial<Live> = {}): Live => ({ id, status, needs, wizard: null, grantId: null, ...extra });

function memoryStorage(): { ref: InterruptedStorage; data: Map<string, string> } {
  const data = new Map<string, string>();
  return {
    data,
    ref: () => ({
      getItem: (k: string) => data.get(k) ?? null,
      setItem: (k: string, v: string) => void data.set(k, v),
      removeItem: (k: string) => void data.delete(k),
    }),
  };
}

const throwing: InterruptedStorage = () => ({
  getItem: () => {
    throw new DOMException("blocked", "SecurityError");
  },
  setItem: () => {
    throw new DOMException("blocked", "SecurityError");
  },
  removeItem: () => {
    throw new DOMException("blocked", "SecurityError");
  },
});

const unreachable: InterruptedStorage = () => {
  throw new DOMException("blocked", "SecurityError");
};

describe("what counts as waiting", () => {
  it("is the deck's NEEDS YOU without the not confirmed, as the shell says", () => {
    const apps = hostApps();
    const waiting = waitingHere(apps, LOCAL);
    // The very list nv-shell's `the_shell_and_the_page_agree_on_the_demo_data` asserts for
    // `waiting_in` on the same fixture (`DEMO_WAITING`).
    expect(waiting.map((a) => a.id)).toEqual(["app-fernway", "app-tallowind", "app-glasswing", "app-kestrel"]);
    // Home's (and the deck's) NEEDS YOU count is unchanged: it also holds the not confirmed one.
    const home = needsOf({ apps: deckApps(), tracking: [], importReview: null, today: "2026-11-20", now: NOW, noReplySetting: null });
    expect(home.deck).toBe(5);
    const notConfirmed = apps.filter((a) => a.status === "uncertain").map((a) => a.id);
    expect(notConfirmed).toEqual(["app-pinecrest"]);
    expect(waiting).toHaveLength(home.deck - notConfirmed.length);
    // Running ones block instead; they are not in the warning.
    expect(waiting.some((a) => a.id === "app-northcove" || a.id === "app-loomstack")).toBe(false);
  });

  it("covers needs you, ready to send and sending with submit it yourself, never not confirmed", () => {
    expect(isWaiting({ status: "needsYou", needs: [need("question")] })).toBe(true);
    expect(isWaiting({ status: "readyToSubmit", needs: [need("approveSubmit")] })).toBe(true);
    // Its tab closed when it became not confirmed: an update closes nothing of it.
    expect(isWaiting({ status: "uncertain", needs: [] })).toBe(false);
    expect(isWaiting({ status: "submitting", needs: [need("submitYourself")] })).toBe(true);
    for (const status of ["queued", "working", "submitting", "submitted", "stopped"] as const) {
      expect(isWaiting({ status, needs: [] })).toBe(false);
    }
  });

  it("knows none on a paired PC's view (that list is the other PC's)", () => {
    expect(waitingHere(hostApps(), REMOTE)).toEqual([]);
    expect(waitingHere(null, LOCAL)).toEqual([]);
  });

  it("reads the applications the shell named in its refusal, and nothing else", () => {
    const data = { waiting: [{ id: "a", company: "Fernway", role: "Platform Engineer", status: "needsYou", needs: ["question", "nonsense"] }, { id: "", status: "needsYou" }, { id: "b", status: "made-up" }] };
    expect(fromRefusal(data)).toEqual([{ id: "a", company: "Fernway", role: "Platform Engineer", status: "needsYou", needs: ["question"] }]);
    // The running refusal carries no list.
    expect(fromRefusal(undefined)).toBeNull();
    expect(fromRefusal({ device: "x" })).toBeNull();
    expect(fromRefusal({ waiting: [] })).toBeNull();
    expect(fromRefusal([1, 2])).toBeNull();
  });
});

describe("the warning", () => {
  const apps: WaitingApp[] = [
    { id: "a", company: "Fernway", role: "Senior Platform Engineer", status: "needsYou", needs: ["question"] },
    { id: "b", company: "Tallowind", role: "Platform Engineer", status: "needsYou", needs: ["stepHelp"] },
    { id: "c", company: "Glasswing Analytics", role: "", status: "needsYou", needs: ["approveVersion"] },
    { id: "d", company: "Kestrel Pay", role: "Backend Engineer", status: "readyToSubmit", needs: ["approveSubmit"] },
    { id: "e", company: "Pinecrest", role: "SRE", status: "uncertain", needs: [] },
  ];

  it("says how many, what updating does, and names at most three", () => {
    expect(waitingSentence(3)).toBe("3 applications are waiting on you. Updating closes their browser tabs. Nostavio fills each form again when you continue with it.");
    expect(waitingSentence(1)).toBe("1 application is waiting on you. Updating closes its browser tab. Nostavio fills its form again when you continue with it.");
    expect(warningWords(apps)).toEqual({
      sentence: "5 applications are waiting on you. Updating closes their browser tabs. Nostavio fills each form again when you continue with it.",
      names: ["Fernway · Senior Platform Engineer", "Tallowind · Platform Engineer", "Glasswing Analytics"],
      more: "and 2 more",
    });
    expect(waitingNames(apps.slice(0, 3)).more).toBeNull();
    expect(nameOf({ company: " ", role: "" })).toBe("An application");
  });

  it("is no extra step when nothing waits", () => {
    expect(warningWords([])).toBeNull();
    expect(needsWarning([], null, "0.3.2")).toBe(false);
  });

  it("comes again when applications started waiting since Update anyway, or for another version", () => {
    const acked = { version: "0.3.2", ids: ["a", "b"] };
    expect(needsWarning([{ id: "a" }, { id: "b" }], null, "0.3.2")).toBe(true);
    expect(needsWarning([{ id: "a" }, { id: "b" }], acked, "0.3.2")).toBe(false);
    expect(needsWarning([{ id: "a" }], acked, "0.3.2")).toBe(false);
    expect(needsWarning([{ id: "a" }, { id: "c" }], acked, "0.3.2")).toBe(true);
    expect(needsWarning([{ id: "a" }], acked, "0.3.3")).toBe(true);
  });

  it("keeps the copy plain: no em dash anywhere", () => {
    const words = [waitingSentence(1), waitingSentence(4), MARK_TAG, ...Object.values(MARK_LINE), ...(warningWords(apps)?.names ?? [])];
    for (const w of words) expect(w).not.toMatch(/—/);
  });
});

describe("what is recorded, per host", () => {
  const waiting = waitingHere(hostApps(), LOCAL);

  it("keeps the ids and how each was waiting, the version and the time", () => {
    const r = interruptedOf(waiting, "0.3.2", NOW);
    expect(r?.version).toBe("0.3.2");
    expect(r?.at).toBe(NOW);
    expect(r?.apps[0]).toEqual({ id: "app-fernway", status: "needsYou", needs: ["question"] });
    expect(r?.apps.find((a) => a.id === "app-kestrel")).toEqual({ id: "app-kestrel", status: "readyToSubmit", needs: ["approveSubmit"] });
    // Not the company or the role: only what the marks need.
    expect(Object.keys(r?.apps[0] ?? {})).toEqual(["id", "status", "needs"]);
    expect(interruptedOf([], "0.3.2", NOW)).toBeNull();
  });

  it("round-trips through storage, one entry per host, and never another host's", () => {
    const { ref, data } = memoryStorage();
    const r = interruptedOf(waiting, "0.3.2", NOW) as Interrupted;
    expect(writeInterrupted(ref, "local", r)).toBe(true);
    expect([...data.keys()]).toEqual(["nostavio.interrupted.local"]);
    expect(readInterrupted(ref, "local")).toEqual(r);
    expect(readInterrupted(ref, "local:sandbox")).toBeNull();
    expect(readInterrupted(ref, "remote:dev-studio")).toBeNull();
    expect(readInterrupted(ref, "local:demo")).toBeNull();
    // Null removes it.
    expect(writeInterrupted(ref, "local", null)).toBe(true);
    expect(data.size).toBe(0);
  });

  it("reads nothing and keeps nothing when storage throws or is missing", () => {
    const r = interruptedOf(waiting, "0.3.2", NOW);
    expect(readInterrupted(throwing, "local")).toBeNull();
    expect(writeInterrupted(throwing, "local", r)).toBe(false);
    expect(readInterrupted(unreachable, "local")).toBeNull();
    expect(writeInterrupted(unreachable, "local", r)).toBe(false);
    expect(readInterrupted(() => null, "local")).toBeNull();
    expect(writeInterrupted(() => null, "local", r)).toBe(false);
  });

  it("reads anything malformed as nothing recorded", () => {
    for (const text of [null, "", "{", "[]", "1", JSON.stringify({ version: "0.3.2", at: "now", apps: [] }), JSON.stringify({ version: "", at: 1, apps: [{ id: "a", status: "needsYou" }] }), JSON.stringify({ version: "0.3.2", at: 1, apps: [{ id: "a", status: "lost" }] })]) {
      expect(parseInterrupted(text)).toBeNull();
    }
    expect(parseInterrupted(JSON.stringify({ version: "0.3.2", at: 5, apps: [{ id: "a", status: "needsYou", needs: ["question", 4] }] }))).toEqual({
      version: "0.3.2",
      at: 5,
      apps: [{ id: "a", status: "needsYou", needs: ["question"] }],
    });
  });

  it("keys this PC's host whichever PC the window shows", () => {
    const connected = { state: "connected", hostName: "This PC", demo: false, sandbox: false } as const;
    expect(localHostKey(connected, LOCAL, { sandbox: false, demo: false })).toBe("local");
    expect(localHostKey(connected, LOCAL, { sandbox: true, demo: false })).toBe("local:sandbox");
    expect(localHostKey({ state: "demo" }, LOCAL, { sandbox: false, demo: true })).toBe("local:demo");
    // On Studio PC's view the install still interrupts this PC's host (its sandbox flag is that PC's).
    expect(localHostKey(connected, REMOTE, { sandbox: true, demo: false })).toBe("local");
    expect(localHostKey({ state: "connecting" }, LOCAL, { sandbox: false, demo: false })).toBeNull();
    expect(interruptedKey("local")).toBe("nostavio.interrupted.local");
  });
});

describe("the marks after the restart", () => {
  const at = NOW;
  const before = at - 30 * 60_000;
  const after = at + 5 * 60_000;

  it("says what happens next, true to what the host does", () => {
    expect(markFor(live("a", "needsYou", [need("question", before)]), at)).toEqual({ phase: "waiting", line: MARK_LINE.answer });
    expect(markFor(live("a", "needsYou", [need("consent", before)]), at)?.line).toBe(MARK_LINE.answer);
    expect(markFor(live("a", "needsYou", [need("budget", before)]), at)?.line).toBe(MARK_LINE.proceed);
    expect(markFor(live("a", "needsYou", [need("approveVersion", before)]), at)?.line).toBe(MARK_LINE.version);
    expect(markFor(live("a", "needsYou", [need("stepHelp", before)]), at)?.line).toBe(MARK_LINE.step);
    expect(markFor(live("a", "readyToSubmit", [need("approveSubmit", before)]), at)?.line).toBe(MARK_LINE.send);
    expect(markFor(live("a", "readyToSubmit", [need("approveSubmit", before)], { grantId: "grant-1" }), at)?.line).toBe(MARK_LINE.batch);
    expect(markFor(live("a", "readyToSubmit", [need("approveSubmit", before)], { wizard: hostApps().find((a) => a.wizard)?.wizard ?? null }), at)?.line).toBe(MARK_LINE.wizard);
    // The question is answered: the host is filling the form again.
    expect(markFor(live("a", "working"), at)).toEqual({ phase: "filling", line: MARK_LINE.filling });
    expect(markFor(live("a", "submitting"), at)?.phase).toBe("filling");
  });

  it("sends a step done in the tab to Open the page again (the tab it needs is gone)", () => {
    for (const kind of ["signIn", "captcha", "systemDialog"] as const) {
      expect(markFor(live("a", "needsYou", [need(kind, before)]), at)).toEqual({ phase: "reopen", line: MARK_LINE.reopen });
    }
    // Even beside a question: answering it leaves the sign-in open.
    expect(markFor(live("a", "needsYou", [need("question", before), need("signIn", before)]), at)?.phase).toBe("reopen");
    expect(MARK_LINE.reopen).toBe("Its tab closed with the update. Open the page again to carry on.");
    // No stop-and-retry wording anywhere.
    for (const line of Object.values(MARK_LINE)) expect(line).not.toMatch(/Retry|Stop it/);
    // Sending with submit it yourself is never interrupted (sending blocks the install): no mark.
    expect(markFor(live("a", "submitting", [need("submitYourself", before)]), at)).toBeNull();
  });

  it("clears once it is back where it was, sent, stopped, retried or settled", () => {
    // Waiting on a need raised after the update: it ran again and waits again.
    expect(markFor(live("a", "needsYou", [need("question", after)]), at)).toBeNull();
    expect(markFor(live("a", "readyToSubmit", [need("approveSubmit", after)]), at)).toBeNull();
    expect(markFor(live("a", "needsYou", [need("signIn", after)]), at)).toBeNull();
    for (const status of ["submitted", "stopped", "queued", "uncertain"] as const) {
      expect(markFor(live("a", status), at)).toBeNull();
    }
  });

  const record: Interrupted = {
    version: "0.3.2",
    at,
    apps: [
      { id: "a", status: "needsYou", needs: ["question"] },
      { id: "b", status: "readyToSubmit", needs: ["approveSubmit"] },
      { id: "c", status: "uncertain", needs: [] },
      { id: "gone", status: "needsYou", needs: ["question"] },
    ],
  };
  const apps = [
    live("a", "needsYou", [need("question", before)]),
    live("b", "readyToSubmit", [need("approveSubmit", before)]),
    live("c", "uncertain"),
    live("x", "needsYou", [need("question", before)]),
  ];

  it("shows only after the update went through (this window runs the recorded version)", () => {
    const before = marksOf(record, "0.3.1", apps, at + 1000);
    expect(before.marks.size).toBe(0);
    expect(before.keep).toBe(record);
    expect(marksOf(record, null, apps, at + 1000).keep).toBe(record);

    const r = marksOf(record, "0.3.2", apps, at + 1000);
    expect([...r.marks.keys()]).toEqual(["a", "b"]);
    // Not another application, even one waiting the same way.
    expect(r.marks.has("x")).toBe(false);
  });

  it("drops a cleared one from the record for good, keeps one not in the list, and removes an empty record", () => {
    const r = marksOf(record, "0.3.2", apps, at + 1000);
    // `c` (not confirmed) cleared; `gone` is not in the list (not loaded, another host's list): kept.
    expect(r.keep?.apps.map((a) => a.id)).toEqual(["a", "b", "gone"]);
    // Kept as it is when nothing cleared.
    const again = marksOf(r.keep, "0.3.2", apps, at + 2000);
    expect(again.keep).toBe(r.keep);
    // Once sent, `b` never comes back, even if it waited the same way later.
    const sent = marksOf(r.keep, "0.3.2", [apps[0], live("b", "submitted")], at + 3000);
    expect(sent.keep?.apps.map((a) => a.id)).toEqual(["a", "gone"]);
    expect(marksOf(sent.keep, "0.3.2", [live("b", "readyToSubmit", [need("approveSubmit", before)])], at + 4000).marks.has("b")).toBe(false);
    // Every one dealt with: nothing left to keep.
    const done = marksOf({ ...record, apps: record.apps.slice(0, 2) }, "0.3.2", [live("a", "stopped"), live("b", "submitted")], at + 5000);
    expect(done.keep).toBeNull();
    expect(done.marks.size).toBe(0);
  });

  it("expires after seven days", () => {
    expect(marksOf(record, "0.3.2", apps, at + MARK_MS - 1).marks.size).toBe(2);
    const late = marksOf(record, "0.3.2", apps, at + MARK_MS + 1);
    expect(late.marks.size).toBe(0);
    expect(late.keep).toBeNull();
    // Even for a version that never came.
    expect(marksOf(record, "0.3.1", apps, at + MARK_MS + 1).keep).toBeNull();
    expect(marksOf(null, "0.3.2", apps, at).keep).toBeNull();
  });
});
