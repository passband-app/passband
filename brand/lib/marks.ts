// The marks (the envelope alone, no tile) and the lockups with the name, in
// each variant:
//
//   colour  the full drawing: gradients and frosted flap. The default.
//   blue    the full drawing in the body's one blue.
//   frost   the full drawing in tints of the ink, frosted flap kept; for screens.
//   mono    four flat tones of the ink; for print and small sizes.
//   stamp   a true single-ink cut-out (mark only).
//
// Every mark shares one frame: the envelope's box plus MARGIN on each side,
// which happens to be exactly 3:2, so swapping variants never shifts anything.

import * as G from "./geometry";
import * as P from "./palette";
import { flatEnvelope, LIGHT_FLAT, type FlatPalette } from "./flat";
import { monoMark, STAMP_TONE, stampPaths } from "./mono";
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

export type Surface = "light" | "dark";
export type Variant = "colour" | "blue" | "frost" | "mono";

const bluePalette = (s: Surface): FlatPalette => {
  const b = P.BLUE[s];
  return {
    deep: [[0, b.body[0]], [1, b.body[1]]],
    sun: [[0, b.band[0]], [1, b.band[1]]],
    bar: b.bars,
    barOpacity: b.barOpacity,
    frost: s === "light" ? { ...LIGHT_FLAT.frost, ice: b.ice, hi: 0.85, max: 0.8 } : { ice: b.ice, lo: 0.3, hi: 0.75, max: 0.75 },
    edge: { color: b.edge, width: 5, opacity: s === "light" ? 0.9 : 0.8 },
  };
};

const frostPalette = (s: Surface): FlatPalette => {
  const f = P.FROST[s];
  return {
    deep: [[0, f.body[0]], [1, f.body[1]]],
    sun: [[0, f.band[0]], [1, f.band[1]]],
    bar: f.bars,
    barOpacity: f.barOpacity,
    frost: { ice: f.ice, ...f.frost },
    edge: { color: f.edge.color, width: 5, opacity: f.edge.opacity },
  };
};

/** The envelope in a variant, in canvas coordinates. */
function envelope(v: Variant, s: Surface): { body: string; defs: string } {
  if (v === "mono") return { body: monoMark(P.MONO_TONES[s]), defs: "" };
  // The colour mark is the day drawing on both grounds; it reads on either.
  return flatEnvelope({ pal: v === "blue" ? bluePalette(s) : v === "frost" ? frostPalette(s) : undefined });
}

/** The name's fill: the body's blue ramp for colour and blue, ink for frost and mono. */
function nameFill(v: Variant, s: Surface): { def: string; paint: string } {
  if (v === "mono" || v === "frost") return { def: "", paint: s === "light" ? P.INK : P.INK_ON_DARK };
  const [top, bottom] = P.NAME_RAMP[s];
  return {
    def: `<linearGradient id="nm" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${top}"/><stop offset="1" stop-color="${bottom}"/></linearGradient>`,
    paint: "url(#nm)",
  };
}

export function mark(v: Variant = "colour", s: Surface = "light"): string {
  const e = envelope(v, s);
  return svgDoc(FRAME.w, FRAME.h, e.body, e.defs, frameBox);
}

export function markStamp(): string {
  const p = stampPaths();
  return svgDoc(
    FRAME.w,
    FRAME.h,
    `<path fill="currentColor" fill-rule="evenodd" d="${p.ink}"/>` +
      `<path fill="currentColor" fill-opacity="${STAMP_TONE}" fill-rule="evenodd" d="${p.tone}"/>`,
    "",
    frameBox,
  );
}

// ---- lockups ---------------------------------------------------------------
// Sizes are set against the name's cap height (the P), not its point size, so
// the envelope and the type are matched on what the eye actually compares.

/** Horizontal: the envelope is this many cap heights tall. The name's cap
    height is centred on the envelope's middle (the name has no descenders). */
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

export function wordmark(s: Surface): string {
  // Set at a size whose cap height matches the horizontal lockup's.
  const w = setWord(G.BOX.h / H_RATIO / CAP);
  const m = MARGIN;
  const top = -w.ascender - m;
  const h = w.ascender + m * 2 + 6; // round letters overshoot the baseline a hair
  const x0 = w.inkL - m;
  const wd = w.inkR - w.inkL + 2 * m;
  const f = nameFill("colour", s);
  return svgDoc(wd, h, `<path fill="${f.paint}" d="${w.d}"/>`, f.def, `${n(x0)} ${n(top)} ${n(wd)} ${n(h)}`);
}

export function lockupHorizontal(v: Variant, s: Surface): string {
  const C = G.BOX.h / H_RATIO;
  const w = setWord(C / CAP);
  const tx = G.X1 + H_GAP * C - w.inkL;
  const e = envelope(v, s);
  const f = nameFill(v, s);
  const x0 = G.X0 - MARGIN;
  const wd = tx + w.inkR + MARGIN - x0;
  const h = G.BOX.h + 2 * MARGIN;
  const base = G.BOT - (G.BOX.h - C) / 2;
  const body = `${e.body}<path fill="${f.paint}" transform="translate(${n(tx)} ${n(base)})" d="${w.d}"/>`;
  return svgDoc(wd, h, body, e.defs + f.def, `${n(x0)} ${n(G.TOP - MARGIN)} ${n(wd)} ${n(h)}`);
}

export function lockupStacked(v: Variant, s: Surface): string {
  const C = G.BOX.h / S_RATIO;
  const w = setWord(C / CAP);
  const base = G.BOT + S_GAP * C + C;
  const tx = G.CX - (w.inkL + w.inkR) / 2;
  const e = envelope(v, s);
  const f = nameFill(v, s);
  const x0 = Math.min(G.X0, tx + w.inkL) - MARGIN;
  const x1 = Math.max(G.X1, tx + w.inkR) + MARGIN;
  const y0 = G.TOP - MARGIN;
  const h = base + 6 + MARGIN - y0;
  const body = `${e.body}<path fill="${f.paint}" transform="translate(${n(tx)} ${n(base)})" d="${w.d}"/>`;
  return svgDoc(x1 - x0, h, body, e.defs + f.def, `${n(x0)} ${n(y0)} ${n(x1 - x0)} ${n(h)}`);
}
