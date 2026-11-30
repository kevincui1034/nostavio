// Takeover — area 5 (Terminals and takeover): `takeover/*` and, in Rust,
// `nv-shell/src/takeover*.rs`.
//
// Spec section 12: its own window (`takeover_open` opens or focuses `takeover-<id>` at
// `#/takeover/<id>`). takeover.tsx: the bar, the canvas, the states; geometry.ts: letterbox and
// canvas → page CSS pixels; input.ts: events → `TabInput`; sender.ts: one `tab.input` in flight,
// nothing after hand back; frames.ts: the channel's frame header and newest-only decoding.
// Reads: useApp(id), useConn, useStatus. Actions: takeoverStart, takeoverFrames, tabInput,
// takeoverEnd. Mock flags: `takeover=inuse|lost|failed|notab|closed|blip`.

export type TakeoverViewProps = { appId: string };
