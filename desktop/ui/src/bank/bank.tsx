// The Bank, "the file" (design spec section 8): the dossier's two-column stage over the blurred
// chart, under the stage's `FIG. 04 · THE FILE`. Left: the person's name in the serif italic (`Your file` while
// empty), the counts line, and the résumé stub with `Bring your work in` (`#/import`). Right: the
// pile with five sheets (round 5): YOU (profile and form answers), WORK (jobs, projects and the
// sources strip), SKILLS, ANSWERS, TEMPLATE, its front sheet synced to the route
// (`#/bank/<sheet>`; the old names `profile`, `forms`, `experience`, `sources` redirect). Every
// sheet has its loading, empty and failed state; on another PC what that PC alone can do says
// `ON THAT PC ONLY`.

import type { ReactNode } from "react";
import { flag } from "../host/boot";
import { useBank, useConn, useSettings } from "../host/store";
import { useNow } from "../host/time";
import { Pile } from "../deck/pile/pile";
import { BANK_SHEETS, bankSheetOf, navigate, type BankSheet } from "../shell/router";
import { Stage } from "../shell/stage";
import { AnswersSheet } from "./answers";
import type { BankViewProps } from "./contracts";
import { WorkSheet } from "./experience";
import { counts, countsLine } from "./model";
import { SheetFailed, SheetHead, SheetLoading } from "./parts";
import { SkillsSheet } from "./skills";
import { ResumeStub } from "./stub";
import { TemplateSheet } from "./template";
import { YouSheet } from "./you";
import styles from "./bank.module.css";

const LABEL: Record<BankSheet, string> = {
  you: "YOU",
  work: "WORK",
  skills: "SKILLS",
  answers: "ANSWERS",
  template: "TEMPLATE",
};

/** `?bank=<sheet>`: the first sheet (old names redirect too). */
const FIRST: BankSheet = bankSheetOf(flag("bank")) ?? "you";

export function BankView({ sheet }: BankViewProps) {
  const bank = useBank();
  const settings = useSettings();
  const { host } = useConn();
  const remote = host.kind === "remote";
  // Sync ages (`SYNCED 3D AGO`) only need the minute.
  const now = useNow(60_000);
  const front: BankSheet = bankSheetOf(sheet) ?? FIRST;
  const snap = bank.status === "ready" ? bank.value : null;
  const c = counts(snap);
  const name = snap?.view.identity.name.trim() ?? "";

  const node = (id: BankSheet): ReactNode => {
    if (bank.status === "loading") {
      return (
        <div>
          <SheetHead label={LABEL[id]} />
          <SheetLoading />
        </div>
      );
    }
    if (bank.status === "failed") {
      return (
        <div>
          <SheetHead label={LABEL[id]} />
          <SheetFailed error={bank.error} />
        </div>
      );
    }
    const s = bank.value;
    switch (id) {
      case "you":
        return <YouSheet view={s.view} />;
      case "work":
        return <WorkSheet snap={s} remote={remote} now={now} />;
      case "skills":
        return <SkillsSheet view={s.view} />;
      case "answers":
        return <AnswersSheet library={s.view.library} />;
      case "template":
        return <TemplateSheet settings={settings.status === "ready" ? settings.value : null} versions={s.versions.length} remote={remote} />;
    }
  };

  const count = (id: BankSheet): number | undefined => {
    if (!snap) return undefined;
    if (id === "skills") return c.skills;
    if (id === "answers") return c.answers;
    return undefined;
  };

  const sheets = BANK_SHEETS.map((id) => {
    const n = count(id);
    return { id, label: LABEL[id], ...(n !== undefined ? { count: n } : {}), node: node(id) };
  });

  return (
    <Stage fig="04" figLabel="THE FILE" layout="two-column">
      <div className={styles.left}>
        <h2 className={styles.name} data-empty={!name || undefined}>
          {name || "Your file"}
        </h2>
        {bank.status === "ready" && <p className={styles.counts}>{countsLine(c)}</p>}
        {bank.status === "loading" && <p className={styles.counts}>LOADING</p>}
        {bank.status === "failed" && <p className={styles.counts}>THE FILE IS UNAVAILABLE</p>}
        <ResumeStub imports={snap?.view.resumeImports ?? []} />
      </div>
      <div className={styles.right}>
        <Pile
          sheets={sheets}
          front={front}
          onFront={(id) => navigate({ view: "bank", sheet: id as BankSheet }, "replace")}
          label="The file"
        />
      </div>
    </Stage>
  );
}
