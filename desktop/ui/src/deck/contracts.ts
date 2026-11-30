// Component contracts for the deck (forked from the website's flightdeck/contracts.ts). Shared:
// areas 1 (Deck live) and 2 (Dossier) code against these; additive edits only.
//
// Store hooks the deck uses: useDeckApps, useDeckApp, useDeckRoles, useBank, useSettings,
// useConn (host/store.ts). Actions: addLinks, addRoles, answerNeed,
// approveVersion, approveSubmit, stopApp, retryApp, reconcile, createBatch, approveBatch,
// takeOver, openResumePdf, openUrl, loadRoles, refreshRoles (host/actions.ts).

import type { DeckApp, SheetId, Status, Tally } from "./model";
import type { DeckRole } from "../host/adapter";
import type { RejectedLink } from "../host/gen";
import type { Ref } from "react";
import type { AppFilter, ChipCounts } from "./manifest-filter.logic";

export type { DeckApp, SheetId, Status, Tally, StageId, LogEntry, LogDetail, Blocker, Proof, DeckResume } from "./model";
export type { DeckRole } from "../host/adapter";

/** A launch through the host. `ids` are the new applications (a batch may add several). */
export type LaunchResult =
  | { ok: true; ids: string[]; existing?: string[]; rejected?: RejectedLink[] }
  | {
      ok: false;
      reason: "invalid" | "duplicate" | "rejected" | "failed";
      message?: string;
      ids?: string[];
      /** Already on the chart (their rows flash). */
      existing?: string[];
      /** Each link the host (or the window) refused, with why. */
      rejected?: RejectedLink[];
    };

/** Batch approval in the manifest (only when submission is Batch and 2+ are ready). */
export type BatchProps = {
  /** Ids of every application ready to submit, in list order. */
  ready: string[];
  /** createBatch then approveBatch with exactly these ids; rejects with a mono line. */
  onApprove: (name: string, ids: string[]) => Promise<void>;
};

export type ManifestProps = {
  /** Sorted and filtered, ready to render. */
  apps: DeckApp[];
  /** Every application, whatever the filter (the three big tallies). */
  counts: Tally;
  /** Round 4 (D15): the search and chips (manifest-filter.logic.ts); the tally cells set the
   * status chip too. */
  view: AppFilter;
  onView: (next: AppFilter) => void;
  /** The chips' counts, over what the search lets through. */
  chips: ChipCounts;
  /** A sent application has an outcome: the outcome chips show. */
  outcomes: boolean;
  /** The search field (`/` focuses it). */
  searchRef?: Ref<HTMLInputElement>;
  selectedId: string | null;
  hoverId: string | null;
  onHover: (id: string | null) => void;
  onSelect: (id: string) => void;
  /** Paste a job link: validated here, then added by the host. */
  onLaunch: (url: string) => Promise<LaunchResult>;
  /** No applications at all (not an empty filter): ghost row, lit dock. */
  firstRun?: boolean;
  /** Opens the launch pad as an overlay (the dock's roles chip). No chip without it. */
  onOpenPad?: () => void;
  /** Matched roles not yet on the chart: the chip reads `{n} ROLES`, or `+` at 0. */
  rolesCount?: number;
  /** One link or several (split on whitespace). Preferred over `onLaunch` when given. */
  onLaunchLinks?: (urls: string[]) => Promise<LaunchResult>;
  /** Present only while batch approval is on offer. */
  batch?: BatchProps;
};

/** The roles the launch pad lists (the host's ranked roles, minus those on the chart). */
export type RolesSearch = {
  status: "loading" | "ready" | "failed";
  roles: DeckRole[];
  total: number;
  boards: number;
  updatedAt: string | null;
  error: string | null;
};

export type LaunchPadProps = {
  /** `first-run`: centred over the empty chart, no close. `overlay`: opened from the dock chip. */
  variant: "first-run" | "overlay";
  search: RolesSearch;
  /** All links pasted at once (split on whitespace). */
  onLaunchLinks: (urls: string[]) => Promise<LaunchResult>;
  /** Adds matched roles by posting key. */
  onLaunchRoles: (roles: DeckRole[]) => Promise<LaunchResult>;
  onRefresh: () => void;
  /** Overlay only: Esc, outside click and the close button call it; focus returns to the chip. */
  onClose?: () => void;
};

export type ChartProps = {
  /** All apps, unfiltered. */
  apps: DeckApp[];
  /** Non-matching markers dim to 25%. */
  filter: Status | null;
  selectedId: string | null;
  hoverId: string | null;
  onHover: (id: string | null) => void;
  onSelect: (id: string) => void;
  /** Backdrop while a dossier is open, and behind every other view. */
  mode: "live" | "backdrop";
  /** The pad's words when nothing is on the chart (default `NOTHING IN FLIGHT`). */
  emptyLabel?: string;
};

export type DossierProps = {
  app: DeckApp;
  onClose: () => void;
  /** Home round: the sheet the route names (`#/deck/a/<id>/<sheet>`), brought to the front on
   * open and when the route changes it; null or absent: the usual front sheet. */
  sheet?: SheetId | null;
  /** The sheet in front changed (the deck writes it into the route with a replace). */
  onSheet?: (sheet: SheetId) => void;
};

export type SheetProps = { app: DeckApp; active: boolean; onJump: (sheet: SheetId) => void };

/*
 * DOM hooks (shared, do not rename):
 *   [data-flightdeck]  the shell root (shell/shell.tsx).
 *   [data-spin-sink]   around the top bar's compass: the chart writes `--spin` (deg) there, and
 *                      never on the shell root (a root custom property restyles the whole window).
 *   [data-marker=id]   one per chart marker.
 *   [data-row=id]      one per manifest row button (Esc returns focus here).
 *   [data-dock]        the launch dock <form>.
 *   [data-roles-chip]  the dock's roles chip (opens the pad; focus returns here when it closes).
 *   [data-first-run]   on the deck root while there are no applications at all.
 *   [data-pad="first-run" | "overlay" | "closed"]
 *                      the one persistent wrapper the launch pad renders in, in every state.
 *   [data-part="tally" | "list"]
 *                      direct children of the Manifest root, next to [data-dock].
 *
 * Keyboard: the deck closes the dossier on Escape unless the event was already handled —
 * a child that uses Escape itself must call `event.preventDefault()`.
 */
