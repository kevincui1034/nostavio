// "Pick up where you left off", pure: the remembered place (memory.ts) checked against live
// data before it is offered. Shown only when the object still exists, what the user was doing
// there is not finished (an application sent or stopped, a job launched, applied to or closed,
// an import applied), and it is at most 14 days old. A place with no object never gets here
// (memory.ts `placeOf`). `undefined`: the data to decide is not in yet (Home waits; no card
// flashes in or out). Tested in pickup.logic.test.ts.

import type { DeckApp, SheetId } from "../deck/model";
import type { Chat, JobCard } from "../host/gen";
import type { BankSheet, Route } from "../shell/router";
import type { Place } from "./memory";

export const PICKUP_MAX_AGE_MS = 14 * 86_400_000;

export type PickUp = {
  /** The needs row it stands for (`app:<id>`, `import`), so the list does not repeat it. */
  key: string;
  /** `You were reviewing the résumé for` */
  lead: string;
  /** `Fernway · Senior Platform Engineer` */
  object: string;
  /** For the button's name: `Fernway, Senior Platform Engineer`. */
  spoken: string;
  at: number;
  target: Route;
};

export type PickUpData = {
  /** null while loading. */
  apps: readonly DeckApp[] | null;
  chats: readonly Chat[] | null;
  /** The remembered job's card: undefined while asked, null when the host has none. */
  job: JobCard | null | undefined;
  /** An import review waiting in this window: how many rows. */
  importReview: { rows: number } | null;
  now: number;
};

const SHEET_LEAD: Partial<Record<SheetId, string>> = {
  resume: "You were reviewing the résumé for",
  answers: "You were answering questions for",
  track: "You were tracking",
  posting: "You were reading the posting for",
  log: "You were reading the log for",
  proof: "You were looking at the proof for",
};

const BANK_WORD: Record<BankSheet, string> = {
  you: "your details",
  work: "your work",
  skills: "your skills",
  answers: "your saved answers",
  template: "your résumé template",
};

/** The card for a remembered place, null when there is none to offer, undefined while deciding. */
export function pickUpOf(place: Place | null, d: PickUpData): PickUp | null | undefined {
  if (!place) return null;
  if (d.now - place.at > PICKUP_MAX_AGE_MS) return null;
  const at = Math.min(place.at, d.now);
  switch (place.kind) {
    case "app": {
      if (!d.apps) return undefined;
      const app = d.apps.find((a) => a.id === place.id);
      if (!app || app.status === "submitted" || app.status === "stopped") return null;
      const object = app.role ? `${app.company} · ${app.role}` : app.company;
      return {
        key: `app:${app.id}`,
        lead: (place.sheet && SHEET_LEAD[place.sheet]) ?? "You were looking at",
        object,
        spoken: app.role ? `${app.company}, ${app.role}` : app.company,
        at,
        // Back to the sheet the user had in front.
        target: place.sheet ? { view: "deck", appId: app.id, sheet: place.sheet } : { view: "deck", appId: app.id },
      };
    }
    case "job": {
      if (d.job === undefined) return undefined;
      const job = d.job;
      if (!job || job.key !== place.key || job.closed || job.applicationId !== null || job.state === "applied" || job.state === "added") return null;
      return {
        key: `job:${job.key}`,
        lead: "You were reading",
        object: `${job.company} · ${job.role}`,
        spoken: `${job.company}, ${job.role}`,
        at,
        target: { view: "jobs", key: job.key },
      };
    }
    case "chat": {
      if (!d.chats) return undefined;
      const chat = d.chats.find((c) => c.id === place.id);
      if (!chat) return null;
      const title = chat.title.trim() || "Untitled chat";
      return { key: `chat:${chat.id}`, lead: "You were in the chat", object: title, spoken: `the chat ${title}`, at, target: { view: "chat", chatId: chat.id } };
    }
    case "bank":
      return {
        key: `bank:${place.sheet}`,
        lead: "You were in the Bank, on",
        object: BANK_WORD[place.sheet],
        spoken: `the Bank, ${BANK_WORD[place.sheet]}`,
        at,
        target: { view: "bank", sheet: place.sheet },
      };
    case "import": {
      if (!d.importReview) return null;
      const n = d.importReview.rows;
      return {
        key: "import",
        lead: "You were reviewing an import:",
        object: n === 1 ? "1 thing found" : `${n} things found`,
        spoken: "the import review",
        at,
        target: { view: "import" },
      };
    }
  }
}
