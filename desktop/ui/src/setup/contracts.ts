// Setting an agent up from the window: `setup/*`. Used by first run's TOOLS
// (boarding/steps/tools.tsx), Settings › Agents, the chat picker, the chat's gate band and the
// Terminals tab.
//
// - agent-setup.logic.ts: pure. `installOffer` (does `Install Claude Code` run Anthropic's
//   installer here, or open the instructions), the words shown before it runs, `stripFor` (what
//   the Terminals tab says under a set-up terminal), `backLabel`.
// - agent-setup.ts: `startInstall`, `startSignIn` (a host terminal, then the Terminals tab),
//   `useClaudeInstall` (the button, wherever it is), `useSetupTerm` (which terminal was opened
//   for which step, and where from, for the page's life).
// - install-note.tsx: the three rows beside the button: where the installer comes from, the
//   host's own line (`HostStatus.claudeInstallCommand`, never one the window makes up), what
//   Claude Code needs, `Instructions`.
// Reads: useStatus (claudeInstallCommand), useConn (another PC's host: the instructions),
// onHostEvent (`term.closed`, `agents.updated`).
// Actions: installClaude, signInClaude (host/actions.ts), openTerminal + termInput (an agent
// other than Claude Code, or any agent on another PC), openUrl.
// Mock flags: `install=fail|slow|off`, `signin=slow`, `agents=none`, `boarding=claude`,
// `state=remote`.

export type { InstallOffer, SetupStep, SetupTerm, Strip } from "./agent-setup.logic";
