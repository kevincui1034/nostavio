import { describe, expect, it, vi } from "vitest";
import type { AddResult, Application } from "../host/gen";
import { approveAsBatch, batchIds, batchReady, toggleTick } from "./manifest-batch";
import { flattenPaste, invalidResult, messageOf, notRecognised, resultOf, sortLinks, splitLinks } from "./manifest-links";

describe("splitLinks", () => {
  it("splits on spaces, tabs and new lines", () => {
    expect(splitLinks("https://a.example/jobs/1 https://b.example/jobs/2\nhttps://c.example/jobs/3\r\n\thttps://d.example/jobs/4")).toEqual([
      "https://a.example/jobs/1",
      "https://b.example/jobs/2",
      "https://c.example/jobs/3",
      "https://d.example/jobs/4",
    ]);
  });

  it("drops blanks and repeats, keeps order", () => {
    expect(splitLinks("  b.example/jobs/2 \n\n a.example/jobs/1  b.example/jobs/2 ")).toEqual(["b.example/jobs/2", "a.example/jobs/1"]);
    expect(splitLinks("   \n ")).toEqual([]);
  });

  it("unwraps <angle-bracketed> links", () => {
    expect(splitLinks("<https://a.example/jobs/1>")).toEqual(["https://a.example/jobs/1"]);
  });

  it("a multi-line paste never glues two links together", () => {
    const pasted = "https://a.example/jobs/1\nhttps://b.example/jobs/2";
    expect(flattenPaste(pasted)).toBe("https://a.example/jobs/1 https://b.example/jobs/2");
    expect(splitLinks(flattenPaste(pasted))).toHaveLength(2);
  });

  it("sorts links from words", () => {
    expect(sortLinks(["https://a.example/jobs/1", "hello", "b.example/jobs/2"])).toEqual({
      valid: ["https://a.example/jobs/1", "b.example/jobs/2"],
      invalid: ["hello"],
    });
  });
});

describe("resultOf and messageOf", () => {
  const app = (id: string) => ({ id }) as Application;
  const add = (added: string[], existing: string[] = [], rejected: string[] = []): AddResult => ({
    added: added.map(app),
    existing: existing.map(app),
    rejected: rejected.map((link) => ({ link, reason: "Not a job posting", appliedBefore: false })),
  });

  it("new ones take off", () => {
    const r = resultOf(add(["n1", "n2"]));
    expect(r).toMatchObject({ ok: true, ids: ["n1", "n2"] });
    expect(messageOf(r)).toBe("2 LAUNCHED");
    expect(messageOf(resultOf(add(["n1"])))).toBeNull();
  });

  it("existing ones flash and read ALREADY ON CHART", () => {
    const r = resultOf(add([], ["e1"]));
    expect(r).toMatchObject({ ok: false, reason: "duplicate", ids: ["e1"] });
    expect(messageOf(r)).toBe("ALREADY ON CHART");
  });

  it("rejected ones are counted, with words that were never links", () => {
    const r = resultOf(add(["n1"], [], ["https://x.example/about"]), ["hello"]);
    expect(r.ok).toBe(true);
    expect(r.rejected).toEqual([
      { link: "hello", reason: "Not a link", appliedBefore: false },
      { link: "https://x.example/about", reason: "Not a job posting", appliedBefore: false },
    ]);
    expect(messageOf(r)).toBe("2 LINKS NOT RECOGNISED");
    expect(notRecognised(1)).toBe("1 LINK NOT RECOGNISED");
  });

  it("nothing parses: NOT A LINK", () => {
    expect(messageOf(invalidResult(["hello", "there"]))).toBe("NOT A LINK");
  });
});

describe("batch selection", () => {
  const apps = [
    { id: "a", hostStatus: "readyToSubmit" as const },
    { id: "b", hostStatus: "working" as const },
    { id: "c", hostStatus: "readyToSubmit" as const },
    { id: "d", hostStatus: "readyToSubmit" as const },
  ];

  it("is on offer only in Batch mode with two or more ready", () => {
    expect(batchReady(apps, "batch")).toEqual(["a", "c", "d"]);
    expect(batchReady(apps, "reviewEach")).toEqual([]);
    expect(batchReady(apps, null)).toEqual([]);
    expect(batchReady(apps.slice(0, 2), "batch")).toEqual([]);
  });

  it("ticks and unticks", () => {
    expect(toggleTick([], "a")).toEqual(["a"]);
    expect(toggleTick(["a", "c"], "a")).toEqual(["c"]);
  });

  it("sends only ticked applications that are still ready", () => {
    expect(batchIds(["d", "a", "b"], ["a", "c", "d"])).toEqual(["a", "d"]);
    expect(batchIds([], ["a", "c"])).toEqual([]);
  });

  it("creates then approves with exactly the ticked ids", async () => {
    const create = vi.fn(async (_name: string, _ids: string[]) => ({ id: "g1" }));
    const approve = vi.fn(async (_id: string) => ({}));
    await approveAsBatch("  Thursday  ", batchIds(["d", "a"], ["a", "c", "d"]), { create, approve });
    expect(create).toHaveBeenCalledWith("Thursday", ["a", "d"]);
    expect(approve).toHaveBeenCalledWith("g1");
    expect(create.mock.invocationCallOrder[0]).toBeLessThan(approve.mock.invocationCallOrder[0]);
  });

  it("refuses an empty name or selection without calling the host", async () => {
    const create = vi.fn(async () => ({ id: "g" }));
    const approve = vi.fn(async () => ({}));
    await expect(approveAsBatch(" ", ["a"], { create, approve })).rejects.toThrow();
    await expect(approveAsBatch("x", [], { create, approve })).rejects.toThrow();
    expect(create).not.toHaveBeenCalled();
  });

  it("a failed approval leaves the caller's selection alone", async () => {
    const ticked = ["a", "c"];
    const create = vi.fn(async () => ({ id: "g" }));
    const approve = vi.fn(async () => {
      throw new Error("conflict");
    });
    const revoke = vi.fn(async (_id: string) => ({}));
    await expect(approveAsBatch("x", ticked, { create, approve, revoke })).rejects.toThrow("conflict");
    expect(ticked).toEqual(["a", "c"]);
    // The named-but-unapproved batch is withdrawn.
    expect(revoke).toHaveBeenCalledWith("g");
  });
});
