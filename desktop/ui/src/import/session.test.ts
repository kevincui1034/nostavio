// The import screen's flows against the mock host (host/mock-import.ts): drop, read, review,
// decide, apply, and the review kept for the window's life.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import demo from "../host/fixtures/demo.json";
import type { DemoFixture, MethodName, ParamsOf, ResultOf } from "../host/gen";
import { githubBatch, handlers as importHandlers } from "../host/mock-import";
import { handlers as rulesHandlers } from "../host/mock-rules";
import { clone, type MockCtx } from "../host/mock-types";
import { getState, setState, startStore } from "../host/store";
import type { Transport } from "../host/transport";
import { applyNow, addFiles, codeFromResume, decide, getSession, noteIdsFor, raiseFound, resetSession, setCoder, startReview } from "./session";
import { batchOf, entry } from "./test-fixtures";

function mockTransport(flags: Record<string, string> = {}) {
  const db = clone(demo as unknown as DemoFixture);
  let id = 0;
  const ctx: MockCtx = {
    db,
    emit: () => {},
    status: () => db.status,
    host: () => ({ kind: "local" }),
    flag: (n) => flags[n],
    flagList: (n) => (flags[n] ?? "").split(",").filter(Boolean),
    nowMs: () => Date.parse(db.now),
    nowIso: () => db.now,
    newId: (p) => `${p}-${++id}`,
  };
  const table = { ...importHandlers(ctx), ...rulesHandlers(ctx) } as Record<string, (p: unknown) => unknown>;
  const t = {
    kind: "mock",
    call: async <M extends MethodName>(method: M, params: ParamsOf<M>) => {
      const h = table[method];
      if (!h) throw new Error(`no mock for ${method}`);
      return (await h(params)) as ResultOf<M>;
    },
    state: async () => ({ conn: { state: "connecting" }, host: { kind: "local" }, sandbox: false, demo: true, revokedBy: null }),
    onEvent: () => () => {},
    onConn: () => () => {},
    onRefetch: () => () => {},
  } as unknown as Transport;
  return { t, db };
}

beforeEach(() => {
  vi.useFakeTimers();
  resetSession(false);
});

afterEach(() => {
  vi.useRealTimers();
});

describe("bring your work in, end to end on the mock", () => {
  it("reads several files at once, each on its own row, and an unreadable one never goes to the host", async () => {
    const { t } = mockTransport();
    await startStore(t);
    addFiles([
      { name: "junomarsh_resume.pdf", bytes: new Uint8Array([1]) },
      { name: "Basic_LinkedInDataExport.zip", bytes: new Uint8Array([1]) },
      { name: "photos.zip", bytes: new Uint8Array([1]) },
      { name: "headshot.png", bytes: new Uint8Array([1]) },
    ]);
    expect(getSession().sources.map((r) => r.state)).toEqual(["reading", "reading", "reading", "unreadable"]);
    await vi.advanceTimersByTimeAsync(1300);
    const rows = getSession().sources;
    expect(rows.map((r) => r.state)).toEqual(["read", "read", "failed", "unreadable"]);
    // The host's answer settles a kind the name only guessed.
    expect(rows[2].error).toMatch(/not a LinkedIn export/);
    // A résumé read suggests the code-projects answer (the mock's jobs are engineering).
    expect(getSession().suggested).toBe(true);
    expect(getSession().coder).toBeNull();
  });

  it("reviews, applies only what is selected, and lands on what was added", async () => {
    const { t, db } = mockTransport();
    await startStore(t);
    setState({ bank: { status: "ready", value: clone(db.bank) } });
    addFiles([{ name: "junomarsh_resume.pdf", path: "C:\\Users\\demo\\junomarsh_resume.pdf" }]);
    await vi.advanceTimersByTimeAsync(1300);
    await startReview();
    const s = getSession();
    expect(s.phase).toBe("review");
    const model = s.review;
    if (!model) throw new Error("no review");
    const skills = model.rows.filter((r) => r.group === "skills" && r.state === "new");
    expect(skills.length).toBeGreaterThan(0);
    // Untick every skill: none of them is confirmed; the new ones are kept as proposals (as the
    // host does with an unticked skill row: `KEPT AS PROPOSED`).
    decide({ type: "group", group: "skills", on: false });
    const confirmedBefore = db.bank.view.skills.filter((x) => x.confirmed).length;
    await applyNow(false);
    expect(getSession().phase).toBe("applied");
    expect(getSession().applied?.parts.some((p) => p.endsWith("KEPT AS PROPOSED"))).toBe(true);
    expect(db.bank.view.skills.filter((x) => x.confirmed).length).toBe(confirmedBefore);
    for (const r of skills) {
      const name = r.item.kind === "skill" ? r.item.skill.name : "";
      expect(db.bank.view.skills.find((x) => x.name === name)?.confirmed).toBe(false);
    }
    expect(db.bank.view.notes.some((n) => n.name === "Brindle Labs")).toBe(true);
    const bank = getState().bank;
    expect(bank.status === "ready" && bank.value.view.notes.some((n) => n.name === "Brindle Labs")).toBe(true);
  });

  it("keeps the review when the screen goes and comes back (the session outlives the view)", async () => {
    const { t } = mockTransport();
    await startStore(t);
    addFiles([{ name: "junomarsh_resume.pdf", bytes: new Uint8Array([1]) }]);
    await vi.advanceTimersByTimeAsync(1300);
    await startReview();
    const id = getSession().review?.rows.find((r) => r.state === "new")?.id ?? "";
    decide({ type: "tick", id });
    // Nothing resets the session but `Bring more in` / a test.
    expect(getSession().review?.rows.find((r) => r.id === id)?.selected).toBe(false);
    setCoder(false);
    expect(getSession().coder).toBe(false);
  });

  it("Automatic drafts bullets for the ticked projects after adding, in one run", async () => {
    const { t, db } = mockTransport();
    db.settings.aiUse.draftBullets = "automatic";
    await startStore(t);
    setCoder(true);
    const { findMyProjects } = await import("./session");
    findMyProjects();
    await vi.advanceTimersByTimeAsync(2100);
    await startReview();
    const salt = getSession().review?.rows.find((r) => r.item.kind === "entry" && r.item.entry.name === "Saltwater Sync");
    expect(salt?.selected).toBe(true);
    const applying = applyNow(true);
    await vi.advanceTimersByTimeAsync(3000);
    await applying;
    expect(getSession().applied?.drafting).toBe("done");
    const note = db.bank.view.notes.find((n) => n.name === "Saltwater Sync");
    expect(note?.bullets.filter((b) => !b.confirmed).length).toBe(3);
  });
});

describe("projects the host found on GitHub by itself (Web view)", () => {
  it("opens the review with its headline and, under it, where the GitHub name came from (H7)", async () => {
    const { t } = mockTransport();
    await startStore(t);
    const from = "A GitHub name your website account showed later. You chose to look it up in Settings.";
    raiseFound({ user: "juno-dev", title: "Projects found on GitHub for juno-dev", batch: githubBatch("juno-dev", false), at: "2026-11-20T09:00:00Z", from });
    await vi.advanceTimersByTimeAsync(10);
    expect(getSession()).toMatchObject({ found: "Projects found on GitHub for juno-dev", foundFrom: from, phase: "review" });
    // A batch kept from before this round carries no sentence: nothing is shown under the headline.
    raiseFound({ user: "juno-dev", title: "Projects found on GitHub for juno-dev", batch: githubBatch("juno-dev", false), at: "2026-11-20T09:00:00Z", from: "  " });
    expect(getSession().foundFrom).toBeNull();
  });
});

describe("AI USE asks first", () => {
  it("a draft the person did not say yes to is refused by an asking gate; asked, it runs", async () => {
    const { t, db } = mockTransport();
    await startStore(t);
    const note = db.bank.view.notes.find((n) => n.kind === "project");
    if (!note) throw new Error("fixture has a project");
    const { draftHeld } = await import("./session");
    await draftHeld("row-x", note.id, 0, false);
    expect(getSession().held["row-x"]).toMatchObject({ state: "failed" });
    const asked = draftHeld("row-x", note.id, 0, true);
    await vi.advanceTimersByTimeAsync(2600);
    await asked;
    expect(getSession().held["row-x"]).toEqual({ state: "done", count: 3 });
  });
});

describe("pure helpers", () => {
  it("a résumé's role family answers `Do you have code projects?`", () => {
    const eng = batchOf({ kind: "resume", file: "a.pdf" }, { entries: [entry({ kind: "job", name: "A", role: "Backend Engineer" })] });
    expect(codeFromResume(eng)).toBe(true);
    const nurse = batchOf({ kind: "resume", file: "b.pdf" }, { entries: [entry({ kind: "job", name: "B", role: "Registered Nurse" })], skills: [{ name: "Patient care", category: null, seenIn: [] }] });
    expect(codeFromResume(nurse)).toBe(false);
    expect(codeFromResume(batchOf({ kind: "resume", file: "c.pdf" }))).toBeNull();
  });

  it("finds the notes for projects just added, from the host's apply result (never by name)", () => {
    const applied = [
      { rowId: "row-3", noteId: "saltwater-sync", kind: "project" as const, added: true },
      { rowId: "row-4", noteId: "quillmark", kind: "job" as const, added: false },
      { rowId: "row-9", noteId: "harbor-map", kind: "project" as const, added: false },
    ];
    expect(noteIdsFor(applied, ["row-3", "row-4", "row-7"])).toEqual(["saltwater-sync"]);
  });
});
