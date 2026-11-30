// The stage with nothing selected (spec §6.2): the screen-space annotation `FIG. 08` /
// `THE FIELD · 212`, the field and its text summary, then the filter groups: each a mono heading
// and chips with live counts from the facets (`Remote 84`); a chip with no matches dims but
// stays. `Minimum pay` (a short mono input), two switches, three quiet toggles with counts, and
// `Clear`.

import { useState, type Dispatch, type ReactNode } from "react";
import type { EmploymentType, FacetCount, JobCard, JobFacets, JobPoint, Portal, Seniority } from "../host/gen";
import { Fig, cx } from "../theme/parts";
import { Field, POINTS_CAP, fieldSummary, scoresReady } from "./field";
import {
  LEVEL_WORD,
  MODE_WORD,
  PORTAL_WORD,
  POSTED_DAYS,
  TYPE_WORD,
  hasFilters,
  parsePay,
  payWord,
  postedWord,
  type JobsQuery,
  type ListDim,
  type QueryAction,
} from "./query";
import styles from "./filters.module.css";

const LEVEL_ORDER: Seniority[] = ["intern", "entry", "mid", "senior", "staff", "principal", "manager", "director", "executive"];
const TYPE_ORDER: EmploymentType[] = ["fullTime", "contract", "partTime", "temporary", "internship"];
const cap = (s: string) => s.charAt(0) + s.slice(1).toLowerCase();

type Known = Record<"workMode" | "seniority" | "employment" | "country" | "portal", string[]>;
const NO_KNOWN: Known = { workMode: [], seniority: [], employment: [], country: [], portal: [] };

/** Values seen so far per dimension (a chip, once seen, stays while counts change). */
export function mergeKnown(known: Known, f: JobFacets | null): Known {
  if (!f) return known;
  const add = (have: string[], list: FacetCount[]) => {
    const extra = list.map((x) => x.value).filter((v) => !have.includes(v));
    return extra.length ? [...have, ...extra] : have;
  };
  const next: Known = {
    workMode: add(known.workMode, f.workMode),
    seniority: add(known.seniority, f.seniority),
    employment: add(known.employment, f.employment),
    country: add(known.country, f.country),
    portal: add(known.portal, f.portal),
  };
  return (Object.keys(next) as (keyof Known)[]).every((k) => next[k] === known[k]) ? known : next;
}

const n = (list: FacetCount[] | undefined, value: string) => list?.find((x) => x.value === value)?.n ?? 0;

type ChipProps = { label: string; count: number | null; on: boolean; onClick: () => void };

function Chip({ label, count, on, onClick }: ChipProps) {
  return (
    <button type="button" className={styles.chip} aria-pressed={on} data-zero={count === 0 && !on ? "" : undefined} onClick={onClick}>
      <span>{label}</span>
      {count !== null && <span className={styles.count}>{count.toLocaleString("en-US")}</span>}
    </button>
  );
}

function Group({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className={styles.group} role="group" aria-label={title}>
      <span className={styles.heading}>{title}</span>
      <div className={styles.chips}>{children}</div>
    </div>
  );
}

function PayInput({ value, onSet }: { value: number | null; onSet: (n: number | null) => void }) {
  const [text, setText] = useState(value === null ? "" : payWord(value));
  const [seen, setSeen] = useState(value);
  const [bad, setBad] = useState(false);
  if (seen !== value) {
    setSeen(value);
    setText(value === null ? "" : payWord(value));
    setBad(false);
  }
  const commit = () => {
    const v = parsePay(text);
    if (text.trim() && v === null) {
      setBad(true);
      return;
    }
    setBad(false);
    if (v !== value) onSet(v);
  };
  return (
    <label className={styles.pay} data-bad={bad ? "" : undefined}>
      <span className={styles.heading}>MINIMUM PAY</span>
      <input
        className={styles.payInput}
        type="text"
        inputMode="numeric"
        value={text}
        placeholder="150k"
        aria-invalid={bad || undefined}
        spellCheck={false}
        onChange={(e) => {
          setText(e.target.value);
          setBad(false);
        }}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") commit();
          if (e.key === "Escape" && text !== (value === null ? "" : payWord(value))) {
            e.preventDefault();
            setText(value === null ? "" : payWord(value));
            setBad(false);
          }
        }}
      />
      {bad && <span className={styles.payBad}>NOT A NUMBER</span>}
    </label>
  );
}

function Switch({ label, on, onClick }: { label: string; on: boolean; onClick: () => void }) {
  return (
    <button type="button" role="switch" aria-checked={on} className={styles.switch} onClick={onClick}>
      <span className={styles.track} aria-hidden="true">
        <span className={styles.knob} />
      </span>
      <span>{label}</span>
    </button>
  );
}

export type FiltersStageProps = {
  query: JobsQuery;
  dispatch: Dispatch<QueryAction>;
  facets: JobFacets | null;
  points: JobPoint[] | null;
  total: number | null;
  loading: boolean;
  /** The list could not be read (the field stays a ghost). */
  failed: boolean;
  find: (key: string) => JobCard | null;
  want: (key: string) => void;
  version: number;
  onOpen: (key: string) => void;
};

export function FiltersStage({ query, dispatch, facets, points, total, loading, failed, find, want, version, onOpen }: FiltersStageProps) {
  const [known, setKnown] = useState<Known>(NO_KNOWN);
  const [seenFacets, setSeenFacets] = useState<JobFacets | null>(null);
  if (facets !== seenFacets) {
    setSeenFacets(facets);
    setKnown((k) => mergeKnown(k, facets));
  }
  const [moreCountries, setMoreCountries] = useState(false);

  const toggle = (dim: ListDim, value: string) => dispatch({ type: "toggle", dim, value });
  const count = (list: FacetCount[] | undefined, value: string): number | null => (facets ? n(list, value) : null);

  // Posted counts come from the field's points (they ignore the posted window), when complete.
  const pointsComplete = points !== null && points.length < POINTS_CAP;
  const postedCount = (d: number) => (pointsComplete && points ? points.filter((p) => p.ageDays <= d).length : null);

  const seniority = LEVEL_ORDER.filter((v) => known.seniority.includes(v) || query.seniority.includes(v));
  const employment = TYPE_ORDER.filter((v) => known.employment.includes(v) || query.employment.includes(v));
  const countriesAll = [...new Set([...known.country, ...query.countries])].sort((a, b) => n(facets?.country, b) - n(facets?.country, a) || (a < b ? -1 : 1));
  const countries = moreCountries ? countriesAll : countriesAll.slice(0, 6).concat(query.countries.filter((c) => !countriesAll.slice(0, 6).includes(c)));
  const portals = [...new Set([...known.portal, ...query.portals])] as Portal[];

  // Still being ranked (every score 0): the ghost field, not every dot flat on the zero line.
  const ranked = points === null || scoresReady(points);
  const summary = failed ? "NOT LOADED" : loading ? "LOADING" : !ranked ? "RANKING" : fieldSummary(total, points);
  const ruled = facets?.ruledOut ?? null;

  return (
    <section className={styles.stage} aria-label="The field and filters">
      <Fig n="08" label={`THE FIELD · ${total === null ? "…" : total.toLocaleString("en-US")}`} className={styles.fig} />
      <p className={styles.summary} role="status">
        {summary}
      </p>
      <Field className={styles.field} points={loading || failed || !ranked ? null : points} within={query.postedWithinDays} find={find} want={want} version={version} onOpen={onOpen} />
      <p className={styles.legend} aria-hidden="true">
        <span className={styles.keyDot} />
        MATCHED
        <span className={styles.keyDot} data-tone="saved" />
        SAVED
        <span className={styles.keyDot} data-tone="deck" />
        ON DECK
      </p>

      <div className={styles.groups}>
        <Group title="WORK MODE">
          {(["remote", "hybrid", "onsite"] as const).map((v) => (
            <Chip key={v} label={cap(MODE_WORD[v])} count={count(facets?.workMode, v)} on={query.workModes.includes(v)} onClick={() => toggle("workModes", v)} />
          ))}
        </Group>
        <Group title="LEVEL">
          {seniority.length === 0 && <span className={styles.none}>NONE YET</span>}
          {seniority.map((v) => (
            <Chip key={v} label={cap(LEVEL_WORD[v])} count={count(facets?.seniority, v)} on={query.seniority.includes(v)} onClick={() => toggle("seniority", v)} />
          ))}
        </Group>
        <Group title="TYPE">
          {employment.length === 0 && <span className={styles.none}>NONE YET</span>}
          {employment.map((v) => (
            <Chip key={v} label={cap(TYPE_WORD[v])} count={count(facets?.employment, v)} on={query.employment.includes(v)} onClick={() => toggle("employment", v)} />
          ))}
        </Group>
        <Group title="POSTED">
          {POSTED_DAYS.map((d) => (
            <Chip key={d} label={postedWord(d).toLowerCase()} count={postedCount(d)} on={query.postedWithinDays === d} onClick={() => dispatch({ type: "posted", days: d })} />
          ))}
        </Group>
        <Group title="COUNTRY">
          {countries.length === 0 && <span className={styles.none}>NONE YET</span>}
          {countries.map((v) => (
            <Chip key={v} label={v} count={count(facets?.country, v)} on={query.countries.includes(v)} onClick={() => toggle("countries", v)} />
          ))}
          {countriesAll.length > 6 && (
            <button type="button" className={styles.more} aria-expanded={moreCountries} onClick={() => setMoreCountries((m) => !m)}>
              {moreCountries ? "Fewer" : `More ${countriesAll.length - 6}`}
            </button>
          )}
        </Group>
        <Group title="BOARD">
          {portals.length === 0 && <span className={styles.none}>NONE YET</span>}
          {portals.map((v) => (
            <Chip key={v} label={cap(PORTAL_WORD[v]).replace("Icims", "iCIMS").replace("Smartrecruiters", "SmartRecruiters")} count={count(facets?.portal, v)} on={query.portals.includes(v)} onClick={() => toggle("portals", v)} />
          ))}
        </Group>
      </div>

      <div className={styles.lower}>
        <PayInput value={query.salaryMin} onSet={(min) => dispatch({ type: "salary", min })} />
        <div className={styles.switches}>
          <Switch label="Hide clearance" on={query.excludeClearance} onClick={() => dispatch({ type: "flag", flag: "excludeClearance" })} />
          <Switch label="Sponsorship stated" on={query.sponsorshipOk} onClick={() => dispatch({ type: "flag", flag: "sponsorshipOk" })} />
        </div>
        <div className={styles.quiet}>
          <button type="button" className={styles.toggle} aria-pressed={query.showRuledOut} onClick={() => dispatch({ type: "flag", flag: "showRuledOut" })}>
            Show ruled out{ruled !== null && <span className={styles.count}>{ruled.toLocaleString("en-US")}</span>}
          </button>
          <button type="button" className={styles.toggle} aria-pressed={query.showClosed} onClick={() => dispatch({ type: "flag", flag: "showClosed" })}>
            Show closed
          </button>
          <button type="button" className={styles.toggle} aria-pressed={query.showHidden} onClick={() => dispatch({ type: "flag", flag: "showHidden" })}>
            Show hidden{facets && <span className={styles.count}>{n(facets.state, "hidden").toLocaleString("en-US")}</span>}
          </button>
          <button type="button" className={cx(styles.toggle, styles.clear)} disabled={!hasFilters(query)} onClick={() => dispatch({ type: "clear" })}>
            Clear
          </button>
        </div>
      </div>
    </section>
  );
}
