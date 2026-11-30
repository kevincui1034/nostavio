// Bank › WORK (round 5: Experience with Sources folded in as the `SOURCES` strip at the top,
// sources.tsx; a found project shows its fact chips: the stack and where it was read).
// Round 4 (D14 and D6): jobs, then projects, each with `Add a job` / `Add a
// project` (a small inline form). Every entry lists every bullet it holds, each with a quiet
// origin tag (`RESUME · file`, `REPO`, `YOURS`): the first five, then `SHOW ALL n`. Proposed
// bullets sit in a citron-edged block with `Confirm` and `Remove` each and `Confirm all`; they
// are never used until confirmed. Click a bullet to edit it (it becomes `YOURS`), `×` removes
// one (asks once), `Add a bullet` opens a growing box. The meta line (role, dates, place, link)
// edits in place. Each entry shows the save mark; a refused save keeps the text, `NOT SAVED`.

import { useEffect, useReducer, useRef, useState } from "react";
import { confirmBullets, removeBullet, updateBank } from "../host/actions";
import type { BankSnapshot, Identity, NoteKind, ProjectNote, WorkspaceView } from "../host/gen";
import { asHostError } from "../host/transport";
import { FAILED_MS, SAVED_MS } from "../theme/marks";
import { Icon, SaveMark, Tag } from "../theme/parts";
import {
  ENTRY_UI,
  FIRST_BULLETS,
  entryReducer,
  addEntryCalls,
  experienceOf,
  keptOf,
  proposedOf,
  shownBullets,
  withBulletAdded,
  withBulletChecked,
  withBulletEdited,
  withExperience,
  type EntryValue,
  type EntryWork,
} from "./experience.logic";
import { AddEntry, BulletRow, GrowBox, InlineField } from "./experience-parts";
import { factChips } from "./model";
import { SourcesStrip } from "./sources";
import { InkButton, Mono, SectionLabel, SheetEmpty, SheetHead, TextButton } from "./parts";
import styles from "./experience.module.css";

export { Bold } from "./experience-parts";

export function WorkSheet({ snap, remote, now }: { snap: BankSnapshot; remote: boolean; now: number }) {
  const view = snap.view;
  const jobs = view.notes.filter((n) => n.kind === "job");
  const projects = view.notes.filter((n) => n.kind === "project");
  const kept = view.notes.reduce((n, note) => n + keptOf(note).length, 0);
  const toConfirm = view.notes.reduce((n, note) => n + proposedOf(note).length, 0);
  const [adding, setAdding] = useState<NoteKind | null>(null);

  return (
    <div className={styles.sheet}>
      <SheetHead label="WORK">
        <Mono tone="muted">
          {kept} {kept === 1 ? "BULLET" : "BULLETS"}
          {toConfirm > 0 ? ` · ${toConfirm} TO CONFIRM` : ""}
        </Mono>
      </SheetHead>

      <SourcesStrip snap={snap} remote={remote} now={now} />

      {view.notes.length === 0 && adding === null && <SheetEmpty title="NOTHING YET" line="Bring your work in, or add it." />}

      <Group kind="job" title="Jobs" notes={jobs} view={view} adding={adding === "job"} onAdding={(on) => setAdding(on ? "job" : null)} />
      <Group kind="project" title="Projects" notes={projects} view={view} adding={adding === "project"} onAdding={(on) => setAdding(on ? "project" : null)} />
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* A group: its label, `Add a …`, its entries                         */
/* ------------------------------------------------------------------ */

function Group({ kind, title, notes, view, adding, onAdding }: { kind: NoteKind; title: string; notes: ProjectNote[]; view: WorkspaceView; adding: boolean; onAdding: (on: boolean) => void }) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const [fresh, setFresh] = useState<string | null>(null);

  const save = async (v: EntryValue) => {
    setBusy(true);
    setFailed(null);
    const { note, identity, undo } = addEntryCalls(v, view.identity, view.notes.map((n) => n.id));
    try {
      await updateBank({ kind: "upsertNote", note });
      // A job's place lives on the profile's experience list: the two go together. If the line
      // is refused, the note goes back out (a job is never in the bank without its line).
      if (identity) {
        try {
          await updateBank({ kind: "identity", identity });
        } catch (e) {
          if (undo) await updateBank({ kind: "removeNote", noteId: undo }).catch(() => undefined);
          throw e;
        }
      }
      setFresh(note.id);
      onAdding(false);
    } catch (e) {
      setFailed(asHostError(e).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <SectionLabel
        aside={
          !adding && (
            <button type="button" className={styles.addEntry} onClick={() => onAdding(true)}>
              <Icon name="plus" size={11} />
              {kind === "job" ? "Add a job" : "Add a project"}
            </button>
          )
        }
      >
        {title}
      </SectionLabel>
      {adding && (
        <AddEntry
          kind={kind}
          notes={view.notes}
          busy={busy}
          failed={failed}
          onSave={(v) => void save(v)}
          onCancel={() => {
            setFailed(null);
            onAdding(false);
          }}
        />
      )}
      {notes.length === 0 && !adding && <p className={styles.none}>{kind === "job" ? "NO JOBS YET" : "NO PROJECTS YET"}</p>}
      {notes.map((note) => (
        <Entry key={note.id} note={note} identity={view.identity} fresh={fresh === note.id} />
      ))}
    </>
  );
}

/* ------------------------------------------------------------------ */
/* One job or project                                                 */
/* ------------------------------------------------------------------ */

function Entry({ note, identity, fresh }: { note: ProjectNote; identity: Identity; fresh: boolean }) {
  const [ui, dispatch] = useReducer(entryReducer, ENTRY_UI);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const ref = useRef<HTMLElement>(null);
  useEffect(() => {
    if (fresh) ref.current?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [fresh]);

  const kept = keptOf(note);
  const proposed = proposedOf(note);
  const { shown, hidden } = shownBullets(kept, ui.showAll);
  const job = note.kind === "job";
  const place = job ? (experienceOf(identity, note)?.location ?? "") : "";

  /** Run one save for this entry: the mark, or the host's reason (and what was typed stays). */
  const run = async (work: EntryWork, save: () => Promise<unknown>): Promise<boolean> => {
    dispatch({ type: "saving" });
    window.clearTimeout(timer.current);
    try {
      await save();
      dispatch({ type: "saved", work });
      timer.current = window.setTimeout(() => dispatch({ type: "settle" }), SAVED_MS);
      return true;
    } catch (e) {
      dispatch({ type: "failed", work, reason: asHostError(e).message });
      timer.current = window.setTimeout(() => dispatch({ type: "settle" }), FAILED_MS);
      return false;
    }
  };
  const upsert = (next: ProjectNote) => updateBank({ kind: "upsertNote", note: next });
  const refuse = (work: EntryWork, reason: string) => {
    dispatch({ type: "failed", work, reason });
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => dispatch({ type: "settle" }), FAILED_MS);
  };

  const addBullet = () => {
    const text = ui.adding ?? "";
    if (!text.trim()) return;
    const next = withBulletAdded(note, text);
    if (!next) return refuse("add", "That bullet is already there");
    void run("add", () => upsert(next));
  };
  const saveEdit = () => {
    if (!ui.editing) return;
    const cur = note.bullets.find((b) => b.id === ui.editing?.id);
    if (cur && ui.editing.draft.trim() === cur.text.trim()) return dispatch({ type: "editCancel" });
    if (!ui.editing.draft.trim()) return refuse("edit", "A bullet needs some text");
    const next = withBulletEdited(note, ui.editing.id, ui.editing.draft);
    if (!next) return refuse("edit", "That bullet is already there");
    void run("edit", () => upsert(next));
  };
  /** A meta field: role, dates, link on the note; a job's place (and the same facts) on the profile. */
  const saveField = (patch: Partial<Pick<ProjectNote, "role" | "dates" | "link" | "summary">> & { location?: string }) =>
    run("fields", async () => {
      const { location, ...onNote } = patch;
      const next = { ...note, ...onNote };
      if (Object.keys(onNote).length > 0) await upsert(next);
      if (job) {
        const exp = { ...(onNote.role !== undefined ? { title: onNote.role } : {}), ...(onNote.dates !== undefined ? { dates: onNote.dates } : {}), ...(onNote.link !== undefined ? { link: onNote.link } : {}), ...(location !== undefined ? { location } : {}) };
        await updateBank({ kind: "identity", identity: withExperience(identity, next, exp) });
      }
    });

  const rowProps = (id: string, isProposed: boolean) => ({
    editing: ui.editing?.id === id ? ui.editing.draft : null,
    asking: ui.asking === id,
    busy: ui.busy,
    proposed: isProposed,
    onEdit: () => dispatch({ type: "edit", id, text: note.bullets.find((b) => b.id === id)?.text ?? "" }),
    onDraft: (text: string) => dispatch({ type: "editDraft", text }),
    onSave: saveEdit,
    onCancel: () => dispatch({ type: "editCancel" }),
    onAsk: () => dispatch({ type: "ask", id }),
    onKeep: () => dispatch({ type: "askCancel" }),
    onRemove: () => void run("remove", () => removeBullet(note.id, id)),
  });

  return (
    <article ref={ref} className={styles.block} data-fresh={fresh || undefined} aria-label={note.name}>
      <header className={styles.blockHead}>
        <h4 className={styles.heading}>{note.name}</h4>
        <span className={styles.markSlot} aria-live="polite">
          {ui.mark && <SaveMark state={ui.mark.state} />}
        </span>
      </header>
      {ui.mark?.state === "failed" && (
        <p className={styles.reason} role="alert">
          {ui.mark.reason}
        </p>
      )}

      <p className={styles.meta}>
        {job ? (
          <InlineField value={note.role} label="Role" empty="+ ROLE" onSave={(role) => saveField({ role })} />
        ) : (
          <InlineField value={note.summary} label="About" empty="+ ABOUT" onSave={(summary) => saveField({ summary })} />
        )}
        <Dot />
        <InlineField value={note.dates} label="Dates" empty="+ DATES" onSave={(dates) => saveField({ dates })} />
        {job && (
          <>
            <Dot />
            <InlineField value={place} label="Place" empty="+ PLACE" onSave={(location) => saveField({ location })} />
          </>
        )}
        <Dot />
        <InlineField value={note.link} label="Link" empty="+ LINK" onSave={(link) => saveField({ link })} />
      </p>

      {!job && <FactChips note={note} />}

      {proposed.length > 0 && (
        <section className={styles.proposed} aria-label={`To confirm in ${note.name}`}>
          <header className={styles.proposedHead}>
            <Tag tone="citron">TO CONFIRM</Tag>
            <span className={styles.proposedCount}>{proposed.length}</span>
            <Mono tone="muted" className={styles.proposedNote}>
              NOT USED UNTIL CONFIRMED
            </Mono>
            {proposed.length > 1 && (
              <InkButton icon="check" disabled={ui.busy} onClick={() => void run("confirm", () => confirmBullets(note.id, []))}>
                Confirm all
              </InkButton>
            )}
          </header>
          <ul className={styles.bullets}>
            {proposed.map((b) => (
              <BulletRow key={b.id} bullet={b} {...rowProps(b.id, true)} onConfirm={() => void run("confirm", () => confirmBullets(note.id, [b.id]))} />
            ))}
          </ul>
        </section>
      )}

      {kept.length > 0 && (
        <ul className={styles.bullets}>
          {shown.map((b) => (
            <BulletRow key={b.id} bullet={b} {...rowProps(b.id, false)} onChecked={() => void run("edit", () => upsert(withBulletChecked(note, b.id)))} />
          ))}
        </ul>
      )}
      {note.bullets.length === 0 && ui.adding === null && <Mono tone="muted">NO BULLETS YET</Mono>}

      <div className={styles.foot}>
        {hidden > 0 && (
          <button type="button" className={styles.more} onClick={() => dispatch({ type: "showAll", on: true })}>
            SHOW ALL {kept.length}
          </button>
        )}
        {ui.showAll && kept.length > FIRST_BULLETS && (
          <button type="button" className={styles.more} onClick={() => dispatch({ type: "showAll", on: false })}>
            SHOW FEWER
          </button>
        )}
        {ui.adding === null && (
          <TextButton className={styles.addBullet} onClick={() => dispatch({ type: "add" })}>
            + Add a bullet
          </TextButton>
        )}
      </div>
      {ui.adding !== null && (
        <div className={styles.adding}>
          <GrowBox
            value={ui.adding}
            label={`New bullet for ${note.name}`}
            placeholder="What you did, in your words"
            busy={ui.busy}
            onChange={(text) => dispatch({ type: "addDraft", text })}
            onSave={addBullet}
            onCancel={() => dispatch({ type: "addCancel" })}
          />
        </div>
      )}
    </article>
  );
}

/** A project's fact card as the bank keeps it: the stack as chips and where it was read. */
function FactChips({ note }: { note: ProjectNote }) {
  const { stack, more, where } = factChips(note);
  if (stack.length === 0 && !where) return null;
  return (
    <p className={styles.facts} aria-label={`${note.name}: stack`}>
      {stack.map((s) => (
        <Tag key={s}>{s}</Tag>
      ))}
      {more > 0 && <Mono tone="muted">+{more}</Mono>}
      {where && (
        <Mono tone="muted" className={styles.factWhere}>
          {where}
        </Mono>
      )}
    </p>
  );
}

function Dot() {
  return (
    <span className={styles.dot} aria-hidden="true">
      ·
    </span>
  );
}
