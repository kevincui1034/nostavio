import { beforeEach, describe, expect, it } from "vitest";
import { UNSENT_MAX_AGE_MS, __resetUnsentForTest, clearUnsent, keepUnsent, unsentFor } from "./unsent-notes";

function memoryStorage() {
  const data = new Map<string, string>();
  return {
    data,
    store: {
      getItem: (k: string) => data.get(k) ?? null,
      setItem: (k: string, v: string) => void data.set(k, v),
      removeItem: (k: string) => void data.delete(k),
    },
  };
}

describe("notes the host does not have yet", () => {
  beforeEach(() => __resetUnsentForTest());

  it("come back for their application until a save goes through", () => {
    const { store } = memoryStorage();
    keepUnsent("a", "Call Dana on Friday", 1_000, store);
    expect(unsentFor("a", "", 2_000, store)).toBe("Call Dana on Friday");
    expect(unsentFor("b", "", 2_000, store)).toBeNull();
    clearUnsent("a", "Call Dana on Friday", store);
    expect(unsentFor("a", "", 3_000, store)).toBeNull();
  });

  it("survive the window closing (read back from storage)", () => {
    const { store, data } = memoryStorage();
    keepUnsent("a", "typed, then the window closed", 1_000, store);
    __resetUnsentForTest();
    expect(unsentFor("a", "older notes", 2_000, store)).toBe("typed, then the window closed");
    clearUnsent("a", "typed, then the window closed", store);
    expect(data.size).toBe(0);
  });

  it("keep newer text when an older save goes through", () => {
    const { store } = memoryStorage();
    keepUnsent("a", "first", 1_000, store);
    keepUnsent("a", "first and more", 1_500, store);
    clearUnsent("a", "first", store);
    expect(unsentFor("a", "first", 2_000, store)).toBe("first and more");
  });

  it("are forgotten when the host already has them, or after a week", () => {
    const { store, data } = memoryStorage();
    keepUnsent("a", "same", 1_000, store);
    expect(unsentFor("a", "same", 2_000, store)).toBeNull();
    expect(data.size).toBe(0);

    keepUnsent("b", "old", 1_000, store);
    expect(unsentFor("b", "", 1_000 + UNSENT_MAX_AGE_MS + 1, store)).toBeNull();
    expect(data.size).toBe(0);
  });

  it("work in memory when storage is missing, unreadable or full", () => {
    keepUnsent("a", "kept", 1_000, null);
    expect(unsentFor("a", "", 2_000, null)).toBe("kept");

    __resetUnsentForTest();
    const broken = {
      getItem: () => "{not json",
      setItem: () => {
        throw new Error("full");
      },
      removeItem: () => {
        throw new Error("no");
      },
    };
    keepUnsent("a", "still kept", 1_000, broken);
    expect(unsentFor("a", "", 2_000, broken)).toBe("still kept");
  });
});
