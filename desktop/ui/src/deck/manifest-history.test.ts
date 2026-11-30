import { describe, expect, it } from "vitest";
import type { PastApplication } from "../host/gen";
import { NO_FILTER } from "./manifest-filter.logic";
import { historyShown, historyState, historyText } from "./manifest-history.logic";

const row = (p: Partial<PastApplication> & Pick<PastApplication, "id" | "company">): PastApplication => ({
  role: "Backend Engineer",
  date: null,
  outcome: null,
  status: "Applied",
  link: "",
  notes: "",
  sourceFile: "applications_2026.csv",
  added: "2026-11-08T09:00:00Z",
  ...p,
});

const history = [
  row({ id: "a", company: "Fernway", role: "Staff Platform Engineer", date: "2026-08-12", outcome: "rejected", status: "Rejected" }),
  row({ id: "b", company: "Brindle Labs", date: "2026-05-04", outcome: "rejected" }),
  row({ id: "c", company: "Copperline", date: "2026-06-18", outcome: "noReply", status: "Ghosted" }),
  row({ id: "d", company: "Zürich Rail", date: null, notes: "Asked for on-call" }),
];

describe("history at the foot of the applications list", () => {
  it("shows every row newest first, a row without a day last", () => {
    expect(historyShown(history, NO_FILTER).map((h) => h.id)).toEqual(["a", "c", "b", "d"]);
  });

  it("is covered by the search: company, role, status and notes, diacritics folded", () => {
    expect(historyShown(history, { ...NO_FILTER, query: "platform" }).map((h) => h.id)).toEqual(["a"]);
    expect(historyShown(history, { ...NO_FILTER, query: "zurich" }).map((h) => h.id)).toEqual(["d"]);
    expect(historyShown(history, { ...NO_FILTER, query: "ghosted" }).map((h) => h.id)).toEqual(["c"]);
    expect(historyShown(history, { ...NO_FILTER, query: "on-call" }).map((h) => h.id)).toEqual(["d"]);
    expect(historyText(history[0])).toBe("fernway staff platform engineer rejected");
  });

  it("counts as sent: under ALL and SENT, never under the other status chips", () => {
    expect(historyShown(history, { ...NO_FILTER, status: "submitted" })).toHaveLength(4);
    expect(historyShown(history, { ...NO_FILTER, status: "flying" })).toEqual([]);
    expect(historyShown(history, { ...NO_FILTER, status: "needs-you" })).toEqual([]);
    expect(historyShown(history, { ...NO_FILTER, status: "stopped" })).toEqual([]);
  });

  it("narrows by an outcome chip", () => {
    expect(historyShown(history, { ...NO_FILTER, status: "submitted", outcome: "rejected" }).map((h) => h.id)).toEqual(["a", "b"]);
    expect(historyShown(history, { ...NO_FILTER, status: "submitted", outcome: "noReply" }).map((h) => h.id)).toEqual(["c"]);
  });

  it("writes the row's end", () => {
    expect(historyState(history[0], 2026)).toBe("12 AUG · REJECTED");
    expect(historyState(history[0], 2027)).toBe("12 AUG 2026 · REJECTED");
    expect(historyState(history[3], 2026)).toBe("APPLIED");
  });
});
