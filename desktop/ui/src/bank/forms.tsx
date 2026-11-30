// Bank › YOU's form sections (round 3 FORMS; round 5: one sheet with the profile, you.tsx).
// Each fact editable in place and saved through `updateBank` with the identity or profile patch:
//
//   ADDRESS · LANGUAGES · WHERE (location order) · HOW YOU HEARD (order) · PAY (and what a
//   single field gets) · START (and the date it gives today) · PERMITS · CITIZENSHIP · STANDING
//   ANSWERS · RATINGS · PAST EMPLOYERS (worked there before)
//
// An empty fact reads `NOT SET`; nothing is filled in for the user. The old one-line answers a
// rule has not replaced yet show with `FROM BEFORE`, `Use it` and `Dismiss`. Permits take Yes, No
// or Not applicable. Ordered lists are numbered chips that move with their arrow buttons or by
// drag. None of this is a host-path action: it works the same on a remote PC.

import { useState, type ReactNode } from "react";
import type { ApplicationProfile, Identity, LanguageLevel, LanguageSkill, MailingAddress, PhoneDevice, Rung, SelfRatingRule, StandingAnswer, StartRule } from "../host/gen";
import { useNow } from "../host/time";
import { formatAmount, parseAmount } from "../settings/model";
import { NumberField, TextField, Toggle } from "../settings/controls";
import { SaveMark, Tag, cx } from "../theme/parts";
import { AddField, CountryRows, OrderChips, Pills } from "./forms-parts";
import {
  EMPTY_PAY,
  LEVELS,
  RUNGS,
  addOrdered,
  currencyCode,
  dismissOld,
  fromOld,
  localDay,
  parseWeeks,
  payPreview,
  removeAt,
  startLine,
  type OldKind,
  type StartKind,
} from "./forms.logic";
import { asHostError } from "../host/transport";
import { EditText, Failure, InkButton, Mono, SectionLabel, TextButton, useSaved } from "./parts";
import styles from "./forms.module.css";

type Saver = ReturnType<typeof useSaved>;
export type SaveIdentity = (patch: Partial<Identity>) => Promise<unknown>;
export type SaveProfile = (patch: Partial<ApplicationProfile>) => Promise<unknown>;

/* ------------------------------------------------------------------ */
/* Frame                                                              */
/* ------------------------------------------------------------------ */

export function Section({ title, saver, aside, children }: { title: string; saver?: Saver; aside?: ReactNode; children: ReactNode }) {
  return (
    <section className={styles.section} aria-label={title}>
      <SectionLabel
        aside={
          <span className={styles.aside} aria-live="polite">
            {aside}
            {saver?.saved && <SaveMark state="saved" />}
          </span>
        }
      >
        {title}
      </SectionLabel>
      {saver?.error && <Failure className={styles.failure}>{saver.error}</Failure>}
      <dl className={styles.rows}>{children}</dl>
    </section>
  );
}

export function Row({ label, children, wide = false }: { label: string; children: ReactNode; wide?: boolean }) {
  return (
    <div className={cx(styles.row, wide && styles.wide)}>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

export function Unset() {
  return <span className={styles.unset}>NOT SET</span>;
}

/**
 * An old one-line answer a rule has not replaced yet (round 4, D11: the Profile no longer shows
 * it). `Use it` fills the rule from it where it reads, else hands the text to the field where
 * the user can finish it; `Dismiss` empties the old answer.
 */
function Legacy({ kind, value, save, onFinish }: { kind: OldKind; value: string; save: SaveProfile; onFinish: (text: string) => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const act = (patch: Partial<ApplicationProfile>) => {
    setBusy(true);
    setError(null);
    save(patch)
      .catch((e: unknown) => setError(asHostError(e).message))
      .finally(() => setBusy(false));
  };
  return (
    <Row label="OLD ANSWER" wide>
      <span className={styles.legacy}>
        <span className={styles.legacyText}>{value}</span>
        <Tag className={styles.before}>FROM BEFORE</Tag>
        <span className={styles.legacyActions}>
          <InkButton
            disabled={busy}
            onClick={() => {
              const r = fromOld(kind, value);
              if (r.kind === "rule") act(r.patch);
              else onFinish(r.text);
            }}
          >
            Use it
          </InkButton>
          <TextButton disabled={busy} onClick={() => act(dismissOld(kind))}>
            Dismiss
          </TextButton>
        </span>
        {error && <span className={styles.legacyError}>NOT SAVED Â· {error}</span>}
      </span>
    </Row>
  );
}

/* ------------------------------------------------------------------ */
/* Address and phone                                                  */
/* ------------------------------------------------------------------ */

const ADDRESS: { field: keyof MailingAddress; label: string }[] = [
  { field: "line1", label: "LINE 1" },
  { field: "line2", label: "LINE 2" },
  { field: "city", label: "CITY" },
  { field: "region", label: "REGION" },
  { field: "postalCode", label: "POSTAL CODE" },
  { field: "country", label: "COUNTRY" },
];

export function AddressSection({ address, save }: { address: MailingAddress; save: SaveIdentity }) {
  return (
    <Section title="Address">
      {ADDRESS.map(({ field, label }) => (
        <Row key={field} label={label}>
          <EditText value={address[field]} label={`Edit address ${label.toLowerCase()}`} onSave={(v) => save({ address: { ...address, [field]: v } })} />
        </Row>
      ))}
    </Section>
  );
}

export const DEVICES: { value: PhoneDevice; label: string }[] = [
  { value: "mobile", label: "Mobile" },
  { value: "home", label: "Home" },
  { value: "work", label: "Work" },
];

/* ------------------------------------------------------------------ */
/* Languages                                                          */
/* ------------------------------------------------------------------ */

export function LanguagesSection({ languages, save }: { languages: LanguageSkill[]; save: SaveIdentity }) {
  const saver = useSaved();
  const put = (next: LanguageSkill[]) => void saver.run(() => save({ languages: next }));
  const set = (i: number, patch: Partial<LanguageSkill>) => put(languages.map((l, j) => (j === i ? { ...l, ...patch } : l)));
  return (
    <Section title="Languages" saver={saver}>
      {languages.length === 0 && (
        <Row label="LANGUAGES">
          <Unset />
        </Row>
      )}
      {languages.map((l, i) => (
        <div key={`${l.language}-${i}`} className={styles.block}>
          <div className={styles.blockHead}>
            <EditText value={l.language} label="Edit the language" className={styles.blockName} onSave={(language) => (language ? save({ languages: languages.map((x, j) => (j === i ? { ...x, language } : x)) }) : Promise.resolve())} />
            <TextButton label={`Remove ${l.language}`} onClick={() => put(removeAt(languages, i))}>
              Remove
            </TextButton>
          </div>
          <Row label="SPOKEN" wide>
            <Pills label={`${l.language} spoken`} value={l.spoken} options={LEVELS} onPick={(spoken) => set(i, { spoken })} />
          </Row>
          <Row label="WRITTEN" wide>
            <Pills label={`${l.language} written`} value={l.written} options={LEVELS} onPick={(written) => set(i, { written })} />
          </Row>
        </div>
      ))}
      <LanguageAdd onAdd={(l) => put([...languages.filter((x) => x.language.toLowerCase() !== l.language.toLowerCase()), l])} />
    </Section>
  );
}

/** A new language with both its levels chosen (nothing is assumed). */
function LanguageAdd({ onAdd }: { onAdd: (l: LanguageSkill) => void }) {
  const [spoken, setSpoken] = useState<LanguageLevel | undefined>(undefined);
  const [written, setWritten] = useState<LanguageLevel | undefined>(undefined);
  return (
    <div className={cx(styles.block, styles.adding)}>
      <Row label="ADD" wide>
        <AddField
          label="Add a language"
          placeholder="A language"
          canAdd={spoken !== undefined && written !== undefined}
          onAdd={(language) => {
            if (!spoken || !written) return;
            onAdd({ language, spoken, written });
            setSpoken(undefined);
            setWritten(undefined);
          }}
        />
      </Row>
      <Row label="SPOKEN" wide>
        <Pills label="New language, spoken" value={spoken} options={LEVELS} onPick={setSpoken} />
      </Row>
      <Row label="WRITTEN" wide>
        <Pills label="New language, written" value={written} options={LEVELS} onPick={setWritten} />
      </Row>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Ordered preferences                                                */
/* ------------------------------------------------------------------ */

export function OrderSection({
  title,
  rowLabel,
  items,
  placeholder,
  legacy,
  saveLegacy,
  onChange,
}: {
  title: string;
  rowLabel: string;
  items: string[];
  placeholder: string;
  legacy?: string | null;
  saveLegacy?: SaveProfile;
  onChange: (next: string[]) => Promise<unknown>;
}) {
  const saver = useSaved();
  return (
    <Section title={title} saver={saver} aside={<Mono tone="muted">FIRST ONE OFFERED</Mono>}>
      <Row label={rowLabel} wide>
        <OrderChips label={title} items={items} placeholder={placeholder} onChange={(next) => void saver.run(() => onChange(next))} />
      </Row>
      {legacy && saveLegacy && <Legacy kind="heard" value={legacy} save={(p) => saver.run(() => saveLegacy(p))} onFinish={() => {}} />}
    </Section>
  );
}

/* ------------------------------------------------------------------ */
/* Pay                                                                */
/* ------------------------------------------------------------------ */

export function PaySection({ profile, legacy, save }: { profile: ApplicationProfile; legacy: string | null; save: SaveProfile }) {
  const saver = useSaved();
  const [bad, setBad] = useState(false);
  // `Use it` on an old answer that does not read as a number: it waits in FIGURE to be finished.
  const [seed, setSeed] = useState<{ text: string; n: number } | null>(null);
  const rule = profile.salaryRule ?? EMPTY_PAY;
  const put = (patch: Partial<typeof rule>) => {
    const next = { ...rule, ...patch };
    const empty = next.figure === null && next.low === null && next.high === null && next.currency === "";
    void saver.run(() => save({ salaryRule: empty ? null : next }));
  };
  const amount = (label: string, value: number | null, key: "figure" | "low" | "high") => (
    <Row label={label}>
      <span className={styles.line}>
        <NumberField
          key={key === "figure" && seed ? `seed-${seed.n}` : key}
          label={`Pay, ${label.toLowerCase()}`}
          value={value}
          format={formatAmount}
          parse={parseAmount}
          placeholder="NOT SET"
          seed={key === "figure" ? seed?.text : undefined}
          width={key === "figure" && seed ? "16rem" : undefined}
          onCommit={(v) => put({ [key]: v })}
        />
      </span>
    </Row>
  );
  return (
    <Section title="Pay" saver={saver} aside={<Mono tone="muted">A YEAR</Mono>}>
      {amount("FIGURE", rule.figure, "figure")}
      {amount("LOW", rule.low, "low")}
      {amount("HIGH", rule.high, "high")}
      <Row label="CURRENCY">
        <span className={styles.line}>
          <TextField
            label="Pay currency, three letters"
            value={rule.currency}
            width="5.5rem"
            onCommit={(v) => {
              const code = currencyCode(v);
              setBad(code === null);
              if (code !== null) put({ currency: code });
            }}
          />
          {bad && <span className={styles.muted}>THREE LETTERS</span>}
          {!bad && !rule.currency && <Unset />}
        </span>
      </Row>
      <p className={styles.preview}>{payPreview(profile.salaryRule)}</p>
      {legacy && <Legacy kind="pay" value={legacy} save={(p) => saver.run(() => save(p))} onFinish={(text) => setSeed((s) => ({ text, n: (s?.n ?? 0) + 1 }))} />}
    </Section>
  );
}

/* ------------------------------------------------------------------ */
/* Start                                                              */
/* ------------------------------------------------------------------ */

const START_KINDS: { value: StartKind; label: string }[] = [
  { value: "date", label: "A date" },
  { value: "weeksAfterOffer", label: "Weeks after offer" },
  { value: "immediately", label: "Immediately" },
];

export function StartSection({ rule, legacy, save }: { rule: StartRule | null; legacy: string | null; save: SaveProfile }) {
  const saver = useSaved();
  const now = useNow(60_000);
  const today = localDay(now);
  // A kind picked but not yet given its date or weeks: nothing is saved until it has one.
  const [picked, setPicked] = useState<StartKind | null>(null);
  // `Use it` on an old answer that is no known phrase: it waits in WEEKS to be finished.
  const [seed, setSeed] = useState<{ text: string; n: number } | null>(null);
  const kind = picked ?? rule?.kind;
  const put = (next: StartRule) => {
    setPicked(null);
    setSeed(null);
    void saver.run(() => save({ startRule: next }));
  };
  return (
    <Section title="Start" saver={saver}>
      <Row label="RULE" wide>
        <span className={styles.line}>
          <Pills
            label="Start"
            value={kind}
            options={START_KINDS}
            onPick={(k) => {
              if (k === "immediately") put({ kind: "immediately" });
              else setPicked(k);
            }}
          />
          {!kind && <Unset />}
        </span>
      </Row>
      {kind === "date" && (
        <Row label="DATE">
          <input
            className={styles.dayInput}
            type="date"
            aria-label="Start date"
            min={today}
            value={rule?.kind === "date" ? rule.value : ""}
            onChange={(e) => {
              if (e.target.value) put({ kind: "date", value: e.target.value });
            }}
          />
        </Row>
      )}
      {kind === "weeksAfterOffer" && (
        <Row label="WEEKS">
          <span className={styles.line}>
            <NumberField
              key={seed ? `seed-${seed.n}` : "weeks"}
              seed={seed?.text}
              label="Weeks after an offer"
              value={rule?.kind === "weeksAfterOffer" ? rule.value : null}
              format={(v) => (v === null ? "" : String(v))}
              parse={(t) => {
                const w = parseWeeks(t);
                return w === null ? { ok: false } : { ok: true, value: w };
              }}
              width={seed ? "16rem" : "4.5rem"}
              unit="WEEKS"
              placeholder="2"
              onCommit={(v) => v !== null && put({ kind: "weeksAfterOffer", value: v })}
            />
          </span>
        </Row>
      )}
      <p className={styles.preview}>{startLine(picked ? null : rule, today)}</p>
      {legacy && (
        <Legacy
          kind="start"
          value={legacy}
          save={(p) => saver.run(() => save(p))}
          onFinish={(text) => {
            setPicked("weeksAfterOffer");
            setSeed((s) => ({ text, n: (s?.n ?? 0) + 1 }));
          }}
        />
      )}
    </Section>
  );
}

/* ------------------------------------------------------------------ */
/* Permits and citizenship                                            */
/* ------------------------------------------------------------------ */

export function PermitsSection({ profile, save }: { profile: ApplicationProfile; save: SaveProfile }) {
  const saver = useSaved();
  return (
    <Section title="Permits" saver={saver}>
      <Row label="WORK PERMIT" wide>
        <CountryRows label="Work permit" list={profile.workPermit} onChange={(workPermit) => void saver.run(() => save({ workPermit }))} />
      </Row>
      <Row label="RESIDENCE" wide>
        <CountryRows label="Residence permit" list={profile.residencePermit} onChange={(residencePermit) => void saver.run(() => save({ residencePermit }))} />
      </Row>
    </Section>
  );
}

export function CitizenshipSection({ profile, save }: { profile: ApplicationProfile; save: SaveProfile }) {
  const saver = useSaved();
  return (
    <Section title="Citizenship" saver={saver}>
      <Row label="CITIZEN OF" wide>
        <CountryRows label="Citizenship" list={profile.citizenship} onChange={(citizenship) => void saver.run(() => save({ citizenship }))} />
      </Row>
    </Section>
  );
}

/* ------------------------------------------------------------------ */
/* Standing answers                                                   */
/* ------------------------------------------------------------------ */

function newId(topic: string): string {
  const slug = topic
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "")
    .slice(0, 32);
  return `legal-${slug || "answer"}-${Math.random().toString(36).slice(2, 7)}`;
}

/** `lead`: the one-line form answers (you.tsx), above the topic and answer pairs. */
export function StandingSection({ legal, save, lead }: { legal: StandingAnswer[]; save: SaveProfile; lead?: ReactNode }) {
  const saver = useSaved();
  const put = (next: StandingAnswer[]) => void saver.run(() => save({ legal: next }));
  const edit = (i: number, patch: Partial<StandingAnswer>) => save({ legal: legal.map((x, j) => (j === i ? { ...x, ...patch } : x)) });
  return (
    <Section title="Standing answers" saver={saver} aside={<Mono tone="muted">TOPICS USED ON AN EXACT MATCH</Mono>}>
      {lead}
      {legal.length === 0 && (
        <Row label="BY TOPIC">
          <Unset />
        </Row>
      )}
      {legal.map((s, i) => (
        <div key={s.id} className={styles.pair}>
          <EditText value={s.topic} label="Edit the topic" className={styles.pairTopic} onSave={(topic) => (topic ? edit(i, { topic }) : Promise.resolve())} />
          <EditText value={s.answer} label={`Edit the answer to ${s.topic}`} className={styles.pairAnswer} onSave={(answer) => edit(i, { answer })} />
          <TextButton label={`Remove ${s.topic}`} onClick={() => put(removeAt(legal, i))}>
            Remove
          </TextButton>
        </div>
      ))}
      <StandingAdd onAdd={(topic, answer) => put([...legal, { id: newId(topic), topic, answer }])} />
    </Section>
  );
}

function StandingAdd({ onAdd }: { onAdd: (topic: string, answer: string) => void }) {
  const [topic, setTopic] = useState("");
  const [answer, setAnswer] = useState("");
  const ok = topic.trim() !== "" && answer.trim() !== "";
  return (
    <form
      className={styles.pairAdd}
      onSubmit={(e) => {
        e.preventDefault();
        if (!ok) return;
        onAdd(topic.trim(), answer.trim());
        setTopic("");
        setAnswer("");
      }}
    >
      <input className={styles.addInput} value={topic} placeholder="Topic, as forms word it" aria-label="New standing answer: topic" onChange={(e) => setTopic(e.target.value)} />
      <input className={styles.addInput} value={answer} placeholder="Answer" aria-label="New standing answer: answer" onChange={(e) => setAnswer(e.target.value)} />
      <button type="submit" className={styles.addButton} disabled={!ok}>
        Add
      </button>
    </form>
  );
}

/* ------------------------------------------------------------------ */
/* Ratings                                                            */
/* ------------------------------------------------------------------ */

const EMPTY_RATING: SelfRatingRule = { default: null, overrides: [], keepPrefilled: false };

export function RatingsSection({ rule, legacy, save }: { rule: SelfRatingRule | null; legacy: string | null; save: SaveProfile }) {
  const saver = useSaved();
  const r = rule ?? EMPTY_RATING;
  const put = (next: SelfRatingRule) => void saver.run(() => save({ ratingRule: next }));
  const [pending, setPending] = useState<Rung | undefined>(undefined);
  // `Use it` on old ratings that do not read: the text waits in the subject field.
  const [seed, setSeed] = useState<{ text: string; n: number } | null>(null);
  return (
    <Section title="Ratings" saver={saver} aside={<Mono tone="muted">SELF-RATING SCALES</Mono>}>
      <Row label="DEFAULT" wide>
        <span className={styles.line}>
          <Pills label="Default rung" value={r.default ?? undefined} options={RUNGS} onPick={(v) => put({ ...r, default: v })} />
          {r.default === null ? (
            <span className={styles.muted}>{rule ? "ASKS YOU" : "NOT SET"}</span>
          ) : (
            <TextButton label="Clear the default rung" onClick={() => put({ ...r, default: null })}>
              Clear
            </TextButton>
          )}
        </span>
      </Row>
      {r.overrides.map((o, i) => (
        <Row key={`${o.subject}-${i}`} label={o.subject.toUpperCase()} wide>
          <span className={styles.line}>
            <Pills label={`${o.subject} rung`} value={o.rung} options={RUNGS} onPick={(rung) => put({ ...r, overrides: r.overrides.map((x, j) => (j === i ? { ...x, rung } : x)) })} />
            <TextButton label={`Remove ${o.subject}`} onClick={() => put({ ...r, overrides: removeAt(r.overrides, i) })}>
              Remove
            </TextButton>
          </span>
        </Row>
      ))}
      <div className={cx(styles.block, styles.adding)}>
        <Row label="ADD" wide>
          <AddField
            key={seed ? `seed-${seed.n}` : "subject"}
            initial={seed?.text}
            label="Add a subject"
            placeholder="A subject (Kubernetes)"
            canAdd={pending !== undefined}
            onAdd={(subject) => {
              if (!pending) return;
              const others = r.overrides.filter((x) => x.subject.toLowerCase() !== subject.toLowerCase());
              put({ ...r, overrides: [...others, { subject, rung: pending }] });
              setPending(undefined);
            }}
          />
        </Row>
        <Row label="ITS RUNG" wide>
          <Pills label="New subject's rung" value={pending} options={RUNGS} onPick={setPending} />
        </Row>
      </div>
      <Row label="PRE-FILLED">
        <span className={styles.line}>
          <Toggle label="Keep pre-filled values" on={r.keepPrefilled} onChange={(keepPrefilled) => put({ ...r, keepPrefilled })} />
          <span className={styles.toggleName}>Keep pre-filled values</span>
        </span>
      </Row>
      {legacy && <Legacy kind="ratings" value={legacy} save={(p) => saver.run(() => save(p))} onFinish={(text) => setSeed((s) => ({ text, n: (s?.n ?? 0) + 1 }))} />}
    </Section>
  );
}

/* ------------------------------------------------------------------ */
/* Worked there before                                                */
/* ------------------------------------------------------------------ */

const YES_NO: { value: boolean; label: string }[] = [
  { value: true, label: "Yes" },
  { value: false, label: "No" },
];

export function WorkedSection({ profile, save }: { profile: ApplicationProfile; save: SaveProfile }) {
  const saver = useSaved();
  const w = profile.workedBefore;
  const put = (next: typeof w) => void saver.run(() => save({ workedBefore: next }));
  return (
    <Section title="Past employers" saver={saver}>
      <Row label="ANYWHERE ELSE">
        <span className={styles.line}>
          <Pills label="Worked there before, by default" value={w.default ?? undefined} options={YES_NO} onPick={(v) => put({ ...w, default: v })} />
          {w.default === null ? (
            <Unset />
          ) : (
            <TextButton label="Clear the default" onClick={() => put({ ...w, default: null })}>
              Clear
            </TextButton>
          )}
        </span>
      </Row>
      <Row label="YES AT" wide>
        <div className={styles.order}>
          {w.employers.length === 0 ? (
            <Unset />
          ) : (
            <ul className={styles.chipSet} aria-label="Employers you worked for">
              {w.employers.map((e, i) => (
                <li key={`${e}-${i}`} className={styles.setChip}>
                  <span>{e}</span>
                  <button type="button" className={styles.orderButton} aria-label={`Remove ${e}`} onClick={() => put({ ...w, employers: removeAt(w.employers, i) })}>
                    <svg width="11" height="11" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden="true" focusable="false">
                      <path d="M4.25 4.25l7.5 7.5M11.75 4.25l-7.5 7.5" />
                    </svg>
                  </button>
                </li>
              ))}
            </ul>
          )}
          <AddField label="Add an employer" placeholder="Add an employer" onAdd={(e) => put({ ...w, employers: addOrdered(w.employers, e) })} />
        </div>
      </Row>
    </Section>
  );
}
