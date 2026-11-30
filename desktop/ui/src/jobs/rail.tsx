// The Jobs rail's head (spec §6.2): the tally in the manifest's numeral style (`MATCHED`, `NEW`,
// `SAVED`, `APPLIED`, each a toggle with the sliding cobalt underline), the search field in the dock's
// ink-pill language (`/` focuses it), the active filters as removable mono chips, the mono sort
// control, and the catalog's progress while it is read (`INDEXING 3,200 OF 6,500`) or re-ranked
// (round 4 correction: `RANKING 1,200 OF 6,500`, or `RANKING` with no count, from the moment a
// change that re-ranks is saved until the host's pass is through: host/ranking.ts).

import { useEffect, useId, useRef, useState, type CSSProperties, type KeyboardEvent, type Ref } from "react";
import type { CatalogStatus, JobSort } from "../host/gen";
import { catalogLine, type RankView } from "../host/ranking";
import { Icon } from "../theme/parts";
import type { Chip, Tally as TallyValue } from "./query";
import styles from "./rail.module.css";

/* ------------------------------------------------------------------ */
/* Tally                                                              */
/* ------------------------------------------------------------------ */

function Roll({ value }: { value: number | null }) {
  const [roll, setRoll] = useState({ value, prev: null as number | null, n: 0 });
  if (roll.value !== value) setRoll({ value, prev: roll.value, n: roll.n + 1 });
  const fmt = (v: number | null) => (v === null ? "–" : v.toLocaleString("en-US"));
  const dir = roll.prev !== null && roll.value !== null && roll.value < roll.prev ? "down" : "up";
  return (
    <span className={styles.roll} data-dir={dir}>
      {roll.n > 0 && (
        <span key={`out-${roll.n}`} className={styles.rollOut} aria-hidden="true">
          {fmt(roll.prev)}
        </span>
      )}
      <span key={`in-${roll.n}`} className={roll.n > 0 ? styles.rollIn : undefined}>
        {fmt(roll.value)}
      </span>
    </span>
  );
}

const CELLS: { tally: TallyValue; label: string }[] = [
  { tally: "all", label: "MATCHED" },
  { tally: "new", label: "NEW" },
  { tally: "saved", label: "SAVED" },
  // Round 4: the jobs already applied to (`jobs.search` `states: ["applied"]`).
  { tally: "applied", label: "APPLIED" },
];

export function Tally({ counts, active, onTally }: { counts: Record<TallyValue, number | null>; active: TallyValue; onTally: (t: TallyValue) => void }) {
  const at = CELLS.findIndex((c) => c.tally === active);
  return (
    <div className={styles.tally} role="group" aria-label="Show">
      {CELLS.map((cell) => {
        const pressed = cell.tally === active && active !== "all";
        const v = counts[cell.tally];
        return (
          <button
            key={cell.tally}
            type="button"
            className={styles.cell}
            aria-pressed={cell.tally === "all" ? active === "all" : pressed}
            onClick={() => onTally(cell.tally === "all" ? (active === "all" ? "all" : active) : cell.tally)}
          >
            <span className={styles.num} data-long={v !== null && v >= 10000 ? "" : v !== null && v >= 1000 ? "mid" : undefined}>
              <Roll value={v} />
            </span>
            <span className={styles.label}>{cell.label}</span>
          </button>
        );
      })}
      <span className={styles.underline} style={{ "--i": Math.max(0, at) } as CSSProperties} data-on="" aria-hidden="true" />
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Search                                                             */
/* ------------------------------------------------------------------ */

export function SearchField({ value, onChange, ref }: { value: string; onChange: (text: string) => void; ref?: Ref<HTMLInputElement> }) {
  const uid = useId();
  return (
    <div className={styles.searchRow}>
      <div className={styles.pill}>
        <svg className={styles.lens} width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden="true">
          <circle cx="7" cy="7" r="4.5" />
          <path d="m10.5 10.5 3 3" />
        </svg>
        <input
          ref={ref}
          id={uid}
          className={styles.input}
          type="search"
          value={value}
          placeholder="Search jobs"
          aria-label="Search jobs"
          aria-keyshortcuts="/"
          autoComplete="off"
          spellCheck={false}
          onChange={(e) => onChange(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape" && value) {
              e.preventDefault();
              e.stopPropagation();
              onChange("");
            }
          }}
        />
        {value ? (
          <button type="button" className={styles.clearText} aria-label="Clear search" onClick={() => onChange("")}>
            <Icon name="cross" size={13} />
          </button>
        ) : (
          <kbd className={styles.slash} aria-hidden="true">
            /
          </kbd>
        )}
      </div>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Active filters                                                     */
/* ------------------------------------------------------------------ */

export function ActiveChips({ chips, onRemove }: { chips: Chip[]; onRemove: (id: string) => void }) {
  if (chips.length === 0) return null;
  return (
    <ul className={styles.chips} aria-label="Active filters">
      {chips.map((c) => (
        <li key={c.id}>
          <button type="button" className={styles.chip} aria-label={`Remove ${c.label}`} onClick={() => onRemove(c.id)}>
            <span>{c.label}</span>
            <Icon name="cross" size={10} />
          </button>
        </li>
      ))}
    </ul>
  );
}

/* ------------------------------------------------------------------ */
/* Sort                                                               */
/* ------------------------------------------------------------------ */

export const SORT_WORD: Record<JobSort, string> = { best: "BEST FIT", newest: "NEWEST", salary: "PAY", company: "COMPANY", relevance: "RELEVANCE" };

export function SortMenu({ sort, searching, onSort }: { sort: JobSort; searching: boolean; onSort: (s: JobSort) => void }) {
  const uid = useId();
  const [open, setOpen] = useState(false);
  const options: JobSort[] = searching ? ["relevance", "best", "newest", "salary", "company"] : ["best", "newest", "salary", "company"];
  const [hot, setHot] = useState(0);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLUListElement>(null);
  const boxRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (open) listRef.current?.focus({ preventScroll: true });
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => {
      if (!boxRef.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", onDown);
    return () => document.removeEventListener("pointerdown", onDown);
  }, [open]);

  const show = () => {
    setHot(Math.max(0, options.indexOf(sort)));
    setOpen(true);
  };
  const choose = (s: JobSort) => {
    onSort(s);
    setOpen(false);
    buttonRef.current?.focus({ preventScroll: true });
  };
  const onKey = (e: KeyboardEvent<HTMLUListElement>) => {
    if (e.key === "ArrowDown") setHot((h) => Math.min(options.length - 1, h + 1));
    else if (e.key === "ArrowUp") setHot((h) => Math.max(0, h - 1));
    else if (e.key === "Home") setHot(0);
    else if (e.key === "End") setHot(options.length - 1);
    else if (e.key === "Enter" || e.key === " ") choose(options[hot]);
    else if (e.key === "Escape" || e.key === "Tab") {
      if (e.key === "Escape") e.stopPropagation();
      setOpen(false);
      if (e.key === "Escape") buttonRef.current?.focus({ preventScroll: true });
      if (e.key === "Tab") return;
    } else return;
    e.preventDefault();
  };

  return (
    <div ref={boxRef} className={styles.sort}>
      <span className={styles.sortWord} id={`${uid}-label`}>
        SORT
      </span>
      <button
        ref={buttonRef}
        type="button"
        className={styles.sortButton}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-labelledby={`${uid}-label ${uid}-value`}
        onClick={() => (open ? setOpen(false) : show())}
        onKeyDown={(e) => {
          if ((e.key === "ArrowDown" || e.key === "ArrowUp") && !open) {
            e.preventDefault();
            show();
          }
        }}
      >
        <span id={`${uid}-value`}>{SORT_WORD[sort]}</span>
        <Icon name="chevron" size={12} className={styles.chev} />
      </button>
      {open && (
        <ul
          ref={listRef}
          className={styles.menu}
          role="listbox"
          tabIndex={-1}
          aria-label="Sort by"
          aria-activedescendant={`${uid}-o${hot}`}
          onKeyDown={onKey}
        >
          {options.map((s, i) => (
            <li
              key={s}
              id={`${uid}-o${i}`}
              role="option"
              aria-selected={s === sort}
              data-hot={i === hot ? "" : undefined}
              className={styles.option}
              onPointerEnter={() => setHot(i)}
              onClick={() => choose(s)}
            >
              {SORT_WORD[s]}
              {s === sort && <Icon name="check" size={12} />}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* The catalog while it is read                                       */
/* ------------------------------------------------------------------ */

export function CatalogLine({ catalog, rank }: { catalog: CatalogStatus | null; rank: RankView }) {
  const line = catalogLine(catalog, rank);
  if (!line) return null;
  return (
    <div className={styles.catalog} role="status">
      <span>{line.words}</span>
      <span className={styles.bar} aria-hidden="true" data-unknown={line.share === null ? "" : undefined}>
        <span className={styles.barFill} style={line.share === null ? undefined : { transform: `scaleX(${line.share})` }} />
      </span>
    </div>
  );
}
