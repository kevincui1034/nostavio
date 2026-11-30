// Motion helpers every JS or WAAPI animation uses (design spec section 16: CSS durations
// collapse globally under reduced motion; script animations check the query themselves).

/** Call only in effects or handlers. */
export function prefersReducedMotion(): boolean {
  return typeof window !== "undefined" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/** The app's standard ease-out, for WAAPI (CSS uses var(--ease-out)). */
export const EASE_OUT = "cubic-bezier(0.22, 1, 0.36, 1)";
