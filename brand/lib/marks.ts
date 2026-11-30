// The marks (the envelope alone, no tile) and the lockups with the name.
//
// Every mark shares one frame: the envelope's box plus MARGIN on each side,
// which happens to be exactly 3:2. Swapping mark.svg for mark-mono.svg or
// mark-line.svg never shifts anything.

import * as G from "./geometry";
import * as P from "./palette";
import { flatEnvelope } from "./flat";
import { linePath, monoPath } from "./mono";
import { setWord } from "./type";
import { svgDoc } from "./svg";

const n = G.n;

/** Margin round the envelope in every mark file. 22 makes the frame 3:2. */
export const MARGIN = 22;
export const FRAME = {
  x: G.X0 - MARGIN,
  y: G.TOP - MARGIN,
  w: G.BOX.w + 2 * MARGIN,
  h: G.BOX.h + 2 * MARGIN,
};
const frameBox = `${n(FRAME.x)} ${n(FRAME.y)} ${n(FRAME.w)} ${n(FRAME.h)}`;

export const mark = () => {
  const e = flatEnvelope();
  return svgDoc(FRAME.w, FRAME.h, e.body, e.defs, frameBox);
};

const monoDoc = (d: string) =>
  svgDoc(FRAME.w, FRAME.h, `<path fill="currentColor" fill-rule="evenodd" d="${d}"/>`, "", frameBox);

export const markMono = () => monoDoc(monoPath());
export const markLine = () => monoDoc(linePath());

// ---- lockups ---------------------------------------------------------------
// Sizes are set against the name's cap height (the P), not its point size, so
// the envelope and the type are matched on what the eye actually compares.

/** Horizontal: the envelope is this many cap heights tall. Its flat bottom
    sits on the baseline (the name has no descenders), and its top clears the
    ascenders by about half a cap height. */
export const H_RATIO = 1.45;
/** Horizontal: space between the envelope and the P, in cap heights. */
export const H_GAP = 0.5;
/** Stacked: the envelope is this many cap heights tall, centred over the name. */
export const S_RATIO = 2.2;
/** Stacked: space between the envelope's floor and the top of the P. */
export const S_GAP = 0.5;
/** Clear space round a lockup, in cap heights. The files carry MARGIN only. */
export const CLEAR_SPACE = 1;

const CAP = 1340 / 2000; // Newsreader's cap height per em

type Surface = "light" | "dark";

/** The name's fill: the body's ramp, run over the word's own bounds from the
    ascenders to the baseline. Returns the gradient def and the paint. */
function nameFill(s: Surface): { def: string; paint: string } {
  const [top, bottom] = P.NAME_RAMP[s];
  return {
    def: `<linearGradient id="nm" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${top}"/><stop offset="1" stop-color="${bottom}"/></linearGradient>`,
    paint: "url(#nm)",
  };
}

export function wordmark(surface: Surface): string {
  // Set at a size whose cap height matches the horizontal lockup's.
  const C = G.BOX.h / H_RATIO;
  const w = setWord(C / CAP);
  const m = MARGIN;
  const top = -w.ascender - m;
  const h = w.ascender + m * 2 + 6; // round letters overshoot the baseline a hair
  const x0 = w.inkL - m;
  const wd = w.inkR - w.inkL + 2 * m;
  const f = nameFill(surface);
  return svgDoc(wd, h, `<path fill="${f.paint}" d="${w.d}"/>`, f.def, `${n(x0)} ${n(top)} ${n(wd)} ${n(h)}`);
}

export function lockupHorizontal(surface: Surface): string {
  const C = G.BOX.h / H_RATIO;
  const w = setWord(C / CAP);
  const tx = G.X1 + H_GAP * C - w.inkL;
  const e = flatEnvelope();
  const x0 = G.X0 - MARGIN;
  const wd = tx + w.inkR + MARGIN - x0;
  const h = G.BOX.h + 2 * MARGIN;
  const f = nameFill(surface);
  const body = `${e.body}<path fill="${f.paint}" transform="translate(${n(tx)} ${n(G.BOT)})" d="${w.d}"/>`;
  return svgDoc(wd, h, body, e.defs + f.def, `${n(x0)} ${n(G.TOP - MARGIN)} ${n(wd)} ${n(h)}`);
}

export function lockupStacked(surface: Surface): string {
  const C = G.BOX.h / S_RATIO;
  const w = setWord(C / CAP);
  const base = G.BOT + S_GAP * C + C;
  const tx = G.CX - (w.inkL + w.inkR) / 2;
  const e = flatEnvelope();
  const x0 = Math.min(G.X0, tx + w.inkL) - MARGIN;
  const x1 = Math.max(G.X1, tx + w.inkR) + MARGIN;
  const y0 = G.TOP - MARGIN;
  const h = base + 6 + MARGIN - y0;
  const f = nameFill(surface);
  const body = `${e.body}<path fill="${f.paint}" transform="translate(${n(tx)} ${n(base)})" d="${w.d}"/>`;
  return svgDoc(x1 - x0, h, body, e.defs + f.def, `${n(x0)} ${n(y0)} ${n(x1 - x0)} ${n(h)}`);
}

/** A horizontal lockup around any mark drawn in canvas coordinates, with its
    own proportions. Used for candidates; the default lockup is above. */
export function lockupWith(
  markBody: string,
  defs: string,
  ink: string,
  { ratio = H_RATIO, gap = H_GAP }: { ratio?: number; gap?: number } = {},
): string {
  const C = G.BOX.h / ratio;
  const w = setWord(C / CAP);
  const tx = G.X1 + gap * C - w.inkL;
  const x0 = G.X0 - MARGIN;
  const wd = tx + w.inkR + MARGIN - x0;
  const h = G.BOX.h + 2 * MARGIN;
  const body = `${markBody}<path fill="${ink}" transform="translate(${n(tx)} ${n(G.BOT)})" d="${w.d}"/>`;
  return svgDoc(wd, h, body, defs, `${n(x0)} ${n(G.TOP - MARGIN)} ${n(wd)} ${n(h)}`);
}
