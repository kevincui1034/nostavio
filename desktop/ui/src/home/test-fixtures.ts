// The demo fixture as Home's logic tests read it: the host's applications, the deck's view of
// them (the adapter, as the deck itself builds it), tracking rows, the status. Fictional data.

import demo from "../host/fixtures/demo.json";
import { toDeck } from "../host/adapter";
import type { Application, DemoFixture, HostStatus, Tracking } from "../host/gen";
import type { DeckApp } from "../deck/model";

export const fixture = demo as unknown as DemoFixture;
export const NOW = Date.parse(fixture.now);
export const HOUR = 3_600_000;
export const DAY = 24 * HOUR;

export const hostApps = (): Application[] => structuredClone(fixture.apps);
export const trackingRows = (): Tracking[] => structuredClone(fixture.tracking);
export const status = (patch: Partial<HostStatus> = {}): HostStatus => ({ ...structuredClone(fixture.status), ...patch });

export function deckOf(apps: readonly Application[], now = NOW): DeckApp[] {
  return apps.map((a) => toDeck(a, { bank: fixture.bank, bearing: 0, now, tracking: null }));
}

export const deckApps = (): DeckApp[] => deckOf(hostApps());
