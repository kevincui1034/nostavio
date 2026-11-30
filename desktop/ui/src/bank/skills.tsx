// Bank › Skills: `Add a skill` with four category chips (pre-selected as you type from a small
// local term list; Enter adds); a `TO CONFIRM` band only when skills are proposed, with
// `Confirm all` and `Dismiss all` (which asks once) beside each row's own `Confirm` / `Dismiss`
// (round 4: shown at once, put back if the host refuses); then the four groups of confirmed skills. Each chip has a tiny mono source mark; selecting one
// shows its sources, accepted spellings and `Remove`. A proposal never appears in the groups.

import { useId, useState, type FormEvent, type KeyboardEvent } from "react";
import { addSkill, confirmSkills, dismissSkills, removeSkill } from "../host/actions";
import type { Skill, SkillCategory, WorkspaceView } from "../host/gen";
import { asHostError } from "../host/transport";
import { useConfirmOnce } from "../theme/confirm";
import { Tag, cx } from "../theme/parts";
import { CATEGORIES, CATEGORY_SHORT, guessCategory, sourceLong, sourceMark } from "./model";
import { Failure, InkButton, Mono, SheetHead, TextButton } from "./parts";
import styles from "./skills.module.css";

export function SkillsSheet({ view }: { view: WorkspaceView }) {
  const confirmed = view.skills.filter((s) => s.confirmed);
  const proposed = view.skills.filter((s) => !s.confirmed);
  const [selected, setSelected] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const confirm = useConfirmOnce<"all">();

  // Confirm and dismiss show at once (the count moves); a refusal puts them back and says why.
  const act = async (run: () => Promise<unknown>) => {
    setError(null);
    try {
      await run();
    } catch (e) {
      setError(`Not saved. ${asHostError(e).message}`);
    }
  };

  return (
    <div className={styles.sheet}>
      <SheetHead label="SKILLS" count={confirmed.length} />

      <AddSkill />

      {proposed.length > 0 && (
        <section className={styles.band} aria-label="To confirm">
          <header className={styles.bandHead}>
            <Mono tone="ink">TO CONFIRM</Mono>
            <span className={styles.bandCount}>{proposed.length}</span>
            <span className={styles.bandAll}>
              {confirm.asking === "all" ? (
                <span className={styles.ask} {...confirm.group} aria-label="Dismiss every proposed skill?">
                  <Mono tone="ink">DISMISS {proposed.length}?</Mono>
                  <InkButton onClick={() => void act(() => dismissSkills([])).finally(confirm.cancel)}>Dismiss all</InkButton>
                  <TextButton {...confirm.safe("all")} onClick={confirm.cancel}>
                    Keep
                  </TextButton>
                </span>
              ) : (
                <>
                  <InkButton icon="check" onClick={() => void act(() => confirmSkills([]))}>
                    Confirm all
                  </InkButton>
                  <TextButton {...confirm.trigger("all")} onClick={() => confirm.ask("all")}>
                    Dismiss all
                  </TextButton>
                </>
              )}
            </span>
          </header>
          <ul className={styles.proposals}>
            {proposed.map((s) => (
              <li key={s.id} className={styles.proposal}>
                <span className={styles.proposalName}>{s.name}</span>
                <Mono tone="muted" className={styles.proposalFrom}>
                  {s.sources.map(sourceLong).join(" · ")}
                </Mono>
                <Mono tone="muted">{CATEGORY_SHORT[s.category]}</Mono>
                <span className={styles.proposalActions}>
                  <InkButton icon="check" onClick={() => void act(() => confirmSkills([s.id]))}>
                    Confirm
                  </InkButton>
                  <TextButton onClick={() => void act(() => dismissSkills([s.id]))}>Dismiss</TextButton>
                </span>
              </li>
            ))}
          </ul>
        </section>
      )}

      {error && <Failure className={styles.error}>{error}</Failure>}

      <div className={styles.groups}>
        {CATEGORIES.map((cat) => {
          const items = confirmed.filter((s) => s.category === cat);
          const open = items.find((s) => s.id === selected);
          return (
            <section key={cat} className={styles.group} aria-label={cat}>
              <header className={styles.groupHead}>
                <Mono>{cat}</Mono>
                <Mono tone="muted">{items.length}</Mono>
              </header>
              {items.length === 0 ? (
                <Mono tone="muted">NONE YET</Mono>
              ) : (
                <ul className={styles.chips}>
                  {items.map((s) => (
                    <li key={s.id}>
                      <button
                        type="button"
                        className={styles.chip}
                        aria-pressed={selected === s.id}
                        onClick={() => setSelected((cur) => (cur === s.id ? null : s.id))}
                      >
                        <span>{s.name}</span>
                        <span className={styles.mark}>{s.sources[0] ? sourceMark(s.sources[0]) : ""}</span>
                      </button>
                    </li>
                  ))}
                </ul>
              )}
              {open && (
                <Detail
                  skill={open}
                  onClose={() => setSelected(null)}
                  onRemove={() =>
                    void act(async () => {
                      await removeSkill(open.id);
                      setSelected(null);
                    })
                  }
                />
              )}
            </section>
          );
        })}
      </div>
    </div>
  );
}

/** The selected chip: where it came from, what else counts as it, `Remove`. */
function Detail({ skill, onClose, onRemove }: { skill: Skill; onClose: () => void; onRemove: () => void }) {
  return (
    <div
      className={styles.detail}
      onKeyDown={(e: KeyboardEvent) => {
        if (e.key === "Escape") onClose();
      }}
    >
      <dl className={styles.detailRows}>
        <div>
          <dt>FROM</dt>
          <dd>{skill.sources.map(sourceLong).join(" · ") || "—"}</dd>
        </div>
        <div>
          <dt>ALSO</dt>
          <dd>{skill.aliases.length ? skill.aliases.join(", ") : <span className={styles.none}>NONE</span>}</dd>
        </div>
      </dl>
      <TextButton onClick={onRemove}>Remove</TextButton>
    </div>
  );
}

/** `Add a skill`: the field, the four category chips (one pre-selected while typing), Enter adds. */
function AddSkill() {
  const uid = useId();
  const [name, setName] = useState("");
  const [picked, setPicked] = useState<SkillCategory | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [added, setAdded] = useState<string | null>(null);
  const guess = guessCategory(name);
  const chosen = picked ?? guess;
  const canAdd = name.trim() !== "" && !busy;

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!canAdd) return;
    setBusy(true);
    setError(null);
    try {
      const s = await addSkill(name.trim(), chosen);
      setName("");
      setPicked(null);
      setAdded(s.name);
    } catch (e) {
      setError(asHostError(e).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <form className={styles.add} onSubmit={(e) => void submit(e)}>
      <label htmlFor={`${uid}-skill`} className={styles.hidden}>
        Add a skill
      </label>
      <div className={styles.field}>
        <input
          id={`${uid}-skill`}
          className={styles.input}
          placeholder="Add a skill"
          value={name}
          autoComplete="off"
          spellCheck={false}
          onChange={(e) => {
            setName(e.target.value);
            setAdded(null);
            if (!e.target.value) setPicked(null);
          }}
        />
        <InkButton type="submit" icon="plus" disabled={!canAdd} label="Add skill">
          Add
        </InkButton>
      </div>
      <div className={styles.cats} role="radiogroup" aria-label="Category">
        {CATEGORIES.map((c) => (
          <button
            key={c}
            type="button"
            role="radio"
            aria-checked={chosen === c}
            className={cx(styles.cat, picked === null && guess === c && styles.catGuess)}
            onClick={() => setPicked(c)}
          >
            {CATEGORY_SHORT[c]}
          </button>
        ))}
        {added && <Tag tone="cobalt">ADDED · {added}</Tag>}
      </div>
      {error && <Failure>{error}</Failure>}
    </form>
  );
}
