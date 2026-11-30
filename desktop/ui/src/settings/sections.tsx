// Settings › the blocks that used to sit inline in the long sheet (spec section 10): MATCHING,
// LOOKING FOR, SUBMISSION, PACING, USAGE, CLAUDE CODE, CHROME, plus ABOUT (WEB VIEW: web-view.tsx). Moved here
// as they were (controls, copy, saving: the whole object through `saveSettings`, `SAVED` by the
// heading, the old value back with the reason on failure). Each takes the page's `Kit`; the
// Advanced rows sit in `<Advanced>` (display only).

import { setupChrome } from "../host/actions";
import type { Currency, HostStatus, Settings, UsageSummary } from "../host/gen";
import { cx, LongCall, ThatPcOnly } from "../theme/parts";
import { ChipList, ChipToggles, NumberField, PickChips, Segmented, StateWord, TextField, Toggle } from "./controls";
import { Row, Section, WideRow } from "./frame";
import { Advanced } from "./level";
import { MAX_LIST, WORK_MODES, addItem, formatAmount, parseAmount, parseCount, removeItem, toggleMode, type Marks, type SectionId } from "./model";
import { LEVELS, toggleLevel } from "./rules.logic";
import { UsageFigures } from "./usage";
import styles from "./settings.module.css";

type Run = (section: SectionId, work: () => Promise<unknown>) => void;

/** What every block on a page gets: the settings, the host's status, and the saver. */
export type Kit = {
  s: Settings;
  st: HostStatus | null;
  usage: UsageSummary | null;
  remote: boolean;
  marks: Marks;
  run: Run;
  save: (section: SectionId, next: Settings) => void;
  prefs: (section: SectionId, patch: Partial<Settings["preferences"]>) => void;
  /** Chrome set-up as the store tracks it (`useLong(LONG.chrome)`): it survives leaving the page. */
  chrome: { seconds: number | null; failed: string | null };
};

/* ------------------------------------------------------------------ */
/* Your search                                                        */
/* ------------------------------------------------------------------ */

export function LookingForSection({ s, marks, prefs }: Kit) {
  const p = s.preferences;
  return (
    <Section id="looking" title="LOOKING FOR" mark={marks.looking}>
      <WideRow name="Roles" hint={p.roles.length >= MAX_LIST ? `${MAX_LIST} OF ${MAX_LIST}` : `UP TO ${MAX_LIST}`}>
        <ChipList
          label="Roles"
          items={p.roles}
          max={MAX_LIST}
          maxLength={80}
          placeholder="Platform Engineer"
          onAdd={(v) => prefs("looking", { roles: addItem(p.roles, v) })}
          onRemove={(v) => prefs("looking", { roles: removeItem(p.roles, v) })}
        />
      </WideRow>
      <WideRow name="Places" hint={p.locations.length >= MAX_LIST ? `${MAX_LIST} OF ${MAX_LIST}` : `UP TO ${MAX_LIST}`}>
        <ChipList
          label="Places"
          items={p.locations}
          max={MAX_LIST}
          maxLength={80}
          placeholder="Seattle, WA"
          onAdd={(v) => prefs("looking", { locations: addItem(p.locations, v) })}
          onRemove={(v) => prefs("looking", { locations: removeItem(p.locations, v) })}
        />
      </WideRow>
      <WideRow name="Level" note={p.levels.length === 0 ? <span className={styles.levelNote}>NONE CHOSEN · WORKED OUT FROM YOUR EXPERIENCE</span> : undefined}>
        <PickChips label="Level" options={LEVELS} selected={p.levels} onToggle={(v) => prefs("looking", { levels: toggleLevel(p.levels, v) })} />
      </WideRow>
      <Row name="Work mode">
        <ChipToggles
          label="Work mode"
          options={WORK_MODES.map((w) => ({ value: w.mode, label: w.label }))}
          selected={p.workModes}
          onToggle={(m) => prefs("looking", { workModes: toggleMode(p.workModes, m) })}
        />
      </Row>
      <Row row="salary" name="Minimum salary">
        <span className={styles.pair}>
          <NumberField
            label="Minimum salary"
            value={p.salaryMin}
            format={formatAmount}
            parse={parseAmount}
            placeholder="None"
            onCommit={(v) => prefs("looking", { salaryMin: v })}
          />
          <Segmented<Currency>
            label="Currency"
            value={p.currency}
            options={[
              { value: "USD", label: "USD" },
              { value: "EUR", label: "EUR" },
              { value: "GBP", label: "GBP" },
            ]}
            onChange={(v) => prefs("looking", { currency: v })}
          />
        </span>
      </Row>
      <Row row="relocate" name="Open to relocating">
        <Toggle label="Open to relocating" on={p.relocate} onChange={(v) => prefs("looking", { relocate: v })} />
      </Row>
      <Row row="sponsorship" name="Need sponsorship">
        <Toggle label="Need sponsorship" on={p.needsSponsorship} onChange={(v) => prefs("looking", { needsSponsorship: v })} />
      </Row>
    </Section>
  );
}

export function MatchingSection({ s, marks, save }: Kit) {
  return (
    <Section id="matching" title="MATCHING" mark={marks.matching}>
      <Row
        name="Skill matching"
        note={
          s.skillMatching === "allPostingKeywords" ? (
            <span className={styles.keywords}>
              <KeywordsDiagram />
              Adds skills you have not confirmed to the skills section.
            </span>
          ) : null
        }
      >
        <Segmented
          label="Skill matching"
          value={s.skillMatching}
          options={[
            { value: "mySkills", label: "My skills" },
            { value: "allPostingKeywords", label: "All posting keywords" },
          ]}
          onChange={(v) => save("matching", { ...s, skillMatching: v })}
        />
      </Row>
      <Row name="Gap filling">
        <Segmented
          label="Gap filling"
          value={s.gapFill}
          options={[
            { value: "off", label: "Off" },
            { value: "mustHavesOnly", label: "Must-haves only" },
          ]}
          onChange={(v) => save("matching", { ...s, gapFill: v })}
        />
      </Row>
    </Section>
  );
}

/* ------------------------------------------------------------------ */
/* Applying                                                           */
/* ------------------------------------------------------------------ */

export function SubmissionSection({ s, marks, save }: Kit) {
  return (
    <Section id="submission" title="SUBMISSION" mark={marks.submission}>
      <Row name="Submission">
        <Segmented
          label="Submission"
          value={s.submission}
          options={[
            { value: "reviewEach", label: "Review each" },
            { value: "batch", label: "Batch on tested forms" },
          ]}
          onChange={(v) => save("submission", { ...s, submission: v })}
        />
      </Row>
      <Row name="Answers">
        <Segmented
          label="Answers"
          value={s.answers}
          options={[
            { value: "semiManual", label: "Ask me" },
            { value: "automatic", label: "Automatic" },
          ]}
          onChange={(v) => save("submission", { ...s, answers: v })}
        />
      </Row>
    </Section>
  );
}

/** Every row a number that tunes behaviour: the whole block is Advanced. */
export function PacingSection({ s, marks, save }: Kit) {
  return (
    <Advanced rows={["per-employer", "per-day", "min-gap"]}>
      <Section id="pacing" title="PACING" mark={marks.pacing}>
        <Row row="per-employer" name="Per employer a day">
          <NumberField
            label="Per employer a day"
            value={s.pacing.perEmployerPerDay}
            format={(v) => (v === null ? "" : String(v))}
            parse={(t) => parseCount(t, 1, 20)}
            width="4.5rem"
            onCommit={(v) => v !== null && save("pacing", { ...s, pacing: { ...s.pacing, perEmployerPerDay: v } })}
          />
        </Row>
        <Row row="per-day" name="Per day">
          <NumberField
            label="Per day"
            value={s.pacing.perDay}
            format={(v) => (v === null ? "" : String(v))}
            parse={(t) => parseCount(t, 1, 200)}
            width="4.5rem"
            onCommit={(v) => v !== null && save("pacing", { ...s, pacing: { ...s.pacing, perDay: v } })}
          />
        </Row>
        <Row row="min-gap" name="Minimum gap">
          <NumberField
            label="Minimum gap in minutes"
            value={Math.round(s.pacing.minGapSecs / 60)}
            format={(v) => (v === null ? "" : String(v))}
            parse={(t) => parseCount(t, 0, 1440)}
            width="4.5rem"
            unit="MIN"
            onCommit={(v) => v !== null && save("pacing", { ...s, pacing: { ...s.pacing, minGapSecs: v * 60 } })}
          />
        </Row>
      </Section>
    </Advanced>
  );
}

/* ------------------------------------------------------------------ */
/* AI                                                                 */
/* ------------------------------------------------------------------ */

export function UsageSection({ s, st, usage, marks, save }: Kit) {
  return (
    <Section id="usage" title="USAGE" mark={marks.usage}>
      <Row row="budget" name="Budget per application">
        <NumberField
          label="Budget per application, in tokens"
          value={s.usageBudgetTokens}
          format={formatAmount}
          parse={parseAmount}
          placeholder="None"
          unit="TOKENS"
          onCommit={(v) => save("usage", { ...s, usageBudgetTokens: v === 0 ? null : v })}
        />
      </Row>
      <div data-row="usage">
        <UsageFigures today={st ? st.usageTodayTokens : null} budget={s.usageBudgetTokens} usage={usage} />
      </div>
    </Section>
  );
}

/**
 * CLAUDE CODE: what the agents list does not already show for it. Found and its version, and
 * whether it is signed in, are on its row in AGENTS; the sign-in method and the small model are
 * here, both Advanced, so the block is Advanced as a whole.
 */
export function ClaudeCodeSection({ s, st, marks, save }: Kit) {
  return (
    <Advanced rows={["sign-in-method", "small-model"]}>
      <Section id="claude" title="CLAUDE CODE" mark={marks.claude}>
        <Row row="sign-in-method" name="Sign-in method">
          <span className={styles.mono}>{st?.claude.method ? methodLabel(st.claude.method) : "—"}</span>
        </Row>
        <Row row="small-model" name="Small model">
          <TextField label="Small model" value={s.smallModel} width="9rem" onCommit={(v) => v && save("claude", { ...s, smallModel: v })} />
        </Row>
      </Section>
    </Advanced>
  );
}

/* ------------------------------------------------------------------ */
/* This PC                                                            */
/* ------------------------------------------------------------------ */

export function ChromeSection({ s, st, remote, marks, save, chrome }: Kit) {
  return (
    <Section id="chrome" title="CHROME" mark={marks.chrome}>
      <Row name="Chrome">
        {st ? <StateWord tone={st.chrome.found ? "ok" : "off"}>{st.chrome.found ? `FOUND · ${st.chrome.version ?? "?"}` : "NOT FOUND"}</StateWord> : <Dash />}
      </Row>
      <Row name="Profile" note={chrome.failed ? <span className={styles.fail}>{chrome.failed}</span> : null}>
        <span className={styles.pair}>
          {st && (
            <StateWord tone={st.chrome.profileReady ? "ok" : "off"}>{st.chrome.profileReady ? "READY" : "NOT SET UP"}</StateWord>
          )}
          {remote ? (
            <>
              <button type="button" className={styles.small} disabled>
                Set up
              </button>
              <ThatPcOnly />
            </>
          ) : chrome.seconds !== null ? (
            <LongCall word="SETTING UP" seconds={chrome.seconds} />
          ) : (
            <button type="button" className={styles.small} onClick={() => void setupChrome()}>
              Set up
            </button>
          )}
        </span>
      </Row>
      <Advanced row="browser-agent">
        <Row
          row="browser-agent"
          name="Browser agent"
          note={st?.chrome.browserAgentNote ? <span className={styles.hostNote}>{st.chrome.browserAgentNote}</span> : null}
        >
          {/* H2: set in the real window on the host PC only; a paired PC shows it read-only. */}
          <span className={styles.pair}>
            <Segmented
              label="Browser agent"
              value={s.browserAgent}
              disabled={remote}
              options={[
                { value: "nostavioTools", label: "Nostavio tools" },
                {
                  value: "claudeInChrome",
                  label: (
                    <>
                      Claude in Chrome <span className={styles.exp}>EXPERIMENTAL</span>
                    </>
                  ),
                },
              ]}
              onChange={(v) => {
                if (!remote) save("chrome", { ...s, browserAgent: v });
              }}
            />
            {remote && <ThatPcOnly />}
          </span>
        </Row>
      </Advanced>
    </Section>
  );
}

/**
 * ABOUT: the name and the version the window already knows (the host's status, `hostVersion`).
 * No version known: the row is left out, never invented. The updater's controls come later.
 */
export function AboutSection({ st }: Kit) {
  const version = st?.hostVersion?.trim();
  if (!version) return null;
  return (
    <Section id="about" title="ABOUT" mark={undefined}>
      <Row row="version" name="Nostavio">
        <span className={styles.mono}>{version}</span>
      </Row>
    </Section>
  );
}

/* ------------------------------------------------------------------ */
/* Parts                                                              */
/* ------------------------------------------------------------------ */

function Dash() {
  return <span className={styles.mono}>—</span>;
}

/** `subscription` → `SUBSCRIPTION`, `apiKeyHelper` → `API KEY HELPER`. */
export function methodLabel(m: string): string {
  return m.replace(/([a-z])([A-Z])/g, "$1 $2").toUpperCase();
}

/** A skills line ending in two outlined chips: the posting's keywords you have not confirmed. */
function KeywordsDiagram() {
  return (
    <svg className={styles.diagram} width="188" height="28" viewBox="0 0 188 28" fill="none" aria-hidden="true">
      <text x="0" y="17.5" className={styles.diagramLabel}>
        SKILLS
      </text>
      <path d="M44 14h4" className={styles.diagramRule} />
      {[52, 78, 104].map((x) => (
        <rect key={x} x={x} y="8" width="22" height="12" rx="6" className={styles.diagramChip} />
      ))}
      {[132, 160].map((x) => (
        <rect key={x} x={x} y="8" width="24" height="12" rx="6" className={cx(styles.diagramAdded)} />
      ))}
    </svg>
  );
}
