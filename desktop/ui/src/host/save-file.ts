// Saving a file the host made (the applications export). Two ways, one per place the page runs:
//
// - the Tauri window, live or `nostavio --demo`: the shell's `save_file` command shows the
//   native Save dialog and writes the bytes where the user chooses (a WebView2 Blob download is
//   not something the window relies on);
// - the plain browser demo: a Blob link and the browser's own download.
//
// `tauri.ts` always takes the dialog; `mock.ts` takes the dialog inside the window and the
// download in a browser.

import { invoke } from "@tauri-apps/api/core";
import { fromBase64 } from "./bytes";
import { asHostError, type SaveRequest } from "./transport";

/** `save_file`'s arguments, in snake_case as the command declares them. */
export function saveFileArgs(file: SaveRequest): Record<string, unknown> {
  return { file_name: file.fileName, mime: file.mime, data: file.data };
}

/** The native Save dialog (`save_file`): the chosen path, or null when cancelled. */
export async function saveWithDialog(file: SaveRequest): Promise<string | null> {
  try {
    return await invoke<string | null>("save_file", saveFileArgs(file));
  } catch (e) {
    throw asHostError(e);
  }
}

/** The browser demo: hand the file to the browser's download (a Blob link). */
export function saveWithDownload(file: SaveRequest): string {
  const bytes = fromBase64(file.data);
  const copy = new Uint8Array(bytes.length);
  copy.set(bytes);
  const url = URL.createObjectURL(new Blob([copy.buffer], { type: file.mime }));
  const a = document.createElement("a");
  a.href = url;
  a.download = file.fileName;
  a.rel = "noopener";
  document.body.append(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 4000);
  return file.fileName;
}
