// The dossier's mock states (area 2), kept out of mock.ts so the shared file only gains three
// calls. Flags (query string or `nostavio --demo --<flag> <value>`), documented in the README:
//
//   resume=diff,added,stale,short,unlock
//                             on Fernway: a gap-filled version whose bold moved and which has a
//                             bullet written for the posting · `All posting keywords` with four
//                             keywords added from the posting · the version marked stale · the
//                             version ran out of confirmed material (`SHORT OF MATERIAL`) ·
//                             (round 5) four confirmed bullets held back for naming unconfirmed
//                             skills (`CONFIRM n SKILLS TO UNLOCK 4 BULLETS`)
//   answers=full              Fernway's form filled across every section, with a low-confidence
//                             answer, two consents and the open question as a needs-you row
//   log=empty                 Halden's log is empty
//   proof=noid                Saltmarsh's site gave no confirmation number
//   needs=consent-required    (with the other `needs` names) a required consent on Fernway
//   fail=needs                answering, approving, reconciling and stopping fail
//   needs=question-suggest,options-suggest
//                             (round 7, with the other `needs` names) a text question with the
//                             app's suggestion pre-filled, and a choice whose suggested option is
//                             marked; `Remember this` says where each answer is kept
//   foryou=review,wizard,auto (round 7) Fernway waits for approval with three answers Automatic
//                             mode chose (`ANSWERED FOR YOU · 3`, each changeable) · `wizard`: the
//                             same on a multi-step site (a change is refused, with its sentence) ·
//                             `auto`: Answers is Automatic (Settings › Applying shows ANSWERED FOR
//                             YOU)

import { flag, flagList } from "./boot";
import type { Answer, AnswerScope, Application, DemoFixture, FillSection, Need, ResumeVersion, RowSource } from "./gen";
import { toIso } from "./time";
import { HostError } from "./transport";

const has = (name: string, value: string) => flagList(name).includes(value);

function row(question: string, answer: string, source: RowSource, section: FillSection, confidence: Answer["confidence"] = "ok"): Answer {
  return {
    question,
    answer,
    words: answer.split(/\s+/).filter(Boolean).length,
    confidence,
    submitted: false,
    fieldRef: null,
    libraryId: source === "library" ? `lib-${question.length}` : null,
    source,
    section,
  };
}

/** Round 7's flags, for `MOCK_FLAGS` (also in ui/README.md). */
export const DOSSIER_R7_FLAGS: Record<string, string> = {
  foryou:
    "review: Fernway waits for approval with three answers chosen for you (ANSWERED FOR YOU · 3, each changeable) · wizard: the same on a multi-step site (a change is refused) · auto: Answers is Automatic",
};

/** Round 7: a question asked directly, with the app's suggestion and where it is remembered. */
function asked(id: string, prompt: string, options: string[], suggestion: string, remember: AnswerScope, created: string): Need {
  return { id, kind: "question", prompt, fieldLabel: prompt, options, created, versionId: null, required: true, suggestion, remember };
}

/** Round 7: an answer Automatic mode chose. */
function forYou(question: string, answer: string, section: FillSection, rule: string, ruleNote: string, options: string[]): Answer {
  return { ...row(question, answer, "answeredForYou", section), rule, ruleNote, options };
}

/** Apply the dossier's flags to the demo data, after the shared `needs` flag ran. */
export function applyDossierFlags(db: DemoFixture, start: number): void {
  const fernway = db.apps.find((a) => a.id === "app-fernway");

  const wanted = flagList("needs");
  const when = (name: string) => toIso(start - (wanted.length - wanted.indexOf(name)) * 60_000);
  if (fernway && wanted.includes("question-suggest")) {
    fernway.needs.push(asked("need-qs", "When could you start?", [], "Two weeks after an offer", { kind: "global" }, when("question-suggest")));
  }
  if (fernway && wanted.includes("options-suggest")) {
    fernway.needs.push(
      asked(
        "need-os",
        "Please check one of the boxes below",
        ["Yes, I have a disability (or previously had a disability)", "No, I do not have a disability", "I do not want to answer"],
        "I do not want to answer",
        { kind: "global" },
        when("options-suggest"),
      ),
    );
  }
  if (fernway && (wanted.includes("question-suggest") || wanted.includes("options-suggest")) && fernway.status !== "uncertain") fernway.status = "needsYou";

  // Round 7: Automatic mode answered three questions for you; the submission waits for approval.
  const foryou = flagList("foryou");
  if (foryou.includes("auto")) db.settings.answers = "automatic";
  if (fernway && (foryou.includes("review") || foryou.includes("wizard"))) {
    fernway.status = "readyToSubmit";
    fernway.stage = "submit";
    fernway.needs = [{ id: "need-s7", kind: "approveSubmit", prompt: "Submit to Fernway?", fieldLabel: null, options: [], created: toIso(start - 60_000), versionId: null, required: false }];
    fernway.answers = [
      ...fernway.answers,
      forYou("When could you start?", "Two weeks after an offer", "logistics", "preference.start", "Your start date rule.", []),
      forYou("Are you open to working on call one week in six?", "Yes", "questions", "willingness.onCall", "Willingness (On-call rotation): the favourable answer.", ["Yes", "No"]),
      forYou(
        "Please check one of the boxes below",
        "I do not want to answer",
        "voluntarySelfId",
        "selfId.decline",
        "Self-identification: the form's own decline option.",
        ["Yes, I have a disability (or previously had a disability)", "No, I do not have a disability", "I do not want to answer"],
      ),
    ];
    if (foryou.includes("wizard")) {
      fernway.wizard = { step: 7, of: 7, kind: "review", label: "Review", tenant: "fernway", press: "" };
    }
  }
  const at = wanted.indexOf("consent-required");
  if (fernway && at >= 0) {
    fernway.needs.push({
      id: "need-k2",
      kind: "consent",
      prompt: "I confirm everything in this application is true.",
      fieldLabel: "Attestation",
      options: ["agree", "skip"],
      created: toIso(start - (wanted.length - at) * 60_000),
      versionId: null,
      required: true,
    });
    if (fernway.status !== "uncertain") fernway.status = "needsYou";
  }

  // A budget need means the application really passed its budget.
  if (fernway && wanted.includes("budget") && db.settings.usageBudgetTokens) {
    const used = fernway.usage.input + fernway.usage.output + fernway.usage.cacheRead + fernway.usage.cacheWrite;
    fernway.usage.cacheRead += Math.max(0, db.settings.usageBudgetTokens - used + 2_300);
  }

  if (fernway && has("resume", "diff")) {
    const base = db.bank.versions.find((v) => v.id === fernway.versionId);
    const note = db.bank.view.notes.find((n) => n.id === "brightwater");
    const deploys = note?.bullets.find((b) => b.id === "bw-deploys");
    if (base && deploys) {
      // The bank bolds Terraform; this version re-aims the bold at Kubernetes.
      deploys.text = "Moved 40 services from hand-run scripts to a Kubernetes platform managed with **Terraform**, cutting a typical deploy from 25 minutes to 4.";
      const doc = structuredClone(base.doc);
      const bw = doc.experience.find((e) => e.noteId === "brightwater");
      if (bw) {
        bw.bullets = bw.bullets.map((b) =>
          b.id === "bw-deploys"
            ? { ...b, text: "Moved 40 services from hand-run scripts to a **Kubernetes** platform managed with Terraform, cutting a typical deploy from 25 minutes to 4." }
            : b,
        );
        // A gap bullet: Docker is a confirmed skill the note supports, but no bullet said it.
        bw.bullets.splice(1, 0, {
          id: "gap-fernway-docker",
          text: "Packaged the platform's 40 services as **Docker** images, built once and promoted unchanged to production.",
          noteId: "brightwater",
          bankId: null,
        });
      }
      const version: ResumeVersion = {
        ...structuredClone(base),
        id: "v-fernway",
        created: toIso(start - 31 * 60_000),
        doc,
        bulletIds: [...doc.experience, ...doc.projects].flatMap((e) => e.bullets.map((b) => b.id)),
        approvedAt: toIso(start - 30 * 60_000),
        step: "gapFill",
      };
      db.bank.versions.push(version);
      fernway.versionId = version.id;
      fernway.tailorStep = "gapFill";
      const tailor = fernway.log.find((l) => l.op === "tailor");
      if (tailor) {
        tailor.summary = "Filled one gap with a short AI pass.";
        tailor.bullets = ["Docker"];
      }
    }
  }

  if (fernway && has("resume", "added")) {
    db.settings.skillMatching = "allPostingKeywords";
    fernway.overlay = { added: [...fernway.gaps] };
  }

  if (fernway && has("resume", "stale")) {
    const v = db.bank.versions.find((x) => x.id === fernway.versionId);
    if (v) v.stale = true;
  }

  // Round 4 correction: the host filled the page and still had room (`checks.fill`). Written
  // with Object.assign so it compiles before and after the generated types carry the field.
  if (fernway && has("resume", "short")) {
    const v = db.bank.versions.find((x) => x.id === fernway.versionId);
    if (v) Object.assign(v.checks, { fill: { ranOutOfMaterial: true, bottomPct: 71, didNotFit: 0, unconfirmed: 3, unverified: 1, namesUnconfirmedSkill: 0, overCap: 0 } });
  }

  // Round 5 (area E): bullets held back because they name skills not confirmed yet.
  if (fernway && has("resume", "unlock")) {
    const v = db.bank.versions.find((x) => x.id === fernway.versionId);
    const short = has("resume", "short");
    if (v) Object.assign(v.checks, { fill: { ranOutOfMaterial: short, bottomPct: short ? 71 : 92, didNotFit: 0, unconfirmed: short ? 3 : 0, unverified: short ? 1 : 0, namesUnconfirmedSkill: 4, overCap: 0 } });
  }

  if (fernway && flag("answers") === "full") {
    const pending: Need | undefined = fernway.needs.find((n) => n.kind === "question" && n.options.length === 0);
    fernway.answers = [
      row("Resume/CV", "junomarsh_platform.pdf", "draft", "documents"),
      row("Email", "juno@marsh.example", "identity", "contact"),
      row("Phone", "555-0187", "identity", "contact"),
      row("LinkedIn profile", "linkedin.example/in/juno-marsh", "identity", "contact"),
      row("Are you legally authorized to work in the United States?", "Yes", "profile", "eligibility"),
      row("Will you now or later need sponsorship?", "No", "profile", "eligibility"),
      ...(pending ? [row(pending.fieldLabel ?? pending.prompt, "", "none", "logistics", "needs-you")] : []),
      row("Desired salary", "$165,000", "profile", "logistics"),
      row("Why Fernway?", "Your routing platform runs on the stack I have spent four years on.", "library", "questions", "low"),
      row("How did you hear about us?", "Company careers page", "library", "questions"),
      row("Gender", "Decline to self-identify", "profile", "voluntarySelfId"),
      row("I agree to the candidate privacy notice.", "ticked", "profile", "consents"),
      row("Send me news about future roles.", "left unticked", "none", "consents"),
    ];
  }

  if (flag("log") === "empty") {
    const halden = db.apps.find((a) => a.id === "app-halden");
    if (halden) halden.log = [];
  }

  if (flag("proof") === "noid") {
    const saltmarsh = db.apps.find((a) => a.id === "app-saltmarsh");
    if (saltmarsh?.proof) {
      saltmarsh.proof.confirmationId = null;
      saltmarsh.log = saltmarsh.log.map((l) => (l.op === "submit" ? { ...l, summary: "The site confirmed; it showed no number." } : l));
    }
  }
}

const FAILING = ["apps.answer", "apps.edit_answer", "apps.approve_submit", "apps.approve_version", "apps.reconcile", "apps.stop", "apps.retry"];

/** `fail=needs`: the dossier's actions are refused, for the shake and its one line. */
export function dossierFault(method: string): void {
  if (has("fail", "needs") && FAILING.includes(method)) {
    throw new HostError("unavailable", "The host did not answer");
  }
}

/**
 * What answering a need writes into the form: a needs-you row for the same field takes the
 * value in place; otherwise a new row (consents under CONSENTS).
 */
export function recordAnswer(app: Application, n: Need, value: string): void {
  if (n.kind !== "question" && n.kind !== "consent") return;
  const label = n.fieldLabel ?? n.prompt;
  const same = (q: string) => q.trim().toLowerCase() === label.trim().toLowerCase() || q.trim().toLowerCase() === n.prompt.trim().toLowerCase();
  const open = app.answers.find((a) => a.confidence === "needs-you" && same(a.question));
  if (open) {
    open.answer = value;
    open.words = value.split(/\s+/).filter(Boolean).length;
    open.confidence = "ok";
    open.source = "user";
    return;
  }
  const consent = n.kind === "consent";
  app.answers.push(
    row(
      consent ? n.prompt : label,
      consent ? (value === "agree" ? "ticked" : "left unticked") : value,
      "user",
      consent ? "consents" : "questions",
    ),
  );
}
