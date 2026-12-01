// The envelope drawn flat, for SVG: no system glass, so the flap is drawn
// honestly as what frosted glass does to what is under it. The content under
// the flap is blurred inside a clip of the flap's shape and laid over pale ice
// by its own lightness, and an even pale outline runs all the way round. No highlights,
// sheens, bevels or shadows: lighting is the renderer's job, and baking it
// into a flat file reads as cheap.

import * as G from "./geometry";
import * as P from "./palette";
import { linear } from "./svg";
import { rdp } from "./poly";

/** The band with its bell simplified to within a fifth of a unit: the icon
    bundle keeps every sample, the flat files do not need 600 of them. */
export const BAND_FLAT =
  `M${G.n(G.X0)},${G.n(G.FLOOR)} ${G.polyline(rdp(G.BELL, 0.2))} L${G.n(G.X1)},${G.n(G.BOT - G.R)} ` +
  `Q${G.n(G.X1)},${G.n(G.BOT)} ${G.n(G.X1 - G.R)},${G.n(G.BOT)} L${G.n(G.X0 + G.R)},${G.n(G.BOT)} ` +
  `Q${G.n(G.X0)},${G.n(G.BOT)} ${G.n(G.X0)},${G.n(G.BOT - G.R)} Z`;

/** Blur radius of the frosted flap, in canvas units. */
export const FLAP_BLUR = 26;
/** Frosted glass lets light content through and turns dark content to ice.
    The blurred content's opacity over an ice ground follows its luminance:
    at or below LO it is all ice, at HI and above it shows at MAX. */
export const FLAP_FROST = {
  ice: P.ICE_FLAT,
  lo: 0.45,
  hi: 0.8,
  max: 0.85,
};
/** RGB passes through; alpha becomes the luminance ramp from lo to hi, scaled to max. */
function frostMatrix(f: { lo: number; hi: number; max: number } = FLAP_FROST): string {
  const { lo, hi, max } = f;
  const s = max / (hi - lo);
  const o = -lo * s;
  const r = (v: number) => (Math.round(v * 10000) / 10000).toString();
  return [
    "1 0 0 0 0",
    "0 1 0 0 0",
    "0 0 1 0 0",
    `${r(0.2126 * s)} ${r(0.7152 * s)} ${r(0.0722 * s)} 0 ${r(o)}`,
  ].join(" ");
}

/** The flap's even outline. */
export const FLAP_EDGE = { color: "#f4fbff", width: 5, opacity: 0.9 };

/** Colours for the flat drawing. The default is the light icon; a dark
    appearance passes its own. */
export type FlatPalette = {
  deep: P.Stop[];
  sun: P.Stop[];
  bar: string;
  barOpacity: number;
  frost: { ice: string; lo: number; hi: number; max: number };
  edge: { color: string; width: number; opacity: number };
};

export const LIGHT_FLAT: FlatPalette = {
  deep: P.DEEP,
  sun: P.SUN,
  bar: P.BAR,
  barOpacity: P.BAR_OPACITY,
  frost: FLAP_FROST,
  edge: FLAP_EDGE,
};

/** Dark is dusk (palette.ts): the smoked glass lets the lit band through and
    turns the dark body to slate, so the key starts lower than by day. */
export const DUSK_FLAT: FlatPalette = {
  deep: [[0, P.DUSK_DEEP[0]], [1, P.DUSK_DEEP[1]]],
  sun: [[0, P.DUSK_SUN[0]], [1, P.DUSK_SUN[1]]],
  bar: P.DUSK_BAR,
  barOpacity: P.DUSK_BAR_OPACITY,
  frost: { ice: P.DUSK_ICE_FLAT, lo: 0.3, hi: 0.7, max: 0.8 },
  edge: { color: "#b9cddd", width: 5, opacity: 0.55 },
};

export type FlatOpts = {
  pal?: FlatPalette;
  /** id prefix, so several marks can share one page */
  id?: string;
  bars?: boolean;
  /** Replace the static bars: called once for the sharp layer and once for the
      blurred copy under the flap. The motion set uses this to animate both. */
  drawBars?: (layer: "sharp" | "blur") => string;
  /** Class hooks for the motion set: ev-body, ev-band, ev-glow (the band's
      copy under the flap, drawn as its own path instead of a <use>), and
      ev-flap round the whole flap. Off, the markup is unchanged. */
  hooks?: boolean;
};

export function staticBars(pal: FlatPalette = LIGHT_FLAT): string {
  return G.BARS.map((b) => `<path d="${G.barPath(b)}" fill="${pal.bar}" opacity="${pal.barOpacity}"/>`).join("");
}

/** Returns defs and body for the envelope, in canvas coordinates. */
export function flatEnvelope(o: FlatOpts = {}): { defs: string; body: string } {
  const id = o.id ?? "p";
  const pal = o.pal ?? LIGHT_FLAT;
  const bars = o.drawBars ?? (o.bars === false ? () => "" : () => staticBars(pal));
  const b = `${id}b`,
    h = `${id}h`,
    fc = `${id}fc`,
    fb = `${id}fb`;
  const defs =
    linear(b, pal.deep, 0, G.TOP, 0, G.BOT) +
    linear(h, pal.sun, 0, G.BELL_TOP, 0, G.BOT) +
    `<clipPath id="${fc}"><path d="${G.FLAP_PATH}"/></clipPath>` +
    // The filter region is generous so the blur never clips square.
    `<filter id="${fb}" x="-20%" y="-20%" width="140%" height="140%" color-interpolation-filters="sRGB">` +
    // Key first, then blur: blurring the keyed content lets the warm fade
    // straight into ice instead of through a ring of half-keyed blue.
    `<feColorMatrix in="SourceGraphic" type="matrix" values="${frostMatrix(pal.frost)}"/>` +
    `<feGaussianBlur stdDeviation="${FLAP_BLUR}" result="keyed"/>` +
    `<feFlood flood-color="${pal.frost.ice}" result="ice"/>` +
    `<feComposite in="keyed" in2="ice" operator="over"/>` +
    `</filter>`;
  // Under the flap, the body is extended past the flap's edge so the blur has
  // body colour to pull from at the top and sides, not the transparent ground.
  const pad = FLAP_BLUR * 3;
  const under =
    `<rect x="${G.n(G.X0 - pad)}" y="${G.n(G.TOP - pad)}" width="${G.n(G.X1 - G.X0 + 2 * pad)}" ` +
    `height="${G.n(G.BOT - G.TOP + pad)}" fill="url(#${b})"/>`;
  const k = o.hooks;
  const glow = k ? `<path class="ev-glow" d="${BAND_FLAT}" fill="url(#${h})"/>` : `<use href="#${id}band"/>`;
  const body =
    `<path${k ? ' class="ev-body"' : ""} d="${G.BODY_PATH}" fill="url(#${b})"/>` +
    `<path id="${id}band"${k ? ' class="ev-band"' : ""} d="${BAND_FLAT}" fill="url(#${h})"/>` +
    bars("sharp") +
    (k ? `<g class="ev-flap">` : "") +
    `<g clip-path="url(#${fc})">` +
    `<g filter="url(#${fb})">${under}${glow}${bars("blur")}</g>` +
    // Drawn at double width inside the clip, so the outline sits wholly on
    // the flap and never widens the envelope.
    `<path d="${G.FLAP_PATH}" fill="none" stroke="${pal.edge.color}" stroke-width="${pal.edge.width * 2}" ` +
    `stroke-opacity="${pal.edge.opacity}"/>` +
    `</g>` +
    (k ? `</g>` : "");
  return { defs, body };
}
