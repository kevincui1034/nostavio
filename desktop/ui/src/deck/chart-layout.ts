// Where each plane sits on the approach chart, and which planes carry a text tag. Pure, no
// React; unit-tested in chart-layout.test.ts. Owned by area 1 (Deck live).
//
// - Radius is progress: the rim (460) to the pad edge (100). Queued planes wait outside the
//   rim (485). Sent planes park around the pad in rings, oldest on the inside, each as close to
//   its own bearing as the ring allows, so a busy pad never piles planes on top of each other.
// - Tags: up to TAG_LIMIT planes on the chart, every plane in flight carries its name. Beyond
//   that only the planes that need you (and the hovered or selected one) do; the rest are
//   glyph-only, so a big search never turns into a wall of labels.

import type { DeckApp, Status } from "./model";

export const RIM = 460;
export const SPAN = 360;
export const PAD = 100;
/** Queued planes hold just outside the rim. */
export const WAIT = 485;
/** More planes than this on the chart and only needs-you planes keep a text tag. */
export const TAG_LIMIT = 16;

export type Density = "normal" | "dense" | "crowded";

/** How tightly the chart is packed: planes shrink as the count grows. */
export function densityOf(count: number): Density {
  if (count <= TAG_LIMIT) return "normal";
  if (count <= 48) return "dense";
  return "crowded";
}

/** Plane scale per density (matches chart.module.css `--craft`). */
export const CRAFT_SCALE: Record<Density, number> = { normal: 1, dense: 0.8, crowded: 0.66 };

const clamp01 = (v: number) => Math.max(0, Math.min(1, v));

/** Distance from the centre for a plane in flight. */
export function radiusOf(progress: number): number {
  return RIM - clamp01(progress) * SPAN;
}

/* ------------------------------------------------------------------ */
/* Tags                                                               */
/* ------------------------------------------------------------------ */

/** Past TAG_LIMIT, at most this many needs-you planes keep their name (the longest waiting). */
export const NEEDS_TAG_LIMIT = 10;

export type TagContext = {
  count: number;
  hoverId: string | null;
  selectedId: string | null;
  /** Needs-you planes that keep a name on a busy chart (`namedNeeds`); all of them when absent. */
  named?: ReadonlySet<string>;
};

/**
 * Whether a plane shows its company name (a text tag) or only its status glyph. Parked (sent)
 * planes are always glyph-only at rest; hover and selection always show the name.
 */
export function showsText(app: { id: string; status: Status }, ctx: TagContext): boolean {
  if (app.id === ctx.hoverId || app.id === ctx.selectedId) return true;
  if (app.status === "submitted") return false;
  if (ctx.count <= TAG_LIMIT) return true;
  return app.status === "needs-you" && (ctx.named?.has(app.id) ?? true);
}

/**
 * On a busy chart even the needs-you names would pile up: the ones waiting longest keep them
 * (their citron `!` and rings stay on every plane).
 */
export function namedNeeds(apps: Pick<DeckApp, "id" | "status" | "updatedAt">[], limit = NEEDS_TAG_LIMIT): Set<string> {
  return new Set(
    apps
      .filter((a) => a.status === "needs-you")
      .sort((a, b) => (a.updatedAt < b.updatedAt ? -1 : a.updatedAt > b.updatedAt ? 1 : a.id < b.id ? -1 : 1))
      .slice(0, limit)
      .map((a) => a.id),
  );
}

/* ------------------------------------------------------------------ */
/* Ambient motion                                                     */
/* ------------------------------------------------------------------ */

/** More planes than this on the chart and only some keep their ambient motion (`keepsAmbient`). */
export const AMBIENT_LIMIT = 48;

/**
 * Whether a plane keeps its ambient motion (bob, shadow, running trail, pings). A plane dimmed by
 * the filter holds still. Past AMBIENT_LIMIT planes only the ones that need you and the hovered or
 * selected one move; the rest hold still, so a big search stays smooth.
 */
export function keepsAmbient(app: { id: string; status: Status }, ctx: Omit<TagContext, "named"> & { dim: boolean }): boolean {
  if (ctx.dim) return false;
  if (app.id === ctx.hoverId || app.id === ctx.selectedId) return true;
  if (ctx.count <= AMBIENT_LIMIT) return true;
  return app.status === "needs-you";
}

/**
 * Whether a moving plane's tag keeps its glyph's halo pulsing. Past AMBIENT_LIMIT planes only the
 * tags that carry a name do (the needs-you planes that keep one, the hovered, the selected); the
 * other needs-you planes keep their pings on the disc, and their glyph-only tags hold still.
 */
export function keepsTagAmbient(app: { id: string; status: Status }, ctx: Omit<TagContext, "named"> & { dim: boolean; text: boolean }): boolean {
  if (!keepsAmbient(app, ctx)) return false;
  return ctx.count <= AMBIENT_LIMIT || ctx.text;
}

/* ------------------------------------------------------------------ */
/* Spreading points on a circle                                       */
/* ------------------------------------------------------------------ */

const norm = (a: number) => ((a % 360) + 360) % 360;

/**
 * Moves angles (degrees) apart until neighbours are at least `gap` apart, keeping their order
 * and moving them as little as it can (clusters slide to the mean of their wishes). Angles
 * already far enough apart do not move. Returns positions in the input's order, 0..360.
 */
export function spreadOnCircle(desired: number[], gap: number): number[] {
  const n = desired.length;
  if (n === 0) return [];
  if (n === 1) return [norm(desired[0])];
  const order = desired.map((a, i) => ({ a: norm(a), i })).sort((x, y) => x.a - y.a || x.i - y.i);

  if (n * gap >= 360) {
    // No room to honour wishes: an even ring starting at the first wish.
    const step = 360 / n;
    const out = new Array<number>(n);
    order.forEach((p, k) => (out[p.i] = norm(order[0].a + k * step)));
    return out;
  }

  // Cut the circle at its widest gap and lay the points on a line from there.
  let cut = 0;
  let widest = -1;
  for (let k = 0; k < n; k++) {
    const next = k + 1 < n ? order[k + 1].a : order[0].a + 360;
    if (next - order[k].a > widest) {
      widest = next - order[k].a;
      cut = (k + 1) % n;
    }
  }
  const line = order.map((_, k) => {
    const p = order[(cut + k) % n];
    return { i: p.i, x: (cut + k) % n < cut ? p.a + 360 : p.a };
  });

  // Pool clusters left to right: a cluster of m points sits at p, p + gap, ..., centred on
  // the mean of its members' wishes (`sum` is their plain sum); merge with the previous
  // cluster while the two would be closer than `gap`.
  type Cluster = { from: number; count: number; sum: number };
  const start = (c: Cluster) => c.sum / c.count - ((c.count - 1) * gap) / 2;
  const stack: Cluster[] = [];
  line.forEach((pt, k) => {
    let c: Cluster = { from: k, count: 1, sum: pt.x };
    while (stack.length > 0) {
      const prev = stack[stack.length - 1];
      if (start(prev) + prev.count * gap <= start(c) + 1e-9) break;
      stack.pop();
      c = { from: prev.from, count: prev.count + c.count, sum: prev.sum + c.sum };
    }
    stack.push(c);
  });
  const placed = new Array<number>(n);
  for (const c of stack) {
    const p0 = start(c);
    for (let j = 0; j < c.count; j++) placed[c.from + j] = p0 + j * gap;
  }

  // Wrapped around into the cut: fall back to an even ring around the group's middle.
  if (placed[n - 1] - placed[0] > 360 - gap + 1e-9) {
    const mid = (placed[0] + placed[n - 1]) / 2;
    const step = 360 / n;
    const out = new Array<number>(n);
    line.forEach((pt, k) => (out[pt.i] = norm(mid + (k - (n - 1) / 2) * step)));
    return out;
  }
  const out = new Array<number>(n);
  line.forEach((pt, k) => (out[pt.i] = norm(placed[k])));
  return out;
}

/* ------------------------------------------------------------------ */
/* Sent planes: rings around the pad                                  */
/* ------------------------------------------------------------------ */

export type Parked = { id: string; bearing: number; /** When it landed (sorts the rings). */ at: string };
export type Slot = { r: number; bearing: number };

export type PackOptions = {
  /** Distance between neighbouring planes along a ring (disc px). */
  spacing: number;
  /** Distance between rings (disc px). */
  ringGap: number;
  /** The innermost ring (the pad's edge). */
  base?: number;
};

/** Planes that fit on a ring of radius r. */
export function ringCapacity(r: number, spacing: number): number {
  return Math.max(1, Math.floor((2 * Math.PI * r) / spacing));
}

/**
 * Parks sent planes in rings around the pad: the earliest landings fill the inner ring, later
 * ones the next ring out. On its ring each plane keeps as close to its own bearing as the
 * spacing allows. Deterministic for the same input.
 */
export function packSent(planes: Parked[], opts: PackOptions): Map<string, Slot> {
  const base = opts.base ?? PAD;
  const sorted = [...planes].sort((a, b) => (a.at < b.at ? -1 : a.at > b.at ? 1 : a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
  const out = new Map<string, Slot>();
  let ring = 0;
  let at = 0;
  while (at < sorted.length) {
    const r = base + ring * opts.ringGap;
    const capacity = ringCapacity(r, opts.spacing);
    const members = sorted.slice(at, at + capacity);
    const gap = (opts.spacing / r) * (180 / Math.PI);
    const spread = spreadOnCircle(
      members.map((m) => m.bearing),
      gap,
    );
    members.forEach((m, i) => out.set(m.id, { r, bearing: Math.round(spread[i] * 100) / 100 }));
    at += members.length;
    ring += 1;
  }
  return out;
}

/** When a sent application landed. */
export function landedAt(app: Pick<DeckApp, "proof" | "updatedAt">): string {
  return app.proof?.submittedAt ?? app.updatedAt;
}

/* ------------------------------------------------------------------ */
/* Every plane's place                                                */
/* ------------------------------------------------------------------ */

/** Each application's radius and the bearing it is drawn at (sent planes may be nudged). */
export function layoutChart(apps: Pick<DeckApp, "id" | "status" | "progress" | "bearing" | "proof" | "updatedAt">[]): Map<string, Slot> {
  const density = densityOf(apps.length);
  const scale = CRAFT_SCALE[density];
  const sent = apps.filter((a) => a.status === "submitted");
  const parked = packSent(
    sent.map((a) => ({ id: a.id, bearing: a.bearing, at: landedAt(a) })),
    { spacing: 46 * scale, ringGap: 44 * scale },
  );
  const out = new Map<string, Slot>();
  for (const a of apps) {
    if (a.status === "submitted") out.set(a.id, parked.get(a.id) ?? { r: PAD, bearing: a.bearing });
    else if (a.status === "queued") out.set(a.id, { r: WAIT, bearing: a.bearing });
    else out.set(a.id, { r: radiusOf(a.progress), bearing: a.bearing });
  }
  return out;
}
