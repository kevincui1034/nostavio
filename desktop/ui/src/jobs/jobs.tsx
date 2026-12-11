// Jobs (round 3, spec §6.2): the deck's layout, the list in the rail and the field or a job on
// the stage.
//
// Rail (340px): the tally, the search field, the active filters, the sort, the catalog's
// progress, then the windowed list (window-list.tsx) of job rows (job-row.tsx), or its states:
// loading (skeleton rows), empty (`NO JOBS MATCH`, `Clear`), failed (`Try again`), host down.
// Stage: nothing selected, the field and the filter groups (filters.tsx); a job selected, its
// detail (detail.tsx). The query is query.ts, held for the window's life with the list's scroll
// (page-state.ts: leaving Jobs and coming back keeps both); the results are `useJobs` (use-jobs.ts).
// Keys: `/` focuses the search; ↑/↓ and the rest move in the list, Enter opens; `s` saves, `h`
// hides; Esc closes the job and puts focus back on its row.

import { useCallback, useEffect, useMemo, useRef, type KeyboardEvent } from "react";
import { jobsSeen } from "../host/actions";
import type { FacetCount, JobCard } from "../host/gen";
import { requestIcons } from "../host/icons";
import { useRanking } from "../host/ranking";
import { noticeFailure } from "../host/notice";
import { useCatalog, useConn } from "../host/store";
import { useNow } from "../host/time";
import { canGoBack, navigate } from "../shell/router";
import { isPlainKey } from "./actions-bar";
import type { JobsViewProps } from "./contracts";
import { JobDetailView } from "./detail";
import { FiltersStage } from "./filters";
import { JobRow, SkeletonRow, rowLabel } from "./job-row";
import { DartHost } from "./launch-dart";
import { jobsScrollFor, saveJobsScroll, useJobsQuery } from "./page-state";
import { chipsOf, hasFilters, resultKey, toParams, type Tally as TallyValue } from "./query";
import { ActiveChips, CatalogLine, SearchField, SortMenu, Tally } from "./rail";
import { BLOCK, useJobs } from "./use-jobs";
import { WindowList, type WindowListHandle } from "./window-list";
import type { Range } from "./window-math";
import styles from "./jobs.module.css";

const n = (list: FacetCount[] | undefined, value: string) => list?.find((x) => x.value === value)?.n ?? 0;

export function JobsView({ jobKey }: JobsViewProps) {
  // The query (and the list's scroll) outlive the page: page-state.ts.
  const [query, dispatch] = useJobsQuery();
  const params = useMemo(() => toParams(query), [query]);
  const cache = useJobs(params);
  const catalog = useCatalog();
  const rank = useRanking();
  const { conn } = useConn();
  const now = useNow(60_000);
  const listRef = useRef<WindowListHandle>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const rangeRef = useRef<Range>({ first: 0, last: -1 });
  const asked = useRef(new Set<string>());

  const status = cache.status();
  const total = cache.total();
  const facets = cache.facets();
  const points = cache.points();
  const version = cache.version;
  const shownKey = cache.shownParams ? resultKey(cache.shownParams) : "";
  const selected = jobKey ? cache.indexOf(jobKey) : -1;

  // The tally: counts over the text and filters, whatever the tally itself picks.
  const st = facets?.state;
  const counts: Record<TallyValue, number | null> = {
    all: st ? st.filter((x) => query.showHidden || x.value !== "hidden").reduce((s, x) => s + x.n, 0) : query.tally === "all" ? total : null,
    new: st ? n(st, "new") : null,
    saved: st ? n(st, "saved") : null,
    applied: st ? n(st, "applied") : null,
  };

  const open = useCallback(
    (key: string) => {
      navigate({ view: "jobs", key }, jobKey ? "replace" : "push");
    },
    [jobKey],
  );

  const close = useCallback(() => {
    if (!jobKey) return;
    const key = jobKey;
    if (canGoBack()) window.history.back();
    else navigate({ view: "jobs", key: null }, "replace");
    requestAnimationFrame(() => {
      const i = cache.indexOf(key);
      if (i >= 0) listRef.current?.focusRow(i);
    });
  }, [jobKey, cache]);

  // The list's window: fetch its blocks; ask for its icons once per block of 50.
  const onRange = useCallback(
    (r: Range) => {
      rangeRef.current = r;
      cache.ensure(r.first, r.last);
    },
    [cache],
  );
  useEffect(() => {
    const r = rangeRef.current;
    if (r.last < r.first) return;
    for (let b = Math.floor(r.first / BLOCK); b <= Math.floor(r.last / BLOCK); b++) {
      const tag = `${shownKey}|${b}`;
      if (asked.current.has(tag)) continue;
      const cards = [];
      for (let i = b * BLOCK; i < (b + 1) * BLOCK; i++) {
        const c = cache.rowAt(i);
        if (c) cards.push(c);
      }
      if (cards.length === 0) continue;
      asked.current.add(tag);
      requestIcons(cards.map((c) => ({ id: c.companyId, etag: c.iconEtag })));
    }
  }, [cache, version, shownKey]);

  // `/` focuses the search; Esc closes the job.
  useEffect(() => {
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key === "/" && isPlainKey(event)) {
        event.preventDefault();
        searchRef.current?.focus();
        searchRef.current?.select();
      } else if (event.key === "Escape" && !event.defaultPrevented && jobKey) {
        event.preventDefault();
        close();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [jobKey, close]);

  // Leaving the page: the NEW tally starts again next time.
  useEffect(() => () => void jobsSeen().catch(() => {}), []);

  // `s` saves and `h` hides the list's active row; a refusal is said (the detail's own buttons
  // say theirs in place, actions-bar.tsx).
  const onListKey = (event: KeyboardEvent<HTMLDivElement>, active: number) => {
    const card = active >= 0 ? cache.rowAt(active) : null;
    if (!card || event.altKey || event.ctrlKey || event.metaKey) return;
    if (event.key === "s") {
      event.preventDefault();
      void cache.mark([card.key], card.saved ? "unsave" : "save").catch(noticeFailure(card.saved ? "That job is still saved" : "That job was not saved"));
    } else if (event.key === "h") {
      event.preventDefault();
      void cache.mark([card.key], card.state === "hidden" ? "unhide" : "hide").catch(noticeFailure(card.state === "hidden" ? "That job is still hidden" : "That job was not hidden"));
    }
  };

  // The list's callbacks stay the same between renders, so a row whose card did not change
  // does not render again.
  const itemAt = useCallback((i: number) => cache.rowAt(i), [cache]);
  const isStale = useCallback((i: number) => cache.isStale(i), [cache]);
  const labelOf = useCallback((c: JobCard | null) => (c ? rowLabel(c, now) : "Loading"), [now]);
  const renderItem = useCallback((c: JobCard | null) => (c ? <JobRow card={c} now={now} /> : <SkeletonRow />), [now]);
  const openRow = useCallback(
    (i: number) => {
      const c = cache.rowAt(i);
      if (c) open(c.key);
    },
    [cache, open],
  );

  const onScrollTop = useCallback((top: number) => saveJobsScroll(shownKey, top), [shownKey]);

  const find = useCallback((key: string) => cache.findCard(key), [cache]);
  const want = useCallback((key: string) => void cache.lookup(key), [cache]);

  const down = conn.state === "offline" || conn.state === "reconnecting" || conn.state === "connecting";
  const clearAll = () => {
    dispatch({ type: "clear" });
    dispatch({ type: "text", text: "" });
  };

  let list;
  if (status === "loading" && down) {
    list = (
      <div className={styles.state}>
        <p className={styles.stateWord}>{conn.state === "offline" ? "HOST NOT RUNNING" : conn.state === "reconnecting" ? "RECONNECTING" : "CONNECTING"}</p>
        {"error" in conn && conn.error && <p className={styles.stateLine}>{conn.error}</p>}
      </div>
    );
  } else if (status === "loading") {
    list = (
      <div className={styles.skeletons} aria-busy="true" aria-label="Loading jobs">
        {Array.from({ length: 9 }, (_, i) => (
          <div key={i} className={styles.skeletonRow}>
            <SkeletonRow />
          </div>
        ))}
      </div>
    );
  } else if (status === "failed") {
    list = (
      <div className={styles.state}>
        <p className={styles.stateWord}>{down ? "HOST NOT RUNNING" : "COULD NOT LOAD"}</p>
        <p className={styles.stateLine}>{cache.error()}</p>
        <button type="button" className={styles.stateButton} onClick={() => cache.retry()}>
          Try again
        </button>
      </div>
    );
  } else if (total === 0) {
    list = (
      <div className={styles.state}>
        <p className={styles.stateWord}>NO JOBS MATCH</p>
        {(hasFilters(query) || query.text.trim()) && (
          <button type="button" className={styles.stateButton} onClick={clearAll}>
            Clear
          </button>
        )}
      </div>
    );
  } else {
    list = (
      <WindowList
        ref={listRef}
        total={total ?? 0}
        label="Jobs"
        selected={selected}
        resetKey={shownKey}
        startTop={jobsScrollFor(shownKey)}
        onScrollTop={onScrollTop}
        onRange={onRange}
        onOpen={openRow}
        onKey={onListKey}
        isStale={isStale}
        itemAt={itemAt}
        labelOf={labelOf}
        renderItem={renderItem}
      />
    );
  }

  return (
    <div className={styles.root}>
      <aside className={styles.rail} aria-label="Jobs">
        <Tally counts={counts} active={query.tally} onTally={(tally) => dispatch({ type: "tally", tally })} />
        <SearchField ref={searchRef} value={query.text} onChange={(text) => dispatch({ type: "text", text })} />
        <ActiveChips chips={chipsOf(query)} onRemove={(chip) => dispatch({ type: "remove", chip })} />
        <SortMenu sort={params.sort} searching={query.text.trim() !== ""} onSort={(sort) => dispatch({ type: "sort", sort })} />
        <CatalogLine catalog={catalog} rank={rank} />
        <div className={styles.list}>{list}</div>
      </aside>
      <main className={styles.stage} data-detail={jobKey ? "" : undefined}>
        {jobKey ? (
          <JobDetailView key={jobKey} jobKey={jobKey} cache={cache} onClose={close} onOpen={open} />
        ) : (
          <FiltersStage
            query={query}
            dispatch={dispatch}
            facets={facets}
            points={points}
            total={total}
            loading={status === "loading"}
            failed={status === "failed"}
            find={find}
            want={want}
            version={version}
            onOpen={open}
          />
        )}
      </main>
      <DartHost />
    </div>
  );
}
