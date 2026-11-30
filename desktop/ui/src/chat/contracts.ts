// Chat — owned by round 5 area G (chat window): `chat/*`, plus `settings/agent-perms.*` (the
// `WHAT AGENTS MAY DO HERE` block) and `settings/agents.*` (the `AGENTS` block). Spec:
// `plans/nostavio-chat-permissions.md` §6 (the tab), §5 (the block), §9 (the addendum: any
// detected agent, plain replies, roomier layout); copy and engineering rules: the window design
// §15, §16.
//
// Route: `#/chat` (no chat open) or `#/chat/<id>` (`{ view: "chat"; chatId }`), `CHAT` between
// `BANK` and `TERMINALS`. The Jobs page's frame: the rail at left (or a strip), the stage at right
// with the `FIG. 09 · CHAT` annotation.
//
// Files:
//   chat.tsx            the view: rail + stage; the picker; the text size and the rail's fold (`[`)
//   rail.tsx            New chat, fold, search (`/`), the chats; rename (double-click, F2), remove (asks once)
//   new-chat.tsx        no chat open: the agents found, `New chat`
//   picker.tsx          the agent picker sheet (new chat, or `Switch agent…`): agent, model, folder, Start
//   conversation.tsx    header (folder, agent, model, preset, text size, Open in terminal), bands, log, composer
//   popover.tsx         the header's menus and the preset's popover
//   log.tsx             the windowed `role="log"` (only items near the viewport mounted), `NEW ↓`
//   item-views.tsx      user bubble / plain reply / tool note / permission card / divider / turn footer
//   composer.tsx        growing box, Enter / Shift+Enter, Stop, paste chips
//   gate-band.tsx       host down, the agent not found or signed out, a read-only chat, with the fixes
//   examples.tsx        the three example prompts
//   markdown.ts         the Markdown subset: text → tree (grammar and limits at the top)
//   markdown-view.tsx   tree → React elements (an allow-list; never HTML)
//   stream.ts           a growing reply: settled chunks parsed once, the tail each frame
//   frame.ts            redraw at most once per animation frame; the measurement probe
//   agents.logic.ts     agents' words, the picker's rules, model names
//   view-state.ts       the text size and the rail's fold (rules and small stores)
//   *.logic.ts, items.ts, gate.ts, log-window.ts   pure rules, each with its test
//
// Reads (host/store.ts): `useChats()`, `useChatItems(chatId)` (merged by id; a copy never goes
// backwards: host/chat-items.ts), `useStore` for primitives (the stage never redraws per
// streamed frame; only the log does), `useStatus()` (Claude Code found / signed in), `useConn()`
// (host down, remote), `useSettings()` (`chat`: default agent and models, text size).
// Actions (host/actions-chat.ts): `openChat`, `newChat`, `sendChat`, `stopChat`, `decide`,
// `renameChat`, `removeChat`, `setChatModel`, `setChatAgent`, `openInTerminal`, `releaseChat`,
// `useAgents` / `loadAgents` / `refreshAgents`, `useReadOnly`, `useAgentPerms` /
// `loadAgentPerms` / `setAgentPerms` (small stores of their own there), `isFolderGone`.
// Mock (host/mock-chat.ts): flags `chat=empty|fail|locked|slow|missing|long|agentgone`,
// `agents=none|one|<kinds>|signedout` (comma lists) and `perms=managed|ask|everything`;
// `state=remote` for another PC.

export type ChatViewProps = { chatId: string | null };
