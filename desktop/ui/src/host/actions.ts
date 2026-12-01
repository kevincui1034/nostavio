// One typed function per user action (design spec section 2's closed list); each is one host
// call. Results that carry an application go into the store at once (the event follows).
// Errors reject with `HostError` (`code`, `message`, `data`). Long calls run through
// `runLong(task)` so their cards can show `READING 12s` (`useLong(task)`).
// Shared file: other areas may add actions, not change these.

import { toBase64 } from "./bytes";
import type {
  AddResult,
  AppSource,
  Application,
  BoardCandidate,
  BoardStatus,
  CompanyIcon,
  ExportFile,
  ExportFormat,
  JobCard,
  JobDetail,
  JobFilters,
  JobMarkAction,
  JobPoint,
  JobsPage,
  JobsSearchParams,
  NoteAddParams,
  Portal,
  PortalNote,
  PortalSession,
  PostingSnapshot,
  TenantTrust,
  Tracking,
  TrackingPatch,
  BankPatch,
  BankSnapshot,
  Device,
  Grant,
  HostStatus,
  LibraryAnswer,
  PairCode,
  PairConfirmResult,
  RepoConnectResult,
  RepoKind,
  RepoSource,
  RolesPage,
  PendingLink,
  Settings,
  WebViewStatus,
  Skill,
  SkillCategory,
  TemplatePreview,
  TermSession,
  TakeoverInfo,
  TabInput,
  ChromeStatus,
} from "./gen";
import { rankAbandoned, rankStarted } from "./ranking";
import { dropPairRequest, getState, getTransport, putRolesPage, putWebView as putWebViewStatus, runLong, setState, upsertApp, upsertTracking } from "./store";
import { optimistic, previewConfirmBullets, previewRemoveBullet, previewSkills } from "./bank-preview";
import { HostError, type HostEntry, type PickKind, type PickedFile, type PickFilesRequest } from "./transport";
import type { FileDrop, Unsubscribe } from "./transport";

const t = () => getTransport();

function keep(app: Application): Application {
  upsertApp(app);
  return app;
}

/** Long-running task names (`useLong(LONG.import)`). */
export const LONG = {
  import: "import",
  template: "template",
  connectRepo: "repo:connect",
  syncRepo: (repoId: string) => `repo:${repoId}`,
  chrome: "chrome",
  pair: "pair",
} as const;

/* ------------------------------------------------------------------ */
/* Applications                                                       */
/* ------------------------------------------------------------------ */

/** Paste one or more employer links. `source` is tracking's `FROM LINK` (default). */
export async function addLinks(links: string[], source: AppSource = "link"): Promise<AddResult> {
  const r = await t().call("apps.add_links", { links, source });
  r.added.forEach(upsertApp);
  return r;
}

/** Add matched roles by posting key (`role.id`). `source`: `pad` (default), `jobs`, `company`. */
export async function addRoles(keys: string[], source: AppSource = "pad"): Promise<AddResult> {
  const r = await t().call("apps.add_posting", { keys, source });
  r.added.forEach(upsertApp);
  return r;
}

/** Answer a need. `remember` saves a question's answer to the library. */
export async function answerNeed(applicationId: string, needId: string, value: string, remember = false): Promise<Application> {
  return keep(await t().call("apps.answer", { applicationId, needId, value, save: remember }));
}

/** Round 7: change an answer the form holds, in the submit review (set on the form, kept as yours). */
export async function editAnswer(applicationId: string, question: string, value: string): Promise<Application> {
  return keep(await t().call("apps.edit_answer", { applicationId, question, value }));
}

export async function approveVersion(applicationId: string, versionId: string): Promise<Application> {
  return keep(await t().call("apps.approve_version", { applicationId, versionId }));
}

/** The only place a single submission is approved. */
export async function approveSubmit(applicationId: string): Promise<Application> {
  return keep(await t().call("apps.approve_submit", { applicationId }));
}

export async function stopApp(applicationId: string, reason?: string): Promise<Application> {
  return keep(await t().call("apps.stop", { applicationId, reason: reason ?? null }));
}

export async function retryApp(applicationId: string): Promise<Application> {
  return keep(await t().call("apps.retry", { applicationId }));
}

/** Settle a `Check it` (uncertain) submission. */
export async function reconcile(applicationId: string, submitted: boolean, confirmationId?: string): Promise<Application> {
  return keep(await t().call("apps.reconcile", { applicationId, submitted, confirmationId: confirmationId ?? null }));
}

/** A named batch over ready applications; then `approveBatch`. */
export async function createBatch(name: string, applicationIds: string[], expires?: string): Promise<Grant> {
  const g = await t().call("batch.create", { name, applicationIds, expires: expires ?? null });
  setState((s) => (s.grants.status === "ready" ? { grants: { status: "ready", value: [g, ...s.grants.value] } } : {}));
  return g;
}

export async function approveBatch(grantId: string): Promise<Grant> {
  return t().call("batch.approve", { grantId });
}

export async function revokeBatch(grantId: string): Promise<Grant> {
  return t().call("batch.revoke", { grantId });
}

/** Open the PDF this application uploads (fetched, written to temp, opened). */
export function openResumePdf(applicationId: string): Promise<string> {
  return t().openPdf({ applicationId });
}

export function openVersionPdf(versionId: string): Promise<string> {
  return t().openPdf({ versionId });
}

/** `https:` links only (the posting, a board). */
export function openUrl(url: string): Promise<void> {
  return t().openUrl(url);
}

/** A file the host named (template preview) or the window wrote. */
export function openPath(path: string): Promise<void> {
  return t().openPath(path);
}

/** Open (or focus) the takeover window for this application. */
export function takeOver(applicationId: string, company?: string): Promise<void> {
  return t().takeoverOpen(applicationId, company);
}

/* ------------------------------------------------------------------ */
/* Roles                                                              */
/* ------------------------------------------------------------------ */

/** A page of matched roles (the pad's `See all` paging). Page 0 also refreshes the store. */
export async function loadRoles(page: number, size = 30): Promise<RolesPage> {
  const r = await t().call("roles.list", { page, size });
  if (page === 0) putRolesPage(r);
  return r;
}

/**
 * Ask the feed for fresh roles (`roles.updated` follows). `REFRESHING` shows from the press
 * until the sweep is through (host/ranking.ts), however long it takes.
 */
export async function refreshRoles(): Promise<void> {
  rankStarted("refresh");
  try {
    await t().call("roles.refresh", {});
  } catch (e) {
    rankAbandoned("refresh");
    throw e;
  }
}

/** A change the host re-ranks the catalog for has been saved (`RANKING` until it is through). */
function reranks<T>(cause: "rules" | "skills", call: Promise<T>): Promise<T> {
  return call.then((v) => {
    rankStarted(cause);
    return v;
  });
}

/* ------------------------------------------------------------------ */
/* Bank                                                               */
/* ------------------------------------------------------------------ */

export function pickFile(kind: PickKind): Promise<string | null> {
  return t().pickFile(kind);
}

/** `pick_files`: several files of these kinds (empty when cancelled); a rules file with its text. */
export function pickFiles(req: PickFilesRequest): Promise<PickedFile[]> {
  return t().pickFiles(req);
}

/** System files dragged onto the window, with their paths (area 3). A no-op on the mock. */
export function onFileDrop(fn: (drop: FileDrop) => void): Unsubscribe {
  return t().onFileDrop?.(fn) ?? (() => {});
}

/** Import a résumé file on the host PC (long: `useLong(LONG.import)`). */
export function importResume(path: string): Promise<unknown> {
  return runLong(LONG.import, async () => {
    await t().call("bank.import_resume", { path });
    const [status, bank] = await Promise.all([t().call("sys.status", {}), t().call("bank.get", {})]);
    setState({ status: { status: "ready", value: status }, bank: { status: "ready", value: bank } });
  });
}

export async function updateBank(patch: BankPatch): Promise<BankSnapshot> {
  const b = await t().call("bank.update", { patch });
  setState({ bank: { status: "ready", value: b } });
  return b;
}

export function addSkill(name: string, category: SkillCategory | null = null, aliases: string[] = []): Promise<Skill> {
  return reranks("skills", t().call("skills.add", { name, category, aliases }));
}

export async function removeSkill(skillId: string): Promise<void> {
  await reranks("skills", t().call("skills.remove", { skillId }));
}

export function confirmSkill(skillId: string, confirmed = true): Promise<Skill> {
  return reranks("skills", t().call("skills.confirm", { skillId, confirmed }));
}

export async function dismissSkill(skillId: string): Promise<void> {
  await t().call("skills.dismiss", { skillId });
}

/**
 * Connect a local folder or a clone URL (long: `useLong(LONG.connectRepo)`). Round 4: the
 * result says `mergedInto` (the existing project it attached to), remembered for its row.
 */
export async function connectRepo(source: string, kind: RepoKind): Promise<RepoConnectResult | undefined> {
  const r = await runLong(LONG.connectRepo, () => t().call("repos.connect", { source, kind }));
  if (r?.mergedInto) mergedRepos.set(r.id, r.mergedInto);
  return r;
}

/** Round 4: repositories this window connected that attached to an existing project. */
const mergedRepos = new Map<string, string>();

/** The project a repository connected in this session attached to (`ADDED TO <project>`). */
export function mergedInto(repoId: string): string | null {
  return mergedRepos.get(repoId) ?? null;
}

/* Round 4 (window B): bulk decisions and bullet edits, shown at once, rolled back on refusal. */

const bankNow = (): BankSnapshot | null => {
  const b = getState().bank;
  return b.status === "ready" ? b.value : null;
};
const putBank = (value: BankSnapshot) => setState({ bank: { status: "ready", value } });

/** Confirm proposed skills (`ids` empty: every proposed one). */
export function confirmSkills(ids: string[]): Promise<BankSnapshot> {
  return reranks("skills", optimistic({ read: bankNow, write: putBank, apply: (b) => previewSkills(b, ids, "confirm"), call: () => t().call("bank.confirm_skills", { ids }) }));
}

/** Dismiss proposed skills (`ids` empty: every proposed one). */
export function dismissSkills(ids: string[]): Promise<BankSnapshot> {
  return reranks("skills", optimistic({ read: bankNow, write: putBank, apply: (b) => previewSkills(b, ids, "dismiss"), call: () => t().call("bank.dismiss_skills", { ids }) }));
}

/** Confirm proposed bullets of one note (`bulletIds` empty: all of them). */
export function confirmBullets(noteId: string, bulletIds: string[]): Promise<BankSnapshot> {
  return optimistic({
    read: bankNow,
    write: putBank,
    apply: (b) => previewConfirmBullets(b, noteId, bulletIds),
    call: () => t().call("bank.confirm_bullets", { noteId, bulletIds }),
  });
}

/** Remove one bullet (confirmed or proposed) from one note. */
export function removeBullet(noteId: string, bulletId: string): Promise<BankSnapshot> {
  return optimistic({
    read: bankNow,
    write: putBank,
    apply: (b) => previewRemoveBullet(b, noteId, bulletId),
    call: () => t().call("bank.remove_bullet", { noteId, bulletId }),
  });
}

export function syncRepo(repoId: string): Promise<RepoSource | undefined> {
  return runLong(LONG.syncRepo(repoId), () => t().call("repos.sync", { repoId }));
}

export async function removeRepo(repoId: string): Promise<void> {
  await t().call("repos.remove", { repoId });
}

export function setAnswer(answer: LibraryAnswer): Promise<LibraryAnswer> {
  return t().call("answers.set", { answer, remove: false });
}

export function removeAnswer(answer: LibraryAnswer): Promise<LibraryAnswer> {
  return t().call("answers.set", { answer, remove: true });
}

/**
 * Rebuild a layout file as a template (long: `useLong(LONG.template)`). `confirm`: the person
 * said yes to this run (AI USE `templateRebuild` on Ask); without it an asking gate refuses
 * with `conflict`.
 */
export function rebuildTemplate(path: string, confirm = false): Promise<TemplatePreview | undefined> {
  return runLong(LONG.template, () => t().call("bank.rebuild_template", { path, confirm }));
}

export async function approveTemplate(templateId: string, fullLineBullets: boolean): Promise<Settings> {
  const s = await t().call("bank.approve_template", { templateId, fullLineBullets });
  setState({ settings: { status: "ready", value: s } });
  return s;
}

/* ------------------------------------------------------------------ */
/* Settings                                                           */
/* ------------------------------------------------------------------ */

/** Save at once; on failure the store keeps (restores) the old value and this rejects. */
export async function saveSettings(next: Settings): Promise<Settings> {
  const before = getState().settings;
  setState({ settings: { status: "ready", value: next } });
  try {
    const s = await t().call("settings.set", { settings: next });
    setState({ settings: { status: "ready", value: s } });
    if (before.status === "ready" && changesRanking(before.value, s)) rankStarted("rules");
    return s;
  } catch (e) {
    setState({ settings: before });
    throw e;
  }
}

/** The parts of the settings the host ranks the catalog by (saving them re-ranks it). */
export function changesRanking(a: Settings, b: Settings): boolean {
  return JSON.stringify(a.matchRules) !== JSON.stringify(b.matchRules) || JSON.stringify(a.preferences) !== JSON.stringify(b.preferences);
}

/**
 * Round 4: save a change made to the settings as they are now in the store (a debounced block
 * saves its own part over whatever other sections saved meanwhile).
 */
export function patchSettings(change: (s: Settings) => Settings): Promise<Settings> {
  const cur = getState().settings;
  if (cur.status !== "ready") return Promise.reject(new HostError("unavailable", "Settings are not loaded"));
  return saveSettings(change(cur.value));
}

/** Write-only: the token is never read back. Empty clears it. */
export async function setWebsiteToken(token: string): Promise<void> {
  await t().call("website.set_token", { token });
}

/* Web view (plans/nostavio-web-view-link.md §4): host PC only; each answers with Web view's
 * state, put into the status at once (the host's `sys.updated` follows). */

function putWebView(w: WebViewStatus): WebViewStatus {
  putWebViewStatus(w);
  return w;
}

/** Turn Web view on: the host asks the website for a code and waits for the sign-in. */
export async function linkWebView(): Promise<WebViewStatus> {
  const r = await t().call("website.link_start", {});
  putWebViewStatus(r.webView, r.link);
  return r.webView;
}

/** The pending link's code and page again (after leaving Settings, a reload): the window on the
 *  host PC only. */
export async function loadWebViewLink(): Promise<PendingLink | null> {
  const link = await t().call("website.link_view", {});
  const cur = getState().status;
  if (cur.status === "ready") putWebViewStatus(cur.value.webView, link);
  return link;
}

/** Stop waiting for the sign-in (or clear a link that failed). */
export async function cancelWebView(): Promise<WebViewStatus> {
  return putWebView(await t().call("website.link_cancel", {}));
}

/** Turn Web view off: the host disconnects this PC on the website and forgets the link. */
export async function unlinkWebView(): Promise<WebViewStatus> {
  return putWebView(await t().call("website.unlink", {}));
}

/** Security round (H7): the answer to a GitHub name the website's re-check showed (`Look up`
 *  is `lookUp: true`, `Not now` false). The window on the host PC only; the host clears the
 *  offer either way, and a look-up raises `import.found` like the first one. */
export async function answerGithubOffer(lookUp: boolean): Promise<WebViewStatus> {
  return putWebView(await t().call("website.github_offer", { lookUp }));
}

export async function setupChrome(): Promise<ChromeStatus | undefined> {
  const chrome = await runLong(LONG.chrome, () => t().call("setup.chrome_profile", {}));
  // The host answers with Chrome's new state and raises no `sys.updated` for it: keep it.
  if (chrome) setState((s) => (s.status.status === "ready" ? { status: { status: "ready", value: { ...s.status.value, chrome } } } : {}));
  return chrome;
}

/** A terminal the host opened goes into the store's terminals at once (the Terminals tab shows it). */
function keepTerminal(s: TermSession): TermSession {
  setState((st) => (st.terminals.status === "ready" ? { terminals: { status: "ready", value: [...st.terminals.value.filter((x) => x.id !== s.id), s] } } : {}));
  return s;
}

/**
 * `Install Claude Code`: the host runs Anthropic's installer (the line in
 * `HostStatus.claudeInstallCommand`, never one the window sends) in a terminal of its own and
 * answers that terminal. This PC only; a running install is answered again.
 */
export async function installClaude(): Promise<TermSession> {
  return keepTerminal(await t().call("setup.install_claude", {}));
}

/** `Sign in` for Claude Code on this PC: a host terminal that runs the Claude Code it found. */
export async function signInClaude(): Promise<TermSession> {
  return keepTerminal(await t().call("setup.sign_in_claude", {}));
}

export function refreshStatus(): Promise<HostStatus> {
  return t().call("sys.status", {}).then((s) => {
    setState({ status: { status: "ready", value: s } });
    return s;
  });
}

/* ------------------------------------------------------------------ */
/* Terminals                                                          */
/* ------------------------------------------------------------------ */

export async function openTerminal(cols: number, rows: number, title?: string): Promise<TermSession> {
  const s = await t().call("term.open", { cols, rows, shell: null, cwd: null, title: title ?? null });
  setState((st) => (st.terminals.status === "ready" ? { terminals: { status: "ready", value: [...st.terminals.value, s] } } : {}));
  return s;
}

/** Keys and paste, as text or bytes. */
export async function termInput(sessionId: string, data: string | Uint8Array): Promise<void> {
  await t().call("term.input", { sessionId, data: toBase64(data) });
}

export async function termResize(sessionId: string, cols: number, rows: number): Promise<void> {
  await t().call("term.resize", { sessionId, cols, rows });
}

export async function closeTerminal(sessionId: string): Promise<void> {
  await t().call("term.close", { sessionId });
}

/** Attach a screen: bytes arrive in order through `onData` (see transport.ts `TermChunk`). */
export function attachTerminal(...args: Parameters<ReturnType<typeof getTransport>["termAttach"]>) {
  return t().termAttach(...args);
}

/** Area 5: reload the session list (`term.list`, on entering Terminals). */
export async function refreshTerminals(): Promise<TermSession[]> {
  const list = await t().call("term.list", {});
  setState({ terminals: { status: "ready", value: list } });
  return list;
}

/** Area 5: close a tab. The host kills the shell (if running) and forgets the session. */
export async function closeTerminalTab(sessionId: string): Promise<void> {
  await t().call("term.close", { sessionId });
  setState((st) =>
    st.terminals.status === "ready" ? { terminals: { status: "ready", value: st.terminals.value.filter((s) => s.id !== sessionId) } } : {},
  );
}

/** Area 5: a new PowerShell on the host, put in the list even when the list had not loaded. */
export async function openTerminalTab(cols: number, rows: number): Promise<TermSession> {
  const s = await t().call("term.open", { cols, rows, shell: null, cwd: null, title: null });
  setState((st) => {
    const list = st.terminals.status === "ready" ? st.terminals.value.filter((x) => x.id !== s.id) : [];
    return { terminals: { status: "ready", value: [...list, s] } };
  });
  return s;
}

/* ------------------------------------------------------------------ */
/* Takeover                                                           */
/* ------------------------------------------------------------------ */

export function takeoverStart(applicationId: string): Promise<TakeoverInfo> {
  return t().call("tab.takeover_start", { applicationId });
}

export async function tabInput(applicationId: string, input: TabInput): Promise<void> {
  await t().call("tab.input", { applicationId, input });
}

export async function takeoverEnd(applicationId: string): Promise<void> {
  await t().call("tab.takeover_end", { applicationId });
}

/** Newest-only frames for the takeover canvas. */
export function takeoverFrames(...args: Parameters<ReturnType<typeof getTransport>["takeoverFrames"]>) {
  return t().takeoverFrames(...args);
}

/* ------------------------------------------------------------------ */
/* Devices and pairing                                                */
/* ------------------------------------------------------------------ */

export function startPairing(): Promise<PairCode> {
  return t().call("pair.start", {});
}

export async function confirmPair(pairingId: string, accept: boolean): Promise<PairConfirmResult> {
  const r = await t().call("pair.confirm", { pairingId, accept });
  dropPairRequest(pairingId);
  return r;
}

export function revokeDevice(deviceId: string): Promise<Device> {
  return t().call("devices.revoke", { deviceId });
}

/* ------------------------------------------------------------------ */
/* Hosts (this PC and paired PCs)                                     */
/* ------------------------------------------------------------------ */

export function listHosts(): Promise<HostEntry[]> {
  return t().hosts();
}

/** `"local"` or a saved id. The store reloads when the new host connects. */
export function switchHost(id: string): Promise<HostEntry[]> {
  return t().switchHost(id);
}

export function forgetHost(id: string): Promise<HostEntry[]> {
  return t().forgetHost(id);
}

/** Pair with another PC (address and its one-time code); resolves once that PC accepts. */
export function pairWithPc(addr: string, code: string): Promise<HostEntry> {
  return t().pair(addr, code);
}

/** `Cancel` on `WAITING FOR THAT PC`: abandons the attempt; if that PC accepts later, nothing switches. */
export function cancelPairing(): Promise<void> {
  return t().pairCancel();
}

/* ------------------------------------------------------------------ */
/* Round 3: jobs (the Jobs page keeps its own results: jobs/use-jobs.ts) */
/* ------------------------------------------------------------------ */

/** One page of jobs (`limit` at most 100); facets when `facets` is set. */
export function searchJobs(params: JobsSearchParams): Promise<JobsPage> {
  return t().call("jobs.search", params);
}

/** The field drawing's dots for a query. */
export function jobPoints(query: string, filters: JobFilters): Promise<JobPoint[]> {
  return t().call("jobs.points", { query, filters });
}

/** One job's detail. */
export function getJob(key: string): Promise<JobDetail> {
  return t().call("jobs.get", { key });
}

/** Save, unsave, hide, unhide or mark viewed (at most 200 keys); the cards after it. */
export function markJobs(keys: string[], mark: JobMarkAction): Promise<JobCard[]> {
  return t().call("jobs.mark", { keys, mark });
}

/** The user looked at the Jobs page (the `NEW` tally starts again). */
export async function jobsSeen(): Promise<void> {
  await t().call("jobs.seen", {});
}

/** `Launch` from the Jobs page (or a company's roles): adds the postings to the deck. */
export function launchJobs(keys: string[], source: AppSource = "jobs"): Promise<AddResult> {
  return addRoles(keys, source);
}

/* ------------------------------------------------------------------ */
/* Round 3: boards and companies                                      */
/* ------------------------------------------------------------------ */

export async function listBoards(): Promise<BoardStatus[]> {
  const boards = await t().call("boards.list", {});
  setState({ boards: { status: "ready", value: boards } });
  return boards;
}

/** The live preview of a careers page link (`GREENHOUSE · acme`, or not a board). */
export function resolveBoard(url: string): Promise<BoardCandidate> {
  return t().call("boards.resolve", { url });
}

/** Add a board and sweep it once. `domain` only on the host PC (a remote PC is refused). */
export function addBoard(url: string, company?: string | null, domain?: string | null): Promise<BoardStatus> {
  return t().call("boards.add", { url, company: company ?? null, domain: domain ?? null });
}

export async function removeBoard(portal: Portal, board: string): Promise<void> {
  await t().call("boards.remove", { portal, board });
}

/** Cached company icons (at most 64 ids; never a fetch). The Jobs page goes through host/icons.ts. */
export function companyIcons(ids: string[]): Promise<CompanyIcon[]> {
  return t().call("companies.icons", { ids });
}

/** Set a company's domain (host PC only); `null` clears it. */
export async function setCompanyDomain(companyId: string, domain: string | null): Promise<void> {
  await t().call("companies.set_domain", { companyId, domain });
}

/* ------------------------------------------------------------------ */
/* Round 3: tracking                                                  */
/* ------------------------------------------------------------------ */

export async function listTracking(): Promise<Tracking[]> {
  const rows = await t().call("tracking.list", {});
  setState({ tracking: { status: "ready", value: rows } });
  return rows;
}

/** One change to an application's tracking (outcome, notes, follow-up, `Not yet`). */
export async function setTracking(applicationId: string, patch: TrackingPatch): Promise<Tracking> {
  const row = await t().call("tracking.set", { applicationId, patch });
  upsertTracking(row);
  return row;
}

/** The posting as it was when the application was sent. */
export function appSnapshot(applicationId: string): Promise<PostingSnapshot> {
  return t().call("apps.snapshot", { applicationId });
}

/** Every application with its tracking as a file (CSV). */
export function exportApps(format: ExportFormat = "csv"): Promise<ExportFile> {
  return t().call("apps.export", { format });
}

/** Save the export where the user chooses (the Save dialog; the browser demo: a download). Null when cancelled. */
export function saveExport(file: ExportFile): Promise<string | null> {
  return t().saveFile({ fileName: file.fileName, mime: file.mime, data: file.data });
}

/* ------------------------------------------------------------------ */
/* Round 3: portal notes and sessions                                 */
/* ------------------------------------------------------------------ */

export async function listPortalNotes(): Promise<PortalNote[]> {
  const notes = await t().call("portal_notes.list", {});
  setState({ portalNotes: { status: "ready", value: notes } });
  return notes;
}

export function decideNote(id: string, accept: boolean): Promise<PortalNote> {
  return t().call("portal_notes.decide", { id, accept });
}

export function addNote(note: NoteAddParams): Promise<PortalNote> {
  return t().call("portal_notes.add", note);
}

export async function removeNote(id: string): Promise<void> {
  await t().call("portal_notes.remove", { id });
}

export async function listSessions(): Promise<PortalSession[]> {
  const sessions = await t().call("sessions.list", {});
  setState({ sessions: { status: "ready", value: sessions } });
  return sessions;
}

/** Switch a company site to `Continue by itself` / `Submit on approval` (host PC only). */
export function setTrust(portal: Portal, tenant: string, trust: TenantTrust): Promise<PortalSession> {
  return t().call("sessions.set_trust", { portal, tenant, trust });
}
