// The single-hue marks, built as polygons and simplified to plain paths.
//
//   mark-mono   the real drawing in four flat tones of one ink: body, band,
//               bars, flap. No gradient, no blur; the flap is set off by a
//               cut along its edge. Two files, light and dark, because the
//               dark one is tuned (its body is the darker tone), not a re-tint.
//   mark-stamp  a true single-ink cut-out for stamps, one-colour print and
//               inline source use (the signup masthead): a solid envelope,
//               the flap cut thinning to the corners, the band as a window
//               behind solid bars, the band tone as the same ink at 40%. In
//               currentColor, so it takes any colour; a tint over a ground is
//               that ink at that opacity, so it matches on any ground.

import * as G from "./geometry";
import type { Pt } from "./geometry";
import { band, cubicPts, diff, inter, quad, rrectRing, type Shape, toPath, union } from "./poly";

/** The flap's lower edge, shoulder to shoulder, sampled. */
export function flapEdge(): Pt[] {
  const f = G.FLAP;
  return [f.shoulderL, ...cubicPts(f.shoulderL, f.c1L, f.c2L, f.tip), ...cubicPts(f.tip, f.c2R, f.c1R, f.shoulderR)];
}

/** The flap's outline from top corner to top corner along its lower edge. */
function flapLine(): Pt[] {
  const f = G.FLAP;
  return [f.topL, ...quad(f.topL, f.cornerL, f.shoulderL, 24), ...flapEdge().slice(1), ...quad(f.shoulderR, f.cornerR, f.topR, 24)];
}

function flapRing(): Pt[] {
  const f = G.FLAP;
  return [f.topL, f.topR, ...quad(f.topR, f.cornerR, f.shoulderR), ...flapEdge().reverse().slice(1), ...quad(f.shoulderL, f.cornerL, f.topL)];
}

const body = () => rrectRing(G.X0, G.TOP, G.X1, G.BOT, G.R);
const underBell = (): Pt[] => [...G.BELL, [G.X1, G.BOT + 50], [G.X0, G.BOT + 50]];

// ---- mark-mono ---------------------------------------------------------------
/** Width of the cut that sets the flap off, in canvas units. */
const MONO_CUT = 14;

export type MonoTones = { body: string; band: string; bars: string; flap: string };

/** Four disjoint regions; the cut along the flap is a true hole. */
export function monoMark(t: MonoTones): string {
  const b = body();
  const cut = inter(band(flapLine(), MONO_CUT), b);
  const flap = inter(flapRing(), b);
  const bars = union(...G.BARS.map((x) => rrectRing(x.x0, x.top, x.x1, x.base, x.r)));
  const bandArea = inter(underBell(), b);
  const p = (s: Shape, fill: string) => `<path fill="${fill}" fill-rule="evenodd" d="${toPath(s)}"/>`;
  return (
    p(diff(b, bandArea, flap, cut), t.body) +
    p(diff(bandArea, bars, flap, cut), t.band) +
    p(diff(bars, flap, cut), t.bars) +
    p(diff(flap, cut), t.flap)
  );
}

// ---- mark-stamp ------------------------------------------------------------------
// Weights, in canvas units: the flap cut swells to CUT_MAX at its low point
// and thins to CUT_MIN at the corners; the rim is lighter at the sides than at
// the floor; the gaps between bars are finer than the cut.
const CUT_MAX = 40;
const CUT_MIN = 6;
const RIM_SIDE = 22;
const RIM_FLOOR = 36;
const BAR_GAP = 16;
/** The band's tone, as a fraction of the ink. */
export const STAMP_TONE = 0.4;

/** A polyline thickened to a width that varies along it: w(t), t from 0 to 1. */
function taper(pts: Pt[], w: (t: number) => number): Pt[] {
  let len = 0;
  const acc = pts.map((p, i) => (i ? (len += Math.hypot(p[0] - pts[i - 1][0], p[1] - pts[i - 1][1])) : 0));
  const side = (s: number) =>
    pts.map((p, i) => {
      const a = pts[Math.max(0, i - 1)],
        b = pts[Math.min(pts.length - 1, i + 1)];
      const dx = b[0] - a[0],
        dy = b[1] - a[1];
      const l = Math.hypot(dx, dy) || 1;
      const d = (s * w(acc[i] / len)) / 2;
      return [p[0] + (dy / l) * d, p[1] - (dx / l) * d] as Pt;
    });
  return [...side(1), ...side(-1).reverse()];
}

/** The stamp's two regions: ink, and the band tone. */
export function stampPaths(): { ink: string; tone: string } {
  const b = body();
  const cut = inter(taper(flapLine(), (t) => CUT_MIN + (CUT_MAX - CUT_MIN) * Math.pow(Math.sin(Math.PI * t), 2.2)), b);
  const floorTop = G.BOT - RIM_FLOOR;
  const inner = rrectRing(G.X0 + RIM_SIDE, G.TOP + RIM_SIDE, G.X1 - RIM_SIDE, floorTop, G.R - RIM_SIDE, Math.max(4, G.R - RIM_FLOOR));
  const window = inter(underBell(), inner);
  const pitch = G.BARS[1].x0 - G.BARS[0].x0;
  const bw = pitch - BAR_GAP;
  const bars = union(
    ...G.BARS.map((x) => {
      const cx = (x.x0 + x.x1) / 2,
        x0 = cx - bw / 2,
        x1 = cx + bw / 2;
      // The icon's stepped heights, kept clear of the bell by a little more than a gap.
      const top = Math.max(x.top, Math.max(G.bellY(x0), G.bellY(x1)) + BAR_GAP * 1.25);
      return rrectRing(x0, top, x1, floorTop + 2, Math.min(bw / 2, 18), 0);
    }),
  );
  const flap = union(inter(flapRing(), b));
  return {
    ink: toPath(diff(union(diff(b, window), bars, flap), cut)),
    tone: toPath(diff(window, bars, flap, cut)),
  };
}
