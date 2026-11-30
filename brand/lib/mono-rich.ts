// The filled single-colour mark, drawn with more hand: the structure of
// mark-mono (solid envelope, flap cut to the corners, the bell's skirts, seven
// bars) but with stroke contrast like the serif beside it. The flap cut
// swells toward its low point and thins to a point at the corners; the rim is
// lighter at the sides than at the floor; the gaps between bars are finer
// than the flap cut; the bars keep the icon's stepped heights and rounded
// tops. Regions come back separately so a second tone can fill the flap or
// the band.

import * as G from "./geometry";
import type { Pt } from "./geometry";
import { flapEdge } from "./mono";
import { diff, inter, quad, rrectRing, type Shape, union } from "./poly";

export type RichOpts = {
  /** flap cut width at its low point and at its ends */
  cutMax: number;
  cutMin: number;
  /** rim weight at the sides and top, and at the floor */
  rimSide: number;
  rimFloor: number;
  /** gap between bars, and between the bars and the bell */
  barGap: number;
  /** bars stand on the floor band with a gap under them, rounded at both ends */
  standing: boolean;
  /** horizontal hairlines cut through the flap: [width, pitch], or none */
  hatch?: [number, number];
};

export const RICH: RichOpts = { cutMax: 40, cutMin: 6, rimSide: 22, rimFloor: 36, barGap: 16, standing: false };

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

function flapRing(): Pt[] {
  const f = G.FLAP;
  return [f.topL, f.topR, ...quad(f.topR, f.cornerR, f.shoulderR), ...flapEdge().reverse().slice(1), ...quad(f.shoulderL, f.cornerL, f.topL)];
}

export type RichParts = {
  body: Shape;
  /** the flap region, solid; and as drawn (hatched, if asked) */
  flapArea: Shape;
  flap: Shape;
  cut: Shape;
  window: Shape;
  bars: Shape;
};

export function richParts(o: RichOpts = RICH): RichParts {
  const body = rrectRing(G.X0, G.TOP, G.X1, G.BOT, G.R);
  // The cut runs on up the flap's corner curve to the top edge, so it reaches
  // the corners, thinning to a hairline there.
  const f = G.FLAP;
  const full: Pt[] = [f.topL, ...quad(f.topL, f.cornerL, f.shoulderL, 24), ...flapEdge().slice(1), ...quad(f.shoulderR, f.cornerR, f.topR, 24)];
  const cut = inter(
    taper(full, (t) => o.cutMin + (o.cutMax - o.cutMin) * Math.pow(Math.sin(Math.PI * t), 2.2)),
    body,
  );
  const floorTop = G.BOT - o.rimFloor;
  const inner = rrectRing(G.X0 + o.rimSide, G.TOP + o.rimSide, G.X1 - o.rimSide, floorTop, G.R - o.rimSide, Math.max(4, G.R - o.rimFloor));
  const underBell: Pt[] = [...G.BELL, [G.X1, G.BOT + 50], [G.X0, G.BOT + 50]];
  const window = inter(underBell, inner);
  const pitch = G.BARS[1].x0 - G.BARS[0].x0;
  const bw = pitch - o.barGap;
  const base = o.standing ? floorTop - o.barGap * 0.9 : floorTop + 2;
  // Standing bars keep a usable height even at the ends, and are clipped a
  // gap inside the bell, so the outer ones tuck under its flanks.
  const underBellInset: Pt[] = [...G.BELL.map(([x, y]) => [x, y + o.barGap * 1.25] as Pt), [G.X1, G.BOT + 50], [G.X0, G.BOT + 50]];
  const bars = G.BARS.map((b) => {
    const cx = (b.x0 + b.x1) / 2,
      x0 = cx - bw / 2,
      x1 = cx + bw / 2;
    const r = Math.min(bw / 2, 18);
    if (o.standing) {
      const top = Math.min(b.top, base - bw * 0.8);
      return inter(rrectRing(x0, top, x1, base, r, Math.min(r, 8)), underBellInset);
    }
    const top = Math.max(b.top, Math.max(G.bellY(x0), G.bellY(x1)) + o.barGap * 1.25);
    return union(rrectRing(x0, top, x1, base, r, 0));
  });
  const flapArea = union(inter(flapRing(), body));
  let flap = flapArea;
  if (o.hatch) {
    const [hw, hp] = o.hatch;
    const lines: Pt[][] = [];
    for (let y = G.TOP + o.rimSide + hp * 0.5; y < G.FLAP_TIP; y += hp)
      lines.push([[G.X0, y - hw / 2], [G.X1, y - hw / 2], [G.X1, y + hw / 2], [G.X0, y + hw / 2]]);
    // Hatching stays inside the flap, clear of the cut and the rim.
    const field = diff(inter(flapRing(), rrectRing(G.X0 + o.rimSide * 2, G.TOP + o.rimSide, G.X1 - o.rimSide * 2, G.BOT, G.R)), cut);
    flap = diff(flap, inter(union(...lines), field));
  }
  return { body: union(body), flapArea, flap, cut, window, bars: union(...bars) };
}


/** Paths for the three ways the parts are coloured. */
export function richOneTone(p: RichParts): Shape {
  const under = diff(union(diff(p.body, p.window), p.bars), p.flapArea);
  return diff(union(under, p.flap), p.cut);
}

/** The flap in a second tone, everything else in ink. */
export function richFlapTone(p: RichParts): { ink: Shape; tone: Shape } {
  return { ink: diff(union(diff(p.body, p.window), p.bars), p.flapArea, p.cut), tone: diff(p.flap, p.cut) };
}

/** The band in a second tone behind ink bars; envelope and flap in ink. */
export function richBandTone(p: RichParts): { ink: Shape; tone: Shape } {
  return {
    ink: diff(union(diff(p.body, p.window), p.bars, p.flap), p.cut),
    tone: diff(p.window, p.bars, p.flapArea, p.cut),
  };
}
