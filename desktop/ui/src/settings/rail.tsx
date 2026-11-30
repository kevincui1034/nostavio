// Settings › the rail: the PC's name, `Search settings` (the deck rail's paper field), the pages in
// their groups (text only; at most one mark at the right: the needs-attention dot, or `ADVANCED`
// on a page only Advanced has), and the `Basic | Advanced` switch pinned at the foot. Typing
// replaces the pages with the matching rows, grouped by page. Up and Down move between items,
// Home and End jump, Enter opens; Escape in the field clears it. Below 820px (the browser demo
// only) the pages are a drop-down above the page.

import { useEffect, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import type { SettingsPageId } from "../shell/router";
import { Icon, cx } from "../theme/parts";
import { Segmented } from "./controls";
import { fold, hitLevel, railGroups, searchSettings, type Level } from "./pages";
import styles from "./rail.module.css";
import { boot } from "../host/boot";
import { shortcutLabel } from "../host/platform";

export function Rail({
  title,
  level,
  page,
  dots,
  query,
  searchRef,
  onQuery,
  onOpen,
  onLevel,
}: {
  title: string;
  level: Level;
  page: SettingsPageId;
  dots: ReadonlySet<SettingsPageId>;
  query: string;
  searchRef: RefObject<HTMLInputElement | null>;
  onQuery: (q: string) => void;
  onOpen: (page: SettingsPageId, row?: string) => void;
  onLevel: (level: Level) => void;
}) {
  const groups = railGroups(level);
  const searching = query.trim() !== "";
  const results = searching ? searchSettings(query) : [];
  const count = results.reduce((n, g) => n + g.hits.length, 0);
  const listRef = useRef<HTMLDivElement>(null);
  /** More of the list is past its bottom (or top) edge: a short fade says so. */
  const [more, setMore] = useState(false);
  const [above, setAbove] = useState(false);
  const measure = () => {
    const list = listRef.current;
    setMore(Boolean(list && list.scrollTop + list.clientHeight < list.scrollHeight - 2));
    setAbove(Boolean(list && list.scrollTop > 2));
  };
  useEffect(() => {
    const list = listRef.current;
    if (!list) return;
    const ro = new ResizeObserver(() => {
      setMore(list.scrollTop + list.clientHeight < list.scrollHeight - 2);
      setAbove(list.scrollTop > 2);
    });
    ro.observe(list);
    if (list.firstElementChild) ro.observe(list.firstElementChild);
    return () => ro.disconnect();
  }, [searching, level]);

  // The current page stays in view in the rail's own scroll (the page never scrolls with it).
  useEffect(() => {
    const list = listRef.current;
    const item = list?.querySelector<HTMLElement>('[aria-current="page"]');
    if (!list || !item) return;
    const top = item.offsetTop; // the list is the item's offset parent
    if (top < list.scrollTop || top + item.offsetHeight > list.scrollTop + list.clientHeight) {
      list.scrollTop = Math.max(0, top - (list.clientHeight - item.offsetHeight) / 2);
    }
  }, [page, searching, level]);

  const fieldKeys = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Escape" && query) {
      e.preventDefault();
      e.stopPropagation();
      onQuery("");
    } else if (e.key === "Enter" && searching) {
      e.preventDefault();
      const first = results[0]?.hits[0];
      if (first) onOpen(first.page.id, first.row.id);
    } else if (e.key === "ArrowDown") {
      const first = e.currentTarget.closest(`.${styles.rail}`)?.querySelector<HTMLButtonElement>("[data-rail-item]");
      if (first) {
        e.preventDefault();
        first.focus();
      }
    }
  };

  return (
    <aside className={styles.rail} aria-label="Settings">
      <p className={styles.pc}>{title}</p>

      <div className={styles.searchRow}>
        <div className={styles.pill}>
          <svg className={styles.lens} width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden="true">
            <circle cx="7" cy="7" r="4.5" />
            <path d="m10.5 10.5 3 3" />
          </svg>
          <input
            ref={searchRef}
            className={styles.input}
            type="search"
            value={query}
            placeholder="Search settings"
            aria-label="Search settings"
            aria-keyshortcuts="Control+F"
            autoComplete="off"
            spellCheck={false}
            onChange={(e) => onQuery(e.target.value)}
            onKeyDown={fieldKeys}
          />
          {query ? (
            <button
              type="button"
              className={styles.clear}
              aria-label="Clear the search"
              onClick={() => {
                onQuery("");
                searchRef.current?.focus();
              }}
            >
              <Icon name="cross" size={12} />
            </button>
          ) : (
            <kbd className={styles.key} aria-hidden="true">
              {shortcutLabel(boot.platform, "f")}
            </kbd>
          )}
        </div>
      </div>

      <div className={styles.listWrap}>
        <div ref={listRef} className={cx(styles.list, searching && styles.listSearching)} onScroll={measure} onKeyDown={(e) => moveFocus(e, searchRef.current)}>
          {searching ? (
            <div className={styles.results}>
              <p className={styles.srOnly} role="status">
                {count === 0 ? "Nothing matches" : count === 1 ? "1 result" : `${count} results`}
              </p>
              {results.length === 0 ? (
                <p className={styles.none} aria-hidden="true">
                  NOTHING MATCHES
                </p>
              ) : (
                results.map((g) => (
                  <section key={g.page.id} className={styles.group} aria-labelledby={`settings-hits-${g.page.id}`}>
                    <h3 id={`settings-hits-${g.page.id}`} className={styles.groupHead}>
                      {g.page.title.toUpperCase()}
                    </h3>
                    <ul className={styles.items}>
                      {g.hits.map((h) => (
                        <li key={h.row.id}>
                          <button type="button" data-rail-item="" className={cx(styles.item, styles.hit)} onClick={() => onOpen(h.page.id, h.row.id)}>
                            <span className={styles.hitText}>
                              <span className={styles.itemName}>{h.row.name}</span>
                              {/* The block heading only where it says more than the page heading above. */}
                              {fold(h.row.block) !== fold(h.page.title) && <span className={styles.hitBlock}>{h.row.block}</span>}
                            </span>
                            {hitLevel(h) === "advanced" && <AdvancedTag />}
                          </button>
                        </li>
                      ))}
                    </ul>
                  </section>
                ))
              )}
            </div>
          ) : (
            <nav className={styles.nav} aria-label="Settings pages">
              {groups.map((g) => (
                <section key={g.heading} className={styles.group} aria-labelledby={`settings-group-${g.heading}`}>
                  <h3 id={`settings-group-${g.heading}`} className={styles.groupHead}>
                    {g.heading}
                  </h3>
                  <ul className={styles.items}>
                    {g.pages.map((p) => (
                      <li key={p.id}>
                        <button
                          type="button"
                          data-rail-item=""
                          className={styles.item}
                          aria-current={p.id === page ? "page" : undefined}
                          onClick={() => onOpen(p.id)}
                        >
                          <span className={styles.itemName}>{p.title}</span>
                          {dots.has(p.id) ? (
                            <>
                              <span className={styles.dot} aria-hidden="true" />
                              <span className={styles.srOnly}>, needs attention</span>
                            </>
                          ) : (
                            p.level === "advanced" && <AdvancedTag />
                          )}
                        </button>
                      </li>
                    ))}
                  </ul>
                </section>
              ))}
            </nav>
          )}
        </div>
        {above && <span className={cx(styles.fade, styles.fadeTop)} aria-hidden="true" />}
        {more && <span className={styles.fade} aria-hidden="true" />}
      </div>

      {/* The browser demo below 820px: the pages as a drop-down. */}
      <label className={styles.narrow}>
        <span className={styles.srOnly}>Settings page</span>
        <select className={styles.narrowSelect} value={page} onChange={(e) => onOpen(e.target.value as SettingsPageId)}>
          {groups.map((g) => (
            <optgroup key={g.heading} label={g.heading}>
              {g.pages.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.title}
                  {dots.has(p.id) ? " · needs attention" : ""}
                </option>
              ))}
            </optgroup>
          ))}
        </select>
      </label>

      <div className={styles.foot}>
        <Segmented<Level>
          label="Settings shown"
          value={level}
          options={[
            { value: "basic", label: "Basic" },
            { value: "advanced", label: "Advanced" },
          ]}
          onChange={onLevel}
          describedBy="settings-level-hint"
        />
        <p id="settings-level-hint" className={styles.footLine}>
          Advanced shows every rule and number.
        </p>
      </div>
    </aside>
  );
}

function AdvancedTag() {
  return (
    <>
      <span className={styles.tag} aria-hidden="true">
        ADVANCED
      </span>
      <span className={styles.srOnly}>, advanced</span>
    </>
  );
}

/** Up and Down between the rail's items, Home and End to the first and last; Up from the first goes to the search. */
function moveFocus(e: KeyboardEvent<HTMLDivElement>, search: HTMLInputElement | null) {
  if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
  if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
  const items = Array.from(e.currentTarget.querySelectorAll<HTMLButtonElement>("[data-rail-item]"));
  const at = items.indexOf(document.activeElement as HTMLButtonElement);
  if (at < 0 || items.length === 0) return;
  e.preventDefault();
  if (e.key === "ArrowUp" && at === 0 && search) {
    search.focus();
    return;
  }
  const next = e.key === "Home" ? 0 : e.key === "End" ? items.length - 1 : e.key === "ArrowDown" ? Math.min(items.length - 1, at + 1) : Math.max(0, at - 1);
  items[next].focus();
}
