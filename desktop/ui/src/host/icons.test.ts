import { describe, expect, it } from "vitest";
import type { CompanyIcon } from "./gen";
import { ICON_BATCH_MAX, IconCache } from "./icons";

function fake() {
  const calls: string[][] = [];
  const cache = new IconCache(async (ids) => {
    calls.push(ids);
    return ids.map((id): CompanyIcon => ({ companyId: id, etag: id.startsWith("none") ? "" : "e1", png: id.startsWith("none") ? null : "iVBOR" }));
  });
  return { calls, cache };
}
const flush = () => new Promise((r) => setTimeout(r, 0));

describe("the company icon cache", () => {
  it("batches wants into calls of at most 64 ids, deduplicated", async () => {
    const { calls, cache } = fake();
    const wants = Array.from({ length: 150 }, (_, i) => ({ id: `c${i % 100}`, etag: "e1" }));
    cache.request(wants);
    await flush();
    expect(calls.length).toBe(2);
    expect(calls[0].length).toBe(ICON_BATCH_MAX);
    expect(calls.flat().length).toBe(100);
  });

  it("keeps data URLs by id and etag, and never asks twice", async () => {
    const { calls, cache } = fake();
    cache.request([{ id: "a", etag: "e1" }]);
    cache.request([{ id: "a", etag: "e1" }]);
    await flush();
    expect(calls.length).toBe(1);
    expect(cache.url("a", "e1")).toBe("data:image/png;base64,iVBOR");
    cache.request([{ id: "a", etag: "e1" }]);
    await flush();
    expect(calls.length).toBe(1);
    // A different etag is a different icon.
    expect(cache.url("a", "e2")).toBeNull();
  });

  it("asks for nothing without an etag, and draws a tile when there is no icon", async () => {
    const { calls, cache } = fake();
    cache.request([{ id: "x", etag: null }]);
    await flush();
    expect(calls.length).toBe(0);
    cache.request([{ id: "none-y", etag: "e1" }]);
    await flush();
    expect(cache.url("none-y", "e1")).toBeNull();
  });

  it("probes a company once when the view has no etag (board rows; live walkthrough: drawn icons showed as letter tiles in BOARDS)", async () => {
    const { calls, cache } = fake();
    cache.request([{ id: "fernway", etag: null }], true);
    cache.request([{ id: "fernway", etag: null }], true);
    await flush();
    expect(calls).toEqual([["fernway"]]);
    // The answer's etag is learned: the tile becomes the icon with no etag from the view.
    expect(cache.url("fernway", null)).toBe("data:image/png;base64,iVBOR");
    // Never probed again; a company with no icon stays a tile.
    cache.request([{ id: "fernway", etag: null }], true);
    cache.request([{ id: "none-z", etag: null }], true);
    await flush();
    expect(calls).toEqual([["fernway"], ["none-z"]]);
    expect(cache.url("none-z", null)).toBeNull();
  });

  it("follows companies.icon_ready: the newer etag wins and is fetched", async () => {
    const { calls, cache } = fake();
    cache.ready("b", "e1");
    await flush();
    expect(calls).toEqual([["b"]]);
    // A card still carrying no etag now shows the icon.
    expect(cache.url("b", null)).toBe("data:image/png;base64,iVBOR");
  });
});
