// The rail's search and filter chips, above the list (round 4, D15). A quiet paper field
// (`Search applications`, `/` focuses it, Esc clears it) and mono chips with their counts: one
// status chip at a time, and, once a sent application has an answer, the outcome chips that
// narrow within `SENT`. The logic is manifest-filter.logic.ts; the state lives in
// use-app-filter.ts (kept while the window is open).

import { useId, type Ref } from "react";
import { Icon } from "../theme/parts";
import {
  OUTCOME_CHIPS,
  STATUS_CHIPS,
  pickOutcome,
  pickStatus,
  type AppFilter,
  type ChipCounts,
} from "./manifest-filter.logic";
import styles from "./manifest-filter.module.css";

export type AppSearchProps = {
  filter: AppFilter;
  counts: ChipCounts;
  /** Show the outcome chips (a sent application has an outcome). */
  outcomes: boolean;
  onChange: (next: AppFilter) => void;
  inputRef?: Ref<HTMLInputElement>;
};

export function AppSearch({ filter, counts, outcomes, onChange, inputRef }: AppSearchProps) {
  const uid = useId();
  const value = filter.query;
  const setQuery = (query: string) => onChange({ ...filter, query });

  return (
    <div data-part="search" className={styles.root}>
      <div className={styles.field}>
        <svg className={styles.lens} width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden="true" focusable="false">
          <circle cx="7" cy="7" r="4.5" />
          <path d="m10.5 10.5 3 3" />
        </svg>
        <input
          ref={inputRef}
          id={`${uid}-q`}
          className={styles.input}
          type="search"
          value={value}
          placeholder="Search applications"
          aria-label="Search applications: company, role, notes"
          aria-keyshortcuts="/"
          autoComplete="off"
          spellCheck={false}
          enterKeyHint="search"
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape" && value) {
              // Clears the search; with nothing typed, Esc goes on to close what is open.
              e.preventDefault();
              e.stopPropagation();
              setQuery("");
            } else if (e.key === "Enter") e.preventDefault();
          }}
        />
        {value ? (
          <button type="button" className={styles.clear} aria-label="Clear search" onClick={() => setQuery("")}>
            <Icon name="cross" size={12} />
          </button>
        ) : (
          <kbd className={styles.slash} aria-hidden="true">
            /
          </kbd>
        )}
      </div>

      <div className={styles.chips} role="group" aria-label="Show applications">
        {STATUS_CHIPS.map((c) => {
          const on = filter.status === c.id && filter.outcome === null;
          const within = filter.status === c.id && filter.outcome !== null;
          return (
            <button
              key={c.id}
              type="button"
              className={styles.chip}
              aria-pressed={on || within}
              data-within={within || undefined}
              onClick={() => onChange(pickStatus(filter, c.id))}
            >
              <span>{c.label}</span>
              <span className={styles.count}>{counts[c.id]}</span>
            </button>
          );
        })}
      </div>

      {outcomes && (
        <div className={styles.chips} data-outcomes="" role="group" aria-label="Sent, by answer">
          {OUTCOME_CHIPS.map((c) => {
            const on = filter.outcome === c.id;
            return (
              <button
                key={c.id}
                type="button"
                className={styles.chip}
                data-outcome={c.id}
                aria-pressed={on}
                onClick={() => onChange(pickOutcome(filter, c.id))}
              >
                <span>{c.label}</span>
                <span className={styles.count}>{counts[c.id]}</span>
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}

/** The list's empty result under a filter: `NO APPLICATIONS MATCH` and `Clear`. */
export function NoMatch({ onClear }: { onClear: () => void }) {
  return (
    <div className={styles.none}>
      <p className={styles.noneWord}>NO APPLICATIONS MATCH</p>
      <button type="button" className={styles.noneClear} onClick={onClear}>
        Clear
      </button>
    </div>
  );
}
