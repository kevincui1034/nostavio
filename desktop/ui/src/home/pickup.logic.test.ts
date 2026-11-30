import { describe, expect, it } from "vitest";
import type { Chat, JobCard } from "../host/gen";
import type { Place } from "./memory";
import { PICKUP_MAX_AGE_MS, pickUpOf, type PickUpData } from "./pickup.logic";
import { DAY, NOW, deckApps, fixture } from "./test-fixtures";

const chats = (): Chat[] => (fixture.chats as unknown as { chat: Chat }[]).map((c) => c.chat);
const card = fixture.jobs[0].card as JobCard;
const data = (patch: Partial<PickUpData> = {}): PickUpData => ({ apps: deckApps(), chats: chats(), job: null, importReview: null, now: NOW, ...patch });
const at = NOW - 2 * DAY;

describe("the pick-up card", () => {
  it("offers an application still in progress, in words, with Continue landing on its dossier", () => {
    const place: Place = { kind: "app", id: "app-glasswing", sheet: "resume", at };
    expect(pickUpOf(place, data())).toEqual({
      key: "app:app-glasswing",
      lead: "You were reviewing the résumé for",
      object: "Glasswing Analytics · Platform Engineer, Data Infrastructure",
      spoken: "Glasswing Analytics, Platform Engineer, Data Infrastructure",
      at,
      target: { view: "deck", appId: "app-glasswing", sheet: "resume" },
    });
    // Continue returns to the sheet the user had in front, and says it.
    expect(pickUpOf({ kind: "app", id: "app-fernway", sheet: "track", at }, data())).toMatchObject({ lead: "You were tracking", target: { view: "deck", appId: "app-fernway", sheet: "track" } });
    expect(pickUpOf({ kind: "app", id: "app-fernway", sheet: "log", at }, data())?.lead).toBe("You were reading the log for");
    expect(pickUpOf({ kind: "app", id: "app-fernway", sheet: "posting", at }, data())?.lead).toBe("You were reading the posting for");
    expect(pickUpOf({ kind: "app", id: "app-fernway", sheet: "answers", at }, data())?.lead).toBe("You were answering questions for");
    expect(pickUpOf({ kind: "app", id: "app-northcove", sheet: null, at }, data())).toMatchObject({ lead: "You were looking at", target: { view: "deck", appId: "app-northcove" } });
  });

  it("is not shown when the object is gone", () => {
    expect(pickUpOf({ kind: "app", id: "app-gone", sheet: null, at }, data())).toBeNull();
    expect(pickUpOf({ kind: "chat", id: "chat-gone", at }, data())).toBeNull();
    expect(pickUpOf({ kind: "job", key: "greenhouse:gone:1", at }, data({ job: null }))).toBeNull();
  });

  it("is not shown when what the user was doing is finished", () => {
    expect(pickUpOf({ kind: "app", id: "app-saltmarsh", sheet: "proof", at }, data())).toBeNull();
    expect(pickUpOf({ kind: "app", id: "app-ombra", sheet: null, at }, data())).toBeNull();
    expect(pickUpOf({ kind: "job", key: card.key, at }, data({ job: { ...card, applicationId: "app-x" } }))).toBeNull();
    expect(pickUpOf({ kind: "job", key: card.key, at }, data({ job: { ...card, closed: true } }))).toBeNull();
    expect(pickUpOf({ kind: "job", key: card.key, at }, data({ job: { ...card, state: "applied" } }))).toBeNull();
    // The import was applied: no review waits any more.
    expect(pickUpOf({ kind: "import", at }, data({ importReview: null }))).toBeNull();
  });

  it("is not shown past 14 days", () => {
    const place: Place = { kind: "app", id: "app-glasswing", sheet: "resume", at: NOW - PICKUP_MAX_AGE_MS - 1 };
    expect(pickUpOf(place, data())).toBeNull();
    expect(pickUpOf({ ...place, at: NOW - PICKUP_MAX_AGE_MS }, data())).not.toBeNull();
  });

  it("waits (undefined) while the data to decide is not in", () => {
    expect(pickUpOf({ kind: "app", id: "app-glasswing", sheet: null, at }, data({ apps: null }))).toBeUndefined();
    expect(pickUpOf({ kind: "chat", id: "chat-tidewatch", at }, data({ chats: null }))).toBeUndefined();
    expect(pickUpOf({ kind: "job", key: card.key, at }, data({ job: undefined }))).toBeUndefined();
  });

  it("offers a job, a chat, a Bank sheet and an import review, each landing on its place", () => {
    expect(pickUpOf({ kind: "job", key: card.key, at }, data({ job: card }))).toMatchObject({ lead: "You were reading", object: `${card.company} · ${card.role}`, target: { view: "jobs", key: card.key } });
    expect(pickUpOf({ kind: "chat", id: "chat-tidewatch", at }, data())).toMatchObject({ lead: "You were in the chat", target: { view: "chat", chatId: "chat-tidewatch" } });
    expect(pickUpOf({ kind: "bank", sheet: "skills", at }, data())).toMatchObject({ object: "your skills", target: { view: "bank", sheet: "skills" } });
    expect(pickUpOf({ kind: "import", at }, data({ importReview: { rows: 12 } }))).toMatchObject({ key: "import", object: "12 things found", target: { view: "import" } });
  });

  it("nothing remembered, nothing offered", () => {
    expect(pickUpOf(null, data())).toBeNull();
  });
});
