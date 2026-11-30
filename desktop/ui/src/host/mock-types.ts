// The mock's shared shapes (round 3): the handler table type and what each mock module gets.
// `mock.ts` builds one `MockCtx` and spreads every module's `handlers(ctx)` into its table, so
// the module owners (mock-jobs: F; mock-tracking, mock-portals: G) never edit `mock.ts`.
// Shared file: additive edits only.

import type { DemoFixture, Event, HostStatus, MethodName, ParamsOf, ResultOf } from "./gen";
import type { HostView } from "./transport";

/** Every method's mock handler. */
export type Handlers = { [M in MethodName]: (params: ParamsOf<M>) => ResultOf<M> | Promise<ResultOf<M>> };

/** The handlers one module answers. */
export type MockHandlers<K extends MethodName> = Pick<Handlers, K>;

/** What a mock module works on. `db` is the mock's live copy of `fixtures/demo.json` (mutate it). */
export type MockCtx = {
  db: DemoFixture;
  /** Raise a host event (durable ones get a sequence number). */
  emit: (event: Event) => void;
  /** `sys.status` as the mock answers it now. */
  status: () => HostStatus;
  /** Which PC the window is on (`remote`: the host refuses host-PC-only calls). */
  host: () => HostView;
  /** A query-string flag (`?demo&jobs=6000`), `undefined` when absent. */
  flag: (name: string) => string | undefined;
  /** A comma-list flag. */
  flagList: (name: string) => string[];
  /** The demo clock now (ms) and as RFC 3339. */
  nowMs: () => number;
  nowIso: () => string;
  /** A fresh id with a prefix. */
  newId: (prefix: string) => string;
};

export const clone = <T,>(v: T): T => structuredClone(v);
