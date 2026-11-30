// AnswersSheet — what the form receives (spec section 7, "Answers"). Owned by area 2 (Dossier).
// Rows under mono section labels: the form's label, the value, a mono source tag (PROFILE,
// LIBRARY, RESUME, YOU) and CHECK on a low-confidence answer. A row that needs the person holds
// the same field as the question card (deck/needs), sharing its draft; consents read TICKED or
// LEFT UNTICKED. An open question with no row of its own is listed under QUESTIONS.

import { useState } from "react";
import type { Answer, FillSection, Need, RowSource } from "../../host/gen";
import { cx } from "../../theme/parts";
import type { SheetProps } from "../contracts";
import type { DeckApp } from "../model";
import { failLine } from "../needs/drafts";
import { QuestionField, useAutomationQuestion } from "../needs/needs";
import { SheetHead } from "./sheet-parts";
import styles from "./answers.module.css";

const SECTION: Record<FillSection, string> = {
  documents: "DOCUMENTS",
  contact: "CONTACT",
  education: "EDUCATION",
  workHistory: "WORK HISTORY",
  eligibility: "ELIGIBILITY",
  logistics: "LOGISTICS",
  questions: "QUESTIONS",
  voluntarySelfId: "SELF ID",
  consents: "CONSENTS",
};

const SOURCE: Record<RowSource, string | null> = {
  identity: "PROFILE",
  profile: "PROFILE",
  draft: "RESUME",
  library: "LIBRARY",
  user: "YOU",
  none: null,
  answeredForYou: "FOR YOU",
};

const ORDER: FillSection[] = ["documents", "contact", "education", "workHistory", "eligibility", "logistics", "questions", "voluntarySelfId", "consents"];

const norm = (s: string) => s.trim().toLowerCase();

/** The open question a needs-you row asks, matched by the field's label or the question. */
function needFor(app: DeckApp, a: Answer): Need | undefined {
  const q = norm(a.question);
  return app.needs.find((n) => n.kind === "question" && (norm(n.prompt) === q || (n.fieldLabel !== null && norm(n.fieldLabel) === q)));
}

/** An open question already has its own needs-you row in the form's answers. */
export function matchesRow(app: DeckApp, fieldLabel: string | null, prompt: string): boolean {
  const keys = [fieldLabel, prompt].filter((k): k is string => !!k).map(norm);
  return app.answers.some((a) => a.confidence === "needs-you" && keys.includes(norm(a.question)));
}

/** A consent's value as the form holds it. */
export function ticked(value: string): boolean {
  return ["ticked", "agree", "agreed", "yes", "true", "checked"].includes(norm(value));
}

type Row = { key: string; label: string; answer: Answer | null; need: Need | null };

export function AnswersSheet({ app }: SheetProps) {
  const loose: Row[] = app.needs
    .filter((n) => n.kind === "question" && !matchesRow(app, n.fieldLabel, n.prompt))
    .map((n) => ({ key: `need-${n.id}`, label: n.fieldLabel ?? n.prompt, answer: null, need: n }));

  const groups = ORDER.map((section) => {
    const rows: Row[] = app.answers
      .filter((a) => a.section === section)
      .map((a, i) => ({
        key: `${section}-${i}-${a.question}`,
        label: a.question,
        answer: a,
        need: a.confidence === "needs-you" ? (needFor(app, a) ?? null) : null,
      }));
    return { section, rows: section === "questions" ? [...loose, ...rows] : rows };
  }).filter((g) => g.rows.length > 0);

  const waiting = groups.reduce((n, g) => n + g.rows.filter((r) => r.need || r.answer?.confidence === "needs-you").length, 0);
  const total = groups.reduce((n, g) => n + g.rows.length, 0);

  return (
    <div className={styles.root}>
      <SheetHead label="ANSWERS" count={total > 0 ? total : undefined}>
        {waiting > 0 && <span className={styles.waiting}>{waiting} NEEDS YOU</span>}
      </SheetHead>
      {groups.length === 0 ? (
        <p className={styles.empty}>NOT FILLED YET</p>
      ) : (
        groups.map((g) => (
          <section key={g.section} className={styles.group} aria-label={SECTION[g.section]}>
            <h4 className={styles.label}>{SECTION[g.section]}</h4>
            <ul className={styles.rows}>
              {g.rows.map((row) => (
                <AnswerRow key={row.key} app={app} row={row} consent={g.section === "consents"} />
              ))}
            </ul>
          </section>
        ))
      )}
    </div>
  );
}

function AnswerRow({ app, row, consent }: { app: DeckApp; row: Row; consent: boolean }) {
  const [error, setError] = useState<string | null>(null);
  const question = useAutomationQuestion(row.need);
  const a = row.answer;

  if (row.need) {
    return (
      <li className={styles.row} data-state="needs">
        <span className={styles.question}>
          <span className={styles.dot} aria-hidden="true" />
          {question?.prompt ?? row.label}
        </span>
        <QuestionField
          className={styles.field}
          appId={app.id}
          need={row.need}
          tone="paper"
          onFail={(e) => setError(failLine(e))}
        />
        {error && (
          <p className={styles.error} role="alert">
            {error}
          </p>
        )}
      </li>
    );
  }

  const source = a ? SOURCE[a.source] : null;
  const low = a?.confidence === "low";
  const open = a?.confidence === "needs-you";
  return (
    <li className={styles.row} data-state={open ? "open" : low ? "check" : undefined}>
      <span className={cx(styles.question, consent && styles.consentText)}>{row.label}</span>
      {consent && a ? (
        <span className={styles.consent} data-on={ticked(a.answer) || undefined}>
          <span className={styles.box} aria-hidden="true" />
          {ticked(a.answer) ? "TICKED" : "LEFT UNTICKED"}
        </span>
      ) : (
        <span className={cx(styles.value, !a?.answer && styles.blank)}>{a?.answer || "—"}</span>
      )}
      <span className={styles.tags}>
        {low && <span className={styles.check}>CHECK</span>}
        {open && <span className={styles.check}>NEEDS YOU</span>}
        {source && !open && <span className={styles.tag}>{source}</span>}
      </span>
    </li>
  );
}
