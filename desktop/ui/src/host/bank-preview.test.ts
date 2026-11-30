import { describe, expect, it } from "vitest";
import demo from "./fixtures/demo.json";
import type { BankSnapshot, DemoFixture } from "./gen";
import { optimistic, previewConfirmBullets, previewRemoveBullet, previewSkills } from "./bank-preview";

const bank = () => structuredClone((demo as unknown as DemoFixture).bank);
const proposed = (b: BankSnapshot) => b.view.skills.filter((s) => !s.confirmed).map((s) => s.id);

describe("previewSkills", () => {
  it("confirms every proposed skill when no ids are given", () => {
    const b = bank();
    expect(proposed(b).length).toBe(4);
    const next = previewSkills(b, [], "confirm");
    expect(proposed(next)).toEqual([]);
    expect(next.view.skills.length).toBe(b.view.skills.length);
    // The input is left alone.
    expect(proposed(b).length).toBe(4);
  });

  it("confirms or dismisses only the ids given", () => {
    const b = bank();
    expect(proposed(previewSkills(b, ["axum"], "confirm"))).toEqual(["webassembly", "protocol-buffers", "helm"]);
    const dismissed = previewSkills(b, ["axum", "helm"], "dismiss");
    expect(proposed(dismissed)).toEqual(["webassembly", "protocol-buffers"]);
    expect(dismissed.view.skills.length).toBe(b.view.skills.length - 2);
  });

  it("never dismisses a confirmed skill, even when named", () => {
    const b = bank();
    const confirmed = b.view.skills.find((s) => s.confirmed)!;
    expect(previewSkills(b, [confirmed.id], "dismiss").view.skills.length).toBe(b.view.skills.length);
    expect(previewSkills(b, [], "dismiss").view.skills.every((s) => s.confirmed)).toBe(true);
  });
});

describe("bullet previews", () => {
  it("confirms a note's proposed bullets (all, or the ones named)", () => {
    const b = bank();
    const ledger = (s: BankSnapshot) => s.view.notes.find((n) => n.id === "ledgerline")!.bullets.filter((x) => !x.confirmed).map((x) => x.id);
    expect(ledger(b)).toEqual(["ll-idem", "ll-audit"]);
    expect(ledger(previewConfirmBullets(b, "ledgerline", ["ll-audit"]))).toEqual(["ll-idem"]);
    expect(ledger(previewConfirmBullets(b, "ledgerline", []))).toEqual([]);
    // Other notes keep their proposals.
    const qm = previewConfirmBullets(b, "ledgerline", []).view.notes.find((n) => n.id === "quillmark")!;
    expect(qm.bullets.some((x) => !x.confirmed)).toBe(true);
  });

  it("removes one bullet from one note", () => {
    const next = previewRemoveBullet(bank(), "brightwater", "bw-kafka");
    expect(next.view.notes.find((n) => n.id === "brightwater")!.bullets.map((x) => x.id)).not.toContain("bw-kafka");
    expect(next.view.notes.find((n) => n.id === "brightwater")!.bullets.length).toBe(5);
  });
});

describe("optimistic", () => {
  function box<T>(initial: T | null) {
    let v = initial;
    const writes: (T | null)[] = [];
    return {
      read: () => v,
      write: (x: T) => {
        v = x;
        writes.push(x);
      },
      get: () => v,
      writes,
    };
  }

  it("shows the preview at once, then the host's answer", async () => {
    const b = box<number>(1);
    let shownDuringCall: number | null = null;
    const r = await optimistic({
      read: b.read,
      write: b.write,
      apply: (x) => x + 10,
      call: async () => {
        shownDuringCall = b.get();
        return 42;
      },
    });
    expect(shownDuringCall).toBe(11);
    expect(r).toBe(42);
    expect(b.get()).toBe(42);
  });

  it("rolls back when the host refuses, and rethrows", async () => {
    const b = box<BankSnapshot>(bank());
    const before = b.get();
    await expect(
      optimistic({
        read: b.read,
        write: b.write,
        apply: (s) => previewSkills(s, [], "confirm"),
        call: () => Promise.reject(new Error("locked")),
      }),
    ).rejects.toThrow("locked");
    expect(b.get()).toBe(before);
    expect(proposed(b.get()!).length).toBe(4);
  });

  it("keeps a newer value that arrived during the call", async () => {
    const b = box<number>(1);
    await expect(
      optimistic({
        read: b.read,
        write: b.write,
        apply: (x) => x + 10,
        call: async () => {
          b.write(99); // an event from the host
          throw new Error("refused");
        },
      }),
    ).rejects.toThrow("refused");
    expect(b.get()).toBe(99);
  });

  it("previews nothing without a value", async () => {
    const b = box<number>(null);
    await expect(optimistic({ read: b.read, write: b.write, apply: (x) => x + 1, call: async () => 5 })).resolves.toBe(5);
    expect(b.writes).toEqual([5]);
  });
});
