// Round 5 actions: the Chat tab and what the agents may do (`plans/nostavio-chat-permissions.md`
// §7, §9.4). One function per host call. Results go into the store at once (the events follow).
// Owner after the foundation: area G.
//
// Agent permissions and chat read-only state are held here. The detected agents are shared
// through the host store with Settings and boarding.

import { useSyncExternalStore } from "react";
import type { AgentInfo, AgentKind, AgentPerms, AgentPermsView, Chat, ChatItem, ChatView, PermissionDecision, TermSession } from "./gen";
import { getTransport, putAgents, putChatItems, reloadAgents, setState, upsertChat, useStore } from "./store";
import { asHostError } from "./transport";

const t = () => getTransport();

export async function listChats(): Promise<Chat[]> {
  const chats = await t().call("chat.list", {});
  setState({ chats: { status: "ready", value: chats } });
  return chats;
}

/**
 * Open a chat: its items into the store (`useChatItems(id)`). Merged, not replaced: events that
 * arrived while the answer travelled are newer than it, and the merge keeps the copy further
 * along (host/chat-items.ts).
 */
export async function openChat(id: string): Promise<ChatView> {
  const view = await t().call("chat.get", { id });
  upsertChat(view.chat);
  putChatItems(id, view.items);
  putReadOnly(id, view.readOnly);
  putFolder(id, { missing: view.folderMissing, branch: view.branch });
  return view;
}

/** A chat in a folder on the host, on a detected agent, with a model (empty: the agent's default). */
export async function newChat(cwd: string, agent: AgentKind, model = ""): Promise<Chat> {
  const chat = await t().call("chat.new", { cwd, agent, model });
  upsertChat(chat);
  putChatItems(chat.id, [], true);
  putReadOnly(chat.id, null);
  return chat;
}

/** The chat's model from its next turn (empty: the agent's default). */
export async function setChatModel(id: string, model: string): Promise<Chat> {
  const chat = await t().call("chat.set_model", { id, model });
  upsertChat(chat);
  return chat;
}

/**
 * Continue the chat on another detected agent: the next turn starts a new session; the host adds
 * a `divider` item (it arrives as `chat.item`). The chat can take messages again.
 */
export async function setChatAgent(id: string, agent: AgentKind, model: string): Promise<Chat> {
  const chat = await t().call("chat.set_agent", { id, agent, model });
  upsertChat(chat);
  putReadOnly(id, null);
  return chat;
}

/** Send a message: the turn starts (items follow as `chat.item`). */
export async function sendChat(id: string, text: string): Promise<Chat> {
  const chat = await t().call("chat.send", { id, text });
  upsertChat(chat);
  return chat;
}

export async function stopChat(id: string): Promise<Chat> {
  const chat = await t().call("chat.stop", { id });
  upsertChat(chat);
  return chat;
}

/** Answer a permission card (`always`: allow, and add the command's prefix to the list). */
export async function decide(chatId: string, requestId: string, decision: PermissionDecision): Promise<ChatItem> {
  const item = await t().call("chat.decide", { requestId, decision, chatId });
  putChatItems(chatId, [item]);
  if (decision === "always") void loadAgentPerms();
  return item;
}

export async function renameChat(id: string, title: string): Promise<Chat> {
  const chat = await t().call("chat.rename", { id, title });
  upsertChat(chat);
  return chat;
}

/** Remove a chat (the agent's own transcript stays). */
export async function removeChat(id: string): Promise<void> {
  await t().call("chat.remove", { id });
  setState((s) => {
    const chatItems = { ...s.chatItems };
    delete chatItems[id];
    return { chats: s.chats.status === "ready" ? { status: "ready", value: s.chats.value.filter((c) => c.id !== id) } : s.chats, chatItems };
  });
}

/**
 * `Open in terminal`: the agent's own resume command in the Terminals tab; the chat locks until
 * it ends. The session goes into the store's terminals at once (the Terminals tab shows it).
 */
export async function openInTerminal(id: string): Promise<TermSession> {
  const session = await t().call("chat.open_terminal", { id });
  setState((s) => (s.terminals.status === "ready" ? { terminals: { status: "ready", value: [...s.terminals.value.filter((x) => x.id !== session.id), session] } } : {}));
  return session;
}

/** `Bring it back` from the terminal. */
export async function releaseChat(id: string): Promise<Chat> {
  const chat = await t().call("chat.release", { id });
  upsertChat(chat);
  return chat;
}

/** The shell can pick files for the composer's `+` (this PC only; the caller checks that). */
export function canPickFiles(): boolean {
  return true;
}

/** The composer's `+`: files of any kind picked starting in the chat's folder, or null when cancelled. */
export async function pickChatFiles(dir: string): Promise<string[] | null> {
  const picked = await t().pickFiles({ kinds: ["any"], multiple: true, dir });
  return picked.length > 0 ? picked.map((f) => f.path) : null;
}

/* ------------------------------------------------------------------ */
/* The chat's folder as the host sees it (`ChatView.folderMissing`,   */
/* `ChatView.branch`), read with each `chat.get`                      */
/* ------------------------------------------------------------------ */

export type FolderState = { missing: boolean; branch: string | null };
const NO_FOLDER: FolderState = { missing: false, branch: null };
const folders = new Map<string, FolderState>();
const folderListeners = new Set<() => void>();

function putFolder(id: string, next: FolderState): void {
  const was = folders.get(id) ?? NO_FOLDER;
  if (was.missing === next.missing && was.branch === next.branch) return;
  folders.set(id, next);
  folderListeners.forEach((fn) => fn());
}

/** Whether the chat's folder is gone, and its git branch, as the host last said (`chat.get`). */
export function useFolder(id: string): FolderState {
  return useSyncExternalStore(
    (fn) => {
      folderListeners.add(fn);
      return () => folderListeners.delete(fn);
    },
    () => folders.get(id) ?? NO_FOLDER,
    () => folders.get(id) ?? NO_FOLDER,
  );
}

/** Read the chat again for its folder state (after a send was refused, after a turn). */
export async function refreshFolder(id: string): Promise<FolderState> {
  const view = await t().call("chat.get", { id });
  putFolder(id, { missing: view.folderMissing, branch: view.branch });
  return { missing: view.folderMissing, branch: view.branch };
}

/* ------------------------------------------------------------------ */
/* Read-only chats (`ChatView.readOnly`: the agent is gone)           */
/* ------------------------------------------------------------------ */

const readOnly = new Map<string, string>();
const readOnlyListeners = new Set<() => void>();

function putReadOnly(id: string, why: string | null): void {
  const was = readOnly.get(id) ?? null;
  if (was === why) return;
  if (why) readOnly.set(id, why);
  else readOnly.delete(id);
  readOnlyListeners.forEach((fn) => fn());
}

/** Why a chat cannot take a message (its agent is no longer detected), as the host said; or null. */
export function useReadOnly(id: string): string | null {
  return useSyncExternalStore(
    (fn) => {
      readOnlyListeners.add(fn);
      return () => readOnlyListeners.delete(fn);
    },
    () => readOnly.get(id) ?? null,
    () => readOnly.get(id) ?? null,
  );
}

/* ------------------------------------------------------------------ */
/* The detected agents                                                */
/* ------------------------------------------------------------------ */

/** Read the detected agents (again: on another PC). */
export const loadAgents = reloadAgents;

/** `Check again`: the host looks again (PATH, versions, sign-in, models). */
export async function refreshAgents(): Promise<AgentInfo[]> {
  const list = await t().call("agents.refresh", {});
  putAgents(list);
  return list;
}

export function useAgents() {
  return useStore((s) => s.agents);
}

/* ------------------------------------------------------------------ */
/* What the agents may do                                             */
/* ------------------------------------------------------------------ */

export type PermsState = { status: "loading" } | { status: "ready"; value: AgentPermsView } | { status: "failed"; error: string };

let perms: PermsState = { status: "loading" };
let permsAsked = false;
const permsListeners = new Set<() => void>();

function putPerms(next: PermsState) {
  perms = next;
  permsListeners.forEach((fn) => fn());
}

/** Read what the agents may do (again). */
export async function loadAgentPerms(): Promise<AgentPermsView | null> {
  permsAsked = true;
  try {
    const view = await getAgentPerms();
    putPerms({ status: "ready", value: view });
    return view;
  } catch (e) {
    if (perms.status !== "ready") putPerms({ status: "failed", error: asHostError(e).message });
    return null;
  }
}

/** What the agents may do, read on first use. */
export function useAgentPerms(): PermsState {
  const state = useSyncExternalStore(
    (fn) => {
      permsListeners.add(fn);
      if (!permsAsked) void loadAgentPerms();
      return () => permsListeners.delete(fn);
    },
    () => perms,
    () => perms,
  );
  return state;
}

export function getAgentPerms(): Promise<AgentPermsView> {
  return t().call("agent_perms.get", {});
}

/** Host PC only. `alwaysDenied` is ignored by the host (it is built in). */
export async function setAgentPerms(next: AgentPerms): Promise<AgentPermsView> {
  const view = await t().call("agent_perms.set", { perms: next });
  putPerms({ status: "ready", value: view });
  return view;
}
