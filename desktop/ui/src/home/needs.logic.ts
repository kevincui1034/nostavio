// Home's "Needs you", pure: the things only the user can do, most urgent first, and the count
// the state line says. The applications that need the user are exactly the deck's: an
// application is one row when the deck counts it under `NEEDS YOU` (its status from the
// adapter, `deckStatus`: needs you, ready to send, an uncertain send, sending with a "submit
// yourself"), so the deck and Home cannot disagree. Home adds what is not an application waiting
// on the user: chats waiting (the chat rail's `NEEDS YOU`), an import review waiting (this
// window's import screen), follow-ups due today or before (the deck's own rule,
// `track.logic.ts`), and no-reply suggestions that are due.
//
// Order: submit approvals, questions, chats, sign-ins (and the other site steps only the user can do),
// résumé approvals, budget stops, sends the site did not confirm, then the import review,
// follow-ups, no-reply suggestions. Within a kind, the one waiting longest first. An application
// is one row, named for its most urgent need. Tested in needs.logic.test.ts.

import type { DeckApp } from "../deck/model";
import { followUpState, followUpWords, isDue, isoOfDay, noReplyDays, noReplyDue } from "../deck/sheets/track.logic";
import { rowState, titleLine } from "../chat/rail.logic";
import type { Chat, ChatItem, Need, NeedKind, Tracking } from "../host/gen";
import type { Route } from "../shell/router";

export type NeedRowKind = "submit" | "question" | "chat" | "signIn" | "resume" | "budget" | "check" | "other" | "import" | "followUp" | "noReply";

/** The order rows are listed in (a chat waiting comes after questions, before sign-ins). */
export const NEED_ORDER: readonly NeedRowKind[] = ["submit", "question", "chat", "signIn", "resume", "budget", "check", "other", "import", "followUp", "noReply"];

export type NeedRow = {
  /** `app:<id>` (the deck's NEEDS YOU), `chat:<id>`, `import`, `follow:<id>`, `noreply:<id>`. */
  key: string;
  kind: NeedRowKind;
  /** The application the row is about (null for the import review and a chat). */
  appId: string | null;
  /** `Company · Role`, or the thing's own name. */
  title: string;
  /** For the button's accessible name: `Fernway, Senior Platform Engineer`. */
  spoken: string;
  /** What is needed, in a few plain words. */
  what: string;
  /** Since when it waits (ISO), or null when unknown. */
  since: string | null;
  /** Mono words for how long, when the time itself is not the point (`DUE TODAY`). */
  due: string | null;
  /** The button: named for the act. */
  act: string;
  /** Where the button lands: the exact place with this need showing. */
  target: Route;
  /** Other open needs on the same application. */
  more: number;
};

type Kind = { kind: NeedRowKind; act: string; what: (n: Need) => string };

/** Each host need: its place in the order, its act and its plain words. */
export const NEED_KIND: Record<NeedKind, Kind> = {
  approveSubmit: { kind: "submit", act: "Review and submit", what: () => "Ready to send, waiting for your yes" },
  submitYourself: { kind: "submit", act: "Review and submit", what: () => "Check the form and send it yourself" },
  question: { kind: "question", act: "Answer", what: (n) => (n.prompt.trim() ? `Asks: ${n.prompt.trim()}` : "A question only you can answer") },
  consent: { kind: "question", act: "Answer", what: (n) => (n.required ? "A consent the form requires" : "A consent to give or skip") },
  signIn: { kind: "signIn", act: "Sign in", what: () => "The site wants you to sign in" },
  captcha: { kind: "signIn", act: "Take over", what: () => "The site shows a CAPTCHA" },
  stepHelp: { kind: "signIn", act: "Finish step", what: () => "A step of the form only you can finish" },
  systemDialog: { kind: "signIn", act: "See dialog", what: () => "A dialog is open on the PC" },
  approveVersion: { kind: "resume", act: "Approve résumé", what: () => "A new résumé version to approve" },
  budget: { kind: "budget", act: "Review budget", what: () => "Passed its usage budget" },
};

const rank = (k: NeedRowKind) => NEED_ORDER.indexOf(k);
const titleOf = (company: string, role: string) => (role ? `${company} · ${role}` : company);
const spokenOf = (company: string, role: string) => (role ? `${company}, ${role}` : company);

/** The one row an application needing the user stands as (its most urgent need). */
export function appNeedRow(app: Pick<DeckApp, "id" | "company" | "role" | "needs" | "check" | "updatedAt">): NeedRow {
  const base = { key: `app:${app.id}`, appId: app.id, title: titleOf(app.company, app.role), spoken: spokenOf(app.company, app.role), due: null };
  const target: Route = { view: "deck", appId: app.id };
  const top = [...app.needs].sort((a, b) => rank(NEED_KIND[a.kind].kind) - rank(NEED_KIND[b.kind].kind) || (a.created < b.created ? -1 : a.created > b.created ? 1 : 0))[0];
  if (top) {
    const k = NEED_KIND[top.kind];
    // An uncertain send outranks nothing above it; it only shows when no need is open.
    return { ...base, kind: k.kind, act: k.act, what: k.what(top), since: top.created, target, more: app.needs.length - 1 };
  }
  if (app.check) return { ...base, kind: "check", act: "Check", what: "The site did not confirm it was sent", since: app.updatedAt, target, more: 0 };
  return { ...base, kind: "other", act: "Open", what: "Waiting for you", since: app.updatedAt, target, more: 0 };
}

export type NeedsInput = {
  /** The deck's applications (adapter applied). */
  apps: readonly DeckApp[];
  /** Every tracking row, or null while loading. */
  tracking: readonly Tracking[] | null;
  /** An import review waiting in this window: how many rows it holds and since when. */
  importReview: { rows: number; since: number } | null;
  /** Local day today (`YYYY-MM-DD`) and the window clock. */
  today: string;
  now: number;
  /** Settings › tracking's no-reply days, for the words. */
  noReplySetting: number | null;
  /** Every chat (the rail's list), and the items of those opened (to tell a card from a question). */
  chats?: readonly Chat[] | null;
  chatItems?: Readonly<Record<string, readonly ChatItem[]>>;
};

export type NeedsResult = {
  rows: NeedRow[];
  /** The deck's `NEEDS YOU` count (applications). */
  deck: number;
  importWaiting: number;
  /** Chats waiting on the user (the rail's `NEEDS YOU`). */
  chats: number;
  followUps: number;
  noReplies: number;
  /** What the state line counts: deck + chats + import + follow-ups + no-reply suggestions. */
  count: number;
};

const byWait = (a: NeedRow, b: NeedRow) => {
  const r = rank(a.kind) - rank(b.kind);
  if (r !== 0) return r;
  const ta = a.since ? Date.parse(a.since) : Number.POSITIVE_INFINITY;
  const tb = b.since ? Date.parse(b.since) : Number.POSITIVE_INFINITY;
  return ta - tb || (a.key < b.key ? -1 : a.key > b.key ? 1 : 0);
};

/**
 * A chat waiting on the user, as the chat rail decides it (`rowState(chat) === "needs"`): a
 * permission card not yet answered, else the agent's question. Its items tell which, once the
 * chat was opened; until then, plainly `Waiting for you`.
 */
export function chatNeedRow(chat: Chat, items: readonly ChatItem[] | undefined): NeedRow {
  const card = items ? [...items].reverse().find((i) => i.body.kind === "permission" && i.body.decision === null) : undefined;
  const title = titleLine(chat);
  return {
    key: `chat:${chat.id}`,
    kind: "chat",
    appId: null,
    title: `Chat · ${title}`,
    spoken: `chat ${title}`,
    what: card ? "Waiting for your permission" : items ? "Asked you a question" : "Waiting for you",
    since: card?.at ?? chat.updated,
    due: null,
    act: "Open chat",
    target: { view: "chat", chatId: chat.id },
    more: 0,
  };
}

export function needsOf({ apps, tracking, importReview, today, now, noReplySetting, chats, chatItems }: NeedsInput): NeedsResult {
  const rows: NeedRow[] = [];
  const waiting = apps.filter((a) => a.status === "needs-you");
  for (const app of waiting) rows.push(appNeedRow(app));
  const waitingChats = (chats ?? []).filter((c) => rowState(c) === "needs");
  for (const chat of waitingChats) rows.push(chatNeedRow(chat, chatItems?.[chat.id]));

  let importWaiting = 0;
  if (importReview) {
    importWaiting = 1;
    rows.push({
      key: "import",
      kind: "import",
      appId: null,
      title: "Import review",
      spoken: "import review",
      what: importReview.rows === 1 ? "1 thing found, waiting for your choice" : `${importReview.rows} things found, waiting for your choices`,
      since: new Date(importReview.since).toISOString(),
      due: null,
      act: "Review import",
      target: { view: "import" },
      more: 0,
    });
  }

  let followUps = 0;
  let noReplies = 0;
  const byId = new Map(apps.map((a) => [a.id, a] as const));
  for (const t of tracking ?? []) {
    const app = byId.get(t.applicationId);
    if (!app) continue;
    const f = followUpState(t.followUp, today);
    if (isDue(f)) {
      followUps += 1;
      rows.push({
        key: `follow:${app.id}`,
        kind: "followUp",
        appId: app.id,
        title: titleOf(app.company, app.role),
        spoken: spokenOf(app.company, app.role),
        what: f.state === "today" ? "Your follow-up is due today" : `Your follow-up was due ${f.days === 1 ? "yesterday" : `${f.days} days ago`}`,
        since: isoOfDay(t.followUp ?? ""),
        due: followUpWords(f),
        act: "Follow up",
        target: { view: "deck", appId: app.id, sheet: "track" },
        more: 0,
      });
    }
    if (app.status === "submitted" && noReplyDue(t, now)) {
      noReplies += 1;
      const sentAt = app.proof?.submittedAt ?? null;
      const days = noReplyDays(noReplySetting, sentAt, t.noReplyAfter);
      rows.push({
        key: `noreply:${app.id}`,
        kind: "noReply",
        appId: app.id,
        title: titleOf(app.company, app.role),
        spoken: spokenOf(app.company, app.role),
        what: `No reply in ${days} days`,
        since: t.noReplyAfter,
        due: null,
        act: "Mark no reply",
        target: { view: "deck", appId: app.id, sheet: "track" },
        more: 0,
      });
    }
  }

  rows.sort(byWait);
  return {
    rows,
    deck: waiting.length,
    chats: waitingChats.length,
    importWaiting,
    followUps,
    noReplies,
    count: waiting.length + waitingChats.length + importWaiting + followUps + noReplies,
  };
}

/** At most five of the deck's rows on Home; every other item always shows. */
export const NEEDS_SHOWN = 5;

/** `All 7 in the deck`: the deck under `NEEDS YOU`, its own count. */
export type MoreLink = { label: string; status: "needs-you" };

/**
 * The rows Home lists: up to five of the deck's (applications needing the user), and every
 * item the deck does not hold (chats, an import review, follow-ups, no-reply suggestions), in
 * the order of `rows`, without the one the pick-up card offers. When application rows are cut,
 * the link names the deck's own `NEEDS YOU` count.
 */
export function shownNeeds(rows: readonly NeedRow[], pickUpKey: string | null, deckCount: number): { shown: NeedRow[]; more: MoreLink | null } {
  const shown: NeedRow[] = [];
  let deckShown = 0;
  let cut = false;
  for (const r of rows) {
    if (r.key === pickUpKey) continue;
    if (r.key.startsWith("app:")) {
      if (deckShown >= NEEDS_SHOWN) {
        cut = true;
        continue;
      }
      deckShown += 1;
    }
    shown.push(r);
  }
  return { shown, more: cut ? { label: `All ${deckCount} in the deck`, status: "needs-you" } : null };
}
