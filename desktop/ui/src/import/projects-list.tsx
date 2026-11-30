// The found projects as a checklist (`import-simplify` §2.2): name, the one line, the stack as
// chips, dates, `YOURS · 92% OF 345 COMMITS` when known; tick to include, `Tick all` / `None`
// (over what the filter shows) and a filter field. Rows are a fixed height and only those in view
// are drawn (projects.ts `windowSlice`), so two hundred scroll as lightly as ten. Arrow keys move
// between rows; space ticks.

import { useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { cx, Icon } from "../theme/parts";
import { datesLine, stackChips, tickedCount, visibleProjects, windowSlice, yoursLine, type ProjectsState } from "./projects";
import { projects } from "./session";
import styles from "./projects-list.module.css";

/** One row's height (px); projects-list.module.css `.row` matches it. */
export const PROJECT_ROW_H = 88;
/** The list's height when it is full (px). */
const LIST_MAX_H = 440;

export function ProjectsList({ state }: { state: ProjectsState }) {
  const shown = visibleProjects(state);
  const scroller = useRef<HTMLDivElement>(null);
  const [top, setTop] = useState(0);
  const [focus, setFocus] = useState<number | null>(null);
  const viewport = Math.min(LIST_MAX_H, Math.max(1, shown.length) * PROJECT_ROW_H);
  const slice = windowSlice(top, viewport, PROJECT_ROW_H, shown.length);
  const rows = shown.slice(slice.start, slice.end);
  const ticked = tickedCount(state);

  // After an arrow key: once the row is drawn, focus its tick.
  useLayoutEffect(() => {
    if (focus === null) return;
    scroller.current?.querySelector<HTMLElement>(`[data-index="${focus}"]`)?.focus({ preventScroll: true });
  }, [focus, slice.start, slice.end]);

  const move = (e: KeyboardEvent, index: number) => {
    const next = e.key === "ArrowDown" ? index + 1 : e.key === "ArrowUp" ? index - 1 : e.key === "Home" ? 0 : e.key === "End" ? shown.length - 1 : null;
    if (next === null || next < 0 || next >= shown.length) return;
    e.preventDefault();
    const el = scroller.current;
    if (el) {
      const rowTop = next * PROJECT_ROW_H;
      if (rowTop < el.scrollTop) el.scrollTop = rowTop;
      else if (rowTop + PROJECT_ROW_H > el.scrollTop + el.clientHeight) el.scrollTop = rowTop + PROJECT_ROW_H - el.clientHeight;
      setTop(el.scrollTop);
    }
    setFocus(next);
  };

  return (
    <section className={styles.wrap} aria-labelledby="import-found-projects">
      <div className={styles.head}>
        <h3 id="import-found-projects" className={styles.title}>
          FOUND · {state.items.length} PROJECT{state.items.length === 1 ? "" : "S"}
          <span className={styles.ticked}>{ticked} TICKED</span>
        </h3>
        <input
          className={styles.filter}
          type="search"
          value={state.filter}
          placeholder="Filter by name or stack"
          aria-label="Filter projects"
          spellCheck={false}
          onChange={(e) => {
            projects({ type: "filter", text: e.target.value });
            if (scroller.current) scroller.current.scrollTop = 0;
            setTop(0);
          }}
        />
        <span className={styles.bulk}>
          <button type="button" className={styles.text} onClick={() => projects({ type: "tickAll" })} disabled={shown.length === 0}>
            Tick all
          </button>
          <button type="button" className={styles.text} onClick={() => projects({ type: "none" })} disabled={shown.length === 0}>
            None
          </button>
        </span>
      </div>
      {shown.length === 0 ? (
        <p className={styles.empty}>{state.items.length === 0 ? "NONE FOUND" : "NOTHING MATCHES"}</p>
      ) : (
        <div ref={scroller} className={styles.scroller} style={{ height: viewport }} onScroll={(e) => setTop(e.currentTarget.scrollTop)} role="list" aria-label="Found projects" aria-rowcount={shown.length}>
          <div style={{ height: slice.top }} aria-hidden="true" />
          {rows.map((p, i) => {
            const index = slice.start + i;
            const f = p.entry.facts;
            const dates = datesLine(f);
            const yours = yoursLine(f);
            const chips = stackChips(p.entry);
            return (
              <div key={p.key} className={styles.row} role="listitem" data-ticked={p.ticked || undefined}>
                <button
                  type="button"
                  role="checkbox"
                  aria-checked={p.ticked}
                  aria-label={`Include ${p.entry.name}`}
                  className={styles.tick}
                  data-index={index}
                  onClick={() => projects({ type: "tick", key: p.key })}
                  onFocus={() => setFocus(index)}
                  onKeyDown={(e) => move(e, index)}
                >
                  {p.ticked && <Icon name="check" size={12} />}
                </button>
                <div className={styles.what}>
                  <p className={styles.name}>
                    <span className={styles.nameText}>{p.entry.name}</span>
                    <span className={styles.from}>{p.from === "github" ? "GITHUB" : "THIS PC"}</span>
                  </p>
                  <p className={styles.line}>{p.entry.summary || f?.readmeLine || "No README line"}</p>
                  <p className={styles.chips} aria-label="Stack">
                    {chips.map((c) => (
                      <span key={c} className={styles.chip}>
                        {c}
                      </span>
                    ))}
                  </p>
                </div>
                <div className={styles.facts}>
                  <span>{dates || "NO DATES"}</span>
                  <span className={cx(yours.startsWith("YOURS") && styles.yours)}>{yours || "NO HISTORY · FILES ONLY"}</span>
                </div>
              </div>
            );
          })}
          <div style={{ height: slice.bottom }} aria-hidden="true" />
        </div>
      )}
    </section>
  );
}
