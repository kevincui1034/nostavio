// One row of the review list: the tick (space ticks; Enter edits the row's value; the arrow keys
// move between rows), the state word, the value (every value editable in place before anything
// is applied), where it was read, and by state: the new bullets of an `ADDS` row (each tickable
// and editable), the two values of a `CONFLICT` side by side, a project's fact card and its
// `Draft bullets`. Memoised: a tick redraws its own row only.

import { memo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import type { AiGate, ImportSource, NoteBullet, ReviewRow } from "../host/gen";
import { useAutomationAgent } from "../host/actions-rules";
import { navigate } from "../shell/router";
import { useConfirmOnce } from "../theme/confirm";
import { cx, Icon, LongCall, Tag } from "../theme/parts";
import { boldRuns } from "../bank/model";
import { datesLine, stackChips, yoursLine } from "./projects";
import { fieldWord, isProposed, canDraft, keptAsProposed, newBulletIndexes, otherAdds, seenWords, whereWords, type DraftMark } from "./review";
import { decide, draftHeld, type HeldDraft } from "./session";
import styles from "./review-row.module.css";

export type RowProps = {
  row: ReviewRow;
  picks: readonly boolean[] | undefined;
  edited: boolean;
  draft: DraftMark | undefined;
  sources: readonly ImportSource[];
  projectNames: ReadonlySet<string>;
  /** `Draft bullets`' gate (skip: absent). */
  draftGate: AiGate;
  held: HeldDraft | undefined;
  /** A held project's bullets still to confirm (the drafts land there). */
  proposed: readonly NoteBullet[];
  seconds: number;
};

const STATE_WORD: Record<ReviewRow["state"], string> = { new: "NEW", adds: "ADDS", same: "HERE", conflict: "CONFLICT" };
const STATE_TONE: Record<ReviewRow["state"], "ink" | "cobalt" | "plain" | "citron"> = { new: "ink", adds: "cobalt", same: "plain", conflict: "citron" };

/** Move focus to the next or previous row's tick. */
function moveFocus(from: HTMLElement, step: number): void {
  const ticks = Array.from(document.querySelectorAll<HTMLElement>("[data-review-tick]"));
  const at = ticks.indexOf(from);
  const next = ticks[at + step];
  if (next) {
    next.focus({ preventScroll: true });
    next.scrollIntoView({ block: "nearest" });
  }
}

/** `**bold**` runs as the bank draws them. */
function Bold({ text }: { text: string }) {
  return (
    <>
      {boldRuns(text).map((r, i) => (r.bold ? <strong key={i}>{r.text}</strong> : <span key={i}>{r.text}</span>))}
    </>
  );
}

/* ------------------------------------------------------------------ */
/* An editable value                                                   */
/* ------------------------------------------------------------------ */

function Editable({
  value,
  label,
  editing,
  onEdit,
  onDone,
  multiline = false,
  className,
  placeholder = "NOT SET",
  rich = false,
}: {
  value: string;
  label: string;
  editing: boolean;
  onEdit: () => void;
  /** `byKey`: Enter or Escape (focus goes back to the row), not a click elsewhere. */
  onDone: (next: string | null, byKey: boolean) => void;
  multiline?: boolean;
  className?: string;
  placeholder?: string;
  /** Draw `**bold**` runs at rest (bullets). */
  rich?: boolean;
}) {
  const [draft, setDraft] = useState(value);
  const [was, setWas] = useState(editing);
  if (was !== editing) {
    setWas(editing);
    if (editing) setDraft(value);
  }
  const keys = (e: KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onDone(null, true);
    } else if (e.key === "Enter" && !(multiline && e.shiftKey)) {
      e.preventDefault();
      onDone(draft.trim() && draft.trim() !== value ? draft : null, true);
    }
  };
  if (editing) {
    return multiline ? (
      <textarea
        className={cx(styles.input, styles.area, className)}
        aria-label={label}
        value={draft}
        rows={Math.min(5, Math.max(2, Math.ceil(draft.length / 70)))}
        autoFocus
        onFocus={(e) => {
          const end = e.currentTarget.value.length;
          e.currentTarget.setSelectionRange(end, end);
          e.currentTarget.scrollIntoView({ block: "nearest" });
        }}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={keys}
        onBlur={() => onDone(draft.trim() && draft.trim() !== value ? draft : null, false)}
      />
    ) : (
      <input
        className={cx(styles.input, className)}
        aria-label={label}
        value={draft}
        autoFocus
        spellCheck={false}
        onFocus={(e) => e.currentTarget.scrollIntoView({ block: "nearest" })}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={keys}
        onBlur={() => onDone(draft.trim() && draft.trim() !== value ? draft : null, false)}
      />
    );
  }
  return (
    <button type="button" className={cx(styles.value, className)} aria-label={`${label}: ${value || "not set"}. Edit`} onClick={onEdit}>
      {value ? rich ? <Bold text={value} /> : value : <span className={styles.unset}>{placeholder}</span>}
    </button>
  );
}

/* ------------------------------------------------------------------ */
/* The row                                                             */
/* ------------------------------------------------------------------ */

export const ReviewRowView = memo(function ReviewRowView(p: RowProps) {
  const { row } = p;
  const [editing, setEditing] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  const tick = useRef<HTMLButtonElement>(null);
  const item = row.item;
  const primary = item.kind === "fact" ? "value" : item.kind === "entry" ? "name" : item.kind === "skill" ? "name" : item.kind === "application" ? "company" : item.kind === "answer" ? "answer" : "text";
  const field = (name: string) => ({
    editing: editing === name,
    onEdit: () => setEditing(name),
    onDone: (next: string | null, byKey: boolean) => {
      setEditing(null);
      if (next !== null) decide({ type: "edit", id: row.id, field: name, value: next });
      if (byKey) tick.current?.focus();
    },
  });
  const label = rowLabel(row);
  const fresh = newBulletIndexes(row);
  const extra = row.state === "adds" ? otherAdds(row) : [];
  const where = item.kind === "skill" ? `SEEN IN ${seenWords(item.skill.seenIn, p.projectNames) || row.sources.join(", ")}` : whereWords(row, p.sources).join(" · ");

  const onTickKey = (e: KeyboardEvent<HTMLButtonElement>) => {
    if (e.key === "Enter") {
      e.preventDefault();
      setEditing(primary);
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      moveFocus(e.currentTarget, e.key === "ArrowDown" ? 1 : -1);
    }
  };

  if (row.under && item.kind === "entry") {
    return (
      <section className={styles.notes} aria-label={`Working notes for ${item.entry.name}`}>
        <h4 className={styles.where}>FROM YOUR NOTES · NOT RESUME-READY</h4>
        <p>Tick the ones worth keeping. They stay proposals until you confirm them in the bank.</p>
        <ul className={styles.bulletList}>
          {item.entry.bullets.map((b, i) => (
            <li key={i} className={styles.bullet}>
              <button type="button" role="checkbox" aria-label={`Take this bullet: ${b.text}`} aria-checked={!!p.picks?.[i]} className={styles.tickSmall} onClick={() => decide({ type: "tickBullet", id: row.id, index: i })}>
                {p.picks?.[i] && <Icon name="check" size={10} />}
              </button>
              <span><Bold text={b.text} /></span>
            </li>
          ))}
        </ul>
      </section>
    );
  }
  return (
    <div className={styles.row} data-state={row.state} data-selected={row.selected || undefined}>
      <button
        type="button"
        disabled={row.state === "same"}
        ref={tick}
        role="checkbox"
        aria-checked={row.selected}
        aria-label={`${row.state === "conflict" ? "Take" : "Add"} ${label}`}
        className={styles.tick}
        data-review-tick=""
        onClick={() => decide({ type: "tick", id: row.id })}
        onKeyDown={onTickKey}
      >
        {row.selected && <Icon name="check" size={12} />}
      </button>
      <div className={styles.body}>
        <div className={styles.top}>
          <Tag tone={STATE_TONE[row.state]} className={styles.state}>
            {STATE_WORD[row.state]}
          </Tag>
          <Main row={row} field={field} />
          {p.edited && <span className={styles.edited}>EDITED</span>}
          {row.sensitive && <Tag tone="citron">{row.selected ? "SENSITIVE" : "SENSITIVE · TICK TO IMPORT"}</Tag>}
          {item.kind === "skill" && isProposed(row) && <span className={styles.where}>NOT A SKILL WE KNOW · TICK TO ADD</span>}
          {keptAsProposed(row) && <span className={styles.edited}>KEPT AS PROPOSED</span>}
        </div>
        <Sub row={row} field={field} />
        <p className={styles.where}>{where}</p>

        {item.kind === "entry" && (fresh.length > 0 || extra.length > 0) && (
          <div className={styles.bullets}>
            <button type="button" className={styles.expand} aria-expanded={open} onClick={() => setOpen((o) => !o)}>
              <span>{bulletWord(row, fresh.length, p.picks)}</span>
              <Icon name="chevron" size={12} className={cx(styles.chev, open && styles.chevOpen)} />
            </button>
            {open && (
              <ul className={styles.bulletList}>
                {fresh.map((i) => {
                  const b = item.entry.bullets[i];
                  const on = p.picks?.[i] ?? true;
                  return (
                    <li key={i} className={styles.bullet} data-off={!on || undefined}>
                      <button type="button" role="checkbox" aria-checked={on} aria-label={`Take this bullet: ${b.text}`} className={styles.tickSmall} onClick={() => decide({ type: "tickBullet", id: row.id, index: i })}>
                        {on && <Icon name="check" size={10} />}
                      </button>
                      <Editable
                        value={b.text}
                        label="Bullet"
                        multiline
                        rich
                        editing={editing === `bullet:${i}`}
                        onEdit={() => setEditing(`bullet:${i}`)}
                        onDone={(next, byKey) => {
                          setEditing(null);
                          if (next !== null) decide({ type: "editBullet", id: row.id, index: i, value: next });
                          if (byKey) tick.current?.focus();
                        }}
                        className={styles.bulletText}
                      />
                    </li>
                  );
                })}
                {extra.map((a) => (
                  <li key={a} className={styles.bullet}>
                    <span className={styles.addWord}>+ {a}</span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}

        {row.state === "conflict" && <Conflicts row={row} where={whereWords(row, p.sources)[0] ?? "FOUND"} />}

        {item.kind === "entry" && item.entry.facts && <FactCardLine row={row} />}
        {canDraft(row) && p.draftGate !== "skip" && <Draft {...p} />}
      </div>
    </div>
  );
});

function rowLabel(row: ReviewRow): string {
  const it = row.item;
  switch (it.kind) {
    case "fact":
      return `${fieldWord(it.fact.field).toLowerCase()} ${it.fact.value}`;
    case "entry":
      return it.entry.name;
    case "skill":
      return it.skill.name;
    case "application":
      return `${it.application.company}, ${it.application.role}`;
    case "answer":
      return it.answer.question;
    case "coverPoint":
      return "cover point";
    case "voice":
      return "voice";
  }
}

function bulletWord(row: ReviewRow, fresh: number, picks: readonly boolean[] | undefined): string {
  const idx = newBulletIndexes(row);
  const on = idx.filter((i) => picks?.[i] ?? true).length;
  if (row.state === "new") return on === fresh ? `${fresh} BULLET${fresh === 1 ? "" : "S"}` : `${on} OF ${fresh} BULLETS`;
  const others = otherAdds(row).length;
  const base = fresh > 0 ? (on === fresh ? `+${fresh} BULLET${fresh === 1 ? "" : "S"}` : `+${on} OF ${fresh} BULLETS`) : "";
  return [base, others > 0 ? `+${others} MORE` : ""].filter(Boolean).join(" · ");
}

type Field = (name: string) => { editing: boolean; onEdit: () => void; onDone: (next: string | null, byKey: boolean) => void };

function Main({ row, field }: { row: ReviewRow; field: Field }) {
  const it = row.item;
  switch (it.kind) {
    case "fact":
      return (
        <span className={styles.main}>
          <span className={styles.fieldWord}>{fieldWord(it.fact.field)}</span>
          <Editable value={it.fact.value} label={fieldWord(it.fact.field).toLowerCase()} {...field("value")} className={styles.strong} />
        </span>
      );
    case "entry":
      return (
        <span className={styles.main}>
          <span className={styles.fieldWord}>{it.entry.kind === "education" ? "SCHOOL" : it.entry.kind.toUpperCase()}</span>
          <Editable value={it.entry.name} label="Name" {...field("name")} className={styles.strong} />
        </span>
      );
    case "skill":
      return (
        <span className={styles.main}>
          <Editable value={it.skill.name} label="Skill" {...field("name")} className={styles.strong} />
          {it.skill.category && <span className={styles.fieldWord}>{it.skill.category.toUpperCase()}</span>}
        </span>
      );
    case "application":
      return (
        <span className={styles.main}>
          <Editable value={it.application.company} label="Company" {...field("company")} className={styles.strong} />
        </span>
      );
    case "answer":
      return (
        <span className={styles.main}>
          <span className={styles.fieldWord}>ANSWER</span>
          <span className={styles.question}>{it.answer.question}</span>
        </span>
      );
    case "coverPoint":
    case "voice":
      return (
        <span className={styles.main}>
          <span className={styles.fieldWord}>{it.kind === "voice" ? "VOICE" : "COVER POINT"}</span>
        </span>
      );
  }
}

/** The row's second line: a job's role, dates and place; an application's role, date, status. */
function Sub({ row, field }: { row: ReviewRow; field: Field }) {
  const it = row.item;
  const parts: ReactNode[] = [];
  if (it.kind === "entry") {
    const e = it.entry;
    if (e.kind !== "project") parts.push(<Editable key="role" value={e.role} label={e.kind === "education" ? "Degree" : "Title"} placeholder="NO TITLE" {...field("role")} />);
    else parts.push(<Editable key="summary" value={e.summary} label="One line" placeholder="NO LINE" {...field("summary")} />);
    parts.push(<Editable key="dates" value={e.dates} label="Dates" placeholder="NO DATES" {...field("dates")} />);
    if (e.location || e.kind === "job") parts.push(<Editable key="loc" value={e.location} label="Place" placeholder="NO PLACE" {...field("location")} />);
  } else if (it.kind === "application") {
    const a = it.application;
    parts.push(<Editable key="role" value={a.role} label="Role" placeholder="NO ROLE" {...field("role")} />);
    parts.push(<Editable key="date" value={a.date ?? ""} label="Date applied" placeholder="NO DATE" {...field("date")} />);
    parts.push(<Editable key="status" value={a.status} label="Status" placeholder="NO STATUS" {...field("status")} />);
  } else if (it.kind === "answer") {
    parts.push(<Editable key="answer" value={it.answer.answer} label="Answer" multiline {...field("answer")} className={styles.long} />);
  } else if (it.kind === "coverPoint" || it.kind === "voice") {
    parts.push(<Editable key="text" value={it.text} label={it.kind === "voice" ? "Voice" : "Cover point"} multiline {...field("text")} className={styles.long} />);
  }
  if (parts.length === 0) return null;
  return <div className={styles.sub}>{parts}</div>;
}

function Conflicts({ row, where }: { row: ReviewRow; where: string }) {
  return (
    <div className={styles.conflicts}>
      {row.conflicts.map((c) => (
        <div key={c.field} className={styles.conflict} role="radiogroup" aria-label={`Which ${fieldWord(c.field).toLowerCase()}`}>
          <span className={styles.conflictField}>{fieldWord(c.field)}</span>
          <button type="button" role="radio" aria-checked={!c.takeFound} className={styles.choice} onClick={() => decide({ type: "choose", id: row.id, field: c.field, takeFound: false })}>
            <span className={styles.choiceWord}>YOURS · KEEP</span>
            <span className={styles.choiceValue}>{c.held}</span>
          </button>
          <button type="button" role="radio" aria-checked={c.takeFound} className={styles.choice} onClick={() => decide({ type: "choose", id: row.id, field: c.field, takeFound: true })}>
            <span className={styles.choiceWord}>FOUND · {where}</span>
            <span className={styles.choiceValue}>{c.found}</span>
          </button>
        </div>
      ))}
    </div>
  );
}

function FactCardLine({ row }: { row: ReviewRow }) {
  if (row.item.kind !== "entry" || !row.item.entry.facts) return null;
  const e = row.item.entry;
  const f = e.facts;
  const dates = datesLine(f);
  const yours = yoursLine(f);
  return (
    <div className={styles.card} aria-label="Fact card">
      <span className={styles.chips}>
        {stackChips(e, 8).map((c) => (
          <span key={c} className={styles.chip}>
            {c}
          </span>
        ))}
      </span>
      <span className={styles.cardFacts}>
        {[dates, yours, f && f.files > 0 ? `${f.files} FILES · ${f.lines.toLocaleString("en-US")} LINES` : ""].filter(Boolean).join(" · ")}
      </span>
    </div>
  );
}

/** `Draft bullets`: now for a project the bank holds; after adding for a new one. */
function Draft(p: RowProps) {
  const agent = useAutomationAgent("draftBullets");
  const { row } = p;
  const confirm = useConfirmOnce<"draft">();
  const auto = p.draftGate === "run";
  const queued = p.draft === "queued" || (auto && p.draft !== "off");
  const held = row.heldId;

  const act = (asked: boolean) => {
    if (held) void draftHeld(row.id, held, p.proposed.length, asked);
    else decide({ type: "draft", ids: [row.id], mark: queued ? "off" : "queued" });
  };

  if (held && p.held?.state === "running") {
    return (
      <div className={styles.draft}>
        <LongCall word="DRAFTING" seconds={p.seconds} />
      </div>
    );
  }

  return (
    <div className={styles.draft}>
      {held && p.proposed.length > 0 && (
        <ul className={styles.drafts} aria-label="Proposed bullets">
          {p.proposed.map((b) => (
            <li key={b.id} className={styles.drafted}>
              <Tag tone="citron">VERIFY</Tag>
              <span>
                <Bold text={b.text.replace(/\s*\(verify\)\s*$/i, "")} />
              </span>
            </li>
          ))}
        </ul>
      )}
      {held && p.held?.state === "failed" && <p className={styles.draftWhy}>{p.held.reason}</p>}
      <div className={styles.draftRow}>
        {confirm.asking === "draft" ? (
          <span className={styles.ask} {...confirm.group}>
            <span className={styles.askWord}>SEND ITS FACT CARD TO {agent.toUpperCase()}?</span>
            <button
              type="button"
              className={styles.inkSmall}
              onClick={() => {
                confirm.cancel();
                act(true);
              }}
            >
              Send
            </button>
            <button type="button" className={styles.textSmall} {...confirm.safe("draft")} onClick={confirm.cancel}>
              Not now
            </button>
          </span>
        ) : !held && queued ? (
          <>
            <span className={styles.queued}>DRAFTS AFTER ADDING · VERIFY</span>
            <button type="button" className={styles.textSmall} onClick={() => decide({ type: "draft", ids: [row.id], mark: "off" })}>
              {auto ? "Not this one" : "Undo"}
            </button>
          </>
        ) : (
          <>
            <button type="button" className={styles.outlineSmall} {...confirm.trigger("draft")} onClick={() => (p.draftGate === "ask" ? confirm.ask("draft") : act(false))}>
              {held && p.proposed.length > 0 ? "Draft more" : "Draft bullets"}
            </button>
            <span className={styles.queued}>{held ? (p.proposed.length > 0 ? "CONFIRM THEM IN WORK" : "THREE OR FOUR · FROM ITS FACT CARD") : "FROM ITS FACT CARD · AFTER ADDING"}</span>
            {held && p.proposed.length > 0 && (
              <button type="button" className={styles.textSmall} onClick={() => navigate({ view: "bank", sheet: "work" })}>
                Open WORK
              </button>
            )}
          </>
        )}
      </div>
    </div>
  );
}
