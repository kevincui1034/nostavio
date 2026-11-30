/*
 * Boarding scene, forked unchanged from the website's boarding/scene.tsx (sign-up spec §11
 * "Scene"); only its imports moved. The landing's final frame, standing still. The pad,
 * a few chart rings, five parked darts, the big folded dart parked at its three-quarter attitude,
 * and one sheet slot hinged on its bottom edge that holds the boarding pass.
 *
 *   .stage (perspective, fade)  ›  .camera (pointer parallax)  ›  .tilt (anchor, --k, rotateX 54°)
 *     ›  .ground  ›  rings, pad, comet, parked darts, the slot mount, the plane
 *
 * Nothing between .stage and the 3D leaves flattens (no overflow, opacity, filter, mask,
 * clip-path, isolation or blend). Motion is CSS keyed on two attributes this component sets on
 * the stage — data-up (the session has been read: the sheet stands) and data-step (cleared: the
 * take-off) — plus a WAAPI hop on step changes and a pointer-parallax loop. A ResizeObserver
 * solves the framing so the screen zones hold (see `fit`).
 *
 * Floor coordinates: pad centre at the origin, x to the right, y towards the camera (element y),
 * z up out of the floor.
 */

import { useEffect, useLayoutEffect, useRef, type CSSProperties, type RefObject } from "react";
import { ProgressGlyph, cx } from "../theme/parts";
import type { SceneProps } from "./contracts";
import type { Step } from "./flow";
import styles from "./scene.module.css";

/* ------------------------------------------------------------------ */
/* Geometry                                                           */
/* ------------------------------------------------------------------ */

const PERSPECTIVE = 1400; // px, matches .stage
const ORIGIN_Y = 0.3; // perspective-origin y, matches .stage
const TILT = 54; // deg, matches .tilt
const D2R = Math.PI / 180;

/** The slot's native size. */
const SHEET_W = 420;
const SHEET_H = 560;
/** The hinge line sits this far towards the camera from the pad centre. */
const HINGE_Y = 120;
/** Most the sheet may be magnified on screen. */
const MAX_SCALE = 1.25;

const PAD_R = 320;

/** Parked attitude of the big dart (the landing's, on the pad): yaw 22°, far wing up 12°, fold line 36 px up. */
const YAW = 22;
const ROLL = -12;
const PARK_Z = 36;

const f1 = (v: number) => (Math.round(v * 10) / 10).toString();

/** Floor point at bearing `deg` (0 = far, clockwise) and radius r. */
const polar = (r: number, deg: number) => [r * Math.sin(deg * D2R), -r * Math.cos(deg * D2R)] as const;

/* ---- Rings: each split into short arcs, each its own small SVG (no large rasters) ---------- */

type Arc = { key: string; box: [number, number, number, number]; d: string; ticks?: string };
type Ring = { r: number; kind: "fine" | "chart" | "dash"; arcs: Arc[] };

function ring(r: number, n: number, kind: Ring["kind"], tick?: { every: number; major: number }): Ring {
  const arcs: Arc[] = [];
  for (let i = 0; i < n; i++) {
    const a0 = (i * 360) / n;
    const a1 = ((i + 1) * 360) / n;
    const [x0, y0] = polar(r, a0);
    const [x1, y1] = polar(r, a1);
    const pts: (readonly [number, number])[] = [];
    for (let j = 0; j <= 12; j++) pts.push(polar(r, a0 + ((a1 - a0) * j) / 12));
    let ticks = "";
    if (tick) {
      for (let a = a0; a < a1 - 0.01; a += tick.every) {
        const len = Math.round(a) % tick.major === 0 ? 24 : 11;
        const [ox, oy] = polar(r, a);
        const [ix, iy] = polar(r - len, a);
        ticks += `M${f1(ox)} ${f1(oy)}L${f1(ix)} ${f1(iy)}`;
        pts.push([ix, iy]);
      }
    }
    const xs = pts.map((p) => p[0]);
    const ys = pts.map((p) => p[1]);
    const l = Math.min(...xs) - 4;
    const t = Math.min(...ys) - 4;
    arcs.push({
      key: `${r}-${i}`,
      box: [l, t, Math.max(...xs) + 4 - l, Math.max(...ys) + 4 - t],
      d: `M${f1(x0)} ${f1(y0)}A${r} ${r} 0 0 1 ${f1(x1)} ${f1(y1)}`,
      ticks: ticks || undefined,
    });
  }
  return { r, kind, arcs };
}

const RINGS: Ring[] = [ring(470, 8, "fine"), ring(760, 12, "chart", { every: 5, major: 30 }), ring(1080, 16, "dash")];

/* ---- Pad ------------------------------------------------------------------------------------ */

/** Painted flat on the floor, pre-stretched along y so it reads with true proportions when tilted. */
const STRETCH = 1.6;

const PAD_TICKS = (() => {
  let d = "";
  for (let a = 15; a < 360; a += 15) {
    const r2 = a % 90 === 0 ? PAD_R - 48 : PAD_R - 32;
    const [ox, oy] = polar(PAD_R - 22, a);
    const [ix, iy] = polar(r2, a);
    d += `M${f1(ox)} ${f1(oy)}L${f1(ix)} ${f1(iy)}`;
  }
  return d;
})();

/* ---- Comet on the nearest ring -------------------------------------------------------------- */

const COMET_R = 470;
const COMET_SPAN = 24; // degrees of tail
const COMET_PATH = (() => {
  const a = COMET_SPAN * D2R;
  return `M${f1(-COMET_R * Math.sin(a))} ${f1(-COMET_R * Math.cos(a))}A${COMET_R} ${COMET_R} 0 0 1 0 ${-COMET_R}`;
})();
const COMET_BOX = [
  -COMET_R * Math.sin(COMET_SPAN * D2R) - 8,
  -COMET_R - 8,
  COMET_R * Math.sin(COMET_SPAN * D2R) + 16,
  COMET_R * (1 - Math.cos(COMET_SPAN * D2R)) + 16,
];

/* ---- Parked darts ---------------------------------------------------------------------------- */

const PARKED = [
  { company: "Fernway", yaw: 4 },
  { company: "Tessel", yaw: -6 },
  { company: "Halden & Co.", yaw: 3 },
  { company: "Northbeam", yaw: -4 },
  { company: "Lumen Row", yaw: 5 },
] as const;
const DART_SCALE = 0.6;

/* ---- Take-off ------------------------------------------------------------------------------- */
/*
 * The plane lifts, drifts away from the sheet (--ox, --oy) and pivots in the air, banking left,
 * from its parked heading (22°, nose to the right, towards the sheet) round to a heading the fit
 * solves for (--hd, always to the left); then it climbs in a straight line along it (--cd forward,
 * --ch up) with the dashed trail revealed behind its tail. The fit simulates the whole take-off —
 * this camera move included — and picks the route whose plane and trail never touch the sheet or
 * the copy column. Times in ms after `cleared`; they match scene.module.css.
 */
const T_FOLD = [500, 1100] as const;
const T_LIFT = [600, 1150] as const;
const T_TURN = [550, 1150] as const;
const T_CAMERA = [1000, 2200] as const;
const T_CLIMB = [1150, 2200] as const;
const EASE_FOLD = [0.5, 0, 0.25, 1] as const;
const EASE_LIFT = [0.3, 0, 0.25, 1] as const;
const EASE_TURN = [0.45, 0, 0.3, 1] as const;
const EASE_CAMERA = [0.45, 0, 0.2, 1] as const;
const EASE_CLIMB = [0.4, 0, 0.7, 0.55] as const;
/** Fold-line height once lifted. */
const LIFT_Z = 82;
/** The trail starts a tail-length behind the lifted plane, so its leading end rides the tail. */
const TAIL = 90;

/** CSS cubic-bezier(x1, y1, x2, y2) at progress x. */
function bezier([x1, y1, x2, y2]: readonly [number, number, number, number], x: number) {
  if (x <= 0) return 0;
  if (x >= 1) return 1;
  const at = (a: number, b: number, t: number) => 3 * a * t * (1 - t) * (1 - t) + 3 * b * t * t * (1 - t) + t * t * t;
  let lo = 0;
  let hi = 1;
  for (let i = 0; i < 30; i++) {
    const m = (lo + hi) / 2;
    if (at(x1, x2, m) < x) lo = m;
    else hi = m;
  }
  return at(y1, y2, (lo + hi) / 2);
}

const progress = (t: number, [a, b]: readonly [number, number]) => Math.max(0, Math.min(1, (t - a) / (b - a)));

/* ------------------------------------------------------------------ */
/* Fit: the screen zones                                              */
/* ------------------------------------------------------------------ */

type V3 = readonly [number, number, number];
type Box = { l: number; r: number; t: number; b: number };
type Frame = { w: number; h: number; ax: number; ay: number; k: number; tilt?: number };

/** Screen position of a floor point at rest (no parallax). */
function project(fr: Frame, p: V3) {
  const c = Math.cos((fr.tilt ?? TILT) * D2R);
  const s = Math.sin((fr.tilt ?? TILT) * D2R);
  const ty = p[1] * c - p[2] * s;
  const tz = p[1] * s + p[2] * c;
  const X = fr.ax + fr.k * p[0];
  const Y = fr.ay + fr.k * ty;
  const f = PERSPECTIVE / (PERSPECTIVE - fr.k * tz);
  const oy = fr.h * ORIGIN_Y;
  return [fr.w / 2 + (X - fr.w / 2) * f, oy + (Y - oy) * f] as const;
}

function bounds(points: (readonly [number, number])[]): Box {
  let l = Infinity;
  let r = -Infinity;
  let t = Infinity;
  let b = -Infinity;
  for (const [x, y] of points) {
    l = Math.min(l, x);
    r = Math.max(r, x);
    t = Math.min(t, y);
    b = Math.max(b, y);
  }
  return { l, r, t, b };
}

const hits = (a: Box, b: Box, m = 0) => a.l < b.r + m && a.r > b.l - m && a.t < b.b + m && a.b > b.t - m;

type P2 = readonly [number, number];

/** Convex hull (monotone chain), counter-clockwise in screen coordinates. */
function hull(points: P2[]): P2[] {
  const pts = [...points].sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  if (pts.length < 3) return pts;
  const cross = (o: P2, a: P2, b: P2) => (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
  const lower: P2[] = [];
  for (const p of pts) {
    while (lower.length >= 2 && cross(lower[lower.length - 2], lower[lower.length - 1], p) <= 0) lower.pop();
    lower.push(p);
  }
  const upper: P2[] = [];
  for (let i = pts.length - 1; i >= 0; i--) {
    const p = pts[i];
    while (upper.length >= 2 && cross(upper[upper.length - 2], upper[upper.length - 1], p) <= 0) upper.pop();
    upper.push(p);
  }
  return [...lower.slice(0, -1), ...upper.slice(0, -1)];
}

/** Whether two convex polygons (a point counts) come within `m` px of each other (separating axes). */
function near(a: P2[], b: P2[], m: number) {
  for (const poly of [a, b]) {
    if (poly.length < 2) continue;
    for (let i = 0; i < poly.length; i++) {
      const p = poly[i];
      const q = poly[(i + 1) % poly.length];
      const nx = q[1] - p[1];
      const ny = p[0] - q[0];
      const n = Math.hypot(nx, ny) || 1;
      let a0 = Infinity;
      let a1 = -Infinity;
      let b0 = Infinity;
      let b1 = -Infinity;
      for (const [x, y] of a) {
        const v = (x * nx + y * ny) / n;
        a0 = Math.min(a0, v);
        a1 = Math.max(a1, v);
      }
      for (const [x, y] of b) {
        const v = (x * nx + y * ny) / n;
        b0 = Math.min(b0, v);
        b1 = Math.max(b1, v);
      }
      if (a0 > b1 + m || b0 > a1 + m) return false;
    }
  }
  return true;
}

const corners = (z: Box): P2[] => [
  [z.l, z.t],
  [z.r, z.t],
  [z.r, z.b],
  [z.l, z.b],
];

/** A dart's silhouette (nose, tail, wing tips, keel) at floor (x, y), ± its 3 px bob. */
function craftPoints(x: number, y: number, scale: number, yaw: number, roll: number): V3[] {
  const local: V3[] = [
    [0, -100, 0],
    [0, 86, 0],
    [43, 100, 10],
    [-43, 100, 10],
    [0, 68, -38],
  ];
  const out: V3[] = [];
  const r = roll * D2R;
  const yw = yaw * D2R;
  for (const dz of [-3, 3]) {
    for (const [x0, y0, z0] of local) {
      const x1 = x0 * Math.cos(r) + z0 * Math.sin(r);
      const z1 = -x0 * Math.sin(r) + z0 * Math.cos(r);
      const x2 = x1 * Math.cos(yw) - y0 * Math.sin(yw);
      const y2 = x1 * Math.sin(yw) + y0 * Math.cos(yw);
      out.push([x + x2 * scale, y + y2 * scale, (z1 + PARK_Z + dz) * scale]);
    }
  }
  return out;
}

/** The dart's silhouette points in its own frame (nose, tail, wing tips, keel), ± its bob. */
const CRAFT: V3[] = [
  [0, -100, 3],
  [0, 86, 3],
  [43, 100, 13],
  [-43, 100, 13],
  [0, 68, -41],
];

/** A craft point placed like the CSS chain: roll (rotateY), pitch up (rotateX(−p)), yaw (rotateZ), at `c`. */
function orient([x0, y0, z0]: V3, c: V3, scale: number, yaw: number, pitch: number, roll: number): V3 {
  const r = roll * D2R;
  const x1 = x0 * Math.cos(r) + z0 * Math.sin(r);
  const z1 = -x0 * Math.sin(r) + z0 * Math.cos(r);
  const p = pitch * D2R;
  const y2 = y0 * Math.cos(p) + z1 * Math.sin(p);
  const z2 = -y0 * Math.sin(p) + z1 * Math.cos(p);
  const yw = yaw * D2R;
  const x3 = x1 * Math.cos(yw) - y2 * Math.sin(yw);
  const y3 = x1 * Math.sin(yw) + y2 * Math.cos(yw);
  return [c[0] + x3 * scale, c[1] + y3 * scale, c[2] + z2 * scale];
}

/** Nose-up pitch for a climb angle (radians → degrees), a little under the path. */
const pitchFor = (a: number) => Math.min(24, (a / D2R) * 0.8);

type Fit = Record<string, number>;

/**
 * Desktop: the standing sheet as large as fits (≤ 1.25×) centred in the focus box (left 54% /
 * tablet 50%, right 6%, top 12%, bottom 10%); the camera is solved so the sheet lands exactly
 * there, then the pad is slid under it until the parked plane clears the sheet's left edge
 * (and is brought nearer if it would meet the copy column). Phones: the sheet in the lower box,
 * the plane small just below its lower-left corner, or hidden. Then up to five parked darts are
 * placed on free floor, never over the sheet, the plane, the copy, the header or the track.
 */
function fit(w: number, h: number, step: Step, text: Box | null): Fit {
  const phone = w < 860;
  const tablet = !phone && w < 1100;
  const c = Math.cos(TILT * D2R);
  const s = Math.sin(TILT * D2R);
  const oy = h * ORIGIN_Y;

  const box = phone
    ? { l: 0.05 * w, r: 0.95 * w, t: 0.28 * h, b: 0.96 * h }
    : { l: (tablet ? 0.5 : 0.54) * w, r: 0.94 * w, t: 0.12 * h, b: 0.9 * h };
  // Let the preference form use the full framing box at normal text size on desktop.
  const tall = step === "want" && !phone;
  const passScale = Math.min((box.b - box.t) / SHEET_H, (box.r - box.l) / SHEET_W, MAX_SCALE);
  const g = tall ? Math.min(passScale, 1) : passScale;
  if (tall) {
    // Match the top and bottom margins of the adjacent YOUR WORK sheet.
    box.t = Math.max(72, 0.09 * h);
    box.b = h - Math.max(24, 0.06 * h);
  }
  const sheetHeight = tall ? (box.b - box.t) / g : SHEET_H;
  const sheetWidth = tall ? (box.r - box.l) / g : SHEET_W;
  // Keep the right edge of the regular pass clear of the progress track.
  const cxBox = (box.l + box.r + passScale * SHEET_W - g * sheetWidth) / 2;
  const bottom = (box.t + box.b + g * sheetHeight) / 2;
  const sheet: Box = { l: cxBox - (g * sheetWidth) / 2, r: cxBox + (g * sheetWidth) / 2, t: bottom - g * sheetHeight, b: bottom };

  const gutter = Math.min(64, Math.max(16, 0.044 * w));
  const copy: Box = phone
    ? { l: 0, r: w, t: 0, b: 0.27 * h }
    : { l: 0, r: gutter + Math.min(34 * 16, (tablet ? 0.36 : 0.38) * w) + 20, t: 0.51 * h - 170, b: 0.51 * h + 150 };

  // The standing sheet is screen-parallel at depth k·HINGE_Y·sin(tilt); its on-screen scale is g.
  const k = (g * PERSPECTIVE) / (PERSPECTIVE + g * HINGE_Y * s);
  const f = g / k;
  const X = w / 2 + (cxBox - w / 2) / f;
  const Y = oy + (bottom - oy) / f;
  const frameAt = (sx: number): Frame => ({ w, h, k, ax: X - k * sx, ay: Y - k * HINGE_Y * c });

  const ps = phone ? 0.42 : 1;
  let pl: [number, number] = phone ? [-120, HINGE_Y + 60] : [-170, 0];
  const planeBox = (fr: Frame) => bounds(craftPoints(pl[0], pl[1], ps, YAW, ROLL).map((p) => project(fr, p)));

  let sx = 0;
  let fr = frameAt(0);
  let plane = planeBox(fr);
  let pon = 1;
  if (!phone) {
    for (let iter = 0; iter < 40; iter++) {
      // Slide the pad (sheet hinge offset sx) until the plane sits clear of the sheet's left edge.
      let lo = -100;
      let hi = 400;
      for (let i = 0; i < 40; i++) {
        const m = (lo + hi) / 2;
        if (planeBox(frameAt(m)).r <= sheet.l - 16) hi = m;
        else lo = m;
      }
      sx = hi;
      fr = frameAt(sx);
      plane = planeBox(fr);
      if (hits(plane, copy, 8) && pl[1] < HINGE_Y + 40) {
        pl = [pl[0], pl[1] + 8];
        continue;
      }
      break;
    }
  } else {
    for (let iter = 0; iter < 60 && plane.t < sheet.b + 6; iter++) {
      pl = [pl[0], pl[1] + 6];
      plane = planeBox(fr);
    }
    if (plane.b > h - 4 || plane.l < 4) pon = 0;
  }

  // Parked darts on free floor, always further away than the big plane so it stays the hero: on
  // the pad ring first, then sitting on the chart rings behind it, preferring the far left.
  const blockers: Box[] = [sheet, copy, { l: 0, r: w, t: 0, b: 72 }];
  if (!phone) blockers.push({ l: 0.94 * w - 8, r: w, t: 0, b: h });
  if (pon) blockers.push({ l: plane.l - 8, r: plane.r + 8, t: plane.t - 8, b: plane.b + 8 });
  const placed: Box[] = [];
  const out: Fit = {};
  let n = 0;
  for (const r of [236, ...RINGS.map((rg) => rg.r)]) {
    const bearings = Array.from({ length: 36 }, (_, i) => i * 10).sort((a, b) => Math.abs(a - 305) - Math.abs(b - 305));
    for (const b of bearings) {
      if (n >= PARKED.length) break;
      const [x, y] = polar(r, b);
      if (y > pl[1] - 70) continue;
      const yaw = b + 180 + PARKED[n].yaw;
      const body = bounds(craftPoints(x, y, DART_SCALE, yaw, 0).map((p) => project(fr, p)));
      const [tx, ty] = project(fr, [x, y, 44 * DART_SCALE]);
      const area: Box = { l: Math.min(body.l, tx - 13), r: Math.max(body.r, tx + 13), t: Math.min(body.t, ty - 46), b: body.b };
      if (area.l < 10 || area.r > w - 10 || area.t < 10 || area.b > h - 10) continue;
      if (blockers.some((z) => hits(area, z, 6)) || placed.some((z) => hits(area, z, 36))) continue;
      placed.push(area);
      out[`--d${n}x`] = x;
      out[`--d${n}y`] = y;
      out[`--d${n}yaw`] = yaw;
      out[`--d${n}on`] = 1;
      n++;
    }
  }
  for (; n < PARKED.length; n++) out[`--d${n}on`] = 0;

  // The take-off keeps clear of the copy text (measured when available, else the whole column).
  // Phones: the sheet fills the width, so the plane takes no trail and leaves low to the left.
  const flight = takeoff(fr, pl, ps, sx, phone ? [] : [text ?? copy], !phone);

  return { ...out, ...flight, "--sheet-width": sheetWidth, "--sheet-height": sheetHeight, "--ax": fr.ax, "--ay": fr.ay, "--k": k, "--g": g, "--sx": sx, "--plx": pl[0], "--ply": pl[1], "--ps": ps * pon };
}

/**
 * The take-off route: where the plane drifts to as it lifts, the heading it turns to (always left
 * of its parked 22°), how far it climbs, and the trail strip that follows it. The whole take-off
 * is simulated, the camera move included, so neither the plane nor the trail ever touches the
 * sheet (standing, folding or flat) or `avoid`, and with a trail the plane is still in frame
 * around 1.7 s. Prefers the smallest drift, then the longest climb, then the straightest heading.
 */
function takeoff(fr: Frame, pl: readonly [number, number], ps: number, sx: number, avoid: Box[], trail: boolean): Fit {
  const half = SHEET_W / 2;
  /** The sheet at fold angle φ (0 flat, TILT standing): its four floor corners. */
  const sheetAt = (phi: number): V3[] => {
    const ty = HINGE_Y - SHEET_H * Math.cos(phi * D2R);
    const tz = SHEET_H * Math.sin(phi * D2R);
    return [
      [sx - half, HINGE_Y, 0],
      [sx + half, HINGE_Y, 0],
      [sx + half, ty, tz],
      [sx - half, ty, tz],
    ];
  };
  const lz = trail ? LIFT_Z : 42;
  const margin = trail ? 8 : 2;
  const others = avoid.map(corners);

  const works = (ox: number, oy: number, hd: number, cd: number, ch: number) => {
    const a = Math.atan2(ch, cd);
    const pt = pitchFor(a);
    const hx = Math.sin(hd * D2R);
    const hy = -Math.cos(hd * D2R);
    const u: V3 = [hx * Math.cos(a), hy * Math.cos(a), Math.sin(a)];
    const len = Math.hypot(cd, ch);
    const base: V3 = [pl[0] + ps * ox, pl[1] + ps * oy, ps * lz];
    /** Floor point d along the climb from the lifted, drifted plane. */
    const at = (d: number): V3 => [base[0] + ps * u[0] * d, base[1] + ps * u[1] * d, base[2] + ps * u[2] * d];
    let seen = !trail;
    for (let t = T_TURN[0]; t <= T_CLIMB[1]; t += 40) {
      const cam = bezier(EASE_CAMERA, progress(t, T_CAMERA));
      const f: Frame = { ...fr, k: fr.k * (1 - 0.14 * cam), tilt: TILT - 24 * cam };
      const phi = TILT * (1 - bezier(EASE_FOLD, progress(t, T_FOLD)));
      const zones = [hull(sheetAt(phi).map((p) => project(f, p))), ...others];
      const d = bezier(EASE_CLIMB, progress(t, T_CLIMB)) * len;
      if (trail && d > 0) {
        for (let j = 0; j <= 16; j++) {
          const q = project(f, at(-TAIL + (d * j) / 16));
          if (zones.some((z) => near([q], z, 16))) return false;
        }
      }
      let body: V3[];
      if (t < T_CLIMB[0]) {
        const l = bezier(EASE_LIFT, progress(t, T_LIFT));
        const heading = YAW + (hd - YAW) * bezier(EASE_TURN, progress(t, T_TURN));
        const c: V3 = [pl[0] + ps * ox * l, pl[1] + ps * oy * l, ps * (PARK_Z + (lz - PARK_Z) * l)];
        body = CRAFT.map((p) => orient(p, c, ps, heading, pt * l, -12 - 12 * l));
      } else {
        body = CRAFT.map((p) => orient(p, at(d), ps, hd, pt, -8));
      }
      const shape = body.map((p) => project(f, p));
      const pb = bounds(shape);
      const onScreen = pb.b > 0 && pb.t < fr.h && pb.r > 0 && pb.l < fr.w;
      if (onScreen && zones.some((z) => near(hull(shape), z, margin))) return false;
      if (t >= 1680 && t <= 1720 && onScreen) seen = true;
    }
    return seen;
  };

  const drifts = trail ? [0, -40, -80, -120, -160, -200] : [0, -40, -80];
  const climbs = trail
    ? [
        [1500, 1000],
        [1300, 900],
        [1100, 800],
        [900, 700],
        [1100, 350],
        [900, 220],
      ]
    : [
        [900, 40],
        [700, 20],
      ];
  let best: [number, number, number, number, number] | null = null;
  search: for (const ox of drifts) {
    for (const oy of [0, 50]) {
      for (const [cd, ch] of climbs) {
        for (let hd = trail ? -10 : -100; hd >= (trail ? -130 : -160); hd -= 4) {
          if (works(ox, oy, hd, cd, ch)) {
            best = [ox, oy, hd, cd, ch];
            break search;
          }
        }
      }
    }
  }
  // No clean route with a trail: fly the same way without one.
  if (!best && trail) return takeoff(fr, pl, ps, sx, avoid, false);
  const [ox, oy, hd, cd, ch] = best ?? [0, 0, -120, 900, 40];
  const a = Math.atan2(ch, cd);
  return {
    "--ox": ox,
    "--oy": oy,
    "--hd": hd,
    "--cd": cd,
    "--ch": ch,
    "--lz": lz,
    "--pt": pitchFor(a),
    "--tl": Math.hypot(cd, ch),
    "--ta": a / D2R,
    "--ty": TAIL * Math.cos(a),
    "--tz": lz - TAIL * Math.sin(a),
    "--trail": trail ? 1 : 0,
  };
}

const LENGTHS = new Set(["--ax", "--ay", "--sheet-width", "--sheet-height"]);

/**
 * Writes the fit on the stage on mount, on every resize and on every step change (the copy line,
 * the page's one <h1>, changes with the step; its box plus the eyebrow above it is what the
 * take-off keeps clear of).
 */
function useFit(ref: RefObject<HTMLDivElement | null>, step: Step) {
  useLayoutEffect(() => {
    const root = ref.current;
    if (!root) return;
    const measure = () => {
      const w = root.clientWidth;
      const h = root.clientHeight;
      if (!w || !h) return;
      const at = root.getBoundingClientRect();
      let text: Box | null = null;
      for (const el of root.closest("[data-boarding]")?.querySelectorAll("h1") ?? []) {
        const r = el.getBoundingClientRect();
        if (!r.width || !r.height) continue;
        // The line may be caught mid turn-over (squashed), so never take it as less than 72 px tall.
        const cy = (r.top + r.bottom) / 2 - at.top;
        const half = Math.max(r.height, 72) / 2;
        const box = { l: r.left - at.left - 16, r: r.right - at.left + 16, t: cy - half - 44, b: cy + half + 16 };
        text = text ? { l: Math.min(text.l, box.l), r: Math.max(text.r, box.r), t: Math.min(text.t, box.t), b: Math.max(text.b, box.b) } : box;
      }
      for (const [name, value] of Object.entries(fit(w, h, step, text))) {
        root.style.setProperty(name, LENGTHS.has(name) ? `${value.toFixed(1)}px` : value.toFixed(4));
      }
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(root);
    return () => observer.disconnect();
  }, [ref, step]);
}

/** Pointer parallax on the camera: mouse only, ≥ 860 px, never under reduced motion. */
function useParallax(ref: RefObject<HTMLDivElement | null>) {
  useEffect(() => {
    const root = ref.current;
    if (!root) return;
    const wide = window.matchMedia("(min-width: 860px)");
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
    let targetX = 0;
    let targetY = 0;
    let x = 0;
    let y = 0;
    let raf = 0;
    let last = 0;
    const clamp1 = (v: number) => Math.max(-1, Math.min(1, v));
    const tick = (now: number) => {
      raf = 0;
      const dt = last ? Math.min(64, now - last) : 16.7;
      last = now;
      const a = 1 - Math.pow(1 - 0.07, dt / 16.7);
      x += (targetX - x) * a;
      y += (targetY - y) * a;
      if (Math.abs(targetX - x) < 0.001) x = targetX;
      if (Math.abs(targetY - y) < 0.001) y = targetY;
      root.style.setProperty("--px", x.toFixed(4));
      root.style.setProperty("--py", y.toFixed(4));
      if (x !== targetX || y !== targetY) raf = requestAnimationFrame(tick);
      else last = 0;
    };
    const wake = () => {
      if (!raf) raf = requestAnimationFrame(tick);
    };
    const onMove = (event: PointerEvent) => {
      if (event.pointerType !== "mouse" || reduced.matches || !wide.matches) {
        targetX = 0;
        targetY = 0;
      } else {
        targetX = clamp1((event.clientX / window.innerWidth) * 2 - 1);
        targetY = clamp1((event.clientY / window.innerHeight) * 2 - 1);
      }
      wake();
    };
    const recentre = () => {
      targetX = 0;
      targetY = 0;
      wake();
    };
    window.addEventListener("pointermove", onMove, { passive: true });
    document.documentElement.addEventListener("pointerleave", recentre);
    window.addEventListener("blur", recentre);
    wide.addEventListener("change", recentre);
    reduced.addEventListener("change", recentre);
    return () => {
      if (raf) cancelAnimationFrame(raf);
      window.removeEventListener("pointermove", onMove);
      document.documentElement.removeEventListener("pointerleave", recentre);
      window.removeEventListener("blur", recentre);
      wide.removeEventListener("change", recentre);
      reduced.removeEventListener("change", recentre);
    };
  }, [ref]);
}

/** The plane's small hop-and-settle when the step changes between pass, resume and check. */
function useHop(ref: RefObject<HTMLDivElement | null>, step: Step, ready: boolean) {
  const previous = useRef<{ step: Step; ready: boolean } | null>(null);
  useEffect(() => {
    const was = previous.current;
    previous.current = { step, ready };
    if (!was || !was.ready || !ready || was.step === step || step === "cleared") return;
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    ref.current?.animate(
      [
        { transform: "translateZ(0) rotateX(0deg)", easing: "cubic-bezier(0.3, 0, 0.2, 1)" },
        { transform: "translateZ(26px) rotateX(-7deg)", offset: 0.4, easing: "cubic-bezier(0.55, 0, 0.6, 1)" },
        { transform: "translateZ(-2px) rotateX(1.5deg)", offset: 0.74, easing: "cubic-bezier(0.3, 0, 0.3, 1)" },
        { transform: "translateZ(0) rotateX(0deg)" },
      ],
      { duration: 680 },
    );
  }, [ref, step, ready]);
}

/* ------------------------------------------------------------------ */
/* Scene                                                              */
/* ------------------------------------------------------------------ */

export function Scene({ step, ready, children }: SceneProps) {
  const rootRef = useRef<HTMLDivElement>(null);
  const hopRef = useRef<HTMLDivElement>(null);
  useFit(rootRef, step);
  useParallax(rootRef);
  useHop(hopRef, step, ready);
  const cleared = step === "cleared";

  return (
    <div ref={rootRef} className={styles.stage} data-step={step} data-up={ready ? "" : undefined}>
      <div className={styles.camera}>
        <div className={styles.tilt}>
          <div className={styles.ground}>
            <div className={styles.decor} aria-hidden="true">
              {RINGS.map((rg) =>
                rg.arcs.map((arc) => (
                  <svg
                    key={arc.key}
                    className={styles.ring}
                    data-kind={rg.kind}
                    viewBox={arc.box.map(f1).join(" ")}
                    style={{ left: arc.box[0], top: arc.box[1], width: arc.box[2], height: arc.box[3] }}
                    focusable="false"
                  >
                    <path d={arc.d} />
                    {arc.ticks && <path className={styles.ticks} d={arc.ticks} />}
                  </svg>
                )),
              )}

              <svg
                className={styles.pad}
                viewBox={`${-PAD_R - 30} ${-PAD_R - 30} ${2 * PAD_R + 60} ${2 * PAD_R + 60}`}
                style={{ left: -PAD_R - 30, top: -PAD_R - 30, width: 2 * PAD_R + 60, height: 2 * PAD_R + 60 }}
                focusable="false"
              >
                <circle className={styles.padDisc} cx="0" cy="0" r={PAD_R} />
                <circle className={styles.padInner} cx="0" cy="0" r={PAD_R - 22} />
                <path className={styles.padTicks} d={PAD_TICKS} />
                <text className={styles.padN} transform={`translate(0 ${-PAD_R + 54}) scale(1 ${STRETCH})`} textAnchor="middle">
                  N
                </text>
              </svg>

              <div className={styles.orbit}>
                <svg
                  className={styles.comet}
                  viewBox={COMET_BOX.map(f1).join(" ")}
                  style={{ left: COMET_BOX[0], top: COMET_BOX[1], width: COMET_BOX[2], height: COMET_BOX[3] }}
                  focusable="false"
                >
                  <defs>
                    <linearGradient id="boarding-comet" gradientUnits="userSpaceOnUse" x1={COMET_BOX[0]} y1="0" x2="0" y2="0">
                      <stop offset="0" stopColor="var(--cobalt)" stopOpacity="0" />
                      <stop offset="1" stopColor="var(--cobalt)" stopOpacity="1" />
                    </linearGradient>
                  </defs>
                  <path d={COMET_PATH} stroke="url(#boarding-comet)" />
                  <circle cx="0" cy={-COMET_R} r="5" />
                </svg>
              </div>
            </div>

            {/* Parked darts: earlier applications, noses in; glyph tags open to the company on hover. */}
            <div className={styles.parkedGroup} aria-hidden="true">
              {PARKED.map((p, i) => (
                <div
                  key={p.company}
                  className={styles.parked}
                  style={
                    {
                      "--x": `var(--d${i}x)`,
                      "--y": `var(--d${i}y)`,
                      "--yaw": `var(--d${i}yaw)`,
                      "--on": `var(--d${i}on)`,
                    } as CSSProperties
                  }
                >
                  <span className={styles.parkedShadow} />
                  <div className={styles.parkedLift}>
                    <Craft className={styles.inked} />
                  </div>
                  <div className={styles.post}>
                    <span className={styles.stem} />
                    <span className={styles.tag}>
                      <ProgressGlyph status="submitted" progress={1} size={18} />
                      <span className={styles.company}>{p.company}</span>
                    </span>
                  </div>
                </div>
              ))}
            </div>

            {/* The one sheet slot, hinged on its bottom edge. */}
            <div className={styles.mount}>
              <span className={styles.slotShadow} aria-hidden="true" />
              <div className={styles.hinge}>
                <div className={styles.slot} data-slot="pass" inert={!ready || cleared}>
                  {children}
                </div>
              </div>
            </div>

            {/* The big dart, parked on the pad. */}
            <div className={styles.plane} aria-hidden="true">
              <span className={styles.planeShadow} data-tight="" />
              <div className={styles.hover}>
                <div className={styles.heading}>
                  <span className={styles.planeShadow} />
                  <div className={styles.trail}>
                    <svg focusable="false">
                      <line x1="8" y1="0" x2="8" y2="100%" />
                    </svg>
                  </div>
                  <div className={styles.climb}>
                    <div className={styles.lift}>
                      <div ref={hopRef} className={styles.hop}>
                        <div className={styles.bob}>
                          <Craft />
                        </div>
                      </div>
                    </div>
                  </div>
                </div>
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Parts                                                              */
/* ------------------------------------------------------------------ */

/** The folded dart (the landing's Craft): two clip-path wings hinged on the crease and a keel. */
function Craft({ className }: { className?: string }) {
  return (
    <span className={cx(styles.craft, className)}>
      <span className={styles.wingL}>
        <svg viewBox="0 0 44 200" preserveAspectRatio="none" focusable="false">
          <path d="M44 0L44 186L0 200Z" className={styles.edge} />
          <path d="M43.2 2L43.2 184" className={styles.fold} />
        </svg>
      </span>
      <span className={styles.wingR}>
        <svg viewBox="0 0 44 200" preserveAspectRatio="none" focusable="false">
          <path d="M0 0L0 186L44 200Z" className={styles.edge} />
          <path d="M0.8 2L0.8 184" className={styles.fold} />
        </svg>
      </span>
      <span className={styles.keel} />
    </span>
  );
}
