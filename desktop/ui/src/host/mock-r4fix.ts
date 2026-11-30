// Round 4 correction round (window half): the mock's re-rank and refresh run like the host's, so
// the window's `RANKING` and `REFRESHING` can be seen. `mock.ts` lays these over its table after
// mock-r4b.ts (`Object.assign(handlers, r4fixHandlers(ctx, { ...handlers }))`); mock-r4b.ts calls
// `rankPass` for its rules re-rank.
//
// Without flags:
// - A re-rank (a rules change, a confirmed, added or removed skill) waits 2 s for more changes
//   (the host's debounce), then reports `ranking` done of total in four steps over about 2.4 s
//   (`sys.updated`), goes back to idle and announces `jobs.updated` and `roles.updated`.
// - `roles.refresh` sweeps (`sweeping`, 1 s), indexes and ranks the same way, then announces;
//   `feed=slow` stretches it to about 8 s. Its start and end are `catalog.refresh`, as the host
//   reports them.
//
// Flags (also in ui/README.md):
//   ranking=hold      the host is ranking (`RANKING 18 OF 45`) and never finishes

import type { CatalogState, Event } from "./gen";
import type { Handlers, MockCtx } from "./mock-types";

export const R4FIX_FLAGS: Record<string, string> = {
  ranking: "hold: the host is re-ranking the catalog (RANKING 18 OF 45 on the Jobs rail, RANKING beside UPDATED on the launch pad) and never finishes",
};

const later = (ms: number) => new Promise<void>((r) => window.setTimeout(r, ms));

/** The host's debounce before a re-rank (`RERANK_DEBOUNCE`). */
export const RERANK_DEBOUNCE_MS = 2000;

let generation = 0;

function progress(ctx: MockCtx, state: CatalogState, done: number, total: number) {
  ctx.db.status.catalog = { ...ctx.db.status.catalog, state, done, total };
  ctx.emit({ type: "sys.updated", data: ctx.status() });
}

/**
 * One ranking pass as the host runs it: `ranking` 0 of n, chunk by chunk, `rescore` in the
 * middle, then idle, a new revision, `jobs.updated` and `roles.updated`. A newer pass started
 * meanwhile (`debounce`) takes over; `ranking=hold` never ends.
 */
export async function rankPass(ctx: MockCtx, rescore: () => Promise<void> | void, opts: { debounce?: boolean; stepMs?: number } = {}): Promise<void> {
  const mine = ++generation;
  if (opts.debounce !== false) {
    await later(RERANK_DEBOUNCE_MS);
    if (mine !== generation) return;
  }
  const total = ctx.db.jobs.length;
  const step = opts.stepMs ?? 600;
  progress(ctx, "ranking", 0, total);
  for (let i = 1; i <= 4; i++) {
    await later(step);
    if (mine !== generation) return;
    if (ctx.flag("ranking") === "hold" && i === 2) return;
    progress(ctx, "ranking", Math.round((total * i) / 4), total);
  }
  await rescore();
  ctx.db.status.catalog = { ...ctx.db.status.catalog, state: "idle", done: total, total, rev: ctx.db.status.catalog.rev + 1 };
  ctx.emit({ type: "sys.updated", data: ctx.status() });
  announce(ctx);
}

function announce(ctx: MockCtx) {
  const now = ctx.nowIso();
  const { db } = ctx;
  db.roles.updatedAt = now;
  const events: Event[] = [
    { type: "jobs.updated", data: { total: db.jobs.length, new: 0, rev: db.status.catalog.rev, updatedAt: now } },
    { type: "roles.updated", data: { total: db.roles.total, boards: db.roles.boards, updatedAt: now } },
  ];
  events.forEach((e) => ctx.emit(e));
}

export function handlers(ctx: MockCtx, base: Handlers): Partial<Handlers> {
  if (ctx.flag("ranking") === "hold") {
    const total = ctx.db.jobs.length;
    ctx.db.status.catalog = { ...ctx.db.status.catalog, state: "ranking", done: Math.round(total * 0.4), total };
  }

  /** A skills change re-ranks (the host's `rerank` after the confirmed skills change). */
  const rerank = () =>
    void rankPass(ctx, async () => {
      await base["jobs.mark"]({ keys: [], mark: "viewed" });
    });

  return {
    "bank.confirm_skills": async (params) => {
      const out = await base["bank.confirm_skills"](params);
      rerank();
      return out;
    },
    "skills.add": async (params) => {
      const out = await base["skills.add"](params);
      rerank();
      return out;
    },
    "skills.remove": async (params) => {
      const out = await base["skills.remove"](params);
      rerank();
      return out;
    },
    "skills.confirm": async (params) => {
      const out = await base["skills.confirm"](params);
      rerank();
      return out;
    },

    "roles.refresh": () => {
      const slow = ctx.flag("feed") === "slow";
      const step = slow ? 1600 : 500;
      // The host's `catalog.refresh` (its start now, its end when the sweep is through), set
      // with Object.assign so it compiles before and after the generated types carry it.
      const run = (finishedAt: string | null) => Object.assign(ctx.db.status.catalog, { refresh: { startedAt, finishedAt, ok: finishedAt !== null } });
      const startedAt = ctx.nowIso();
      run(null);
      ctx.emit({ type: "sys.updated", data: ctx.status() });
      void (async () => {
        if (ctx.flag("ranking") === "hold") return;
        progress(ctx, "sweeping", 0, 0);
        await later(step * 2);
        progress(ctx, "indexing", 0, 6);
        await later(step);
        progress(ctx, "indexing", 6, 6);
        await rankPass(ctx, () => undefined, { debounce: false, stepMs: step / 2 });
        run(ctx.nowIso());
        ctx.emit({ type: "sys.updated", data: ctx.status() });
      })();
      return {};
    },
  };
}
