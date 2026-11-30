// The need cards (spec section 7, "Dossier, left column"): one citron card per open need,
// newest first, each its own shape. See contracts.ts for the rules. Owned by area 2 (Dossier);
// round 3's `StepHelp` card and the company-site `SignIn` card by G.

import { useRef, useState, type ReactNode } from "react";
import { approveSubmit, answerNeed, reconcile, takeOver } from "../../host/actions";
import type { Need, TailorStep } from "../../host/gen";
import { useBank, useSettings, useStore } from "../../host/store";
import { clock } from "../../host/time";
import { Icon, InkPill, cx, type IconName } from "../../theme/parts";
import type { DeckApp } from "../model";
import type { NeedCardProps, NeedItem, NeedStackProps } from "./contracts";
import { AI_ASK_YES, automationQuestion, pressLine, signInAsk, siteOf, stepLine } from "./asks";
import { AnswerBox } from "./answer-box";
import { answerQuestion, failLine, useDraft } from "./drafts";
import { initialText, rememberWords, suggestedOption } from "./direct.logic";
import { ForYouList } from "./for-you";
import { REOPEN_LABEL, isNoTabRefusal, offersReopen, reopenValue } from "./reopen.logic";
import { useInterruptedMark } from "../../host/interrupted-marks";
import { noteNoTab, useNoTab } from "../../takeover/no-tab";
import styles from "./needs.module.css";

const CHECK_ID = "check-it";
const REDUCED = "(prefers-reduced-motion: reduce)";

export const STEP_WORD: Record<TailorStep, string> = {
  reuse: "REUSED",
  assemble: "ASSEMBLED",
  gapFill: "GAPS FILLED",
  rewrite: "REWRITTEN",
};

const LABEL: Record<Need["kind"], string> = {
  question: "QUESTION",
  approveVersion: "RESUME VERSION",
  approveSubmit: "SUBMISSION",
  submitYourself: "SUBMIT YOURSELF",
  captcha: "CAPTCHA",
  signIn: "SIGN IN",
  systemDialog: "ON THE PC",
  budget: "USAGE BUDGET",
  consent: "CONSENT",
  stepHelp: "THIS STEP",
};

/** `40K`, `152K`, `950`. */
export function compactTokens(n: number): string {
  if (n >= 999_500) return `${(n / 1_000_000).toFixed(1).replace(/\.0$/, "")}M`;
  if (n >= 1000) return `${Math.round(n / 1000)}K`;
  return String(Math.max(0, Math.round(n)));
}

/** The file the form receives: the uploaded PDF's name, else the name the host gives it. */
export function resumeFileOf(app: DeckApp, personName: string | null): string {
  const uploaded = app.answers.find((a) => /resume|cv/i.test(a.question) && /\.pdf$/i.test(a.answer.trim()));
  if (uploaded) return uploaded.answer.trim();
  if (!app.resume.versionId || !personName) return "—";
  const stem = personName
    .split(/[^A-Za-z0-9]+/)
    .filter(Boolean)
    .join("_")
    .slice(0, 60);
  return `${stem || "Resume"}_Resume.pdf`;
}

function itemsOf(app: DeckApp): NeedItem[] {
  const list: NeedItem[] = app.needs.map((n) => ({ id: n.id, need: n, created: n.created }));
  if (app.check) list.unshift({ id: CHECK_ID, need: null, created: app.updatedAt });
  return list;
}

const order = (a: NeedItem, b: NeedItem) => {
  if (a.id === CHECK_ID) return -1;
  if (b.id === CHECK_ID) return 1;
  return a.created < b.created ? 1 : a.created > b.created ? -1 : a.id < b.id ? -1 : 1;
};

/* ------------------------------------------------------------------ */
/* The stack                                                          */
/* ------------------------------------------------------------------ */

export function NeedStack({ app, onSheet, onSettled }: NeedStackProps) {
  const bank = useBank();
  const settings = useSettings();
  const current = itemsOf(app);
  const sig = current.map((i) => i.id).join("|");

  // A need that leaves the application stays on screen for its exit (check morph, collapse).
  const [seen, setSeen] = useState({ sig, items: current });
  const [leaving, setLeaving] = useState<NeedItem[]>([]);
  if (seen.sig !== sig) {
    const removed = seen.items.filter((i) => !current.some((c) => c.id === i.id));
    setSeen({ sig, items: current });
    if (removed.length > 0) setLeaving((l) => [...l.filter((x) => !removed.some((r) => r.id === x.id)), ...removed]);
  }
  const exiting = leaving.filter((l) => !current.some((c) => c.id === l.id));
  const all = [...current, ...exiting].sort(order);
  if (all.length === 0) return null;

  const main = current.find((i) => i.need?.kind === "approveSubmit") ?? current[0];
  const primaryId = main && main.id !== CHECK_ID ? main.id : null;
  const name = bank.status === "ready" ? bank.value.view.identity.name : null;
  const budget = settings.status === "ready" ? settings.value.usageBudgetTokens : null;

  const gone = (id: string, hadFocus: boolean) => {
    setLeaving((l) => l.filter((x) => x.id !== id));
    if (hadFocus) onSettled();
  };

  return (
    <div className={styles.stack}>
      {all.map((item) => (
        <NeedCard
          key={item.id}
          app={app}
          item={item}
          primary={item.id === primaryId}
          leaving={!current.some((c) => c.id === item.id)}
          onGone={gone}
          onSheet={onSheet}
          resumeFile={resumeFileOf(app, name)}
          budget={budget}
        />
      ))}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* One card                                                           */
/* ------------------------------------------------------------------ */

type Act = (label: string, run: () => Promise<unknown>, opts?: { settles?: boolean }) => void;

function NeedCard({ app, item, primary, leaving, onGone, onSheet, resumeFile, budget }: NeedCardProps) {
  const cardRef = useRef<HTMLElement>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const need = item.need;
  const busy = picked !== null || leaving;

  const fail = (e: unknown) => {
    setPicked(null);
    setError(failLine(e));
    const el = cardRef.current;
    if (el && !window.matchMedia(REDUCED).matches) {
      el.animate(
        [
          { transform: "translateX(0)" },
          { transform: "translateX(-7px)", offset: 0.18 },
          { transform: "translateX(6px)", offset: 0.4 },
          { transform: "translateX(-4px)", offset: 0.6 },
          { transform: "translateX(2px)", offset: 0.8 },
          { transform: "translateX(0)" },
        ],
        { duration: 440, easing: "ease-out" },
      );
    }
  };

  // `settles`: success clears the need (the card then leaves). Otherwise the card stays.
  const act: Act = (label, run, opts = { settles: true }) => {
    if (busy) return;
    setError(null);
    if (opts.settles) setPicked(label);
    run().then(() => {
      if (!opts.settles) setPicked(null);
    }, fail);
  };

  const label = need ? labelOf(need) : "CHECK IT";
  const body = need ? (
    <Body need={need} app={app} primary={primary} picked={picked} act={act} onSheet={onSheet} onFail={fail} resumeFile={resumeFile} budget={budget} />
  ) : (
    <>
      <p className={styles.heading}>The site did not confirm.</p>
      <div className={styles.actions}>
        <Choice label="It went through" picked={picked} busy={busy} onClick={() => act("It went through", () => reconcile(app.id, true))} />
        <Choice label="It did not" picked={picked} busy={busy} onClick={() => act("It did not", () => reconcile(app.id, false))} />
      </div>
    </>
  );

  return (
    <div
      className={styles.wrap}
      data-done={leaving || undefined}
      data-kind={need?.kind ?? "check"}
      onAnimationEnd={(event) => {
        if (!leaving || event.target !== event.currentTarget) return;
        onGone(item.id, event.currentTarget.contains(document.activeElement));
      }}
    >
      <div className={styles.clip}>
        <section ref={cardRef} className={styles.card} aria-label={labelText(need)}>
          <p className={styles.head}>
            <Glyph question={need === null} />
            <span className={styles.label}>{label}</span>
            {need?.kind === "consent" && need.required && <span className={styles.required}>REQUIRED</span>}
            {need && <time className={styles.time} dateTime={need.created}>{clock(need.created)}</time>}
          </p>
          {body}
          {error && (
            <p className={styles.error} role="alert">
              {error}
            </p>
          )}
        </section>
      </div>
    </div>
  );
}

function labelOf(need: Need): string {
  if (need.kind !== "question") return LABEL[need.kind];
  const f = need.fieldLabel?.trim();
  // A field label that only repeats the question says nothing.
  return f && f.toLowerCase() !== need.prompt.trim().toLowerCase() ? f.toUpperCase() : LABEL.question;
}

function labelText(need: Need | null): string {
  return need ? LABEL_TEXT[need.kind] : "Check it";
}

const LABEL_TEXT: Record<Need["kind"], string> = {
  question: "Question",
  approveVersion: "Résumé version",
  approveSubmit: "Ready to send",
  submitYourself: "Submit yourself",
  captcha: "Captcha",
  signIn: "Sign in",
  systemDialog: "On the PC",
  budget: "Usage budget",
  consent: "Consent",
  stepHelp: "Finish this step",
};

/* ------------------------------------------------------------------ */
/* Bodies, one per kind                                               */
/* ------------------------------------------------------------------ */

function Body({
  need,
  app,
  primary,
  picked,
  act,
  onSheet,
  onFail,
  resumeFile,
  budget,
}: {
  need: Need;
  app: DeckApp;
  primary: boolean;
  picked: string | null;
  act: Act;
  onSheet: NeedCardProps["onSheet"];
  onFail: (e: unknown) => void;
  resumeFile: string;
  budget: number | null;
}) {
  const question = useAutomationQuestion(need);
  const busy = picked !== null;
  // A step done in the tab, when the tab is gone (an update closed it, or the takeover was just
  // refused for having none): `Open the page again` answers it, and the host opens the form
  // again and asks again with a live tab (reopen.logic.ts).
  const interrupted = useInterruptedMark(app.id) !== null;
  const noTab = useNoTab(app.id);
  const reopen = offersReopen(need, { interrupted, noTab });
  const value = reopenValue(need.kind);
  const takeOverTab = (
    <div className={styles.actions}>
      {reopen && value !== null ? (
        <Main primary={primary} label={REOPEN_LABEL} picked={picked} busy={busy} onClick={() => act(REOPEN_LABEL, () => answerNeed(app.id, need.id, value))} />
      ) : (
        <Main
          primary={primary}
          label="Take over tab"
          picked={picked}
          busy={busy}
          icon="arrowUpRight"
          onClick={() =>
            act(
              "Take over tab",
              () =>
                takeOver(app.id, app.company).catch((e: unknown) => {
                  if (isNoTabRefusal(e)) noteNoTab(app.id, [need.id]);
                  throw e;
                }),
              { settles: false },
            )
          }
        />
      )}
    </div>
  );

  switch (need.kind) {
    case "question":
      return (
        <>
          <p className={styles.heading}>{question?.prompt ?? need.prompt}</p>
          <QuestionField appId={app.id} need={need} tone="citron" onFail={onFail} />
          <Remember need={need} />
        </>
      );

    case "approveVersion": {
      const r = app.resume;
      return (
        <>
          <p className={styles.heading}>New résumé version</p>
          {(r.total > 0 || r.step) && (
            <p className={styles.line}>
              {r.total > 0 && (
                <span>
                  {r.covered} of {r.total} keywords
                </span>
              )}
              {r.step && <span className={styles.tag}>{STEP_WORD[r.step]}</span>}
            </p>
          )}
          <AddedChips added={r.added} />
          <div className={styles.actions}>
            <Main primary={primary} label="Review" picked={null} busy={false} onClick={() => onSheet("resume")} />
          </div>
        </>
      );
    }

    case "approveSubmit": {
      const filled = app.answers.filter((a) => a.confidence !== "needs-you").length;
      return (
        <>
          <p className={styles.heading}>Ready to send</p>
          <dl className={styles.facts}>
            <div>
              <dt>RESUME</dt>
              <dd>{resumeFile}</dd>
            </div>
            <div>
              <dt>ANSWERS</dt>
              <dd>{filled}</dd>
            </div>
            <div>
              <dt>FORM</dt>
              <dd>{app.host || "—"}</dd>
            </div>
            {app.grantName && (
              <div>
                <dt>BATCH</dt>
                <dd>{app.grantName}</dd>
              </div>
            )}
          </dl>
          <AddedChips added={app.resume.added} />
          {/* Round 7: what Automatic mode answered for you, each one changeable before approval. */}
          <ForYouList appId={app.id} answers={app.answers} busy={busy} />
          <div className={styles.actions}>
            {/* The only place a single submission is approved. */}
            <Main
              primary
              label="Approve and submit"
              picked={picked}
              busy={busy}
              onClick={() => act("Approve and submit", () => approveSubmit(app.id))}
            />
          </div>
        </>
      );
    }

    case "submitYourself":
      return (
        <>
          <p className={styles.heading}>Check the form and submit it.</p>
          <p className={styles.sub}>You submit this one.</p>
          {takeOverTab}
        </>
      );

    case "captcha":
      return (
        <>
          <p className={styles.heading}>{need.prompt}</p>
          {takeOverTab}
        </>
      );

    // Round 3: a company site's sign-in. The site in mono, the one thing it asks; the user
    // types it in the tab, never the app.
    case "signIn":
      return (
        <>
          <p className={styles.heading}>{signInAsk(need.prompt)}</p>
          <p className={styles.site}>
            <Icon name="lock" size={12} className={styles.siteIcon} />
            <span className={styles.siteName}>{siteOf(app.wizard, app.host, need.prompt)}</span>
          </p>
          <p className={styles.never}>NOSTAVIO NEVER TYPES IT</p>
          {takeOverTab}
        </>
      );

    // Round 3: a wizard step the user finishes (an unknown step, or the site is supervised).
    // `Done` answers the need once the tab is handed back.
    case "stepHelp": {
      const held = app.source.takenOver;
      const step = stepLine(app.wizard);
      const press = pressLine(app.wizard);
      return (
        <>
          <p className={styles.heading}>Finish this step</p>
          {step && <p className={styles.step}>{step}</p>}
          {press && <p className={styles.sub}>{press}</p>}
          {/* Round 7: on a single-page form, what to fill (a field the host could not place). */}
          {!step && need.prompt.trim() && need.prompt.trim() !== "Finish this step" && <p className={styles.sub}>{need.prompt}</p>}
          <div className={styles.actions}>
            <Main
              primary={primary}
              label="Take over tab"
              picked={picked}
              busy={busy}
              icon="arrowUpRight"
              onClick={() => act("Take over tab", () => takeOver(app.id, app.company), { settles: false })}
            />
            <Choice
              label="Done"
              picked={picked}
              busy={busy || held}
              onClick={() => {
                if (!held) act("Done", () => answerNeed(app.id, need.id, "done"));
              }}
            />
            {held && <span className={styles.handBack}>HAND BACK FIRST</span>}
          </div>
        </>
      );
    }

    case "systemDialog":
      return (
        <>
          <p className={styles.heading}>{need.prompt}</p>
          {/* The dialog went with its tab: the page is opened again instead (the dialog dismissed). */}
          {reopen ? (
            takeOverTab
          ) : (
            <p className={styles.onPc}>
              <span className={styles.pcDot} aria-hidden="true" />
              Answer this on the PC
            </p>
          )}
        </>
      );

    case "budget":
      return (
        <>
          <p className={styles.heading}>{need.prompt}</p>
          <Gauge used={app.tokens} budget={budget} />
          <div className={styles.actions}>
            <Main
              primary={primary}
              label="Continue"
              picked={picked}
              busy={busy}
              onClick={() => act("Continue", () => answerNeed(app.id, need.id, "continue"))}
            />
            <Choice label="Stop" picked={picked} busy={busy} onClick={() => act("Stop", () => answerNeed(app.id, need.id, "stop"))} />
          </div>
        </>
      );

    case "consent":
      return (
        <>
          <blockquote className={styles.quote}>
            <p>{need.prompt}</p>
          </blockquote>
          <div className={styles.actions}>
            <Main
              primary={primary}
              label="Agree"
              picked={picked}
              busy={busy}
              onClick={() => act("Agree", () => answerNeed(app.id, need.id, "agree"))}
            />
            <Choice label="Skip" picked={picked} busy={busy} onClick={() => act("Skip", () => answerNeed(app.id, need.id, "skip"))} />
          </div>
        </>
      );
  }
}

/* ------------------------------------------------------------------ */
/* Pieces                                                             */
/* ------------------------------------------------------------------ */

/** The disc whose `!` (or `?`) morphs into a check when the card is answered. */
function Glyph({ question }: { question: boolean }) {
  return (
    <svg className={styles.glyph} width="20" height="20" viewBox="0 0 20 20" fill="none" aria-hidden="true" focusable="false">
      <circle cx="10" cy="10" r="9" className={styles.disc} />
      {question ? (
        <path d="M7.7 7.6a2.3 2.3 0 1 1 3.3 2.1c-.6.3-1 .8-1 1.5v.3M10 14.2v.05" className={styles.bang} />
      ) : (
        <path d="M10 5.6v5.2M10 14.1v.05" className={styles.bang} />
      )}
      <path d="M6 10.3l2.7 2.6 5.3-5.8" className={styles.morph} pathLength={1} />
    </svg>
  );
}

/** The card's main action: the ink pill with the cobalt arrow when primary, else an outline pill. */
function Main({
  primary,
  label,
  picked,
  busy,
  icon = "arrow",
  onClick,
}: {
  primary: boolean;
  label: string;
  picked: string | null;
  busy: boolean;
  icon?: IconName;
  onClick: () => void;
}) {
  if (!primary) return <Choice label={label} picked={picked} busy={busy} onClick={onClick} />;
  const on = picked === label;
  return (
    <InkPill
      className={styles.main}
      icon={on ? "check" : icon}
      data-picked={on || undefined}
      data-faded={(picked !== null && !on) || undefined}
      aria-disabled={busy || undefined}
      onClick={onClick}
    >
      {label}
    </InkPill>
  );
}

function Choice({ label, picked, busy, suggested = false, onClick }: { label: string; picked: string | null; busy: boolean; suggested?: boolean; onClick: () => void }) {
  const on = picked === label;
  return (
    <button
      type="button"
      className={styles.choice}
      data-picked={on || undefined}
      data-suggested={suggested || undefined}
      data-faded={(picked !== null && !on) || undefined}
      aria-disabled={busy || undefined}
      onClick={onClick}
    >
      {on && <Icon name="check" size={13} className={styles.choiceCheck} />}
      <span>{label}</span>
      {suggested && !on && <span className={styles.suggested}>SUGGESTED</span>}
    </button>
  );
}

function AddedChips({ added }: { added: string[] }) {
  if (added.length === 0) return null;
  return (
    <div className={styles.added}>
      <span className={styles.addedLabel}>ADDED FROM POSTING</span>
      <ul className={styles.addedList}>
        {added.map((k) => (
          <li key={k}>{k}</li>
        ))}
      </ul>
    </div>
  );
}

/** Tokens used against the budget, as a small arc. */
function Gauge({ used, budget }: { used: number; budget: number | null }) {
  const share = budget && budget > 0 ? Math.min(1, used / budget) : 0;
  return (
    <p className={styles.gauge}>
      <svg width="30" height="30" viewBox="0 0 30 30" fill="none" aria-hidden="true" focusable="false">
        <circle cx="15" cy="15" r="11.5" className={styles.gaugeTrack} />
        {budget !== null && (
          <circle
            cx="15"
            cy="15"
            r="11.5"
            className={styles.gaugeArc}
            pathLength={100}
            strokeDasharray="100"
            strokeDashoffset={100 - Math.max(2, share * 100)}
            transform="rotate(-90 15 15)"
          />
        )}
      </svg>
      <span>
        {compactTokens(used)}
        {budget !== null && <> OF {compactTokens(budget)}</>} TOKENS
      </span>
    </p>
  );
}

/** Round 7: `Remember this`, on by default, saying where the answer is kept (the need's scope). */
function Remember({ need }: { need: Need }) {
  const [draft, setDraft] = useDraft(need.id, initialText(need));
  return (
    <button
      type="button"
      role="switch"
      aria-checked={draft.remember}
      className={styles.remember}
      onClick={() => setDraft({ remember: !draft.remember })}
    >
      <span className={styles.switch} aria-hidden="true" />
      <span>Remember this</span>
      <span className={styles.rememberWhere}>{rememberWords(need.remember).toUpperCase()}</span>
    </button>
  );
}

/* ------------------------------------------------------------------ */
/* The question's field (also the Answers sheet's needs-you row)      */
/* ------------------------------------------------------------------ */

export function useAutomationQuestion(need: Need | null) {
  const usage = useStore((s) => s.aiUse);
  return need?.kind === "question" ? automationQuestion(need, usage.status === "ready" ? usage.value.today : []) : null;
}

/**
 * Option chips, or an answer box with the cobalt arrow (one line, growing for an essay
 * answer: Enter sends, Shift+Enter breaks the line; answer-box.tsx). Answers through `answerNeed` with
 * `Remember`; the typed text is shared (drafts.ts) with every other field for the same need.
 */
export function QuestionField({
  appId,
  need,
  tone,
  onFail,
  className,
}: {
  appId: string;
  need: Need;
  tone: "citron" | "paper";
  onFail: (e: unknown) => void;
  className?: string;
}): ReactNode {
  const [draft, setDraft] = useDraft(need.id, initialText(need));
  const [picked, setPicked] = useState<string | null>(null);
  const [multi, setMulti] = useState(false);
  const suggested = suggestedOption(need);
  const question = useAutomationQuestion(need);
  const done = picked !== null;
  const label = need.fieldLabel ?? question?.prompt ?? need.prompt;
  const optionLabel = (option: string) => option === AI_ASK_YES && question ? question.yes : option;

  const send = (raw: string) => {
    const value = raw.trim();
    if (!value || done) return;
    setPicked(value);
    answerQuestion(appId, need, value).then(
      () => setDraft({ text: "" }),
      (e) => {
        setPicked(null);
        onFail(e);
      },
    );
  };

  if (need.options.length > 0) {
    return (
      <div className={cx(styles.choices, className)} data-tone={tone} role="group" aria-label={label}>
        {need.options.map((option) => (
          <Choice
            key={option}
            label={optionLabel(option)}
            picked={picked === null ? null : optionLabel(picked)}
            busy={done}
            suggested={option === suggested}
            onClick={() => send(option)}
          />
        ))}
      </div>
    );
  }

  return (
    <form
      className={cx(styles.field, className)}
      data-tone={tone}
      data-multi={multi || undefined}
      onSubmit={(event) => {
        event.preventDefault();
        send(draft.text);
      }}
    >
      <AnswerBox className={styles.input} value={done ? (picked ?? "") : draft.text} onChange={(text) => setDraft({ text })} label={label} readOnly={done} onMulti={setMulti} />
      <button
        type="submit"
        className={styles.send}
        aria-label="Send"
        disabled={!done && !draft.text.trim()}
        aria-disabled={done || undefined}
        data-done={done || undefined}
      >
        <Icon name="arrow" size={15} className={styles.sendArrow} />
        <Icon name="check" size={15} className={styles.sendCheck} />
      </button>
    </form>
  );
}
