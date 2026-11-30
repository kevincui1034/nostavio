// Tauri's drag-and-drop event (`DragDropEvent`, @tauri-apps/api/webview) as the page's
// `FileDrop`. Pure; tested in file-drop.test.ts. The window's native handler takes system file
// drags (the web view's own HTML drop events do not fire), so this is how a dropped résumé
// reaches boarding, with its real path.

import type { DragDropEvent } from "@tauri-apps/api/webview";
import type { FileDrop } from "./transport";

export function fileDropOf(e: DragDropEvent): FileDrop {
  switch (e.type) {
    case "enter":
      return { kind: "enter", paths: e.paths };
    case "over":
      return { kind: "over", paths: [] };
    case "drop":
      return { kind: "drop", paths: e.paths };
    case "leave":
      return { kind: "leave", paths: [] };
  }
}
