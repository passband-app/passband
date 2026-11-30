// Single-colour marks, `currentColor` only, for the signup masthead, tinted
// contexts, print and stamps. No gradients and nothing translucent: every
// part is ink or a hole, so the mark works on any ground and in any colour.
//
// Both keep the icon's reading order at one weight (GAP):
//
//   mark-mono  filled. A solid envelope; the passband is a window cut out of
//              its lower half; the bars stand in that window, growing out of
//              the floor; the flap is solid and set off by a cut along its
//              lower edge, so the bell shows as the two flanks rising beside
//              it, as it does beside the glass in the icon.
//   mark-line  the same drawing as even strokes: outline, flap edge, the
//              bell's flanks, and the bars as teeth standing on the floor.
//
// Shapes are combined as polygons and simplified to one evenodd path each.

import * as G from "./geometry";
import type { Pt } from "./geometry";
import { band, cubicPts, diff, inter, quad, rrectRing, toPath, union } from "./poly";

/** The one weight: every cut and every stroke. About 1.5px at 24px tall. */
export const GAP = 30;
/** Corner radius of a filled bar's top. */
const BAR_TOP_R = 14;

/** The flap's lower edge, shoulder to shoulder, sampled. */
export function flapEdge(): Pt[] {
  const f = G.FLAP;
  return [f.shoulderL, ...cubicPts(f.shoulderL, f.c1L, f.c2L, f.tip), ...cubicPts(f.tip, f.c2R, f.c1R, f.shoulderR)];
}

function flapRing(): Pt[] {
  const f = G.FLAP;
  return [
    f.topL,
    f.topR,
    ...quad(f.topR, f.cornerR, f.shoulderR),
    ...flapEdge().reverse().slice(1),
    ...quad(f.shoulderL, f.cornerL, f.topL),
  ];
}

const g = GAP;
const body = () => rrectRing(G.X0, G.TOP, G.X1, G.BOT, G.R);
const inner = () => rrectRing(G.X0 + g, G.TOP + g, G.X1 - g, G.BOT - g, G.R - g);
/** The band's region: everything under the bell. */
const underBell = (): Pt[] => [...G.BELL, [G.X1, G.BOT + 50], [G.X0, G.BOT + 50]];
/** The bars keep the icon's spacing; their width gives up one GAP to the cut. */
const pitch = G.BARS[1].x0 - G.BARS[0].x0;
const centre = (b: G.Bar) => (b.x0 + b.x1) / 2;

/** Filled: solid envelope, window, bars from the floor, solid flap with a cut edge. */
export function monoPath(): string {
  const bw = pitch - g;
  const hollow = inter(underBell(), inner());
  const bars = G.BARS.map((b) => {
    const x0 = centre(b) - bw / 2,
      x1 = centre(b) + bw / 2;
    // The icon's stepped heights, but never closer than one GAP to the bell.
    const top = Math.max(b.top, Math.max(G.bellY(x0), G.bellY(x1)) + g);
    return rrectRing(x0, top, x1, G.BOT - g + 2, Math.min(bw / 2, BAR_TOP_R), 0);
  });
  const cut = band(flapEdge(), g);
  // Clipped to the body: the icon's flap corners sit a hair outside the body's
  // rounded corners, which glass hides and a single colour would show as nubs.
  return toPath(inter(diff(union(diff(body(), hollow), ...bars, flapRing()), cut), body()));
}

/** Line: outline, flap edge, the bell's flanks, bars as teeth on the floor. */
export function linePath(): string {
  const fe = flapEdge();
  const flapZone = union(flapRing(), band(fe, 3 * g)); // the flap plus one GAP of clearance
  const outline = diff(body(), inner());
  const flapLine = inter(band(fe, g), body());
  const flanks = diff(inter(band(G.BELL, g), inner()), flapZone);
  const teeth = G.BARS.map((b) => {
    const cx = centre(b);
    // One stroke wide, round top; clear of the bell line by a GAP.
    const top = Math.max(b.top, Math.max(G.bellY(cx - g / 2), G.bellY(cx + g / 2)) + 1.5 * g);
    return rrectRing(cx - g / 2, top, cx + g / 2, G.BOT - g + 2, g / 2, 0);
  });
  return toPath(union(outline, flapLine, flanks, diff(union(...teeth), flapZone)));
}

/** The line mark in two parts, so the bars can take their own colour. */
export function lineParts(): { frame: string; teeth: string } {
  const fe = flapEdge();
  const flapZone = union(flapRing(), band(fe, 3 * g));
  const teeth = G.BARS.map((b) => {
    const cx = centre(b);
    const top = Math.max(b.top, Math.max(G.bellY(cx - g / 2), G.bellY(cx + g / 2)) + 1.5 * g);
    return rrectRing(cx - g / 2, top, cx + g / 2, G.BOT - g, g / 2, 0);
  });
  const frame = union(
    diff(body(), inner()),
    inter(band(fe, g), body()),
    diff(inter(band(G.BELL, g), inner()), flapZone),
  );
  return { frame: toPath(frame), teeth: toPath(diff(union(...teeth), flapZone)) };
}
