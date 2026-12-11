// The shell's update commands (nv-shell `updates.rs`): `update_state`, `update_check`,
// `update_download { install, acknowledged_waiting? }`, `update_cancel`,
// `update_install { acknowledged_waiting? }`,
// and the `update://state` event. Granted to the main window only; the updater plugin's own
// commands are not reachable from the page.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { UpdateView } from "../settings/updates.logic";
import { asHostError } from "./transport";
import type { UpdateDriver } from "./updates";

async function command(name: string, args?: Record<string, unknown>): Promise<UpdateView> {
  try {
    return await invoke<UpdateView>(name, args);
  } catch (e) {
    throw asHostError(e);
  }
}

export function tauriUpdates(): UpdateDriver {
  return {
    timed: true,
    state: () => command("update_state"),
    check: () => command("update_check"),
    // `acknowledged_waiting` (the bridge's snake_case) only when the user pressed `Update anyway`.
    download: (install, acknowledgedWaiting) => command("update_download", acknowledgedWaiting ? { install, acknowledged_waiting: true } : { install }),
    cancel: () => command("update_cancel"),
    install: (acknowledgedWaiting) => command("update_install", acknowledgedWaiting ? { acknowledged_waiting: true } : {}),
    onState(fn) {
      let off: (() => void) | null = null;
      let gone = false;
      void listen<UpdateView>("update://state", (e) => fn(e.payload)).then((unlisten) => {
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
