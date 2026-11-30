import { describe, expect, it } from "vitest";
import { tally } from "../deck/model";
import { localDay } from "../deck/sheets/track.logic";
import type { Chat, ChatItem, Need } from "../host/gen";
import { NEED_ORDER, needsOf, shownNeeds, type NeedsInput } from "./needs.logic";
import { DAY, HOUR, NOW, deckApps, deckOf, fixture, hostApps, trackingRows } from "./test-fixtures";

const input = (patch: Partial<NeedsInput> = {}): NeedsInput => ({
  apps: deckApps(),
  tracking: trackingRows(),
  importReview: null,
  today: localDay(NOW),
  now: NOW,
  noReplySetting: 30,
  ...patch,
});

const need = (id: string, kind: Need["kind"], minutesAgo: number, prompt = "Earliest start date?"): Need => ({
  id,
  kind,
  prompt,
  fieldLabel: null,
  options: [],
  created: new Date(NOW - minutesAgo * 60_000).toISOString(),
  versionId: null,
  required: false,
});

describe("what needs the user: the deck's truth", () => {
  it("lists exactly the applications the deck counts under NEEDS YOU, one row each", () => {
    const apps = deckApps();
    const r = needsOf(input({ apps }));
    expect(r.deck).toBe(tally(apps).needsYou);
    const appRows = r.rows.filter((x) => x.key.startsWith("app:")).map((x) => x.appId);
    expect(new Set(appRows)).toEqual(new Set(apps.filter((a) => a.status === "needs-you").map((a) => a.id)));
    expect(appRows).toHaveLength(r.deck);
  });

  it("counts the deck's NEEDS YOU plus an import waiting, follow-ups due and no-reply suggestions", () => {
    const tracking = trackingRows();
    const salt = tracking.find((t) => t.applicationId === "app-saltmarsh");
    if (salt) salt.followUp = localDay(NOW - DAY);
    const halden = tracking.find((t) => t.applicationId === "app-halden-data");
    if (halden) {
      halden.outcome = "waiting";
      halden.noReplyAfter = new Date(NOW - DAY).toISOString();
    }
    const r = needsOf(input({ tracking, importReview: { rows: 12, since: NOW - HOUR } }));
    expect(r.importWaiting).toBe(1);
    expect(r.followUps).toBe(1);
    // Halden's, and Northcove Data's already due in the fixture.
    expect(r.noReplies).toBe(2);
    expect(r.count).toBe(r.deck + 4);
    expect(r.rows).toHaveLength(r.count);
  });

  it("does not count a follow-up later than today, or a no-reply that is not due", () => {
    const r = needsOf(input());
    // The fixture's follow-up (Saltmarsh, 24 Nov) is later; Northcove Data's no-reply is due.
    expect(r.followUps).toBe(0);
    expect(r.noReplies).toBe(1);
  });

  it("an uncertain send counts and reads as a check", () => {
    const r = needsOf(input());
    const pinecrest = r.rows.find((x) => x.appId === "app-pinecrest");
    expect(pinecrest).toMatchObject({ kind: "check", act: "Check" });
  });
});

describe("the order, most urgent first", () => {
  it("submit approvals, questions, sign-ins, résumé approvals, budget, then the rest", () => {
    const apps = hostApps();
    const set = (id: string, needs: Need[]) => {
      const a = apps.find((x) => x.id === id);
      if (a) {
        a.status = "needsYou";
        a.needs = needs;
      }
    };
    set("app-fernway", [need("n1", "budget", 300)]);
    set("app-tallowind", [need("n2", "approveVersion", 200)]);
    set("app-glasswing", [need("n3", "signIn", 100)]);
    set("app-kestrel", [need("n4", "question", 50)]);
    set("app-halden", [need("n5", "approveSubmit", 5)]);
    const tracking = trackingRows();
    const salt = tracking.find((t) => t.applicationId === "app-saltmarsh");
    if (salt) salt.followUp = localDay(NOW);
    const r = needsOf(input({ apps: deckOf(apps), tracking, importReview: { rows: 3, since: NOW - 10 * DAY } }));
    expect(r.rows.map((x) => x.kind)).toEqual(["submit", "question", "signIn", "resume", "budget", "check", "import", "followUp", "noReply"]);
    expect(r.rows.map((x) => x.act)).toEqual(["Review and submit", "Answer", "Sign in", "Approve résumé", "Review budget", "Check", "Review import", "Follow up", "Mark no reply"]);
    // The order is the spec's, every kind in it.
    const seen = r.rows.map((x) => NEED_ORDER.indexOf(x.kind));
    expect([...seen].sort((a, b) => a - b)).toEqual(seen);
  });

  it("within a kind, the one waiting longest first", () => {
    const apps = hostApps();
    for (const [id, ago] of [["app-fernway", 5], ["app-glasswing", 90], ["app-tallowind", 30]] as const) {
      const a = apps.find((x) => x.id === id);
      if (a) {
        a.status = "needsYou";
        a.needs = [need(`q-${id}`, "question", ago)];
      }
    }
    const r = needsOf(input({ apps: deckOf(apps), tracking: [] }));
    expect(r.rows.filter((x) => x.kind === "question").map((x) => x.appId)).toEqual(["app-glasswing", "app-tallowind", "app-fernway"]);
  });

  it("an application with several needs is one row, named for its most urgent", () => {
    const apps = hostApps();
    const f = apps.find((x) => x.id === "app-fernway");
    if (f) f.needs = [need("q", "question", 1), need("s", "approveSubmit", 2), need("v", "approveVersion", 3)];
    const r = needsOf(input({ apps: deckOf(apps), tracking: [] }));
    const row = r.rows.find((x) => x.appId === "app-fernway");
    expect(row).toMatchObject({ kind: "submit", act: "Review and submit", more: 2 });
    expect(r.rows.filter((x) => x.appId === "app-fernway")).toHaveLength(1);
  });
});

describe("where each button lands", () => {
  it("an application's need opens its dossier; a follow-up its TRACK sheet; the import its review", () => {
    const tracking = trackingRows();
    const salt = tracking.find((t) => t.applicationId === "app-saltmarsh");
    if (salt) salt.followUp = localDay(NOW);
    const r = needsOf(input({ tracking, importReview: { rows: 2, since: NOW } }));
    expect(r.rows.find((x) => x.appId === "app-fernway")?.target).toEqual({ view: "deck", appId: "app-fernway" });
    expect(r.rows.find((x) => x.kind === "followUp")?.target).toEqual({ view: "deck", appId: "app-saltmarsh", sheet: "track" });
    expect(r.rows.find((x) => x.kind === "noReply")?.target).toEqual({ view: "deck", appId: "app-northcove-data", sheet: "track" });
    expect(r.rows.find((x) => x.kind === "import")?.target).toEqual({ view: "import" });
  });

  it("names each button for its act and object", () => {
    const r = needsOf(input());
    const fern = r.rows.find((x) => x.appId === "app-fernway");
    expect(`${fern?.act}, ${fern?.spoken}`).toBe("Answer, Fernway, Senior Platform Engineer");
    expect(fern?.title).toBe("Fernway · Senior Platform Engineer");
    expect(fern?.what).toBe("Asks: Earliest start date?");
  });
});

describe("at most five of the deck's rows, every other item always", () => {
  const many = () => {
    const tracking = trackingRows();
    const salt = tracking.find((t) => t.applicationId === "app-saltmarsh");
    if (salt) salt.followUp = localDay(NOW);
    return needsOf(input({ tracking, importReview: { rows: 2, since: NOW } }));
  };

  /** The fixture plus extra applications needing the user, so the deck's rows overflow. */
  const crowded = () => {
    const apps = hostApps();
    for (const id of ["app-halden", "app-northcove", "app-loomstack"]) {
      const a = apps.find((x) => x.id === id);
      if (a) {
        a.status = "needsYou";
        a.needs = [need(`q-${id}`, "question", 10)];
      }
    }
    const tracking = trackingRows();
    const salt = tracking.find((t) => t.applicationId === "app-saltmarsh");
    if (salt) salt.followUp = localDay(NOW);
    return needsOf(input({ apps: deckOf(apps), tracking, importReview: { rows: 2, since: NOW } }));
  };

  it("drops the item the pick-up card offers, but still counts it", () => {
    const r = many();
    const { shown } = shownNeeds(r.rows, "app:app-glasswing", r.deck);
    expect(shown.some((x) => x.appId === "app-glasswing")).toBe(false);
    expect(r.count).toBe(8);
  });

  it("never hides a non-application item behind the link", () => {
    const r = crowded();
    expect(r.deck).toBe(8);
    const { shown, more } = shownNeeds(r.rows, null, r.deck);
    expect(shown.filter((x) => x.key.startsWith("app:"))).toHaveLength(5);
    for (const k of ["import", "follow:app-saltmarsh", "noreply:app-northcove-data"]) expect(shown.some((x) => x.key === k)).toBe(true);
    // The link counts only what is in the deck: its own NEEDS YOU number.
    expect(more).toEqual({ label: "All 8 in the deck", status: "needs-you" });
  });

  it("offers no link when no application row is cut", () => {
    const r = many();
    expect(r.rows.length).toBeGreaterThan(5);
    const { shown, more } = shownNeeds(r.rows, null, r.deck);
    expect(shown).toHaveLength(r.rows.length);
    expect(more).toBeNull();
  });

  it("the pick-up's row frees a place for a sixth application", () => {
    const r = crowded();
    const { shown } = shownNeeds(r.rows, "app:app-kestrel", r.deck);
    expect(shown.filter((x) => x.key.startsWith("app:"))).toHaveLength(5);
    expect(shown.some((x) => x.key === "app:app-kestrel")).toBe(false);
  });
});

describe("chats waiting on the user", () => {
  type Entry = { chat: Chat; items: ChatItem[] };
  const entries = () => fixture.chats as unknown as Entry[];
  const chatsOf = (): Chat[] => entries().map((c) => structuredClone(c.chat));
  const itemsOf = (id: string): ChatItem[] => structuredClone(entries().find((c) => c.chat.id === id)?.items ?? []);

  it("lists the chats the rail tags NEEDS YOU, after questions and before sign-ins, and counts them", () => {
    const chats = chatsOf();
    const apps = hostApps();
    const g = apps.find((x) => x.id === "app-glasswing");
    if (g) g.needs = [need("i", "signIn", 3)];
    const r = needsOf(input({ apps: deckOf(apps), chats, chatItems: { "chat-ledgerline": itemsOf("chat-ledgerline") } }));
    expect(r.chats).toBe(1);
    expect(r.count).toBe(r.deck + r.chats + r.importWaiting + r.followUps + r.noReplies);
    const row = r.rows.find((x) => x.kind === "chat");
    expect(row).toMatchObject({
      key: "chat:chat-ledgerline",
      title: "Chat · Help me write a bullet about the idempotent…",
      what: "Waiting for your permission",
      act: "Open chat",
      target: { view: "chat", chatId: "chat-ledgerline" },
    });
    expect(row?.since).toBe("2026-11-20T08:55:00Z");
    const kinds = r.rows.map((x) => x.kind);
    expect(kinds.indexOf("chat")).toBeGreaterThan(kinds.lastIndexOf("question"));
    expect(kinds.indexOf("chat")).toBeLessThan(kinds.indexOf("signIn"));
  });

  it("a chat whose card was answered but still waits has asked a question; unopened, it waits", () => {
    const chats = chatsOf();
    const items = itemsOf("chat-ledgerline").map((i) => (i.body.kind === "permission" ? { ...i, body: { ...i.body, decision: "allow" as const } } : i));
    const asked = needsOf(input({ chats, chatItems: { "chat-ledgerline": items } }));
    expect(asked.rows.find((x) => x.kind === "chat")?.what).toBe("Asked you a question");
    const unopened = needsOf(input({ chats, chatItems: {} }));
    expect(unopened.rows.find((x) => x.kind === "chat")?.what).toBe("Waiting for you");
  });

  it("an idle or running chat is not a need", () => {
    const chats = chatsOf().map((c) => ({ ...c, state: { kind: "idle" as const } }));
    expect(needsOf(input({ chats })).chats).toBe(0);
  });
});
