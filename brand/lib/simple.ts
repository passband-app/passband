// A reduced envelope for flat use next to type: a solid envelope, the flap
// as one cut, five bars below it stepped to the bell, standing on the floor.
// No skirts. The passband is a separate region (the part of the band below
// the flap) so two-colour versions can fill it.
//
// The flap here is shallower than the icon's (FLAP_DEPTH) so the bars have
// room to step under it.

import * as G from "./geometry";
import type { Pt } from "./geometry";
import { GAP } from "./mono";
import { band, cubicPts, diff, inter, quad, rrectRing, toPath, union, type Shape } from "./poly";

/** How far down the body the reduced flap reaches (the icon's is 0.6). */
export const FLAP_DEPTH = 0.42;
export const BAR_COUNT = 5;
/** Bar heights, centre outward, as fractions of the room under the flap. */
const STEPS = [1, 0.74, 0.46];

const g = GAP;
const tip = G.TOP + (G.BOT - G.TOP) * FLAP_DEPTH;

function flapEdge(): Pt[] {
  const f = G.FLAP;
  const c1L: Pt = [f.c1L[0], tip],
    c2L: Pt = [f.c2L[0], tip],
    c1R: Pt = [f.c1R[0], tip],
    c2R: Pt = [f.c2R[0], tip],
    t: Pt = [G.CX, tip];
  return [f.shoulderL, ...cubicPts(f.shoulderL, c1L, c2L, t), ...cubicPts(t, c2R, c1R, f.shoulderR)];
}

const flapY = (x: number, edge: Pt[]) => {
  let best = edge[0];
  for (const p of edge) if (Math.abs(p[0] - x) < Math.abs(best[0] - x)) best = p;
  return best[1];
};

export type SimpleParts = { body: Shape; band: Shape; bars: Shape; cut: Shape };

export function simpleParts(): SimpleParts {
  const body = rrectRing(G.X0, G.TOP, G.X1, G.BOT, G.R);
  const edge = flapEdge();
  const cut = union(inter(band(edge, g), body));
  const f = G.FLAP;
  const flapRing: Pt[] = [f.topL, f.topR, ...quad(f.topR, f.cornerR, f.shoulderR), ...[...edge].reverse().slice(1), ...quad(f.shoulderL, f.cornerL, f.topL)];
  const underBell: Pt[] = [...G.BELL, [G.X1, G.BOT + 50], [G.X0, G.BOT + 50]];
  const bandShape = diff(inter(underBell, body), flapRing, cut);
  // Five bars centred, the same pitch as the icon's seven but wider.
  const span = G.BARS[5].x1 - G.BARS[1].x0; // the icon's middle five
  const bw = (span - (BAR_COUNT - 1) * g) / BAR_COUNT;
  const floor = G.BOT - g;
  const bars: Pt[][] = [];
  const room = floor - (tip + g * 1.5);
  for (let i = 0; i < BAR_COUNT; i++) {
    const x0 = G.CX - span / 2 + i * (bw + g),
      x1 = x0 + bw;
    const step = STEPS[Math.abs(i - (BAR_COUNT - 1) / 2)];
    let top = floor - room * step;
    // Never closer than one GAP and a half to the flap's cut, or a GAP to the bell.
    top = Math.max(top, Math.max(flapY(x0, edge), flapY(x1, edge)) + g * 1.5, Math.max(G.bellY(x0), G.bellY(x1)) + g);
    bars.push(rrectRing(x0, top, x1, floor, Math.min(bw / 2, 16), 0));
  }
  return { body: union(body), band: bandShape, bars: union(...bars), cut };
}

export type SimpleColours = {
  /** the envelope */
  body: string;
  /** the passband below the flap; omit to draw it in the body colour */
  band?: string;
  /** fill the bars instead of cutting them out */
  bars?: string;
};

/** The reduced mark's SVG body (canvas coordinates). Holes are true holes. */
export function simpleMark(c: SimpleColours): string {
  const p = simpleParts();
  const path = (s: Shape, fill: string) => `<path fill="${fill}" fill-rule="evenodd" d="${toPath(s)}"/>`;
  let out = "";
  if (c.band) {
    out += path(diff(p.body, p.cut, p.band), c.body);
    out += path(c.bars ? p.band : diff(p.band, p.bars), c.band);
    if (c.bars) out += path(inter(p.bars, p.band), c.bars);
  } else {
    out += path(diff(p.body, p.cut, p.bars), c.body);
    if (c.bars) out += path(p.bars, c.bars);
  }
  return out;
}
