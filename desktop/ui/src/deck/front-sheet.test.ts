import { describe, expect, it } from "vitest";
import { frontSheetOf, initialOrder } from "./front-sheet";
import type { DeckApp } from "./model";

type Input = Parameters<typeof frontSheetOf>[0];

const resume = (awaitingApproval = false): DeckApp["resume"] => ({
  versionId: null,
  step: null,
  covered: 0,
  total: 0,
  missing: [],
  added: [],
  awaitingApproval,
  doc: null,
  shortOfMaterial: false,
});

const app = (patch: Partial<Input>): Input => ({ status: "flying", stage: "read", resume: resume(), needs: [], ...patch });
const need = (kind: DeckApp["needs"][number]["kind"]) => ({ kind }) as DeckApp["needs"][number];

describe("the dossier's front sheet", () => {
  it("submitted opens on Proof", () => {
    expect(frontSheetOf(app({ status: "submitted", stage: "submit" }))).toBe("proof");
  });

  it("tailoring opens on Résumé (the original design)", () => {
    expect(frontSheetOf(app({ status: "flying", stage: "tailor" }))).toBe("resume");
  });

  it("a version waiting opens on Résumé, from the flag or the need", () => {
    expect(frontSheetOf(app({ status: "needs-you", stage: "tailor", resume: resume(true) }))).toBe("resume");
    expect(frontSheetOf(app({ status: "needs-you", stage: "tailor", needs: [need("approveVersion")] }))).toBe("resume");
  });

  it("a question opens on Answers; otherwise Log", () => {
    expect(frontSheetOf(app({ status: "needs-you", stage: "fill", needs: [need("question")] }))).toBe("answers");
    expect(frontSheetOf(app({ status: "flying", stage: "read" }))).toBe("log");
    expect(frontSheetOf(app({ status: "queued", stage: "tailor" }))).toBe("log");
    expect(frontSheetOf(app({ status: "stopped", stage: "tailor" }))).toBe("log");
  });

  it("the order holds every sheet once, the front first", () => {
    const order = initialOrder(app({ status: "flying", stage: "tailor" }));
    expect(order[0]).toBe("resume");
    expect([...order].sort()).toEqual(["answers", "log", "posting", "proof", "resume", "track"]);
  });
});

describe("a sheet named by the route (`#/deck/a/<id>/<sheet>`)", () => {
  it("comes to the front, the rest keep their order", () => {
    const a = app({ status: "submitted", stage: "submit" });
    expect(initialOrder(a, "track")[0]).toBe("track");
    expect(initialOrder(a, "resume")[0]).toBe("resume");
    expect([...initialOrder(a, "posting")].sort()).toEqual(["answers", "log", "posting", "proof", "resume", "track"]);
  });

  it("falls back to the usual front sheet when none or an unknown one is named", () => {
    const a = app({ status: "submitted", stage: "submit" });
    expect(initialOrder(a, null)).toEqual(initialOrder(a));
    expect(initialOrder(a, "nope" as never)[0]).toBe("proof");
  });
});
