// Terminals — area 5 (Terminals and takeover): `terminals/*` and, in Rust,
// `nv-shell/src/term*.rs`.
//
// Spec section 11. Route: `#/terminals` or `#/terminals/<sessionId>`.
// - terminals.tsx: the panel, the folder tabs, `+ New terminal`, `RUNS ON …`, the states.
// - screens.ts: one xterm.js screen per session for the page's life (attach once; the Rust side
//   re-attaches after a reconnect and sends `reset` then the scrollback). Loaded lazily.
// - keys.ts: copy/paste keys, bracketed paste, xterm's own query answers (never sent).
// - input-queue.ts: one `term.input` in flight per session, the rest joined in order.
// - setup-strip.tsx: the strip under a terminal the window opened to install an agent or sign
//   in to it (setup/agent-setup.ts): what is happening, `Sign in` next, the way back.
// - palette.ts + theme/terminal.css: the screen's colours. xterm loads under Tauri's
//   freezePrototype through the Vite plugin in ../../xterm-freeze.ts.
// Reads: useTerminals, useConn, onHostEvent (`term.closed` exit codes).
// Actions: refreshTerminals, openTerminalTab, closeTerminalTab, attachTerminal, termInput,
// termResize.
// Mock flags: `terms=empty|ended|rich|failed`, `state=offline`, `drop=<ms>`.

export type TerminalsViewProps = { sessionId: string | null };
