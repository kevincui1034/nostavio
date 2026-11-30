// The one door to the host (design spec section 4). Two implementations: `tauri.ts` (the
// window's Rust bridge) and `mock.ts` (the browser demo, from fixtures/demo.json). Views never
// import either: they read the store (store.ts) and call actions (actions.ts).
// Shared file: other areas may add, not change.

import type { ErrorCode, EventEnvelope, JsonValue, MethodName, ParamsOf, ResultOf, TermAttachResult } from "./gen";

/** The connection as the window's Rust side reports it (`host_state().conn`, `host://conn`). */
export type ConnView =
  | { state: "demo" }
  | { state: "connecting" }
  | { state: "connected"; hostName: string; demo: boolean; sandbox: boolean }
  | { state: "reconnecting"; attempt: number; error: string }
  | { state: "offline"; error: string; code: ErrorCode | null };

/** Which host, without secrets. */
export type HostView = { kind: "local" } | { kind: "remote"; id: string; name: string; addr: string };

export type HostState = {
  conn: ConnView;
  host: HostView;
  /** The host runs `--sandbox`. */
  sandbox: boolean;
  /** No host: the mock answers. */
  demo: boolean;
  /** The remote PC that last revoked this device (`REVOKED BY THAT PC`). */
  revokedBy: string | null;
};

/** A saved PC (`host_list`). No secrets. */
export type HostEntry = { id: string; name: string; addr: string; revoked: boolean; active: boolean };

/** What `pick_file` asks for (`folder`: the folder picker). */
export type PickKind = "resume" | "template" | "folder";

/** A kind of file `pick_files` offers (the shell's fixed list; `any` and `json` alone). */
export type FileKind = "pdf" | "docx" | "zip" | "csv" | "xlsx" | "json" | "any";

/** `pick_files`: several files of these kinds, optionally starting in `dir`. */
export type PickFilesRequest = { kinds: FileKind[]; multiple: boolean; dir?: string | null };

/** A file `pick_files` returns: its path on this PC, and a rules file's text (`json`). */
export type PickedFile = { path: string; text: string | null };

/** What `saveFile` saves: the shape of `apps.export`'s `ExportFile` (`data` in base64). */
export type SaveRequest = { fileName: string; mime: string; data: string };

/** A system file drag over the window (`onFileDrop`): `drop` carries the files' paths. */
export type FileDrop = { kind: "enter" | "over" | "leave" | "drop"; paths: string[] };

/** A terminal channel message: `reset` clears the screen (the scrollback follows as data). */
export type TermChunk = { kind: "reset" } | { kind: "data"; bytes: Uint8Array };

/** One takeover frame (newest only). */
export type TabFrame = { width: number; height: number; seq: number; jpeg: Uint8Array };

export type Unsubscribe = () => void;

/** A rejected host call or bridge command: `{ code, message, data? }`. */
export class HostError extends Error {
  readonly code: ErrorCode;
  readonly data: JsonValue | undefined;
  constructor(code: ErrorCode, message: string, data?: JsonValue) {
    super(message);
    this.name = "HostError";
    this.code = code;
    this.data = data;
  }

  /** The device named by an `in_use` refusal (`data.device`). */
  get inUseBy(): string | null {
    if (this.code !== "in_use") return null;
    const d = this.data;
    if (d && typeof d === "object" && !Array.isArray(d) && typeof d.device === "string") return d.device;
    return "another device";
  }
}

/** Anything thrown at the page, as a `HostError`. */
export function asHostError(e: unknown): HostError {
  if (e instanceof HostError) return e;
  if (e && typeof e === "object" && "code" in e && "message" in e) {
    const o = e as { code: ErrorCode; message: string; data?: JsonValue };
    return new HostError(o.code, String(o.message), o.data);
  }
  return new HostError("internal", e instanceof Error ? e.message : String(e));
}

export interface Transport {
  readonly kind: "tauri" | "mock";
  /** Any host method, typed by the generated `Methods` map. Rejects with `HostError`. */
  call<M extends MethodName>(method: M, params: ParamsOf<M>): Promise<ResultOf<M>>;
  state(): Promise<HostState>;
  hosts(): Promise<HostEntry[]>;
  switchHost(id: "local" | string): Promise<HostEntry[]>;
  forgetHost(id: string): Promise<HostEntry[]>;
  /** Resolves once that PC accepts (up to five minutes). */
  pair(addr: string, code: string): Promise<HostEntry>;
  /** Cancel a waiting `pair`: it rejects, and a late accept never switches the window. */
  pairCancel(): Promise<void>;
  pickFile(kind: PickKind): Promise<string | null>;
  /**
   * The native open dialog for files of the kinds named (`pick_files`): the import screen's
   * résumés, exports and trackers; any file for the chat's `+`, starting in its folder; one
   * rules `.json`, with its text. Empty when cancelled.
   */
  pickFiles(req: PickFilesRequest): Promise<PickedFile[]>;
  /** Fetch a PDF from the host, write it to temp, open it. Resolves to its path. */
  openPdf(target: { applicationId: string } | { versionId: string }): Promise<string>;
  openPath(path: string): Promise<void>;
  /** `https:` and `http:` (a link the user clicks in a chat); nothing else. */
  openUrl(url: string): Promise<void>;
  /**
   * Save a file the host made (the applications export, a `.csv`; the rules export, a `.json`): the native Save dialog in
   * the window (`save_file`), the browser's download in the browser demo. Resolves to where it
   * went (the browser: the file name), or null when the user cancelled.
   */
  saveFile(file: SaveRequest): Promise<string | null>;
  /** Bytes arrive de-duplicated and in order. Call `detach` when the screen goes away. */
  termAttach(
    sessionId: string,
    onData: (chunk: TermChunk) => void,
  ): Promise<{ attach: TermAttachResult; detach: Unsubscribe }>;
  takeoverOpen(applicationId: string, company?: string): Promise<void>;
  takeoverFrames(applicationId: string, onFrame: (frame: TabFrame) => void): Promise<Unsubscribe>;
  onEvent(fn: (env: EventEnvelope) => void): Unsubscribe;
  onConn(fn: (conn: ConnView) => void): Unsubscribe;
  onRefetch(fn: () => void): Unsubscribe;
  /**
   * Files dragged onto the window from the system, with their paths on this PC (area 3: the
   * résumé dropped on the boarding pass). Optional: the browser mock has no paths to give.
   */
  onFileDrop?(fn: (drop: FileDrop) => void): Unsubscribe;
}
