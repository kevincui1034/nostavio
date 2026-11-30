// The Tauri implementation of the transport: section 4's commands and events, nothing else.
// Arguments go in snake_case, as the commands declare them.

import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { fileDropOf } from "./file-drop";
import type { EventEnvelope, MethodName, ParamsOf, ResultOf, TermAttachResult } from "./gen";
import { saveFileArgs } from "./save-file";
import {
  asHostError,
  type ConnView,
  type HostEntry,
  type HostState,
  type PickedFile,
  type PickKind,
  type TabFrame,
  type TermChunk,
  type Transport,
  type Unsubscribe,
} from "./transport";

async function command<T>(name: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(name, args);
  } catch (e) {
    throw asHostError(e);
  }
}

/** A channel payload as bytes (raw responses arrive as an ArrayBuffer). */
function bytesOf(message: unknown): Uint8Array {
  if (message instanceof ArrayBuffer) return new Uint8Array(message);
  if (ArrayBuffer.isView(message)) return new Uint8Array(message.buffer, message.byteOffset, message.byteLength);
  if (Array.isArray(message)) return Uint8Array.from(message as number[]);
  return new Uint8Array();
}

/** `listen` is async; hand back a synchronous unsubscribe that also covers the wait. */
function subscribe<T>(event: string, fn: (payload: T) => void): Unsubscribe {
  let off: (() => void) | null = null;
  let gone = false;
  void listen<T>(event, (e) => fn(e.payload)).then((unlisten) => {
    if (gone) unlisten();
    else off = unlisten;
  });
  return () => {
    gone = true;
    off?.();
  };
}

export function tauriTransport(): Transport {
  return {
    kind: "tauri",
    call<M extends MethodName>(method: M, params: ParamsOf<M>): Promise<ResultOf<M>> {
      return command<ResultOf<M>>("host_call", { method, params: params ?? {} });
    },
    state: () => command<HostState>("host_state"),
    hosts: () => command<HostEntry[]>("host_list"),
    switchHost: (id) => command<HostEntry[]>("host_switch", { id }),
    forgetHost: (id) => command<HostEntry[]>("host_forget", { id }),
    pair: (addr, code) => command<HostEntry>("host_pair", { addr, code }),
    pairCancel: () => command<void>("host_pair_cancel"),
    pickFile: (kind: PickKind) => command<string | null>("pick_file", { kind }),
    pickFiles: (req) => command<PickedFile[]>("pick_files", { kinds: req.kinds, multiple: req.multiple, dir: req.dir ?? null }),
    openPdf: (target) =>
      command<string>(
        "open_pdf",
        "applicationId" in target ? { application_id: target.applicationId } : { version_id: target.versionId },
      ),
    openPath: (path) => command<void>("open_path", { path }),
    openUrl: (url) => command<void>("open_url", { url }),
    saveFile: (file) => command<string | null>("save_file", saveFileArgs(file)),
    async termAttach(sessionId: string, onData: (chunk: TermChunk) => void) {
      const channel = new Channel<ArrayBuffer>();
      channel.onmessage = (message) => {
        const bytes = bytesOf(message);
        if (bytes.length === 0) return;
        if (bytes[0] === 1) onData({ kind: "reset" });
        else onData({ kind: "data", bytes: bytes.subarray(1) });
      };
      const attach = await command<TermAttachResult>("term_attach", { session_id: sessionId, on_data: channel });
      return {
        attach,
        detach: () => {
          channel.onmessage = () => {};
          void command<void>("term_detach", { session_id: sessionId }).catch(() => {});
        },
      };
    },
    takeoverOpen: (applicationId, company) =>
      command<void>("takeover_open", { application_id: applicationId, company: company ?? null }),
    async takeoverFrames(applicationId: string, onFrame: (frame: TabFrame) => void) {
      const channel = new Channel<ArrayBuffer>();
      channel.onmessage = (message) => {
        const bytes = bytesOf(message);
        if (bytes.length < 16) return;
        const view = new DataView(bytes.buffer, bytes.byteOffset, 16);
        onFrame({
          width: view.getUint32(0, true),
          height: view.getUint32(4, true),
          seq: Number(view.getBigUint64(8, true)),
          jpeg: bytes.subarray(16),
        });
      };
      await command<void>("takeover_frames", { application_id: applicationId, on_frame: channel });
      return () => {
        channel.onmessage = () => {};
      };
    },
    onEvent: (fn) => subscribe<EventEnvelope>("host://event", fn),
    onConn: (fn) => subscribe<ConnView>("host://conn", fn),
    onRefetch: (fn) => subscribe<null>("host://refetch", () => fn()),
    // System files dragged onto this window's web view (Tauri's native handler: real paths).
    // Only this web view's events, so a drop on the takeover window imports nothing.
    onFileDrop(fn) {
      let off: (() => void) | null = null;
      let gone = false;
      void getCurrentWebview()
        .onDragDropEvent((e) => fn(fileDropOf(e.payload)))
        .then((unlisten) => {
          if (gone) unlisten();
          else off = unlisten;
        });
      return () => {
        gone = true;
        off?.();
      };
    },
  };
}
