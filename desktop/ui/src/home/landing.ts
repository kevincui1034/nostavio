// The first route, pure: where the window lands. The Tauri window's boot script names Home
// (`nv-shell` `MAIN_ROUTE`, `#/home`); a plain browser with no hash reads as Home too
// (`parseHash("")`). The host's status then decides, once per page life: a PC whose first run
// is not finished (`boarding/flow.ts` `needsBoarding`, the same rule as before) goes on to
// boarding; everyone else stays on Home. Only a landing is redirected (Home, or the bare deck
// as before): a link that names a place (`#/deck/a/<id>`, `#/settings/agents`, the takeover)
// is kept. Tested in landing.test.ts.

import type { AgentInfo, HostStatus } from "../host/gen";
import { needsBoarding } from "../boarding/flow";
import type { Route } from "../shell/router";

/** A route the window may land on and that first run may replace with boarding. */
export function isLanding(route: Route): boolean {
  return route.view === "home" || (route.view === "deck" && !route.appId);
}

/**
 * Where the window should go instead of `route` once the status is known, or `null` to stay.
 * `agents`: `null` when the lookup failed (agent readiness unknown: not a reason for boarding).
 */
export function firstRouteRedirect(route: Route, status: HostStatus, agents: readonly AgentInfo[] | null): Route | null {
  if (!isLanding(route)) return null;
  return needsBoarding(status, agents) ? { view: "boarding" } : null;
}

/**
 * Whether the shell has made its one first-route decision in this page's life. Until then Home
 * shows its skeleton when the decision will be boarding, so a new user never sees a frame of
 * Home before boarding.
 */
let decided = false;

export function markLandingDecided(): void {
  decided = true;
}

export function landingDecided(): boolean {
  return decided;
}
