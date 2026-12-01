// The envelope's geometry, in Icon Composer's 1024 canvas (y down).
//
// Everything that draws the mark (the app icon layers, the flat SVGs, the
// mono marks, the lockups, the motion set) reads its shapes from here, so a
// change to a number below reaches every asset on the next build.
//
// The construction, in order:
//   1. an envelope body: a rounded rectangle centred a little below the middle
//   2. a passband: a flat-topped bell rising from the two lower corners, with
//      the warm floor under it running the full width
//   3. seven bars standing on the floor inside the band, stepped so their tops
//      draw the bell (1-2-4-5-4-2-1)
//   4. a flap over the top, the only glass layer in the app icon

export const CANVAS = 1024;
export const CX = 512;

/** The whole envelope is drawn at this scale of the base proportions below. */
export const SCALE = 1.1;

// ---- 1. body ---------------------------------------------------------------
const BODY_HALF_W = 316; // before SCALE
const BODY_HALF_H = 204;
const BODY_CY = 522; // a little below centre, so the tile reads balanced
const BODY_R = 60;

export const X0 = CX - BODY_HALF_W * SCALE;
export const X1 = CX + BODY_HALF_W * SCALE;
export const TOP = BODY_CY - BODY_HALF_H * SCALE;
export const BOT = BODY_CY + BODY_HALF_H * SCALE;
export const R = BODY_R * SCALE;

// ---- 2. passband -----------------------------------------------------------
/** The floor line the bell rises from: where the lower corners start to turn. */
export const FLOOR = BOT - R;
/** Bell height above the floor, half-width, and flatness exponent. */
export const BELL_H = 270 * SCALE;
export const BELL_W = 175 * SCALE;
export const BELL_P = 3.2;
export const BELL_TOP = FLOOR - BELL_H;
const BELL_SAMPLES = 600;

export type Pt = [number, number];

/**
 * Points along the flat-topped bell from x0 to x1, normalised so both ends
 * land exactly on the floor and the curve meets the body's sides cleanly.
 */
export function bell(
  x0 = X0,
  x1 = X1,
  base = FLOOR,
  h = BELL_H,
  w = BELL_W,
  p = BELL_P,
  n = BELL_SAMPLES,
): Pt[] {
  const f = (x: number) => Math.exp(-Math.pow(Math.abs((x - CX) / w), p));
  const e = Math.max(f(x0), f(x1));
  const pts: Pt[] = [];
  for (let i = 0; i <= n; i++) {
    const x = x0 + ((x1 - x0) * i) / n;
    pts.push([x, base - h * Math.max(0, (f(x) - e) / (1 - e))]);
  }
  return pts;
}

export const BELL = bell();

/** Height of the bell at x, from the nearest sample (as the original did). */
export function bellY(x: number): number {
  let best = BELL[0];
  for (const q of BELL) if (Math.abs(q[0] - x) < Math.abs(best[0] - x)) best = q;
  return best[1];
}

// ---- 3. bars ---------------------------------------------------------------
export const BAR_COUNT = 7;
/** Gap between bars as a fraction of a bar's width. */
const BAR_GAP_FRAC = 0.3;
/** The bars span the part of the band taller than this fraction of its height. */
const BAR_MIN_H = 0.12;
/** Each bar sits this far under the bell, so the steps read as steps. */
const BAR_INSET = 16 * SCALE;
/** The bars' own, narrower height profile (width, exponent, height) so the
    lower steps show below the flap instead of hiding behind it. */
const BAR_PROFILE = { w: 0.62, p: 2.2, h: 1.0 };
/** The floor the bars stand on, a little above the body's bottom edge. */
export const BAR_BASE = BOT - 22 * SCALE;
const BAR_MAX_R = 16 * SCALE;

export type Bar = { i: number; x0: number; x1: number; top: number; base: number; r: number };

export const BARS: Bar[] = (() => {
  const span = BELL.filter((q) => FLOOR - q[1] > BELL_H * BAR_MIN_H);
  const s0 = span[0][0];
  const s1 = span[span.length - 1][0];
  const bw = (s1 - s0) / (BAR_COUNT + (BAR_COUNT - 1) * BAR_GAP_FRAC);
  const gap = bw * BAR_GAP_FRAC;
  const r = Math.min(bw / 2, BAR_MAX_R);
  const out: Bar[] = [];
  for (let i = 0; i < BAR_COUNT; i++) {
    const x0 = s0 + i * (bw + gap);
    const x1 = x0 + bw;
    // Stepped: a bar fits under the band across its whole width.
    let top = Math.max(bellY(x0), bellY(x1)) + BAR_INSET;
    const xm = (x0 + x1) / 2;
    const prof =
      FLOOR -
      BAR_PROFILE.h * BELL_H * Math.exp(-Math.pow(Math.abs((xm - CX) / (BAR_PROFILE.w * BELL_W)), BAR_PROFILE.p));
    top = Math.max(top, prof);
    top = Math.min(top, BAR_BASE - 2 * r);
    out.push({ i, x0, x1, top, base: BAR_BASE, r });
  }
  return out;
})();

// ---- 4. flap ---------------------------------------------------------------
/** How far down the body the flap's lowest point reaches. */
const FLAP_DEPTH = 0.6;
/** How far in from each side the lower edge's control points pull. */
const FLAP_K = 0.36;
const FLAP_HANDLE = 70 * SCALE;
export const FLAP_TIP = TOP + (BOT - TOP) * FLAP_DEPTH;

// ---- paths -----------------------------------------------------------------
export const n = (v: number) => (Math.round(v * 100) / 100).toString();

export function rrect(x0: number, y0: number, x1: number, y1: number, r: number): string {
  return (
    `M${n(x0 + r)},${n(y0)} L${n(x1 - r)},${n(y0)} Q${n(x1)},${n(y0)} ${n(x1)},${n(y0 + r)} ` +
    `L${n(x1)},${n(y1 - r)} Q${n(x1)},${n(y1)} ${n(x1 - r)},${n(y1)} L${n(x0 + r)},${n(y1)} ` +
    `Q${n(x0)},${n(y1)} ${n(x0)},${n(y1 - r)} L${n(x0)},${n(y0 + r)} Q${n(x0)},${n(y0)} ${n(x0 + r)},${n(y0)} Z`
  );
}

export const polyline = (pts: Pt[]) => pts.map(([x, y]) => `L${n(x)},${n(y)}`).join(" ");

export const BODY_PATH = rrect(X0, TOP, X1, BOT, R);

/** The warm band: the bell on top, the body's lower corners underneath. */
export const BAND_PATH =
  `M${n(X0)},${n(FLOOR)} ${polyline(BELL)} L${n(X1)},${n(BOT - R)} ` +
  `Q${n(X1)},${n(BOT)} ${n(X1 - R)},${n(BOT)} L${n(X0 + R)},${n(BOT)} Q${n(X0)},${n(BOT)} ${n(X0)},${n(BOT - R)} Z`;

export const barPath = (b: Bar) => rrect(b.x0, b.top, b.x1, b.base, b.r);

/** The flap's corners: where its top meets the body's top edge, and where
    its sides turn into the lower edge. Each side is a quadratic from the top
    corner to the shoulder; the lower edge is two cubics meeting at the tip. */
export const FLAP = (() => {
  const t = FLAP_TIP;
  return {
    topL: [X0 + R * 0.55, TOP] as Pt,
    topR: [X1 - R * 0.55, TOP] as Pt,
    cornerL: [X0 + R * 0.1, TOP + R * 0.05] as Pt,
    cornerR: [X1 - R * 0.1, TOP + R * 0.05] as Pt,
    shoulderL: [X0 + R * 0.6, TOP + R * 0.55] as Pt,
    shoulderR: [X1 - R * 0.6, TOP + R * 0.55] as Pt,
    tip: [CX, t] as Pt,
    // lower edge, left half: shoulderL -> c1 -> c2 -> tip; the right mirrors it
    c1L: [CX - (CX - X0) * FLAP_K, t] as Pt,
    c2L: [CX - FLAP_HANDLE, t] as Pt,
    c1R: [CX + (X1 - CX) * FLAP_K, t] as Pt,
    c2R: [CX + FLAP_HANDLE, t] as Pt,
  };
})();

const P2 = (p: Pt) => `${n(p[0])},${n(p[1])}`;

export const FLAP_PATH = (() => {
  const f = FLAP;
  return (
    `M${P2(f.topL)} L${P2(f.topR)} Q${P2(f.cornerR)} ${P2(f.shoulderR)} ` +
    `C${P2(f.c1R)} ${P2(f.c2R)} ${P2(f.tip)} C${P2(f.c2L)} ${P2(f.c1L)} ${P2(f.shoulderL)} ` +
    `Q${P2(f.cornerL)} ${P2(f.topL)} Z`
  );
})();

/** On the app icon's tile the envelope is drawn larger than the geometry
    above, scaled about its own centre, so it spans TILE_SPAN of the tile's
    width. Tile-less assets (marks, lockups, motion) use the geometry as is. */
export const TILE_SPAN = 0.72;
export const tileScale = (span = TILE_SPAN) => (span * CANVAS) / (X1 - X0);
/** Wraps tile content so it is drawn at the tile scale. */
export function onTile(content: string, span = TILE_SPAN): string {
  const k = tileScale(span);
  const cy = (TOP + BOT) / 2;
  return `<g transform="translate(${n(CX)} ${n(cy)}) scale(${Math.round(k * 10000) / 10000}) translate(${n(-CX)} ${n(-cy)})">${content}</g>`;
}

/** The envelope's bounding box, for trimming the marks. */
export const BOX = { x: X0, y: TOP, w: X1 - X0, h: BOT - TOP };
