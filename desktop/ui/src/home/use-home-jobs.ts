// Home's reads of the jobs catalog (not in the global store; the Jobs view keeps its own):
// up to three strong matches not yet on the deck, one page of the newest unseen jobs for "while
// you were away", and the remembered job's card for the pick-up card. Each is one `jobs.search`
// or `jobs.get`, asked again when the host says the catalog changed (`jobs.updated`,
// `jobs.marked`, a launch). Only while the host is reachable.

import { useEffect, useState } from "react";
import { getJob, searchJobs } from "../host/actions";
import type { JobCard, JobFilters } from "../host/gen";
import { onHostEvent, type Loadable } from "../host/store";
import { asHostError } from "../host/transport";
import { DEFAULT_FILTERS } from "../jobs/query";
import { STRONG_FIT, type NewJobs } from "./away.logic";

export const MATCHES_SHOWN = 3;
/** The newest page read for "new openings" (the host takes at most 100). */
export const NEWEST_LIMIT = 100;

/** Strong matches the user has not acted on: unseen, seen or saved, fit 4, nothing ruled out. */
export const MATCH_FILTERS: JobFilters = { ...DEFAULT_FILTERS, states: ["new", "viewed", "saved"], minFit: STRONG_FIT, hideApplied: true };
/** Jobs not opened yet, newest first. */
export const NEW_FILTERS: JobFilters = { ...DEFAULT_FILTERS, states: ["new"] };

/** The matches shown: launchable ones (not on the deck, not ruled out, open), best first. */
export function matchesOf(items: readonly JobCard[]): JobCard[] {
  return items.filter((c) => c.applicationId === null && !c.hardRule && !c.closed).slice(0, MATCHES_SHOWN);
}

/** `newest`: undefined while asked, null when not asked or it failed. */
export type HomeJobs = { matches: Loadable<JobCard[]>; newest: NewJobs | null | undefined; job: JobCard | null | undefined };

/**
 * `live`: the host can be asked. `wantNewest`: there is a last-here to compare with.
 * `jobKey`: the remembered job, if the pick-up place is one.
 */
export function useHomeJobs(live: boolean, wantNewest: boolean, jobKey: string | null): HomeJobs & { reload: () => void } {
  const [rev, setRev] = useState(0);
  const [matches, setMatches] = useState<Loadable<JobCard[]>>({ status: "loading" });
  const [newest, setNewest] = useState<{ rev: number; page: NewJobs | null } | null>(null);
  const [job, setJob] = useState<{ key: string; card: JobCard | null } | null>(null);

  useEffect(
    () =>
      onHostEvent((env) => {
        if (env.event.type === "jobs.updated" || env.event.type === "jobs.marked") setRev((r) => r + 1);
      }),
    [],
  );

  useEffect(() => {
    if (!live) return;
    let on = true;
    searchJobs({ query: "", filters: MATCH_FILTERS, sort: "best", offset: 0, limit: MATCHES_SHOWN * 3, facets: false }).then(
      (page) => on && setMatches({ status: "ready", value: matchesOf(page.items) }),
      (e: unknown) => on && setMatches((m) => (m.status === "ready" ? m : { status: "failed", error: asHostError(e).message })),
    );
    if (wantNewest) {
      searchJobs({ query: "", filters: NEW_FILTERS, sort: "newest", offset: 0, limit: NEWEST_LIMIT, facets: false }).then(
        (page) => on && setNewest({ rev, page: { items: page.items, limit: NEWEST_LIMIT } }),
        () => on && setNewest({ rev, page: null }),
      );
    }
    return () => {
      on = false;
    };
  }, [live, wantNewest, rev]);

  useEffect(() => {
    if (!live || !jobKey) return;
    let on = true;
    getJob(jobKey).then(
      (d) => on && setJob({ key: jobKey, card: d.card }),
      () => on && setJob({ key: jobKey, card: null }),
    );
    return () => {
      on = false;
    };
  }, [live, jobKey, rev]);

  const card = !jobKey ? null : job && job.key === jobKey ? job.card : undefined;
  // The first answer settles it; a later re-read replaces it when it comes (no wait shown again).
  const page = !wantNewest || !live ? null : newest === null ? undefined : newest.page;
  return { matches, newest: page, job: card, reload: () => setRev((r) => r + 1) };
}
