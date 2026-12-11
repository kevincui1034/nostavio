// The page's update store over a fake driver: the background download with Automatic updates,
// Later, Try again, and the shell's refusal to install shown as the reason.

import { afterEach, describe, expect, it } from "vitest";
import type { Application } from "./gen";
import type { UpdatePhase, UpdateView } from "../settings/updates.logic";
import { hostApps } from "../home/test-fixtures";
import { getInterrupted, resetInterrupted } from "./interrupted";
import { setState } from "./store";
import { HostError } from "./transport";
import {
  cancelUpdate,
  __setUpdatesForTest,
  checkForUpdates,
  closeUpdateCard,
  downloadAndInstall,
  getUpdates,
  installUpdate,
  retryUpdate,
  setAutomaticUpdates,
  updateAnyway,
  updateLater,
  type UpdateDriver,
} from "./updates";

const offer = { version: "0.2.0", notes: "", date: null };
const v = (phase: UpdatePhase): UpdateView => ({ current: "0.1.0", checkedAt: 1, ...phase });

function fake(answers: Partial<Record<"check" | "download" | "install", () => Promise<UpdateView>>>) {
  const calls: string[] = [];
  const d: UpdateDriver = {
    timed: false,
    state: async () => v({ state: "idle" }),
    check: () => (calls.push("check"), answers.check?.() ?? Promise.resolve(v({ state: "upToDate" }))),
    download: (install, ack) => (calls.push(`download:${install}${ack ? ":ack" : ""}`), answers.download?.() ?? Promise.resolve(v({ state: "downloading", offer, received: 0, total: 10 }))),
    cancel: () => (calls.push("cancel"), Promise.resolve(v({ state: "available", offer }))),
    install: (ack) => (calls.push(`install${ack ? ":ack" : ""}`), answers.install?.() ?? Promise.resolve(v({ state: "installing", offer }))),
    onState: () => () => {},
  };
  return { d, calls };
}

/** The store as on this PC: the demo's applications, minus the two running ones (they would block). */
function onThisPc(apps: Application[] = hostApps().filter((a) => a.status !== "working" && a.status !== "submitting")) {
  setState({ conn: { state: "demo" }, host: { kind: "local" }, sandbox: false, demo: true, apps: { status: "ready", value: apps } });
}

function memoryStorage() {
  const data = new Map<string, string>();
  const ref = () => ({ getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, val: string) => void data.set(k, val), removeItem: (k: string) => void data.delete(k) });
  return { data, ref };
}

afterEach(() => {
  setState({ conn: { state: "connecting" }, host: { kind: "local" }, demo: false, apps: { status: "loading" } });
  resetInterrupted();
});

const flush = () => new Promise((r) => setTimeout(r, 0));

describe("the update store", () => {
  it("downloads by itself once an update is found, with Automatic updates on, and never installs", async () => {
    const { d, calls } = fake({ check: async () => v({ state: "available", offer }) });
    __setUpdatesForTest(d, { automatic: true });
    await checkForUpdates();
    await flush();
    expect(calls).toEqual(["check", "download:false"]);
    // A second look at the same offer does not start it again.
    await checkForUpdates();
    await flush();
    expect(calls.filter((c) => c.startsWith("download"))).toHaveLength(1);
    expect(calls).not.toContain("install");
  });

  it("only asks with Automatic updates off", async () => {
    const { d, calls } = fake({ check: async () => v({ state: "available", offer }) });
    __setUpdatesForTest(d, { automatic: false });
    await checkForUpdates();
    await flush();
    expect(calls).toEqual(["check"]);
    // Switched on while an offer waits: it starts.
    setAutomaticUpdates(true);
    await flush();
    expect(calls).toEqual(["check", "download:false"]);
    setAutomaticUpdates(false);
  });

  it("downloads and installs when the user presses, and shows the shell's refusal", async () => {
    const { d, calls } = fake({
      install: async () => {
        throw new HostError("conflict", "2 applications are running. Install when they finish.");
      },
    });
    __setUpdatesForTest(d, { view: v({ state: "available", offer }) });
    await downloadAndInstall();
    expect(calls).toEqual(["download:true"]);
    __setUpdatesForTest(d, { view: v({ state: "ready", offer }) });
    await installUpdate();
    expect(getUpdates().installError).toBe("2 applications are running. Install when they finish.");
  });

  it("puts the offer aside with Later, and tries the failed step again", async () => {
    const { d, calls } = fake({});
    __setUpdatesForTest(d, { view: v({ state: "ready", offer }) });
    updateLater();
    expect(getUpdates().dismissed).toBe("0.2.0");

    __setUpdatesForTest(d, { view: v({ state: "failed", sentence: "x", retry: "download", offer }) });
    await retryUpdate();
    __setUpdatesForTest(d, { view: v({ state: "failed", sentence: "x", retry: "check", offer: null }) });
    await retryUpdate();
    expect(calls).toEqual(["download:false", "check"]);
  });

  it("brings the card up for a found update, keeps it closed after ×, and Later closes it too", async () => {
    const { d } = fake({ check: async () => v({ state: "available", offer }) });
    __setUpdatesForTest(d, {});
    await checkForUpdates();
    expect(getUpdates().card.shownFor).toBe("0.2.0");
    closeUpdateCard("0.2.0");
    await checkForUpdates();
    expect(getUpdates().card.closed).toEqual(["0.2.0"]);
    // The chip's state is untouched by ×: only Later puts the offer aside.
    expect(getUpdates().dismissed).toBeNull();

    __setUpdatesForTest(d, {});
    await checkForUpdates();
    updateLater();
    expect(getUpdates().card.closed).toEqual(["0.2.0"]);
    expect(getUpdates().dismissed).toBe("0.2.0");
  });

  it("warns before an update closes the tabs of applications waiting on the user", async () => {
    const { d, calls } = fake({});
    const { data, ref } = memoryStorage();
    resetInterrupted(ref);
    onThisPc();
    __setUpdatesForTest(d, { view: v({ state: "available", offer }) });
    await downloadAndInstall("card");
    // Nothing was downloaded: the warning shows instead, where it was asked.
    expect(calls).toEqual([]);
    expect(getUpdates().warning).toEqual({ version: "0.2.0", step: "download", origin: "card", listed: null });
    expect(data.size).toBe(0);

    await updateAnyway();
    expect(calls).toEqual(["download:true:ack"]);
    expect(getUpdates().warning).toBeNull();
    expect(getUpdates().acked).toEqual({ version: "0.2.0", ids: ["app-fernway", "app-tallowind", "app-glasswing", "app-kestrel"] });
    // Recorded for this PC's (demo) host before the shell was asked: the version and the time.
    const rec = getInterrupted("local:demo");
    expect(rec?.version).toBe("0.2.0");
    expect(rec?.apps.map((a) => a.id)).toEqual(["app-fernway", "app-tallowind", "app-glasswing", "app-kestrel"]);
    expect([...data.keys()]).toEqual(["nostavio.interrupted.local:demo"]);
  });

  it("asks again at Restart to update only for applications that started waiting since", async () => {
    const { d, calls } = fake({});
    resetInterrupted(memoryStorage().ref);
    const apps = hostApps().filter((a) => a.status !== "working" && a.status !== "submitting");
    onThisPc(apps);
    __setUpdatesForTest(d, { view: v({ state: "ready", offer }), acked: { version: "0.2.0", ids: apps.filter((a) => a.id !== "app-kestrel").map((a) => a.id) } });
    await installUpdate();
    expect(calls).toEqual([]);
    expect(getUpdates().warning?.step).toBe("install");

    // The same ones as acknowledged: straight to the install, the shell told the user agreed.
    __setUpdatesForTest(d, { view: v({ state: "ready", offer }), acked: { version: "0.2.0", ids: apps.map((a) => a.id) } });
    await installUpdate();
    expect(calls).toEqual(["install:ack"]);
  });

  it("is no extra step when nothing waits, and never tells the shell the user agreed", async () => {
    const { d, calls } = fake({});
    const { data, ref } = memoryStorage();
    resetInterrupted(ref);
    data.set("nostavio.interrupted.local:demo", JSON.stringify({ version: "0.2.0", at: 1, apps: [{ id: "old", status: "needsYou", needs: [] }] }));
    onThisPc(hostApps().filter((a) => a.status === "submitted"));
    __setUpdatesForTest(d, { view: v({ state: "available", offer }) });
    await downloadAndInstall();
    expect(calls).toEqual(["download:true"]);
    expect(getUpdates().warning).toBeNull();
    // An older record cannot mark anything after this install.
    expect(data.size).toBe(0);
  });

  it("warns about the applications the shell names when it refuses (a paired PC's view)", async () => {
    const named = [{ id: "app-x", company: "Fernway", role: "Platform Engineer", status: "needsYou", needs: ["question"] }];
    let refuse = true;
    const { d, calls } = fake({
      install: async () => {
        if (refuse) throw new HostError("conflict", "1 application is waiting on you. Updating closes its browser tab. Nostavio fills its form again when you continue with it.", { waiting: named });
        return v({ state: "installing", offer });
      },
    });
    resetInterrupted(memoryStorage().ref);
    setState({ conn: { state: "demo" }, host: { kind: "remote", id: "dev-studio", name: "Studio PC", addr: "100.64.0.2:7420" }, demo: true, apps: { status: "ready", value: hostApps() } });
    __setUpdatesForTest(d, { view: v({ state: "ready", offer }) });
    await installUpdate();
    expect(calls).toEqual(["install"]);
    expect(getUpdates().installError).toBeNull();
    expect(getUpdates().warning?.listed?.map((a) => a.id)).toEqual(["app-x"]);
    refuse = false;
    await updateAnyway();
    expect(calls).toEqual(["install", "install:ack"]);
    // Kept for THIS PC's host (the one the install interrupts), never Studio PC's.
    expect(getInterrupted("local:demo")?.apps.map((a) => a.id)).toEqual(["app-x"]);
    expect(getInterrupted("remote:dev-studio:demo")).toBeNull();
  });

  it("puts the warning away with Later, and drops it once the offer moves on", async () => {
    const { d } = fake({});
    onThisPc();
    __setUpdatesForTest(d, { view: v({ state: "available", offer }) });
    await downloadAndInstall();
    expect(getUpdates().warning).not.toBeNull();
    updateLater();
    expect(getUpdates().warning).toBeNull();
    expect(getUpdates().dismissed).toBe("0.2.0");

    __setUpdatesForTest(d, { view: v({ state: "available", offer }) });
    await downloadAndInstall();
    __setUpdatesForTest(d, { view: v({ state: "available", offer }), warning: getUpdates().warning });
    // A check that finds nothing newer: the warning has nothing left to ask about.
    await checkForUpdates();
    expect(getUpdates().warning).toBeNull();
  });

  it("Cancel stops a download, offers the update again, and automatic updates do not restart it", async () => {
    const { d, calls } = fake({ check: async () => v({ state: "available", offer }) });
    __setUpdatesForTest(d, { automatic: true });
    await checkForUpdates();
    // Automatic updates started the download by themselves.
    await Promise.resolve();
    expect(calls).toEqual(["check", "download:false"]);
    expect(getUpdates().view?.state).toBe("downloading");
    await cancelUpdate();
    expect(getUpdates().view?.state).toBe("available");
    await Promise.resolve();
    expect(calls).toEqual(["check", "download:false", "cancel"]);

    // Outside a download there is nothing to cancel.
    await cancelUpdate();
    expect(calls).toEqual(["check", "download:false", "cancel"]);
  });

  it("never checks during a download, an install, or in a copy that is not installed", async () => {
    const { d, calls } = fake({});
    for (const phase of [{ state: "downloading", offer, received: 0, total: 1 }, { state: "installing", offer }, { state: "notInstalled" }] as UpdatePhase[]) {
      __setUpdatesForTest(d, { view: v(phase) });
      await checkForUpdates();
    }
    expect(calls).toEqual([]);
  });
});
