// The Flight deck view (forked from the website's flightdeck.tsx): manifest rail | stage (the
// approach chart, the dossier over it, the launch pad). Runs on the store through the adapter;
// the website's simulation is gone. Selection lives in the route (`#/deck/a/<id>`).
// Owned by area 1 (Deck live).
//
// Connection: while the line is down the deck keeps what it has (the top bar's chip says
// RECONNECTING); with nothing loaded the chart stands bare with `HOST NOT RUNNING` or
// `CONNECTING`, and neither the rail nor the first-run pad shows.
//
// Round 4 (D15): the rail's search and chips filter the list and the chart together (the chart
// draws only what passes); the tallies keep counting everything. The filter lives for the page
// (use-app-filter.ts); `/` focuses the search.

import { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { addLinks, addRoles, approveBatch, createBatch, refreshRoles, revokeBatch } from "../host/actions";
import { noticeFailure } from "../host/notice";
import { useApps, useConn, useDeckApps, useDeckRoles, useSettings, useTrackingAll } from "../host/store";
import { asHostError } from "../host/transport";
import { canGoBack, navigate } from "../shell/router";
import { Chart } from "./chart";
import type { BatchProps, DeckRole, LaunchResult, RolesSearch } from "./contracts";
import { Dossier } from "./dossier";
import { LaunchPad } from "./launch-pad";
import { Manifest } from "./manifest";
import { approveAsBatch, batchReady } from "./manifest-batch";
import { invalidResult, resultOf, sortLinks, splitLinks } from "./manifest-links";
import { applyFilter, chipCounts, hasOutcomes, isPageKey, searchText } from "./manifest-filter.logic";
import { sortApps, tally, type DeckApp, type SheetId, type Status } from "./model";
import { setAppFilter, useAppFilter } from "./use-app-filter";
import styles from "./flightdeck.module.css";

function focusRow(id: string) {
  document.querySelector<HTMLElement>(`[data-row="${CSS.escape(id)}"]`)?.focus({ preventScroll: false });
}

function focusRolesChip() {
  document.querySelector<HTMLElement>("[data-roles-chip]")?.focus({ preventScroll: true });
}

const SENTENCE: Record<Status, string> = {
  queued: "queued",
  flying: "in flight",
  "needs-you": "needs you",
  submitted: "submitted",
  stopped: "stopped",
};

/** A launch the host did not answer: `NOT CONNECTED` while the line is down. */
function failure(e: unknown): LaunchResult {
  return asHostError(e).code === "unavailable" ? { ok: false, reason: "failed", message: "NOT CONNECTED" } : { ok: false, reason: "failed" };
}

const said = (app: DeckApp) => (app.check ? "needs a check" : SENTENCE[app.status]);
const key = (app: DeckApp) => `${app.status}${app.check ? "?" : ""}`;

/**
 * The polite live region's latest sentence ("Fernway needs you", "Loomstack submitted"): only
 * status changes that arrive while the deck is open, never the first load.
 */
function useAnnouncement(apps: DeckApp[], ready: boolean): string {
  const [heard, setHeard] = useState({ text: "", seen: null as Map<string, string> | null });
  if (!ready) return heard.text;
  const lines: string[] = [];
  for (const app of apps) {
    const was = heard.seen?.get(app.id);
    if (was !== undefined && was !== key(app)) lines.push(`${app.company} ${said(app)}`);
  }
  const changed = heard.seen === null || apps.length !== heard.seen.size || apps.some((a) => heard.seen?.get(a.id) !== key(a));
  if (changed) setHeard({ text: lines.length ? lines.join(". ") : heard.text, seen: new Map(apps.map((a) => [a.id, key(a)])) });
  return heard.text;
}

export function Flightdeck({ appId, sheet = null }: { appId: string | null; sheet?: SheetId | null }) {
  const load = useApps();
  const apps = useDeckApps();
  const roles = useDeckRoles();
  const settings = useSettings();
  const { conn } = useConn();
  const sorted = useMemo(() => sortApps(apps), [apps]);
  const counts = useMemo(() => tally(apps), [apps]);
  const loaded = load.status === "ready";
  const announcement = useAnnouncement(apps, loaded);
  const firstRun = loaded && apps.length === 0;
  /** Nothing to show yet (or the host never answered): the bare chart, no rail, no pad. */
  const bare = !loaded;
  const view = useAppFilter();
  const tracking = useTrackingAll();
  const searchRef = useRef<HTMLInputElement>(null);
  const [hoverId, setHoverId] = useState<string | null>(null);
  const [padOpen, setPadOpen] = useState(false);
  const layerRef = useRef<HTMLDivElement>(null);
  // Opening a dossier (a row, a marker, Back, a link) closes the overlay pad.
  const [seenAppId, setSeenAppId] = useState(appId);
  if (seenAppId !== appId) {
    setSeenAppId(appId);
    if (appId) setPadOpen(false);
  }

  const pad = bare ? "closed" : firstRun ? "first-run" : padOpen ? "overlay" : "closed";
  const selected = appId ? (apps.find((a) => a.id === appId) ?? null) : null;
  const selectedId = selected?.id ?? null;

  // Each application's search text (company, role, notes), folded once per change, not per key.
  const texts = useMemo(() => {
    const notes = new Map<string, string>();
    if (tracking.status === "ready") for (const t of tracking.value) if (t.notes) notes.set(t.applicationId, t.notes);
    return new Map(apps.map((a) => [a.id, searchText(a, notes.get(a.id))]));
  }, [apps, tracking]);
  const { searched, shown: listed } = useMemo(() => applyFilter(sorted, view, (a) => texts.get(a.id) ?? ""), [sorted, view, texts]);
  const chips = useMemo(() => chipCounts(searched), [searched]);
  // The chart follows a keystroke a frame behind the list, so typing never waits on its planes.
  const charted = useDeferredValue(listed);
  const outcomes = useMemo(() => hasOutcomes(apps), [apps]);

  const emptyLabel =
    conn.state === "offline"
      ? "HOST NOT RUNNING"
      : load.status === "failed"
        ? "COULD NOT LOAD"
        : conn.state === "connecting" || conn.state === "reconnecting" || load.status === "loading"
          ? "CONNECTING"
          : "NOTHING IN FLIGHT";

  const search: RolesSearch = useMemo(
    () => ({
      status: roles.status,
      roles: roles.roles,
      total: roles.total,
      boards: roles.boards,
      updatedAt: roles.updatedAt,
      error: roles.error,
    }),
    [roles],
  );

  const submission = settings.status === "ready" ? settings.value.submission : null;
  const ready = useMemo(() => batchReady(sorted, submission), [sorted, submission]);
  const readyKey = ready.join("|");
  const batch: BatchProps | undefined = useMemo(
    () =>
      readyKey
        ? {
            ready: readyKey.split("|"),
            onApprove: (name: string, ids: string[]) =>
              approveAsBatch(name, ids, { create: createBatch, approve: approveBatch, revoke: revokeBatch }),
          }
        : undefined,
    [readyKey],
  );

  const closePad = useCallback(() => {
    setPadOpen(false);
    requestAnimationFrame(focusRolesChip);
  }, []);

  /** One link or several: words that are not links stay here; the rest go to the host. */
  const launchLinks = useCallback(async (urls: string[]): Promise<LaunchResult> => {
    const links = splitLinks(urls.join(" "));
    const { valid, invalid } = sortLinks(links);
    if (valid.length === 0) return invalidResult(invalid);
    try {
      return resultOf(await addLinks(valid), invalid);
    } catch (e) {
      return failure(e);
    }
  }, []);

  const launchRoles = useCallback(async (picked: DeckRole[]): Promise<LaunchResult> => {
    try {
      return resultOf(await addRoles(picked.map((r) => r.id)));
    } catch (e) {
      return failure(e);
    }
  }, []);

  const open = useCallback(
    (id: string) => {
      if (id === selectedId) return;
      // First open pushes (so Back closes); switching between apps replaces.
      navigate({ view: "deck", appId: id }, selectedId ? "replace" : "push");
    },
    [selectedId],
  );

  // Home round: the dossier's front sheet lives in the route too, written with a replace (no
  // history entry per turn of the pile), so Back and Forward and the rows behave as before.
  const reportSheet = useCallback(
    (next: SheetId) => {
      if (selectedId) navigate({ view: "deck", appId: selectedId, sheet: next }, "replace");
    },
    [selectedId],
  );

  const close = useCallback(() => {
    if (!selectedId) return;
    if (canGoBack()) window.history.back();
    else navigate({ view: "deck", appId: null }, "replace");
    focusRow(selectedId);
  }, [selectedId]);

  // `/` focuses the search (as on Jobs), unless something else has the key.
  useEffect(() => {
    if (firstRun || bare) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "/" || !isPageKey(event)) return;
      event.preventDefault();
      searchRef.current?.focus();
      searchRef.current?.select();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [firstRun, bare]);

  // Esc closes the overlay pad first (capture, so the dossier's own Esc handler stands aside).
  useEffect(() => {
    if (pad !== "overlay") return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      event.preventDefault();
      closePad();
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [pad, closePad]);

  // Esc closes the dossier, unless a child already handled it (preventDefault).
  useEffect(() => {
    if (!selectedId) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      event.preventDefault();
      close();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [selectedId, close]);

  // Move focus into the dossier when it opens, unless the dossier already took it.
  useEffect(() => {
    if (!selectedId) return;
    const frame = requestAnimationFrame(() => {
      const layer = layerRef.current;
      if (layer && !layer.contains(document.activeElement)) layer.focus({ preventScroll: true });
    });
    return () => cancelAnimationFrame(frame);
  }, [selectedId]);

  const railOff = firstRun || bare;

  return (
    <div
      className={styles.root}
      data-first-run={firstRun ? "" : undefined}
      data-bare={bare ? "" : undefined}
      data-conn={conn.state}
    >
      <div className={styles.rail} inert={railOff} aria-hidden={railOff || undefined}>
        <Manifest
          apps={listed}
          counts={counts}
          view={view}
          onView={setAppFilter}
          chips={chips}
          outcomes={outcomes}
          searchRef={searchRef}
          selectedId={selectedId}
          hoverId={hoverId}
          onHover={setHoverId}
          onSelect={open}
          onLaunch={(url) => launchLinks([url])}
          onLaunchLinks={launchLinks}
          firstRun={firstRun}
          onOpenPad={() => setPadOpen(true)}
          rolesCount={roles.status === "ready" ? roles.total : 0}
          batch={batch}
        />
      </div>

      <main className={styles.stage}>
        <div className={styles.chart}>
          <Chart
            apps={charted}
            filter={null}
            selectedId={selectedId}
            hoverId={hoverId}
            onHover={setHoverId}
            onSelect={open}
            mode={selected ? "backdrop" : "live"}
            emptyLabel={apps.length > 0 && charted.length === 0 ? "NO APPLICATIONS MATCH" : emptyLabel}
          />
        </div>
        {selected && (
          <div ref={layerRef} className={styles.dossier} tabIndex={-1} role="region" aria-label={selected.company}>
            <Dossier key={selected.id} app={selected} onClose={close} sheet={sheet} onSheet={reportSheet} />
          </div>
        )}
        <div
          className={styles.pad}
          data-pad={pad}
          onClick={(event) => {
            if (pad === "overlay" && event.target === event.currentTarget) closePad();
          }}
        >
          {pad !== "closed" && (
            <LaunchPad
              variant={pad}
              search={search}
              onLaunchLinks={launchLinks}
              onLaunchRoles={launchRoles}
              onRefresh={() => void refreshRoles().catch(noticeFailure("The roles were not refreshed"))}
              onClose={pad === "overlay" ? closePad : undefined}
            />
          )}
        </div>
      </main>

      <p className={styles.live} aria-live="polite" aria-atomic="true">
        {announcement}
      </p>
    </div>
  );
}
