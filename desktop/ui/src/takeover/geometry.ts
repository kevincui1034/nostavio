// Where the tab is drawn on the canvas, and canvas positions back to the page's CSS pixels.
// Pure: tested in takeover.test.ts.

export type Rect = { x: number; y: number; w: number; h: number };
export type Size = { w: number; h: number };

/**
 * The largest rectangle with the page's aspect ratio that fits in `box` less `pad` on every
 * side, centred (letterboxed). All in CSS pixels of the canvas element.
 */
export function fitRect(page: Size, box: Size, pad = 0): Rect {
  const bw = Math.max(0, box.w - pad * 2);
  const bh = Math.max(0, box.h - pad * 2);
  if (page.w <= 0 || page.h <= 0 || bw === 0 || bh === 0) return { x: pad, y: pad, w: bw, h: bh };
  const scale = Math.min(bw / page.w, bh / page.h);
  const w = page.w * scale;
  const h = page.h * scale;
  return { x: (box.w - w) / 2, y: (box.h - h) / 2, w, h };
}

/**
 * Where the page is drawn: [`fitRect`] with its corner on a whole device pixel, so a frame drawn
 * at 1:1 (the takeover window's default size, the tab's 1280 x 720 page) stays sharp. The size
 * is the fitted one; the pointer is mapped back through the same rectangle ([`toPage`]).
 */
export function placeRect(page: Size, box: Size, pad: number, dpr: number): Rect {
  const r = fitRect(page, box, pad);
  const d = dpr > 0 && Number.isFinite(dpr) ? dpr : 1;
  return { x: Math.round(r.x * d) / d, y: Math.round(r.y * d) / d, w: r.w, h: r.h };
}

/** The page's scale on the canvas (CSS pixels of the window per CSS pixel of the page). */
export function pageScale(drawn: Rect, page: Size): number {
  return page.w > 0 ? drawn.w / page.w : 0;
}

/**
 * A point on the canvas element (CSS pixels from its top-left, `clientX - rect.left`) to the
 * page's CSS pixels. `null` outside the drawn page, unless `clamp` (a drag that left it).
 * Independent of the device pixel ratio: the canvas backing store is scaled, its CSS box is not.
 */
export function toPage(px: number, py: number, drawn: Rect, page: Size, clamp = false): { x: number; y: number } | null {
  if (drawn.w <= 0 || drawn.h <= 0 || page.w <= 0 || page.h <= 0) return null;
  const rx = (px - drawn.x) / drawn.w;
  const ry = (py - drawn.y) / drawn.h;
  const inside = rx >= 0 && rx <= 1 && ry >= 0 && ry <= 1;
  if (!inside && !clamp) return null;
  const cx = Math.min(1, Math.max(0, rx));
  const cy = Math.min(1, Math.max(0, ry));
  // Round to 1/100 of a pixel: the host takes floats; this keeps messages short.
  return { x: Math.round(cx * page.w * 100) / 100, y: Math.round(cy * page.h * 100) / 100 };
}

/** The canvas backing store for a CSS box at a device pixel ratio (whole device pixels). */
export function backingSize(box: Size, dpr: number): Size {
  const r = dpr > 0 && Number.isFinite(dpr) ? dpr : 1;
  return { w: Math.max(1, Math.round(box.w * r)), h: Math.max(1, Math.round(box.h * r)) };
}

/** Wheel deltas in pixels, whatever unit the event used. */
export function wheelPixels(e: { deltaX: number; deltaY: number; deltaMode: number }, pageHeight: number): { dx: number; dy: number } {
  const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? Math.max(1, pageHeight) : 1;
  return { dx: e.deltaX * unit, dy: e.deltaY * unit };
}
