// Jobs (round 3, `nostavio-jobs-portals-build.md` §6.2) — owned by area F: `jobs/**`,
// `theme/company-icon.*`, `host/{icons,mock-jobs}.ts`, the `All jobs →` link in
// `deck/launch-pad.tsx`.
//
// Route: `#/jobs` (`{ view: "jobs", key: null }`) and `#/jobs/j/<key>` (a job open);
// `navigate({ view: "jobs", key })`. Nav: `JOBS` between `DECK` and `BANK`.
//
// Files:
//   jobs.tsx          the view: rail (tally, search, chips, sort, catalog line, list) + stage
//   query.ts          the query, its reducer, `toParams`, chips, cache keys, pay parsing
//   use-jobs.ts       `JobsCache` (blocks of 50 per query + LRU, facets, points, details,
//                     optimistic marks, sequence-checked answers) and `useJobs` (180 ms debounce)
//   window-math.ts    windowing arithmetic; window-list.tsx the listbox (64px rows by transform)
//   job-row.tsx       a row's content, its tags and state glyph, fit bars, skeleton
//   rail.tsx          Tally, SearchField, ActiveChips, SortMenu, CatalogLine
//   filters.tsx       the stage with nothing selected; field.tsx the canvas field
//   detail.tsx        a job opened; actions-bar.tsx Launch / ON DECK, Save, Hide, Open posting;
//                     sheets/{role,skills,match,form,company}.tsx; launch-dart.tsx the dart to DECK
//
// Data is NOT in the global store: `useJobs` calls searchJobs, jobPoints, getJob, markJobs
// (host/actions.ts) and hears `jobs.updated` / `jobs.marked` through `onHostEvent`. Reads
// useCatalog() (`INDEXING 3,200 OF 6,500`), useConn (host down), useBank (a skill's source),
// useBoards (the company sheet's board line). Launch: launchJobs(keys, "jobs"). Icons:
// `<CompanyIcon id name etag size />` over host/icons.ts.
// Mock: host/mock-jobs.ts, flags `jobs=<n>`, `jobsfeed=loading|empty|failed|indexing`,
// `icons=none|slow`, `ruledout` (and `boards=failing|empty` for Settings).

export type JobsViewProps = {
  /** The open job's posting key, or null for the list and the field. */
  jobKey: string | null;
};
