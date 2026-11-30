// WHAT YOU WANT (round 5: the old 05 NEXT, 06 WHERE and 07 TERMS on one scrolling card, in three
// groups). ROLES: the direction, up to ten roles from the round 4 suggestions (roles.ts: the
// résumé's titles and the families its skills point to) or typed, the level chips (levels.ts:
// none = "work it out from my experience"). WHERE: up to ten places (the résumé's place offered,
// never added), the work modes, relocating. TERMS: an optional minimum salary and currency, the
// countries the person may work in (the country a place points to offered), sponsorship.
// `Next` writes `settings.preferences` once a role, a mode and (unless remote only) a place are
// there; until then one quiet line says what is missing. Each group's entries live in the flow
// (drafts.ts `next`, `where`, `terms`), so back, forward and leaving lose nothing; Enter in a
// field adds its value or does nothing, never `Next` (holdEnter).

import { useId, useState, type FormEvent } from "react";
import type { Currency, Direction, WorkMode } from "../../host/gen";
import { nowMs } from "../../host/time";
import { asHostError } from "../../host/transport";
import { cx } from "../../theme/parts";
import { nextDraft, savedWant, termsDraft, wantMissing, whereDraft, type NextDraft, type TermsDraft, type WhereDraft } from "../drafts";
import { LEVELS, levelAside, levelsFor, toggleLevel } from "../levels";
import {
  CURRENCIES,
  EMPTY_PREFERENCES,
  MAX_COUNTRIES,
  MAX_PLACES,
  MAX_ROLES,
  WORK_MODES,
  addTo,
  clampSalary,
  cleanText,
  guessCountry,
  removeFrom,
  thousands,
} from "../prefs";
import { signalsOf, suggestRoles } from "../roles";
import type { Boarding } from "../use-boarding";
import { AddField, Disc, FaceHead, FieldLabel, Message, Ready, Segmented, Suggest, Switch, Toggle, holdEnter, parts } from "./step-parts";
import styles from "./want.module.css";

const DIRECTIONS: { value: Direction; label: string }[] = [
  { value: "same", label: "More of the same" },
  { value: "step-up", label: "A step up" },
  { value: "different", label: "Something different" },
];

const MODES: { mode: WorkMode; label: string }[] = [
  { mode: "remote", label: "Remote" },
  { mode: "hybrid", label: "Hybrid" },
  { mode: "onsite", label: "On-site" },
];

const CURRENCY_OPTIONS = CURRENCIES.map((c) => ({ value: c, label: c }));

/** Suggestion tiles offered beside the chosen roles (chosen roles always show). */
const TILES = 6;

const MISSING: Record<"role" | "mode" | "place", string> = {
  role: "CHOOSE A ROLE",
  mode: "CHOOSE A WORK MODE",
  place: "ADD A PLACE, OR REMOTE ONLY",
};

export function WantFace({ b }: { b: Boarding }) {
  const uid = useId();
  const levelId = `${uid}-level`;
  const salaryId = `${uid}-salary`;
  const countryId = `${uid}-country`;
  const saved = b.settings?.preferences ?? EMPTY_PREFERENCES;
  const savedOrNull = b.settings?.preferences ?? null;
  const experiences = b.bank?.view.identity.experiences ?? [];
  const n = nextDraft(b.drafts, savedOrNull, levelsFor(experiences, nowMs()));
  const w = whereDraft(b.drafts, savedOrNull);
  const t = termsDraft(b.drafts, savedOrNull);
  const setNext = (patch: Partial<NextDraft>) => b.setDraft("next", { ...n, ...patch });
  const setWhere = (patch: Partial<WhereDraft>) => b.setDraft("where", { ...w, ...patch });
  const setTerms = (patch: Partial<TermsDraft>) => b.setDraft("terms", { ...t, ...patch });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const missing = wantMissing(n, w);
  const canGo = missing === null && !busy;

  // Roles.
  const rolesFull = n.roles.length >= MAX_ROLES;
  const suggested = suggestRoles(signalsOf(b.bank), n.direction);
  const lower = new Set(suggested.map((r) => r.toLowerCase()));
  const choices = [...suggested, ...n.roles.filter((r) => !lower.has(r.toLowerCase()))];
  const isOn = (role: string) => n.roles.some((r) => r.toLowerCase() === role.toLowerCase());
  const room = Math.max(0, TILES - choices.filter(isOn).length);
  const spare = new Set(choices.filter((role) => !isOn(role)).slice(0, room));
  const tiles = choices.filter((role) => isOn(role) || spare.has(role));
  const toggleRole = (role: string) => {
    const clean = cleanText(role);
    if (isOn(clean)) setNext({ roles: removeFrom(n.roles, clean) });
    else if (!rolesFull) setNext({ roles: [...n.roles, clean] });
  };

  // Where.
  const placesFull = w.locations.length >= MAX_PLACES;
  const home = cleanText(b.bank?.view.identity.location ?? "");
  const offerPlace = home && !placesFull && !w.locations.some((l) => l.toLowerCase() === home.toLowerCase()) ? home : null;

  // Terms.
  const countriesFull = t.authorizedIn.length >= MAX_COUNTRIES;
  const guess = guessCountry(w.locations[0] ?? saved.locations[0] ?? "") ?? guessCountry(b.bank?.view.identity.location ?? "");
  const offerCountry = guess && !countriesFull && !t.authorizedIn.some((c) => c.toLowerCase() === guess.toLowerCase()) ? guess : null;

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!canGo) return;
    const next = savedWant(saved, n, w, t);
    // What was still in a field is now a chip.
    b.setDraft("next", { ...n, roles: next.roles, text: "" });
    b.setDraft("where", { ...w, locations: next.locations, text: "" });
    b.setDraft("terms", { ...t, authorizedIn: next.authorizedIn, text: "" });
    setBusy(true);
    setError(null);
    try {
      await b.savePrefs(next);
    } catch (e) {
      setError(asHostError(e).message);
      setBusy(false);
    }
  };

  return (
    <form className={cx(parts.face, styles.step)} onSubmit={(e) => void submit(e)} onKeyDown={holdEnter} noValidate>
      <FaceHead
        label="HEADING"
        aside={
          <span className={styles.headAside}>
            {n.roles.length > 0 && (
              <span className={styles.count} aria-live="polite">
                {n.roles.length} OF {MAX_ROLES}
              </span>
            )}
            {b.done.want && <Ready />}
          </span>
        }
      />

      <div className={styles.scroll}>
        {/* ---------------- ROLES ---------------- */}
        <section className={styles.group} aria-labelledby={`${uid}-roles`}>
          <h2 id={`${uid}-roles`} className={styles.groupLabel}>
            ROLES
          </h2>
          <Segmented label="Direction" options={DIRECTIONS} value={n.direction} onChange={(v) => setNext({ direction: v })} className={styles.direction} />
          <div key={n.direction} className={styles.roles} role="group" aria-label={`Roles, up to ${MAX_ROLES}`}>
            {tiles.length === 0 ? (
              <p className={styles.none}>TYPE A ROLE BELOW</p>
            ) : (
              tiles.map((role) => {
                const on = isOn(role);
                return (
                  <Toggle key={role} className={styles.role} pressed={on} disabled={!on && rolesFull} onClick={() => toggleRole(role)}>
                    {role}
                  </Toggle>
                );
              })
            )}
          </div>
          <AddField
            label="Add a role"
            placeholder={rolesFull ? `${MAX_ROLES} roles chosen` : "Add a role"}
            draft={n.text}
            full={rolesFull}
            first
            onDraft={(v) => setNext({ text: v.slice(0, 60) })}
            onAdd={() => setNext({ roles: addTo(n.roles, n.text, MAX_ROLES), text: "" })}
            className={styles.addRole}
          />
          <div className={styles.level}>
            <div className={styles.levelHead}>
              <p className={styles.levelLabel} id={levelId}>
                Level
              </p>
              {levelAside(n.levels) === "none" ? (
                <span className={styles.levelHint}>NONE: FROM YOUR EXPERIENCE</span>
              ) : (
                <button type="button" className={styles.levelClear} aria-label="Clear the levels" onClick={() => setNext({ levels: [] })}>
                  Clear
                </button>
              )}
            </div>
            <div className={styles.levels} role="group" aria-labelledby={levelId}>
              {LEVELS.map((l) => (
                <button
                  key={l.id}
                  type="button"
                  className={styles.levelChip}
                  aria-pressed={n.levels.includes(l.id)}
                  onClick={() => setNext({ levels: toggleLevel(n.levels, l.id) })}
                >
                  {l.label}
                </button>
              ))}
            </div>
          </div>
        </section>

        {/* ---------------- WHERE ---------------- */}
        <section className={styles.group} aria-labelledby={`${uid}-where`}>
          <h2 id={`${uid}-where`} className={styles.groupLabel}>
            WHERE
          </h2>
          <FieldLabel
            aside={
              offerPlace ? (
                <Suggest value={offerPlace} label="Add" onTake={() => setWhere({ locations: addTo(w.locations, offerPlace, MAX_PLACES) })} />
              ) : w.locations.length > 0 ? (
                <span className={parts.hint} aria-live="polite">
                  {w.locations.length} OF {MAX_PLACES}
                </span>
              ) : undefined
            }
          >
            Places
          </FieldLabel>
          <AddField
            label="Add a place"
            placeholder="Add a place"
            draft={w.text}
            full={placesFull}
            items={w.locations}
            listLabel="Places"
            autoComplete="address-level2"
            onDraft={(v) => setWhere({ text: v.slice(0, 60) })}
            onAdd={() => setWhere({ locations: addTo(w.locations, w.text, MAX_PLACES), text: "" })}
            onRemove={(place) => setWhere({ locations: removeFrom(w.locations, place) })}
            className={styles.places}
          />
          <div className={styles.modes} role="group" aria-label="Work mode">
            {MODES.map(({ mode, label }) => (
              <Toggle
                key={mode}
                pressed={w.workModes.includes(mode)}
                onClick={() => setWhere({ workModes: WORK_MODES.filter((x) => (x === mode ? !w.workModes.includes(x) : w.workModes.includes(x))) })}
              >
                {label}
              </Toggle>
            ))}
          </div>
          <div className={styles.switch}>
            <Switch checked={w.relocate} onChange={(v) => setWhere({ relocate: v })}>
              Open to relocating
            </Switch>
          </div>
        </section>

        {/* ---------------- TERMS ---------------- */}
        <section className={styles.group} aria-labelledby={`${uid}-terms`}>
          <h2 id={`${uid}-terms`} className={styles.groupLabel}>
            TERMS
          </h2>
          <FieldLabel htmlFor={salaryId} aside={<span className={parts.hint}>OPTIONAL</span>}>
            Minimum salary
          </FieldLabel>
          <div className={styles.salary}>
            <div className={cx(parts.box, styles.amount)}>
              <input
                id={salaryId}
                className={parts.boxInput}
                inputMode="numeric"
                autoComplete="off"
                enterKeyHint="next"
                value={t.salaryMin === null ? "" : thousands(t.salaryMin)}
                onChange={(event) => {
                  const digits = event.target.value.replace(/\D/g, "");
                  setTerms({ salaryMin: clampSalary(digits ? Number(digits) : null) });
                }}
              />
            </div>
            <Segmented label="Currency" options={CURRENCY_OPTIONS} value={t.currency} onChange={(c: Currency) => setTerms({ currency: c })} className={styles.currency} />
          </div>
          <div className={styles.field}>
            <FieldLabel
              htmlFor={countryId}
              aside={offerCountry ? <Suggest value={offerCountry} label="Add" onTake={() => setTerms({ authorizedIn: addTo(t.authorizedIn, offerCountry, MAX_COUNTRIES) })} /> : undefined}
            >
              Authorised to work in
            </FieldLabel>
            <AddField
              id={countryId}
              label="Add a country"
              placeholder="Add a country"
              draft={t.text}
              full={countriesFull}
              items={t.authorizedIn}
              listLabel="Authorised to work in"
              autoComplete="country-name"
              onDraft={(v) => setTerms({ text: v.slice(0, 60) })}
              onAdd={() => setTerms({ authorizedIn: addTo(t.authorizedIn, t.text, MAX_COUNTRIES), text: "" })}
              onRemove={(country) => setTerms({ authorizedIn: removeFrom(t.authorizedIn, country) })}
            />
          </div>
          <div className={styles.switch}>
            <Switch checked={t.needsSponsorship} onChange={(v) => setTerms({ needsSponsorship: v })}>
              I need visa sponsorship
            </Switch>
          </div>
        </section>
      </div>

      <div className={styles.foot}>
        {error ? <Message>{error}</Message> : missing ? <p className={styles.missing}>{MISSING[missing]}</p> : <span />}
        <button type="submit" className={cx(parts.ink, styles.go)} data-disc="" disabled={!canGo} aria-busy={busy || undefined}>
          <span>Next</span>
          <Disc />
        </button>
      </div>
    </form>
  );
}
