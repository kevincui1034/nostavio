// The mock's tracking (round 3): `tracking.*`, `apps.snapshot`, `apps.export`, answered from the
// fixture's `tracking` and `snapshots`. Owner: G (Dossier TRACK and POSTING sheets, manifest
// outcome words, EXPORT, the wizard step, the sign-in asks, the Bank's FORMS states).
//
// The flags are applied once, when the mock starts (`handlers(ctx)` runs after mock.ts has
// applied its own), by changing the mock's copy of the fixture.

import { toBase64 } from "./bytes";
import { HostError } from "./transport";
import type { Application, Need, Outcome, Posting, PostingSnapshot, Tracking } from "./gen";
import { clone, type MockCtx, type MockHandlers } from "./mock-types";

/** Flags this module reads. */
export const TRACKING_FLAGS: Record<string, string> = {
  outcome: "waiting · interviewing · offer · rejected · noReply · withdrawn: that outcome on Saltmarsh (with its history)",
  noreply: "present: Saltmarsh is waiting and its no-reply suggestion is due",
  followup: "today · overdue: Saltmarsh's follow-up falls today / fell three days ago",
  wizard: "3of7: Fernway runs a multi-step portal and stands on step 3 of 7 (working, unless needs= is given)",
  stopped: "already: Ombra stopped because an application was already there (`Already applied there.`)",
  signin: "plain · create · code · password: a sign-in need on Fernway asking for that (Sign in, Create your account, Enter the code, Type your password)",
  tracking: "fail: every tracking.set fails (notes keep their text, `NOT SAVED`)",
  snapshot: "failed: apps.snapshot fails · none: no copy of any posting",
  export: "fail: apps.export fails",
  forms: "legacy: the Bank's FORMS rules are unset and the old one-line answers show `FROM BEFORE` · empty: every FORMS fact unset",
};

type Methods = "tracking.list" | "tracking.set" | "apps.snapshot" | "apps.export";

const OUTCOMES: Outcome[] = ["waiting", "interviewing", "offer", "rejected", "noReply", "withdrawn"];
const DAY = 86_400_000;

/** A CSV cell, quoted; a leading formula character gets a `'` (the host's rule). */
function cell(v: string): string {
  const safe = /^[=+\-@]/.test(v) ? `'${v}` : v;
  return `"${safe.replace(/"/g, '""')}"`;
}

const iso = (ms: number) => new Date(ms).toISOString().replace(/\.\d{3}Z$/, "Z");

/** `YYYY-MM-DD` of an instant, in this PC's own calendar (the follow-up's day). */
function localDay(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

const SIGN_IN_ASK: Record<string, string> = {
  plain: "Sign in",
  create: "Create your account",
  code: "Enter the code",
  password: "Type your password, press Continue",
};

/** The flags' changes to the mock's fixture copy. */
function applyFlags(ctx: MockCtx): void {
  const { db } = ctx;
  const now = ctx.nowMs();
  const app = (id: string) => db.apps.find((a) => a.id === id);
  const track = (id: string) => db.tracking.find((t) => t.applicationId === id);

  // Saltmarsh: sent 18 Nov; an outcome picked by the flag, with the history that leads to it.
  const salt = track("app-saltmarsh");
  const outcome = ctx.flag("outcome") as Outcome | undefined;
  if (salt && outcome && OUTCOMES.includes(outcome)) {
    const sent = "2026-11-19T07:00:00Z";
    const history: Tracking["history"] = [{ outcome: "waiting", at: sent }];
    if (outcome === "offer") history.push({ outcome: "interviewing", at: iso(now - 26 * 3_600_000) });
    if (outcome !== "waiting") history.push({ outcome, at: iso(now - 4 * 3_600_000) });
    salt.history = history;
    salt.outcome = outcome;
    salt.outcomeAt = history[history.length - 1].at;
    salt.noReplyAfter = null;
  }
  if (salt && ctx.flag("noreply") !== undefined) {
    salt.outcome = "waiting";
    salt.outcomeAt = iso(now - 31 * DAY);
    salt.history = [{ outcome: "waiting", at: salt.outcomeAt }];
    salt.noReplyAfter = iso(now - DAY);
    salt.noReplyDismissedAt = null;
  }
  const follow = ctx.flag("followup");
  if (salt && follow === "today") salt.followUp = localDay(now);
  if (salt && follow === "overdue") salt.followUp = localDay(now - 3 * DAY);

  // Fernway on a multi-step portal, step 3 of 7.
  const fernway = app("app-fernway");
  if (fernway && ctx.flag("wizard") === "3of7") {
    fernway.wizard = { step: 3, of: 7, kind: "experience", label: "My Experience", tenant: "careers.fernway.example", press: "Save and Continue" };
    fernway.stage = "fill";
    if (ctx.flagList("needs").length === 0) {
      fernway.needs = [];
      fernway.status = "working";
    }
  }

  // Ombra: the site already had an application from this person.
  const ombra = app("app-ombra");
  if (ombra && ctx.flag("stopped") === "already") {
    ombra.stopCode = "alreadyApplied";
    ombra.stopReason = "An application for this role is already on the site.";
    ombra.stage = "read";
  }

  // A sign-in need on Fernway asking for one thing.
  const ask = SIGN_IN_ASK[ctx.flag("signin") ?? ""];
  if (fernway && ask) {
    const need: Need = {
      id: "need-signin-ask",
      kind: "signIn",
      prompt: ask,
      fieldLabel: null,
      options: [],
      created: iso(now - 60_000),
      versionId: null,
      required: false,
    };
    fernway.needs = [...fernway.needs.filter((n) => n.kind !== "signIn"), need];
    fernway.status = "needsYou";
    fernway.stage = "fill";
  }

  // The Bank's FORMS facts.
  const forms = ctx.flag("forms");
  if (forms === "legacy" || forms === "empty") {
    const v = db.bank.view;
    const p = v.profile;
    p.salaryRule = null;
    p.startRule = null;
    p.hearAboutOrder = [];
    p.salary = forms === "legacy" ? "$170,000" : "";
    p.startDate = forms === "legacy" ? "Two weeks after an offer" : "";
    p.hearAbout = forms === "legacy" ? "Company careers page" : "";
    if (forms === "empty") {
      v.identity.address = { line1: "", line2: "", city: "", region: "", postalCode: "", country: "" };
      v.identity.phoneDevice = null;
      v.identity.languages = [];
      v.identity.education = v.identity.education.map((e) => ({ ...e, fieldOfStudy: [], country: "" }));
      p.locationOrder = [];
      p.workPermit = [];
      p.residencePermit = [];
      p.citizenship = [];
      p.legal = [];
      p.ratingRule = null;
      p.workedBefore = { default: null, employers: [] };
    }
  }
}

/** The posting as it stands now, for an application not yet sent (a live copy). */
function liveCopy(ctx: MockCtx, a: Application): PostingSnapshot {
  const { db } = ctx;
  const role = db.roles.items.find((r) => r.posting.key === a.posting);
  const job = db.jobs.find((j) => j.card.key === a.posting);
  const posting: Posting = role
    ? clone(role.posting)
    : {
        key: a.posting,
        company: a.company,
        role: a.role,
        location: a.location,
        workMode: job?.facts.workMode ?? null,
        posted: job?.card.posted ?? null,
        comp: job?.facts.comp ?? null,
        url: job?.url ?? a.url,
        applyUrl: job?.applyUrl ?? a.url,
        description: job?.description ?? "",
        questions: [],
        questionsKnown: false,
        fetchedAt: ctx.nowIso(),
        updated: null,
        department: job?.facts.department ?? "",
        team: job?.facts.team ?? "",
        employmentRaw: "",
        countryRaw: "",
        requisitionId: job?.facts.requisitionId ?? "",
        language: "",
        offices: [],
        compTiers: [],
      };
  const facts = job
    ? clone(job.facts)
    : {
        seniority: null,
        employment: null,
        yearsMin: null,
        yearsMax: null,
        country: null,
        region: null,
        workMode: posting.workMode,
        department: "",
        team: "",
        requisitionId: "",
        comp: posting.comp,
        sponsorship: null,
        clearance: false,
        must: [],
        nice: [],
        tech: [],
        tools: [],
        domains: [],
        essayPrompts: [],
        flags: [],
        applyHost: "",
      };
  return { applicationId: a.id, takenAt: a.created, frozen: false, posting, facts };
}

export function handlers(ctx: MockCtx): MockHandlers<Methods> {
  const { db } = ctx;
  applyFlags(ctx);
  const row = (applicationId: string): Tracking => {
    let t = db.tracking.find((x) => x.applicationId === applicationId);
    if (!t) {
      if (!db.apps.some((a) => a.id === applicationId)) throw new HostError("not_found", `application ${applicationId}`);
      t = {
        applicationId,
        outcome: null,
        outcomeAt: null,
        history: [],
        notes: "",
        followUp: null,
        source: "link",
        noReplyDismissedAt: null,
        noReplyAfter: null,
      };
      db.tracking.unshift(t);
    }
    return t;
  };
  return {
    "tracking.list": () => clone(db.tracking),
    "tracking.set": async ({ applicationId, patch }) => {
      if (ctx.flag("tracking") === "fail") {
        await new Promise((r) => window.setTimeout(r, 300));
        throw new HostError("unavailable", "The tracking file is locked");
      }
      const t = row(applicationId);
      const app = db.apps.find((a) => a.id === applicationId);
      switch (patch.kind) {
        case "outcome": {
          // The host refuses an outcome before the application was sent.
          if (app && app.status !== "submitted") throw new HostError("conflict", "Not sent yet");
          const at = patch.at ?? ctx.nowIso();
          const same = t.outcome === patch.outcome;
          t.outcome = patch.outcome;
          t.outcomeAt = at;
          // Correcting the date of the current outcome rewrites its entry; a new outcome adds one.
          const last = t.history[t.history.length - 1];
          if (same && last && last.outcome === patch.outcome) t.history = [...t.history.slice(0, -1), { outcome: patch.outcome, at }];
          else t.history = [...t.history, { outcome: patch.outcome, at }];
          if (patch.outcome !== "waiting") t.noReplyAfter = null;
          break;
        }
        case "notes":
          if (patch.text.length > 4000) throw new HostError("bad_request", "Notes are longer than 4000 characters");
          t.notes = patch.text;
          break;
        case "followUp":
          if (patch.day !== null && !/^\d{4}-\d{2}-\d{2}$/.test(patch.day)) throw new HostError("bad_request", "Not a day");
          t.followUp = patch.day;
          break;
        case "dismissNoReply":
          t.noReplyDismissedAt = ctx.nowIso();
          t.noReplyAfter = null;
          break;
      }
      ctx.emit({ type: "tracking.updated", data: clone(t) });
      return clone(t);
    },
    "apps.snapshot": async ({ applicationId }) => {
      await new Promise((r) => window.setTimeout(r, 260));
      const f = ctx.flag("snapshot");
      if (f === "failed") throw new HostError("unavailable", "The snapshot could not be read");
      const s = db.snapshots.find((x) => x.applicationId === applicationId);
      if (s && f !== "none") return clone(s);
      const a = db.apps.find((x) => x.id === applicationId);
      if (!a || f === "none") throw new HostError("not_found", `snapshot of ${applicationId}`);
      return liveCopy(ctx, a);
    },
    "apps.export": async () => {
      await new Promise((r) => window.setTimeout(r, 900));
      if (ctx.flag("export") === "fail") throw new HostError("unavailable", "The export could not be written");
      // The host's columns, in the host's order.
      const head = ["date", "company", "role", "status", "location", "outcome", "outcome_date", "follow_up", "source", "url", "notes"];
      const lines = db.apps.map((a) => {
        const t = db.tracking.find((x) => x.applicationId === a.id);
        return [
          (a.proof?.submittedAt ?? a.created).slice(0, 10),
          a.company,
          a.role,
          a.status,
          a.location,
          t?.outcome ?? "",
          t?.outcomeAt?.slice(0, 10) ?? "",
          t?.followUp ?? "",
          t?.source ?? "",
          a.url,
          t?.notes ?? "",
        ]
          .map(cell)
          .join(",");
      });
      const csv = [head.join(","), ...lines].join("\r\n") + "\r\n";
      return { fileName: `nostavio-applications-${ctx.nowIso().slice(0, 10)}.csv`, mime: "text/csv", data: toBase64(csv) };
    },
  };
}
