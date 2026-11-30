// The one external store (design spec section 5): connection, host status, applications,
// roles, bank, devices, grants, usage, settings, terminal sessions, pair requests. Host events
// update it in place; connecting and `host://refetch` reload everything. Views read it through
// the hooks below and never call the transport themselves (actions.ts does).
// Shared file: other areas may add hooks and slices, not change these.

import { useMemo, useSyncExternalStore } from "react";
import type { DeckApp } from "../deck/model";
import { assignBearings, toDeck, toRole, type DeckRole } from "./adapter";
import type {
  AgentInfo,
  AgentKind,
  AiUseView,
  Application,
  BankSnapshot,
  BoardStatus,
  CatalogStatus,
  CheckSummary,
  Chat,
  ChatItem,
  Device,
  DeviceKind,
  EventEnvelope,
  Grant,
  HostStatus,
  PastApplication,
  PendingLink,
  PortalNote,
  PortalSession,
  RolesPage,
  Settings,
  TermSession,
  Tracking,
  UsageSummary,
} from "./gen";
import { mergeChatItems } from "./chat-items";
import { rankCatalog, rankEvent, setRankClock } from "./ranking";
import { mergeRolesPage, withRolesEvent } from "./roles-page";
import { nowMs, useNow } from "./time";
import { asHostError, type ConnView, type HostView, type Transport } from "./transport";

export type Loadable<T> = { status: "loading" } | { status: "ready"; value: T } | { status: "failed"; error: string };

/** A device that sent the right code and waits for this PC to accept (`pair.requested`). */
export type PairRequest = { pairingId: string; deviceName: string; kind: DeviceKind };

type CheckStep = { probe: string; index: number; passed: boolean };
type RunningCheck = {
  agent: AgentKind;
  probe: string;
  index: number;
  count: number;
  steps: readonly CheckStep[];
};

const NO_CHECKS = { running: null, summaries: {} };

export type StoreState = {
  conn: ConnView;
  host: HostView;
  sandbox: boolean;
  /** The page runs on the mock (browser demo or `nostavio --demo`). */
  demo: boolean;
  revokedBy: string | null;
  status: Loadable<HostStatus>;
  /** Most recently updated first. */
  apps: Loadable<Application[]>;
  roles: Loadable<RolesPage>;
  bank: Loadable<BankSnapshot>;
  devices: Loadable<Device[]>;
  grants: Loadable<Grant[]>;
  usage: Loadable<UsageSummary>;
  settings: Loadable<Settings>;
  aiUse: Loadable<AiUseView>;
  agents: Loadable<AgentInfo[]>;
  confinement: {
    running: RunningCheck | null;
    summaries: Partial<Record<AgentKind, CheckSummary>>;
  };
  terminals: Loadable<TermSession[]>;
  pairRequests: PairRequest[];
  /** Stable chart angle per application id. */
  bearings: Readonly<Record<string, number>>;
  /** Long-running calls in flight: task → when it started (window clock, ms). */
  long: Readonly<Record<string, number>>;
  /** The last failure of each long-running call, until it runs again. */
  longFailed: Readonly<Record<string, string>>;
  // Round 3. Jobs query results are NOT here: the Jobs page keeps its own (jobs/use-jobs.ts,
  // owner F), listening to `jobs.updated` / `jobs.marked` through `onHostEvent`.
  /** Every application's tracking row (`tracking.list`, `tracking.updated`). */
  tracking: Loadable<Tracking[]>;
  /** Boards the feed reads (`boards.list`, `boards.updated`). */
  boards: Loadable<BoardStatus[]>;
  /** Portal notes (`portal_notes.list`, `portal_notes.updated`). */
  portalNotes: Loadable<PortalNote[]>;
  /** Company-site sessions (`sessions.list`, `sessions.updated`). */
  sessions: Loadable<PortalSession[]>;
  /** Past applications from imported trackers (`history.list`; `import.apply` adds to it). */
  history: Loadable<PastApplication[]>;
  /** Every chat, most recently updated first (`chat.list`, `chat.updated`). */
  chats: Loadable<Chat[]>;
  /** Items per chat id, in order, merged by id (`chat.get`, `chat.item`, `chat.permission`); a chat
   *  not opened yet has no entry. */
  chatItems: Readonly<Record<string, readonly ChatItem[]>>;
  /** Web view: the pending link's code and page, for the window on the host PC only (from
   *  `website.link_start` / `website.link_view`; never in the status). Null while not linking. */
  webViewLink: PendingLink | null;
};

const LOADING = { status: "loading" } as const;

let state: StoreState = {
  conn: { state: "connecting" },
  host: { kind: "local" },
  sandbox: false,
  demo: false,
  revokedBy: null,
  status: LOADING,
  apps: LOADING,
  roles: LOADING,
  bank: LOADING,
  devices: LOADING,
  grants: LOADING,
  usage: LOADING,
  settings: LOADING,
  aiUse: LOADING,
  agents: LOADING,
  confinement: NO_CHECKS,
  terminals: LOADING,
  pairRequests: [],
  bearings: {},
  long: {},
  longFailed: {},
  tracking: LOADING,
  boards: LOADING,
  portalNotes: LOADING,
  sessions: LOADING,
  history: LOADING,
  chats: LOADING,
  chatItems: {},
  webViewLink: null,
};

const listeners = new Set<() => void>();
const eventListeners = new Set<(env: EventEnvelope) => void>();
let transport: Transport | null = null;

function subscribe(fn: () => void) {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
}

export function getState(): StoreState {
  return state;
}

/** Replace slices (immutably) and tell subscribers. */
export function setState(patch: Partial<StoreState> | ((s: StoreState) => Partial<StoreState>)): void {
  const next = typeof patch === "function" ? patch(state) : patch;
  const host = next.host;
  const switched = host && (host.kind !== state.host.kind || (host.kind === "remote" && state.host.kind === "remote" && host.id !== state.host.id));
  state = { ...state, ...(switched ? { confinement: NO_CHECKS, webViewLink: null } : {}), ...next };
  listeners.forEach((fn) => fn());
}

/** The transport the store was started with (actions.ts calls through it). */
export function getTransport(): Transport {
  if (!transport) throw new Error("the store has not been started");
  return transport;
}

/** Every host event, after the store has applied it (Terminals and Takeover listen here). */
export function onHostEvent(fn: (env: EventEnvelope) => void): () => void {
  eventListeners.add(fn);
  return () => {
    eventListeners.delete(fn);
  };
}

/* ------------------------------------------------------------------ */
/* Loading                                                            */
/* ------------------------------------------------------------------ */

async function load<K extends keyof StoreState>(key: K, run: () => Promise<StoreState[K] extends Loadable<infer T> ? T : never>) {
  try {
    const value = await run();
    setState({ [key]: { status: "ready", value } } as Partial<StoreState>);
  } catch (e) {
    setState({ [key]: { status: "failed", error: asHostError(e).message } } as Partial<StoreState>);
  }
}

let aiUseSeq = 0;
let agentsSeq = 0;

export function putAgents(value: AgentInfo[]): void {
  ++agentsSeq;
  setState({ agents: { status: "ready", value } });
}

export function finishConfinementCheck(summary: CheckSummary): void {
  setState(({ confinement }) => ({
    confinement: {
      running: confinement.running?.agent === summary.agent ? null : confinement.running,
      summaries: { ...confinement.summaries, [summary.agent]: summary },
    },
  }));
}

export async function reloadAgents(): Promise<AgentInfo[] | null> {
  const mine = ++agentsSeq;
  try {
    const value = await getTransport().call("agents.list", {});
    if (mine === agentsSeq) putAgents(value);
    return value;
  } catch (e) {
    if (mine === agentsSeq) setState({ agents: { status: "failed", error: asHostError(e).message } });
    return null;
  }
}

export async function reloadAiUse(): Promise<void> {
  const mine = ++aiUseSeq;
  try {
    const value = await getTransport().call("ai_use.get", {});
    if (mine === aiUseSeq) setState({ aiUse: { status: "ready", value } });
  } catch (e) {
    if (mine === aiUseSeq) setState({ aiUse: { status: "failed", error: asHostError(e).message } });
  }
}

/**
 * Read the roles page again (round 4 correction). Each read is numbered and only the newest
 * one's answer goes in, merged so the time never moves backwards (roles-page.ts); `replace`
 * (a full reload, possibly another PC) takes the answer as it is.
 */
let rolesSeq = 0;
export async function reloadRoles(replace = false): Promise<void> {
  const mine = ++rolesSeq;
  try {
    const page = await getTransport().call("roles.list", { page: 0, size: 30 });
    if (mine !== rolesSeq) return;
    setState((s) => ({ roles: { status: "ready", value: replace ? page : mergeRolesPage(s.roles.status === "ready" ? s.roles.value : null, page) } }));
  } catch (e) {
    if (mine !== rolesSeq) return;
    // A failed re-read keeps the page on screen; only a first read shows the failure.
    setState((s) => (s.roles.status === "ready" && !replace ? {} : { roles: { status: "failed", error: asHostError(e).message } }));
  }
}

/** A roles page read elsewhere (the pad's page 0) goes in as a newer read. */
export function putRolesPage(page: RolesPage): void {
  ++rolesSeq;
  setState((s) => ({ roles: { status: "ready", value: mergeRolesPage(s.roles.status === "ready" ? s.roles.value : null, page) } }));
}

function setApps(apps: Application[]) {
  const sorted = [...apps].sort((a, b) => (a.updated < b.updated ? 1 : a.updated > b.updated ? -1 : 0));
  setState((s) => ({ apps: { status: "ready", value: sorted }, bearings: assignBearings(sorted, s.bearings) }));
  wantVersions();
}

let bankRefetching = false;
/** An application names a version the bank does not list yet: fetch the bank once. */
function wantVersions() {
  const { apps, bank } = state;
  if (bankRefetching || apps.status !== "ready" || bank.status !== "ready" || !transport) return;
  const missing = apps.value.some((a) => a.versionId && !bank.value.versions.some((v) => v.id === a.versionId));
  if (!missing) return;
  bankRefetching = true;
  void load("bank", () => getTransport().call("bank.get", {})).finally(() => {
    bankRefetching = false;
  });
}

const refreshHooks = new Set<() => void>();

/** Run `fn` after every full reload (connecting, `host://refetch`), as views' own slices do. */
export function onRefreshAll(fn: () => void): () => void {
  refreshHooks.add(fn);
  return () => {
    refreshHooks.delete(fn);
  };
}

/** Reload everything the views show. */
export function refreshAll(): void {
  const t = getTransport();
  refreshHooks.forEach((fn) => fn());
  void load("status", () => t.call("sys.status", {}));
  void (async () => {
    try {
      const page = await t.call("apps.list", { filter: "all", page: 0, size: 500 });
      setApps(page.items);
    } catch (e) {
      setState({ apps: { status: "failed", error: asHostError(e).message } });
    }
  })();
  void reloadRoles(true);
  void load("bank", () => t.call("bank.get", {})).then(wantVersions);
  void load("devices", () => t.call("devices.list", {}));
  void load("grants", () => t.call("grants.list", {}));
  void load("usage", () => t.call("usage.get", {}));
  void load("settings", () => t.call("settings.get", {}));
  void reloadAiUse();
  void reloadAgents();
  void load("terminals", () => t.call("term.list", {}));
  // Round 3.
  void load("tracking", () => t.call("tracking.list", {}));
  void load("boards", () => t.call("boards.list", {}));
  void load("portalNotes", () => t.call("portal_notes.list", {}));
  void load("sessions", () => t.call("sessions.list", {}));
  // Round 5.
  void load("history", () => t.call("history.list", {}));
  void load("chats", () => t.call("chat.list", {}));
}

/** Round 5: put items into one chat's list (merged by id, kept in order). */
export function putChatItems(chatId: string, items: readonly ChatItem[], replace = false): void {
  setState((s) => ({ chatItems: { ...s.chatItems, [chatId]: mergeChatItems(replace ? [] : (s.chatItems[chatId] ?? []), items) } }));
}

/** Round 5: put one chat into the list (from an action's result), newest first. */
export function upsertChat(chat: Chat): void {
  setState((s) => {
    const others = s.chats.status === "ready" ? s.chats.value.filter((c) => c.id !== chat.id) : [];
    const value = [chat, ...others].sort((a, b) => (a.updated < b.updated ? 1 : a.updated > b.updated ? -1 : 0));
    return { chats: { status: "ready", value } };
  });
}

/** Put one tracking row in (from `tracking.updated` or an action's result). */
export function upsertTracking(row: Tracking): void {
  setState((s) => {
    if (s.tracking.status !== "ready") return { tracking: { status: "ready", value: [row] } };
    const others = s.tracking.value.filter((t) => t.applicationId !== row.applicationId);
    return { tracking: { status: "ready", value: [row, ...others] } };
  });
}

/** Put one application in (from an event or an action's result). */
/**
 * Put an application into the store, unless the store already holds a newer one. An action's
 * reply and the host's events travel separately through the bridge, so a reply (the application
 * as it was when the call returned) can arrive after the events that followed it.
 */
export function upsertApp(app: Application): void {
  if (state.apps.status !== "ready") return;
  const held = state.apps.value.find((a) => a.id === app.id);
  if (held && isOlder(app, held)) return;
  const list = state.apps.value.filter((a) => a.id !== app.id);
  setApps([app, ...list]);
}

/** `a` is an older snapshot of the same application than `b` (by the host's `updated`). */
export function isOlder(a: Pick<Application, "updated">, b: Pick<Application, "updated">): boolean {
  const ta = Date.parse(a.updated);
  const tb = Date.parse(b.updated);
  return Number.isFinite(ta) && Number.isFinite(tb) && ta < tb;
}

function updateApp(id: string, fn: (a: Application) => Application) {
  if (state.apps.status !== "ready") return;
  const list = state.apps.value;
  const i = list.findIndex((a) => a.id === id);
  if (i < 0) return;
  const next = list.slice();
  next[i] = fn(list[i]);
  setState({ apps: { status: "ready", value: next } });
}

function applyEvent(env: EventEnvelope) {
  const e = env.event;
  switch (e.type) {
    case "app.updated":
      upsertApp(e.data);
      break;
    case "need.raised":
      updateApp(e.data.applicationId, (a) =>
        a.needs.some((n) => n.id === e.data.need.id) ? a : { ...a, needs: [...a.needs, e.data.need] },
      );
      break;
    case "need.cleared":
      updateApp(e.data.applicationId, (a) => ({ ...a, needs: a.needs.filter((n) => n.id !== e.data.needId) }));
      break;
    case "roles.updated": {
      // The label follows the event itself; the rows follow the re-read.
      const data = e.data;
      setState((s) => {
        if (s.roles.status !== "ready") return {};
        const value = withRolesEvent(s.roles.value, data);
        return value === s.roles.value || !value ? {} : { roles: { status: "ready", value } };
      });
      void reloadRoles();
      break;
    }
    case "bank.updated":
      setState({ bank: { status: "ready", value: e.data } });
      break;
    case "usage.updated":
      setState({ usage: { status: "ready", value: e.data } });
      break;
    case "device.updated":
      setState((s) => {
        if (s.devices.status !== "ready") return {};
        const others = s.devices.value.filter((d) => d.id !== e.data.id);
        const at = s.devices.value.findIndex((d) => d.id === e.data.id);
        const value = at < 0 ? [...others, e.data] : s.devices.value.map((d) => (d.id === e.data.id ? e.data : d));
        return { devices: { status: "ready", value } };
      });
      break;
    case "sys.updated": {
      const before = state.status.status === "ready" ? state.status.value.webView : null;
      setState((s) => ({
        status: { status: "ready", value: e.data },
        sandbox: e.data.sandbox,
        webViewLink: e.data.webView.state === "linking" ? s.webViewLink : null,
      }));
      // Web view sets and clears the status address itself (linking, turning off, a website
      // disconnect): read the settings again so a later save never sends back an old address.
      if (webViewMoved(before, e.data.webView) && transport) void load("settings", () => getTransport().call("settings.get", {}));
      break;
    }
    case "term.closed":
      setState((s) =>
        s.terminals.status !== "ready"
          ? {}
          : {
              terminals: {
                status: "ready",
                value: s.terminals.value.map((t) => (t.id === e.data.sessionId ? { ...t, alive: false } : t)),
              },
            },
      );
      break;
    case "pair.requested":
      setState((s) =>
        s.pairRequests.some((r) => r.pairingId === e.data.pairingId) ? {} : { pairRequests: [...s.pairRequests, e.data] },
      );
      break;
    case "term.output":
    case "tab.frame":
      // These go down their own channels (term_attach, takeover_frames).
      break;
    // Round 3.
    case "tracking.updated":
      upsertTracking(e.data);
      break;
    case "boards.updated":
      setState({ boards: { status: "ready", value: e.data } });
      break;
    case "portal_notes.updated":
      setState({ portalNotes: { status: "ready", value: e.data } });
      break;
    case "sessions.updated":
      setState({ sessions: { status: "ready", value: e.data } });
      break;
    // Round 5.
    case "chat.updated":
      setState({ chats: { status: "ready", value: e.data } });
      break;
    case "chat.item":
      putChatItems(e.data.chatId, e.data.items);
      break;
    case "chat.permission":
      putChatItems(e.data.chatId, [e.data.item]);
      break;
    case "agents.updated":
      putAgents(e.data);
      void reloadAiUse();
      break;
    case "automation.check_progress": {
      const { agent, probe, index, count, passed } = e.data;
      const { confinement } = state;
      const current = confinement.running;
      const steps = current?.agent === agent ? current.steps : [];
      const finished = passed === null
        ? steps
        : [...steps.filter((step) => step.index !== index), { probe, index, passed }].sort((a, b) => a.index - b.index);
      setState({ confinement: { ...confinement, running: { agent, probe, index, count, steps: finished } } });
      break;
    }
    case "automation.check_finished":
      finishConfinementCheck(e.data);
      break;
    case "jobs.updated":
    case "jobs.marked":
    case "companies.icon_ready":
    case "import.found":
      // The Jobs page (jobs/use-jobs.ts), the icon cache (host/icons.ts) and, for Web view's
      // GitHub look-up, the import screen (import/session.ts `watchFound`) listen through
      // `onHostEvent`; nothing global changes.
      break;
    default: {
      // A new host event does not typecheck until it has a case above (the generated `Event`).
      const unhandled: never = e;
      void unhandled;
    }
  }
}

/**
 * Web view's state from an action's answer (`website.*`), with the same settings re-read; `link`
 * (from `website.link_start` / `website.link_view`): the pending code, kept while linking.
 */
export function putWebView(w: HostStatus["webView"], link?: PendingLink | null): void {
  const before = state.status.status === "ready" ? state.status.value.webView : null;
  setState((s) => ({
    ...(s.status.status === "ready" ? { status: { status: "ready" as const, value: { ...s.status.value, webView: w } } } : {}),
    webViewLink: w.state !== "linking" ? null : link !== undefined ? link : s.webViewLink,
  }));
  if (webViewMoved(before, w) && transport) void load("settings", () => getTransport().call("settings.get", {}));
}

/** Web view's link changed (its state, or the account it is connected through). */
export function webViewMoved(before: HostStatus["webView"] | null | undefined, after: HostStatus["webView"] | null | undefined): boolean {
  if (!before || !after) return false;
  return before.state !== after.state || before.account !== after.account;
}

/** Drop a pair request once it was accepted or rejected. */
export function dropPairRequest(pairingId: string): void {
  setState((s) => ({ pairRequests: s.pairRequests.filter((r) => r.pairingId !== pairingId) }));
}

/* ------------------------------------------------------------------ */
/* Long-running calls (`READING 12s`)                                 */
/* ------------------------------------------------------------------ */

/** Run a call that may take minutes, marked as `task` while it runs. A second start is ignored. */
export async function runLong<T>(task: string, run: () => Promise<T>): Promise<T | undefined> {
  if (state.long[task] !== undefined) return undefined;
  setState((s) => {
    const longFailed = { ...s.longFailed };
    delete longFailed[task];
    return { long: { ...s.long, [task]: nowMs() }, longFailed };
  });
  try {
    return await run();
  } catch (e) {
    setState((s) => ({ longFailed: { ...s.longFailed, [task]: asHostError(e).message } }));
    return undefined;
  } finally {
    setState((s) => {
      const long = { ...s.long };
      delete long[task];
      return { long };
    });
  }
}

/* ------------------------------------------------------------------ */
/* Start                                                              */
/* ------------------------------------------------------------------ */

/** Connect the store to a transport: events, connection changes, the first load. */
export async function startStore(t: Transport): Promise<void> {
  transport = t;
  setRankClock(nowMs);
  // The catalog's progress, however the status arrived (a load, `sys.updated`, an action).
  let catalog: CatalogStatus | null = null;
  subscribe(() => {
    const next = state.status.status === "ready" ? state.status.value.catalog : null;
    if (next === catalog) return;
    catalog = next;
    rankCatalog(next);
  });
  t.onEvent((env) => {
    applyEvent(env);
    rankEvent(env.event.type);
    eventListeners.forEach((fn) => fn(env));
  });
  t.onConn((conn) => {
    const was = state.conn.state;
    setState({ conn, ...(conn.state === "connected" ? { sandbox: conn.sandbox } : {}) });
    if ((conn.state === "connected" || conn.state === "demo") && was !== "connected" && was !== "demo") {
      void t.state().then((s) => setState({ host: s.host, revokedBy: s.revokedBy, sandbox: s.sandbox }));
      refreshAll();
    }
    if (conn.state === "connecting") void t.state().then((s) => setState({ host: s.host, revokedBy: s.revokedBy }));
  });
  t.onRefetch(() => refreshAll());
  const s = await t.state();
  setState({ conn: s.conn, host: s.host, sandbox: s.sandbox, demo: t.kind === "mock" || s.demo, revokedBy: s.revokedBy });
  if (s.conn.state === "connected" || s.conn.state === "demo") refreshAll();
}

/* ------------------------------------------------------------------ */
/* Hooks                                                              */
/* ------------------------------------------------------------------ */

/** Any slice; the selector must return a value already in the store (no new objects). */
export function useStore<T>(select: (s: StoreState) => T): T {
  return useSyncExternalStore(subscribe, () => select(state), () => select(state));
}

export function useConn(): Pick<StoreState, "conn" | "host" | "sandbox" | "demo" | "revokedBy"> {
  const conn = useStore((s) => s.conn);
  const host = useStore((s) => s.host);
  const sandbox = useStore((s) => s.sandbox);
  const demo = useStore((s) => s.demo);
  const revokedBy = useStore((s) => s.revokedBy);
  return useMemo(() => ({ conn, host, sandbox, demo, revokedBy }), [conn, host, sandbox, demo, revokedBy]);
}

export const useStatus = () => useStore((s) => s.status);
export const useApps = () => useStore((s) => s.apps);
export const useRoles = () => useStore((s) => s.roles);
export const useBank = () => useStore((s) => s.bank);
export const useDevices = () => useStore((s) => s.devices);
export const useGrants = () => useStore((s) => s.grants);
export const useSettings = () => useStore((s) => s.settings);
export const useUsage = () => useStore((s) => s.usage);
export const useTerminals = () => useStore((s) => s.terminals);
export const usePairRequests = () => useStore((s) => s.pairRequests);
/** Web view: the pending link's code and page (the window on the host PC only). */
export const useWebViewLink = () => useStore((s) => s.webViewLink);

// Round 3.
/** Every tracking row (most recently updated first). */
export const useTrackingAll = () => useStore((s) => s.tracking);
/** Boards the feed reads, with their sweep health. */
export const useBoards = () => useStore((s) => s.boards);
/** Every portal note, newest first. */
export const usePortalNotes = () => useStore((s) => s.portalNotes);
/** Every company-site session with its trust. */
export const useSessions = () => useStore((s) => s.sessions);

// Round 5.
/** Past applications from imported trackers, newest import first. */
export const useHistory = () => useStore((s) => s.history);
/** Every chat, most recently updated first. */
export const useChats = () => useStore((s) => s.chats);
/** One chat's items in order, or undefined until the chat was opened (`openChat`). */
export function useChatItems(chatId: string | null | undefined): readonly ChatItem[] | undefined {
  return useStore((s) => (chatId ? s.chatItems[chatId] : undefined));
}

/** One application's tracking row, or undefined (not loaded, or none). */
export function useTracking(applicationId: string | null | undefined): Tracking | undefined {
  return useStore((s) =>
    applicationId && s.tracking.status === "ready" ? s.tracking.value.find((t) => t.applicationId === applicationId) : undefined,
  );
}

/** The jobs catalog's work in progress (`sys.status.catalog`), or null before the status loads. */
export function useCatalog(): CatalogStatus | null {
  return useStore((s) => (s.status.status === "ready" ? s.status.value.catalog : null));
}

/** One host application, or undefined. */
export function useApp(id: string | null | undefined): Application | undefined {
  return useStore((s) => (id && s.apps.status === "ready" ? s.apps.value.find((a) => a.id === id) : undefined));
}

/** Seconds a long-running task has run, or null when it is not running (ticks each second). */
export function useLong(task: string): { seconds: number | null; failed: string | null } {
  const started = useStore((s) => s.long[task]);
  const failed = useStore((s) => s.longFailed[task] ?? null);
  const now = useNow(1000, started !== undefined);
  return { seconds: started === undefined ? null : Math.max(0, Math.floor((now - started) / 1000)), failed };
}

/** The deck's applications (adapter applied), most recently updated first. */
export function useDeckApps(): DeckApp[] {
  const apps = useApps();
  const bank = useBank();
  const bearings = useStore((s) => s.bearings);
  const tracking = useTrackingAll();
  const flying = apps.status === "ready" && apps.value.some((a) => a.status === "working" || a.status === "submitting");
  // Elapsed times tick only while something is in flight.
  const now = useNow(1000, flying);
  return useMemo(() => {
    if (apps.status !== "ready") return [];
    const b = bank.status === "ready" ? bank.value : null;
    const rows = new Map(tracking.status === "ready" ? tracking.value.map((t) => [t.applicationId, t] as const) : []);
    return apps.value.map((a) => toDeck(a, { bank: b, bearing: bearings[a.id] ?? 0, now, tracking: rows.get(a.id) ?? null }));
  }, [apps, bank, bearings, now, tracking]);
}

/** One application on the deck, or undefined. */
export function useDeckApp(id: string | null | undefined): DeckApp | undefined {
  const all = useDeckApps();
  return useMemo(() => all.find((a) => a.id === id), [all, id]);
}

/**
 * How many boards the feed reads, as the launch pad says it (`FROM 9 BOARDS`): the boards list
 * as `boards.updated` last sent it (so a removed board drops out at once), else the count the
 * roles page came with (the host's own fallback when the boards table is empty).
 */
export function boardCount(fromRoles: number, boards: Loadable<readonly unknown[]>): number {
  return boards.status === "ready" && boards.value.length > 0 ? boards.value.length : fromRoles;
}

/** Matched roles for the launch pad, without those already on the chart. */
export function useDeckRoles(): { status: Loadable<RolesPage>["status"]; roles: DeckRole[]; total: number; boards: number; updatedAt: string | null; error: string | null } {
  const roles = useRoles();
  const apps = useApps();
  const boards = useBoards();
  return useMemo(() => {
    if (roles.status !== "ready") {
      return { status: roles.status, roles: [], total: 0, boards: 0, updatedAt: null, error: roles.status === "failed" ? roles.error : null };
    }
    const taken = new Set(apps.status === "ready" ? apps.value.map((a) => a.posting) : []);
    const now = nowMs();
    const list = roles.value.items.filter((r) => !taken.has(r.posting.key)).map((r) => toRole(r, now));
    return {
      status: "ready",
      roles: list,
      total: Math.max(0, roles.value.total - (roles.value.items.length - list.length)),
      boards: boardCount(roles.value.boards, boards),
      updatedAt: roles.value.updatedAt,
      error: null,
    };
  }, [roles, apps, boards]);
}
