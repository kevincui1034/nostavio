// The review list (`import-simplify` §4): whatever the door, one list grouped `YOU`, `WORK`,
// `SKILLS`, `APPLICATIONS`, each with its count and `Confirm all` / `None`; rows by state
// (review-row.tsx); what is already held folded under `ALREADY HERE · n`; what had no home under
// `NOT IMPORTED · n` with the reason, never hidden. Nothing reaches the bank until `Add to my
// bank`. The foot (`n TO ADD · m CHANGES`) is drawn by the screen, sticky at its bottom.

import { useAutomationAgent } from "../host/actions-rules";
import { useState } from "react";
import type { AiGate, BankSnapshot, NoteBullet, ReviewGroup } from "../host/gen";
import { nowMs, useNow } from "../host/time";
import { useConfirmOnce } from "../theme/confirm";
import { cx, Icon } from "../theme/parts";
import { canDraft, draftsFor, draftsSkippedWord, GROUP_WORD, groupsOf, projectNamesOf, whereWords, type ReviewModel } from "./review";
import { ReviewRowView } from "./review-row";
import { decide, type HeldDraft } from "./session";
import styles from "./review-list.module.css";

const NONE: readonly NoteBullet[] = [];

function runningFor(h: HeldDraft | undefined, now: number): number {
  return h?.state === "running" ? Math.max(0, Math.round((Math.max(now, nowMs()) - h.at) / 1000)) : 0;
}

/** A held project's bullets still to confirm (where its drafts land). */
function proposedOf(bank: BankSnapshot | null, noteId: string | null): readonly NoteBullet[] {
  if (!bank || !noteId) return NONE;
  return bank.view.notes.find((n) => n.id === noteId)?.bullets.filter((b) => !b.confirmed) ?? NONE;
}

export function ReviewList({
  model,
  draftGate,
  held,
  bank,
}: {
  model: ReviewModel;
  draftGate: AiGate;
  held: Record<string, HeldDraft>;
  bank: BankSnapshot | null;
}) {
  const groups = groupsOf(model);
  const names = projectNamesOf(model);
  const drafting = Object.values(held).some((h) => h.state === "running");
  const now = useNow(1000, drafting);
  // The host still uses the legacy reader tag for fallback batches from any agent.
  const ai = model.base.readers.filter((r) => r.reader === "claude" || r.reader.startsWith("resume (")).length;

  return (
    <div className={styles.list}>
      <p className={styles.summary}>
        {model.base.sources.length} SOURCE{model.base.sources.length === 1 ? "" : "S"} · {ai === 0 ? "READ BY RULES · NO AI" : `${ai} READ WITH AI`}
      </p>
      {groups.map((g) => (
        <section key={g.group} className={styles.group} aria-labelledby={`review-${g.group}`}>
          <GroupHead group={g.group} shown={g.rows.length} selected={g.selected} model={model} draftGate={draftGate} />
          {g.rows.length === 0 && <p className={styles.quiet}>NOTHING NEW</p>}
          {g.rows.map((r) => (
            <ReviewRowView
              key={r.id}
              row={r}
              picks={model.picks[r.id]}
              edited={model.edited[r.id] === true}
              draft={model.draft[r.id]}
              sources={model.base.sources}
              projectNames={names}
              draftGate={draftGate}
              held={held[r.id]}
              proposed={r.heldId && canDraft(r) ? proposedOf(bank, r.heldId) : NONE}
              seconds={runningFor(held[r.id], now)}
            />
          ))}
          {g.same.length > 0 && <AlreadyHere rows={g.same} sources={model.base.sources} />}
        </section>
      ))}
      {model.base.notImported.length > 0 && (
        <section className={styles.group} aria-labelledby="review-not-imported">
          <div className={styles.head}>
            <h3 id="review-not-imported" className={styles.title}>
              NOT IMPORTED <span className={styles.count}>{model.base.notImported.length}</span>
            </h3>
            <span className={styles.note}>NO HOME FOR THESE · NEVER GUESSED</span>
          </div>
          <ul className={styles.skipped}>
            {model.base.notImported.map((s, i) => (
              <li key={i} className={styles.skip}>
                <span className={styles.skipWhat}>{s.what}</span>
                <span className={styles.skipWhy}>{s.why}</span>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}

function GroupHead({ group, shown, selected, model, draftGate }: { group: ReviewGroup; shown: number; selected: number; model: ReviewModel; draftGate: AiGate }) {
  const agent = useAutomationAgent("draftBullets");
  const skipped = group === "applications" ? draftsSkippedWord(model.base.draftsSkipped) : null;
  const confirm = useConfirmOnce<"all">();
  const projects = group === "work" ? model.rows.filter((r) => r.group === "work" && r.selected && canDraft(r)) : [];
  const auto = draftGate === "run";
  const pending = projects.filter((r) => !draftsFor(model, r, auto));
  const queueAll = () => decide({ type: "draft", ids: pending.map((r) => r.id), mark: "queued" });
  return (
    <div className={styles.head}>
      <h3 id={`review-${group}`} className={styles.title}>
        {GROUP_WORD[group]} <span className={styles.count}>{shown}</span>
        {shown > 0 && <span className={styles.picked}>{selected} TICKED</span>}
      </h3>
      {skipped && <span className={styles.note}>{skipped}</span>}
      {projects.length > 0 && draftGate !== "skip" && (
        <span className={styles.draftAll}>
          {pending.length === 0 ? (
            <span className={styles.note}>{auto ? "DRAFTS AFTER ADDING · AUTOMATIC" : "DRAFTS AFTER ADDING"}</span>
          ) : confirm.asking === "all" ? (
            <span className={styles.ask} {...confirm.group}>
              <span className={styles.askWord}>
                SEND {pending.length} FACT CARD{pending.length === 1 ? "" : "S"} TO {agent.toUpperCase()}?
              </span>
              <button
                type="button"
                className={styles.inkSmall}
                onClick={() => {
                  confirm.cancel();
                  queueAll();
                }}
              >
                Send
              </button>
              <button type="button" className={styles.text} {...confirm.safe("all")} onClick={confirm.cancel}>
                Not now
              </button>
            </span>
          ) : (
            <button type="button" className={styles.outlineSmall} {...confirm.trigger("all")} onClick={() => (draftGate === "ask" ? confirm.ask("all") : queueAll())}>
              Draft for all ticked
            </button>
          )}
        </span>
      )}
      {shown > 0 && (
        <span className={styles.bulk}>
          <button type="button" className={styles.text} onClick={() => decide({ type: "group", group, on: true })}>
            Confirm all
          </button>
          <button type="button" className={styles.text} onClick={() => decide({ type: "group", group, on: false })}>
            None
          </button>
        </span>
      )}
    </div>
  );
}

function AlreadyHere({ rows, sources }: { rows: ReviewModel["rows"]; sources: ReviewModel["base"]["sources"] }) {
  const [open, setOpen] = useState(false);
  return (
    <div className={styles.here}>
      <button type="button" className={styles.hereToggle} aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        <span>ALREADY HERE · {rows.length}</span>
        <Icon name="chevron" size={12} className={cx(styles.chev, open && styles.chevOpen)} />
      </button>
      {open && (
        <ul className={styles.hereList}>
          {rows.map((r) => (
            <li key={r.id} className={styles.hereRow}>
              <Icon name="check" size={11} />
              <span>{hereWord(r)}</span>
              <span className={styles.hereFrom}>{whereWords(r, sources).join(" · ")}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function hereWord(r: ReviewModel["rows"][number]): string {
  const it = r.item;
  switch (it.kind) {
    case "fact":
      return it.fact.value;
    case "entry":
      return it.entry.role ? `${it.entry.name} · ${it.entry.role}` : it.entry.name;
    case "skill":
      return it.skill.name;
    case "application":
      return `${it.application.company} · ${it.application.role}`;
    case "answer":
      return it.answer.question;
    case "coverPoint":
    case "voice":
      return it.text;
  }
}
