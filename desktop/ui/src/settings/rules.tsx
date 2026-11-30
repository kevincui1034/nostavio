// Settings › MATCHING RULES and ASSEMBLY (round 4, spec §2.1 and §5). Plain rules with defaults:
// the score's weights as steppers with each part's live share (`40 → 38%`); the three rule-outs;
// `Reset weights and rules` (asks once; the keyword lists are the user's own words and stay);
// the two keyword lists as chip inputs; then how a résumé is
// put together. Changes show at once and save after a short pause (one save for a run of
// clicks), with the section's usual mark; input that does not check out never reaches the host.
// These are preferences, so they work from a paired device too.

import { useEffect, useRef, useState } from "react";
import { patchSettings } from "../host/actions";
import type { AssemblyRules, MatchRules, Settings } from "../host/gen";
import { useConfirmOnce } from "../theme/confirm";
import { ChipList, Stepper, Toggle } from "./controls";
import { createDraft } from "./draft";
import { Row, Section } from "./frame";
import { Advanced } from "./level";
import type { Mark, SectionId } from "./model";
import {
  BULLETS,
  DEFAULT_WEIGHTS,
  KEYWORDS_MAX,
  KEYWORD_MAX,
  MARGIN,
  WEIGHTS,
  WEIGHT_MAX,
  WEIGHT_MIN,
  addKeyword,
  checkAssembly,
  checkRules,
  removeKeyword,
  resetRules,
  rulesAtDefaults,
  shareWord,
  shares,
} from "./rules.logic";
import styles from "./rules.module.css";

/** How long a run of changes waits before it is saved. */
export const SAVE_PAUSE_MS = 700;

type Run = (section: SectionId, work: () => Promise<unknown>) => void;

/**
 * A block's own copy while it is being changed: shown at once, saved after a pause when it
 * checks out (`check` gives the reason it does not). A save still waiting when the block unmounts
 * (its page left, Settings left, or a Basic switch) goes out then (`draft.ts`). After the save
 * the stored value (already the new one) shows again.
 */
function useDraft<T>(stored: T, save: (v: T) => void, check: (v: T) => string | null): { value: T; change: (next: T) => void; problem: string | null } {
  const [draft, setDraft] = useState<T | null>(null);
  const saveRef = useRef(save);
  useEffect(() => {
    saveRef.current = save;
  });
  const [ctl] = useState(() =>
    createDraft<T>({
      save: () => saveRef.current,
      check,
      pauseMs: SAVE_PAUSE_MS,
      timers: { set: (fn, ms) => window.setTimeout(fn, ms), clear: (id) => window.clearTimeout(id) },
      settled: () => setDraft(null),
    }),
  );
  useEffect(() => () => ctl.flush(), [ctl]);
  const change = (next: T) => {
    setDraft(next);
    ctl.change(next);
  };
  const value = draft ?? stored;
  return { value, change, problem: draft === null ? null : check(draft) };
}

/* ------------------------------------------------------------------ */
/* MATCHING RULES                                                     */
/* ------------------------------------------------------------------ */

export function MatchingRulesSection({ settings, mark, run }: { settings: Settings; mark: Mark | undefined; run: Run }) {
  const { value: r, change, problem } = useDraft<MatchRules>(
    settings.matchRules,
    (next) => run("rules", () => patchSettings((s) => ({ ...s, matchRules: next }))),
    checkRules,
  );
  const [refused, setRefused] = useState<{ list: "extra" | "ignored"; why: string } | null>(null);
  const share = shares(r.weights);
  const set = (patch: Partial<MatchRules>) => change({ ...r, ...patch });
  const keyword = (list: "extra" | "ignored", word: string) => {
    const mine = list === "extra" ? r.extraKeywords : r.ignoredKeywords;
    const other = list === "extra" ? r.ignoredKeywords : r.extraKeywords;
    const out = addKeyword(mine, word, other);
    setRefused(out.refused ? { list, why: out.refused } : null);
    if (out.refused) return;
    set(list === "extra" ? { extraKeywords: out.list, ignoredKeywords: out.other } : { ignoredKeywords: out.list, extraKeywords: out.other });
  };
  const margin = r.experienceGapYears;
  const confirm = useConfirmOnce<"reset">();

  return (
    <Section id="rules" title="MATCHING RULES" mark={mark} foot="RE-RANKS YOUR JOBS">
      {problem && <p className={styles.problem}>{problem}</p>}
      {WEIGHTS.map(({ key, label }) => (
        <Advanced key={key} row={`weight-${key}`} changed={r.weights[key] !== DEFAULT_WEIGHTS[key]}>
          <Row row={`weight-${key}`} name={label} hint={key === "base" ? "EVERY POSTING" : undefined}>
            <span className={styles.weight}>
              <Stepper label={`${label} weight`} value={r.weights[key]} min={WEIGHT_MIN} max={WEIGHT_MAX} onChange={(v) => set({ weights: { ...r.weights, [key]: v } })} />
              <span className={styles.share} aria-label={`${share[key]} percent of the score`}>
                {shareWord(r.weights[key], share[key]).replace(/^\d+ /, "")}
              </span>
            </span>
          </Row>
        </Advanced>
      ))}
      <Row row="rule-experience" name="Rule out roles asking more experience than you have" wrap>
        <span className={styles.pair}>
          {margin !== null && (
            <Advanced row="experience-margin" changed={margin !== MARGIN.fallback}>
              <span className={styles.margin} data-row="experience-margin">
                <span className={styles.word}>MARGIN</span>
                <Stepper label="Margin in years" value={margin} min={MARGIN.min} max={MARGIN.max} onChange={(v) => set({ experienceGapYears: v })} />
                <span className={styles.word}>{margin === 1 ? "YEAR" : "YEARS"}</span>
              </span>
            </Advanced>
          )}
          <Toggle label="Rule out roles asking more experience than you have" on={margin !== null} onChange={(on) => set({ experienceGapYears: on ? MARGIN.fallback : null })} />
        </span>
      </Row>
      <Row row="rule-level" name="Rule out roles above your level" wrap>
        <Toggle label="Rule out roles above your level" on={r.ruleOutLevels} onChange={(ruleOutLevels) => set({ ruleOutLevels })} />
      </Row>
      <Row row="rule-countries" name="Rule out roles outside your work countries" wrap>
        <Toggle label="Rule out roles outside your work countries" on={r.ruleOutOtherCountries} onChange={(ruleOutOtherCountries) => set({ ruleOutOtherCountries })} />
      </Row>

      {/* It resets the weights with the rule-outs: Advanced only, so Basic never resets what it does not show. */}
      <Advanced rows={[]}>
        <div className={styles.reset}>
          {confirm.asking === "reset" ? (
            <span className={styles.ask} aria-label="Reset the weights and rules?" {...confirm.group}>
              <span className={styles.askWord}>YOUR WORD LISTS STAY</span>
              <button
                type="button"
                className={styles.small}
                onClick={() => {
                  change(resetRules(r));
                  confirm.cancel();
                }}
              >
                Reset
              </button>
              <button type="button" className={styles.keep} {...confirm.safe("reset")} onClick={confirm.cancel}>
                Keep
              </button>
            </span>
          ) : (
            <button type="button" className={styles.small} disabled={rulesAtDefaults(r)} {...confirm.trigger("reset")} onClick={() => confirm.ask("reset")}>
              Reset weights and rules
            </button>
          )}
        </div>
      </Advanced>

      <Advanced rows={["extra-keywords", "ignored-keywords"]}>
        <KeywordRow
          row="extra-keywords"
          name="ALSO TREAT AS SKILLS"
          items={r.extraKeywords}
          placeholder="LLM"
          refused={refused?.list === "extra" ? refused.why : null}
          onAdd={(w) => keyword("extra", w)}
          onRemove={(w) => set({ extraKeywords: removeKeyword(r.extraKeywords, w) })}
        />
        <KeywordRow
          row="ignored-keywords"
          name="NEVER TREAT AS SKILLS"
          items={r.ignoredKeywords}
          placeholder="Code"
          refused={refused?.list === "ignored" ? refused.why : null}
          onAdd={(w) => keyword("ignored", w)}
          onRemove={(w) => set({ ignoredKeywords: removeKeyword(r.ignoredKeywords, w) })}
        />
      </Advanced>
    </Section>
  );
}

function KeywordRow({ row, name, items, placeholder, refused, onAdd, onRemove }: { row: string; name: string; items: string[]; placeholder: string; refused: string | null; onAdd: (w: string) => void; onRemove: (w: string) => void }) {
  return (
    <div className={styles.keywords} data-row={row}>
      <div className={styles.keywordsHead}>
        <span className={styles.word}>{name}</span>
        <span className={styles.count}>{items.length === 0 ? "NONE" : `${items.length} OF ${KEYWORDS_MAX}`}</span>
        {refused && <span className={styles.refused}>{refused}</span>}
      </div>
      <span className={styles.keywordChips}>
        <ChipList label={name.charAt(0) + name.slice(1).toLowerCase()} items={items} max={KEYWORDS_MAX} maxLength={KEYWORD_MAX} placeholder={placeholder} onAdd={onAdd} onRemove={onRemove} />
      </span>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* ASSEMBLY                                                           */
/* ------------------------------------------------------------------ */

export function AssemblySection({ settings, mark, run }: { settings: Settings; mark: Mark | undefined; run: Run }) {
  const { value: a, change, problem } = useDraft<AssemblyRules>(
    settings.assembly,
    (next) => run("assembly", () => patchSettings((s) => ({ ...s, assembly: next }))),
    checkAssembly,
  );
  const set = (patch: Partial<AssemblyRules>) => change({ ...a, ...patch });
  return (
    <Section id="assembly" title="ASSEMBLY" mark={mark} foot="APPLIES TO THE NEXT RESUME">
      {problem && <p className={styles.problem}>{problem}</p>}
      <Row row="fill-page" name="Fill the page">
        <Toggle label="Fill the page" on={a.fillPage} onChange={(fillPage) => set({ fillPage })} />
      </Row>
      <Row row="keep-current" name="Always keep current jobs">
        <Toggle label="Always keep current jobs" on={a.keepCurrentJobs} onChange={(keepCurrentJobs) => set({ keepCurrentJobs })} />
      </Row>
      {/* The window does not know assembly's defaults: these count as hidden, never as changed. */}
      <Advanced row="bullets">
        <Row row="bullets" name="Bullets per entry" hint="1 TO 8">
          <Stepper label="Bullets per entry" value={a.maxBulletsPerEntry} min={BULLETS.min} max={BULLETS.max} onChange={(maxBulletsPerEntry) => set({ maxBulletsPerEntry })} />
        </Row>
      </Advanced>
      <Advanced row="skill-lines">
        <Row row="skill-lines" name="Fill the skills lines">
          <Toggle label="Fill the skills lines" on={a.fillSkillLines} onChange={(fillSkillLines) => set({ fillSkillLines })} />
        </Row>
      </Advanced>
    </Section>
  );
}
