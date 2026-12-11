// How long the save marks stay (theme/parts `SaveMark`): `SAVED` after a change that saved at
// once (Settings, the Bank's in-place edits), and a failure's reason. Pure, so models and tests
// can read them.

/** `SAVED` by the heading or the value. */
export const SAVED_MS = 1800;
/** `NOT SAVED` and its reason (the old value is back). */
export const FAILED_MS = 6000;

/**
 * The short words beside a paste field (`ADDED`, `NOT A LINK`; the deck's dock, the launch pad,
 * Home's paste bar). Long enough to read at an ordinary pace.
 */
export const MESSAGE_MS = 4000;
/** A message that carries a link to what was added (`OPEN IT`). */
export const MESSAGE_LINK_MS = 8000;

/**
 * How long a field's message stays, or `null`: it stays until the next message or until the
 * field is edited. Links the host refused are the `null` case: the reasons take time to read,
 * and the refused links are back in the field for the user to fix.
 */
export function messageMs(message: { details?: readonly unknown[]; openId?: string }): number | null {
  if (message.details?.length) return null;
  return message.openId ? MESSAGE_LINK_MS : MESSAGE_MS;
}
