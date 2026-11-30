// How long the save marks stay (theme/parts `SaveMark`): `SAVED` after a change that saved at
// once (Settings, the Bank's in-place edits), and a failure's reason. Pure, so models and tests
// can read them.

/** `SAVED` by the heading or the value. */
export const SAVED_MS = 1800;
/** `NOT SAVED` and its reason (the old value is back). */
export const FAILED_MS = 6000;
