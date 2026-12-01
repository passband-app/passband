// The motion set: animated SVGs built from the same geometry as every other
// asset. CSS keyframes inside the SVG, no scripts, no external files. Under
// prefers-reduced-motion every animation is removed and the drawing rests on
// its finished frame, which is also what the un-animated styles describe.
//
// The envelope's own parts move, each on its own timing:
//   bars   slide through the floor they stand on (clipped there), so their
//          rounded tops keep their shape; drawn twice, sharp and in the
//          blurred copy under the flap, so the glow behind the glass follows
//   band   swells or settles a touch, scaled from the envelope's floor
//   glow   the band's copy under the flap brightens or dims
//   flap   lifts a few units and settles, hinged on its top edge
//   body   (announce only) rises from the floor
//
// Three dressings from one source: the bare mark on a transparent ground, the
// app icon on its light tile, and the dusk icon on the dark tile. The tile
// dressings keep the envelope in canvas coordinates and scale the viewBox
// instead, so every transform below means the same thing in all three.

import * as G from "./geometry";
import * as P from "./palette";
import { DUSK_FLAT, flatEnvelope, LIGHT_FLAT, staticBars, type FlatPalette } from "./flat";
import { FRAME } from "./marks";
import { OLD, oldLineY } from "./old-mark";
import { svgDoc } from "./svg";

const n = G.n;
export type Dressing = "mark" | "tile" | "dusk";

// ---- frames ------------------------------------------------------------------
const K = G.tileScale();
const CY = (G.TOP + G.BOT) / 2;
/** The 1024 tile, in canvas coordinates. */
const TILE = { x: G.CX - G.CX / K, y: CY - CY / K, w: G.CANVAS / K };
/** A point on the 1024 tile, in canvas coordinates. */
const fromTile = (x: number, y: number): [number, number] => [G.CX + (x - G.CX) / K, CY + (y - CY) / K];
/** The app-icon corner, as near as a rounded rectangle gets to the squircle. */
const TILE_RADIUS = 0.2237 * TILE.w;

const stopsXml = (stops: readonly (readonly [number, string])[]) =>
  stops.map(([o, c]) => `<stop offset="${o}" stop-color="${c}"/>`).join("");

function tileGround(id: string, stops: readonly (readonly [number, string])[], cls = ""): { def: string; el: string } {
  return {
    def:
      `<linearGradient id="${id}" gradientUnits="userSpaceOnUse" x1="0" y1="${n(TILE.y)}" x2="0" y2="${n(TILE.y + TILE.w)}">` +
      `${stopsXml(stops)}</linearGradient>`,
    el:
      `<rect${cls ? ` class="${cls}"` : ""} x="${n(TILE.x)}" y="${n(TILE.y)}" width="${n(TILE.w)}" height="${n(TILE.w)}" ` +
      `rx="${n(TILE_RADIUS)}" fill="url(#${id})"/>`,
  };
}

// ---- motion vocabulary -----------------------------------------------------------
/** Scale vertically about the line y0 (transform-origin is the user origin). */
const sY = (y0: number, s: number) => `translate(0px,${n(y0 * (1 - s))}px) scale(1,${s})`;
const ty = (v: number) => `translateY(${n(v)}px)`;
/** Hidden means a few units past the floor, so no sliver shows on the line. */
const H = G.BARS.map((b) => b.base - b.top + 4);
const MID = (G.BAR_COUNT - 1) / 2;
const dist = (i: number) => Math.abs(i - MID);

const EASE_OUT = "cubic-bezier(0.22, 0.61, 0.36, 1)";
const EASE_IN_OUT = "cubic-bezier(0.45, 0, 0.55, 1)";
const SETTLE = "cubic-bezier(0.33, 0, 0.2, 1)"; // a long, soft landing
const pct = (t: number, total: number) => `${Math.round((t / total) * 10000) / 100}%`;

const paletteFor = (d: Dressing): FlatPalette => (d === "dusk" ? DUSK_FLAT : LIGHT_FLAT);

function bars(pal: FlatPalette) {
  return (_layer: "sharp" | "blur") =>
    `<g clip-path="url(#floor)">` +
    G.BARS.map((b) => `<path class="b b${b.i}" d="${G.barPath(b)}" fill="${pal.bar}" opacity="${pal.barOpacity}"/>`).join("") +
    `</g>`;
}

/** The envelope in a dressing, with the given CSS. */
function scene(d: Dressing, css: string): string {
  const pal = paletteFor(d);
  const e = flatEnvelope({ pal, hooks: true, drawBars: bars(pal) });
  // The floor: bars show above the line they stand on, hidden below it.
  const floor =
    `<clipPath id="floor"><rect x="${n(G.X0)}" y="${n(G.TOP - 200)}" width="${n(G.BOX.w)}" ` +
    `height="${n(G.BAR_BASE - G.TOP + 200)}"/></clipPath>`;
  const style =
    `<style>.ev-body,.ev-band,.ev-glow,.ev-flap,.b{transform-box:view-box;transform-origin:0 0}${css}` +
    `@media (prefers-reduced-motion: reduce){*{animation:none!important}}</style>`;
  if (d === "mark") {
    return svgDoc(FRAME.w, FRAME.h, style + e.body, e.defs + floor, `${n(FRAME.x)} ${n(FRAME.y)} ${n(FRAME.w)} ${n(FRAME.h)}`);
  }
  const g = tileGround("tile", d === "dusk" ? P.TILE_DARK : P.TILE);
  return svgDoc(G.CANVAS, G.CANVAS, style + g.el + e.body, g.def + e.defs + floor, `${n(TILE.x)} ${n(TILE.y)} ${n(TILE.w)} ${n(TILE.w)}`);
}

// ---- the four ------------------------------------------------------------------------

/** intro, once, 1.4s: the band comes up from a little below, the bars rise
    centre first, and the flap, lifted at the start, settles shut last as the
    glow under it comes up. */
export function intro(d: Dressing): string {
  let css =
    `@keyframes inBand{from{transform:${sY(G.BOT, 0.9)}}to{transform:none}}` +
    `@keyframes inGlow{from{opacity:.5}to{opacity:1}}` +
    `@keyframes inFlap{from{transform:${sY(G.TOP, 0.88)}}to{transform:none}}` +
    `.ev-band{animation:inBand .7s ${EASE_OUT} both}` +
    `.ev-glow{animation:inBand .7s ${EASE_OUT} both,inGlow 1.1s ${EASE_IN_OUT} .2s both}` +
    `.ev-flap{animation:inFlap .9s ${SETTLE} .45s both}`;
  G.BARS.forEach((b, i) => {
    css += `@keyframes ir${i}{from{transform:${ty(H[i])}}to{transform:none}}`;
    css += `.b${i}{animation:ir${i} .66s ${EASE_OUT} ${(0.18 + dist(i) * 0.09).toFixed(2)}s both}`;
  });
  return scene(d, css);
}

/** tuning, loops: a live spectrum. Each bar breathes on its own period, no
    two the same and none a simple multiple of another, so the whole never
    falls into a wave and never shows a seam: every bar loops cleanly on its
    own. The band and the glow drift on slower periods of their own. Nothing
    ever rises above its resting height. */
export const TUNING_PERIODS = [2.3, 1.9, 2.9, 3.4, 2.6, 2.1, 3.1];
export function tuning(d: Dressing): string {
  const STEPS = 24;
  let css =
    `@keyframes tnBand{0%,100%{transform:none}50%{transform:${sY(G.BOT, 0.985)}}}` +
    `@keyframes tnGlow{0%,100%{opacity:1}50%{opacity:.84}}` +
    `.ev-band{animation:tnBand 5.3s ${EASE_IN_OUT} infinite}` +
    `.ev-glow{animation:tnBand 5.3s ${EASE_IN_OUT} infinite,tnGlow 4.1s ${EASE_IN_OUT} infinite}`;
  G.BARS.forEach((b, i) => {
    const p1 = (i * 0.618034) % 1;
    const p2 = (i * 0.381966 + 0.25) % 1;
    const depth = 0.12 + 0.04 * dist(i);
    let frames = "";
    for (let s = 0; s <= STEPS; s++) {
      const t = s / STEPS;
      const v = depth * (0.6 * ((1 - Math.cos(2 * Math.PI * (t + p1))) / 2) + 0.4 * ((1 - Math.cos(4 * Math.PI * (t + p2))) / 2));
      frames += `${Math.round(t * 1000) / 10}%{transform:${ty(v * H[i])}}`;
    }
    css += `@keyframes tn${i}{${frames}}.b${i}{animation:tn${i} ${TUNING_PERIODS[i]}s linear infinite}`;
  });
  return scene(d, css);
}

/** received, once, 1.2s: the flap eases open a few units as the centre bar
    lights; the light passes outward through the bars, the band swells a
    touch under it, and the flap settles shut. */
export function received(d: Dressing): string {
  const base = paletteFor(d).barOpacity;
  let css =
    `@keyframes rvFlap{0%{transform:none;animation-timing-function:${EASE_OUT}}26%{transform:${sY(G.TOP, 0.94)}}` +
    `40%{transform:${sY(G.TOP, 0.94)};animation-timing-function:${SETTLE}}100%{transform:none}}` +
    `@keyframes rvBand{0%,100%{transform:none}40%{transform:${sY(G.BOT, 1.025)}}}` +
    `.ev-flap{animation:rvFlap 1.15s linear both}` +
    `.ev-band,.ev-glow{animation:rvBand .8s ${EASE_IN_OUT} .15s both}`;
  for (let k = 0; k <= MID; k++) {
    const peak = Math.min(0.92, base + 0.5 - 0.1 * k);
    css += `@keyframes rv${k}{0%{opacity:${base}}35%{opacity:${n(peak)}}100%{opacity:${base}}}`;
  }
  G.BARS.forEach((b, i) => {
    css += `.b${i}{animation:rv${dist(i)} .6s ${EASE_IN_OUT} ${(0.08 + dist(i) * 0.085).toFixed(3)}s both}`;
  });
  return scene(d, css);
}

/** quiet, once, 1.4s: the bars sink into the floor, the outer ones first;
    the flap lifts a hair and settles; the glow under it dims and stays dim.
    The resting style is the quiet state. */
export function quiet(d: Dressing): string {
  let css =
    `@keyframes qtFlap{0%{transform:none}35%{transform:${sY(G.TOP, 0.965)}}100%{transform:none}}` +
    `@keyframes qtGlow{from{opacity:1}to{opacity:.9}}` +
    `.ev-flap{animation:qtFlap 1.2s ${EASE_IN_OUT} .1s both}` +
    `.ev-glow{opacity:.9;animation:qtGlow .9s ${EASE_IN_OUT} .45s both}`;
  G.BARS.forEach((b, i) => {
    css += `@keyframes qt${i}{from{transform:none}to{transform:${ty(H[i])}}}`;
    css += `.b${i}{transform:${ty(H[i])};animation:qt${i} .7s ${EASE_IN_OUT} ${(0.05 + (MID - dist(i)) * 0.08).toFixed(2)}s both}`;
  });
  return scene(d, css);
}

// ---- announce ------------------------------------------------------------------------
// The old icon becomes the new one, once, in 3.5s. The shared parts actually
// transform: seven of the thirteen bars travel and resize into the seven, the
// line's own outline thickens into the band, and the envelope closes over
// them. Only the grounds crossfade.

export const ANNOUNCE_SECONDS = 3.5;
/** Old bars that become the seven, left to right. The rest fold away. */
const KEPT = [1, 3, 5, 6, 7, 9, 11];
const SAMPLES = 96;

type Rect = { x0: number; y0: number; x1: number; y1: number };
const oldBar = (i: number): Rect => {
  const [x0, y0] = fromTile(OLD.X0 + i * OLD.PITCH, OLD.TOPS[i]);
  const [x1, y1] = fromTile(OLD.X0 + i * OLD.PITCH + OLD.W, OLD.BASE);
  return { x0, y0, x1, y1 };
};
const newBar = (j: number): Rect => {
  const b = G.BARS[j];
  return { x0: b.x0, y0: b.top, x1: b.x1, y1: b.base };
};
/** The transform that carries rect a onto rect b. */
const carry = (a: Rect, b: Rect) => {
  const sx = (b.x1 - b.x0) / (a.x1 - a.x0),
    sy = (b.y1 - b.y0) / (a.y1 - a.y0);
  const r = (v: number) => Math.round(v * 10000) / 10000;
  return `matrix(${r(sx)},0,0,${r(sy)},${n(b.x0 - sx * a.x0)},${n(b.y0 - sy * a.y0)})`;
};

/** Evenly spaced points along a polyline (by length). */
function resample(pts: [number, number][], count: number): [number, number][] {
  const acc = [0];
  for (let i = 1; i < pts.length; i++) acc.push(acc[i - 1] + Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]));
  const L = acc[acc.length - 1];
  const out: [number, number][] = [];
  let k = 0;
  for (let s = 0; s < count; s++) {
    const t = (L * s) / (count - 1);
    while (k < acc.length - 2 && acc[k + 1] < t) k++;
    const f = (t - acc[k]) / (acc[k + 1] - acc[k] || 1);
    out.push([pts[k][0] + (pts[k + 1][0] - pts[k][0]) * f, pts[k][1] + (pts[k + 1][1] - pts[k][1]) * f]);
  }
  return out;
}

const polyD = (pts: [number, number][]) => pts.map(([x, y], i) => `${i ? "L" : "M"}${n(x)} ${n(y)}`).join(" ") + " Z";

/** The old line's outline (a ribbon STROKE wide), the same line filled down
    to its baseline (a hill), and the new band, as closed shapes with the same
    number of points, so each morphs into the next: the line fills beneath
    itself, then the fill draws in to become the band. */
function morphShapes(): { from: string; mid: string; to: string } {
  const half = OLD.LINE.STROKE / 2;
  const xs = Array.from({ length: SAMPLES }, (_, i) => OLD.LINE.from + ((OLD.LINE.to - OLD.LINE.from) * i) / (SAMPLES - 1));
  const top = xs.map((x) => fromTile(x, oldLineY(x) - half));
  const bottom = xs.map((x) => fromTile(x, oldLineY(x) + half)).reverse();
  const bell = G.bell(G.X0, G.X1, G.FLOOR, G.BELL_H, G.BELL_W, G.BELL_P, SAMPLES - 1) as [number, number][];
  // The band's underside: down the right corner, along the bottom, up the left.
  const under: [number, number][] = [];
  const q = (p0: [number, number], c: [number, number], p1: [number, number]) => {
    for (let i = 1; i <= 16; i++) {
      const t = i / 16,
        u = 1 - t;
      under.push([u * u * p0[0] + 2 * u * t * c[0] + t * t * p1[0], u * u * p0[1] + 2 * u * t * c[1] + t * t * p1[1]]);
    }
  };
  under.push([G.X1, G.FLOOR]);
  q([G.X1, G.FLOOR], [G.X1, G.BOT], [G.X1 - G.R, G.BOT]);
  under.push([G.X0 + G.R, G.BOT]);
  q([G.X0 + G.R, G.BOT], [G.X0, G.BOT], [G.X0, G.FLOOR]);
  const crest = xs.map((x) => fromTile(x, oldLineY(x)));
  const base = xs.map((x) => fromTile(x, OLD.BASE)).reverse();
  return {
    from: polyD([...top, ...bottom]),
    mid: polyD([...crest, ...base]),
    to: polyD([...bell, ...resample(under, SAMPLES)]),
  };
}

export function announce(dark: boolean): string {
  const T = ANNOUNCE_SECONDS;
  const at = (t: number) => pct(t, T);
  const old = dark ? OLD.dark : OLD.light;
  const pal = dark ? DUSK_FLAT : LIGHT_FLAT;
  const m = morphShapes();

  // ---- drawing
  const newTile = tileGround("tile", dark ? P.TILE_DARK : P.TILE);
  const oldTile = tileGround("otile", old.ground, "an-oldtile");
  const [lx0] = fromTile(OLD.LINE.from, 0);
  const [lx1] = fromTile(OLD.LINE.to, 0);
  let defs =
    newTile.def +
    oldTile.def +
    `<linearGradient id="oline" gradientUnits="userSpaceOnUse" x1="${n(lx0)}" y1="0" x2="${n(lx1)}" y2="0">${stopsXml(old.line)}</linearGradient>` +
    old.bars.map((c, i) => `<linearGradient id="ob${i}" x1="0" y1="0" x2="0" y2="1">${stopsXml([[0, c[0]], [0.5, c[1]], [1, c[2]]])}</linearGradient>`).join("");
  let ground = newTile.el + oldTile.el;
  if (old.under) {
    defs += `<linearGradient id="ounder" x1="0" y1="0" x2="0" y2="1">${stopsXml(old.under)}</linearGradient>`;
    const xs = Array.from({ length: SAMPLES }, (_, i) => OLD.LINE.from + ((OLD.LINE.to - OLD.LINE.from) * i) / (SAMPLES - 1));
    const pts = [...xs.map((x) => fromTile(x, oldLineY(x))), fromTile(OLD.LINE.to, 1024), fromTile(OLD.LINE.from, 1024)];
    // Clipped to the tile: the old icon was a full-bleed square.
    defs += `<clipPath id="tclip"><rect x="${n(TILE.x)}" y="${n(TILE.y)}" width="${n(TILE.w)}" height="${n(TILE.w)}" rx="${n(TILE_RADIUS)}"/></clipPath>`;
    ground += `<path class="an-under" clip-path="url(#tclip)" d="${polyD(pts)}" fill="url(#ounder)"/>`;
  }
  const rr = (r: Rect, rad: number, attrs: string) =>
    `<rect ${attrs} x="${n(r.x0)}" y="${n(r.y0)}" width="${n(r.x1 - r.x0)}" height="${n(r.y1 - r.y0)}" rx="${n(rad)}"/>`;
  const oldR = OLD.R / K;
  // In front of the band, behind the flap: the old bars, then the new bars in
  // their final places.
  // The old line's ribbon sits behind the envelope, so the warm band can fade
  // in over it while it is still opaque, instead of two half-faded layers
  // greying each other out.
  ground += `<path class="an-ribbon" d="${m.to}" fill="url(#oline)"/>`;
  const sharp =
    old.bars.map((_, i) => (KEPT.includes(i) ? "" : rr(oldBar(i), oldR, `class="an-fold an-x${i}" fill="url(#ob${i})"`))).join("") +
    KEPT.map((i, j) => rr(oldBar(i), oldR, `class="an-ob an-ob${j}" fill="url(#ob${i})"`)).join("") +
    G.BARS.map((b, j) => `<path class="an-nb an-nb${j}" d="${G.barPath(b)}" fill="${pal.bar}" opacity="${pal.barOpacity}"/>`).join("");
  const e = flatEnvelope({ pal, hooks: true, drawBars: (layer) => (layer === "sharp" ? sharp : staticBars(pal)) });

  // ---- choreography
  const io = `animation-timing-function:${EASE_IN_OUT}`;
  const out = `animation-timing-function:${EASE_OUT}`;
  const settle = `animation-timing-function:${SETTLE}`;
  let css =
    `.ev-body,.ev-band,.ev-flap,.an-ob,.an-nb,.an-fold{transform-box:view-box;transform-origin:0 0}` +
    // the grounds: the old tile warms away into the new one
    `@keyframes aTile{0%,${at(0.7)}{opacity:1;${io}}${at(1.8)},100%{opacity:0}}.an-oldtile{opacity:0;animation:aTile ${T}s linear}` +
    `@keyframes aUnder{0%,${at(0.6)}{opacity:1;${io}}${at(1.2)},100%{opacity:0}}.an-under{opacity:0;animation:aUnder ${T}s linear}` +
    // the line: its outline thickens and fills into the band, cooling colours handing over to warm
    `@keyframes aShape{0%,${at(0.8)}{d:path("${m.from}");${io}}${at(1.3)}{d:path("${m.mid}");${io}}${at(1.9)},100%{d:path("${m.to}")}}` +
    `@keyframes aWarm{0%,${at(0.95)}{opacity:0;${io}}${at(1.6)},100%{opacity:1}}` +
    `@keyframes aCool{0%,${at(1.6)}{opacity:1}${at(1.62)},100%{opacity:0}}` +
    `.ev-band{animation:aShape ${T}s linear,aWarm ${T}s linear}` +
    `.an-ribbon{opacity:0;animation:aShape ${T}s linear,aCool ${T}s linear}` +
    // the body rises from the floor once the band is there to hide its foot
    `@keyframes aBody{0%,${at(1.89)}{opacity:0;transform:${sY(G.BOT, 0.14)}}${at(1.9)}{opacity:1;transform:${sY(G.BOT, 0.14)};${io}}` +
    `${at(2.45)},100%{opacity:1;transform:none}}.ev-body{animation:aBody ${T}s linear}` +
    // the flap swings down over the top and settles
    `@keyframes aFlap{0%,${at(2.42)}{opacity:0;transform:${sY(G.TOP, 0.02)}}${at(2.47)}{opacity:1;transform:${sY(G.TOP, 0.06)};${settle}}` +
    `${at(3.25)},100%{opacity:1;transform:none}}.ev-flap{animation:aFlap ${T}s linear}`;
  KEPT.forEach((i, j) => {
    const a = oldBar(i),
      b = newBar(j);
    // a small stagger from the centre out, so the gather reads as a gather
    const t0 = 0.45 + dist(j) * 0.05,
      t1 = 1.3 + dist(j) * 0.05;
    css +=
      `@keyframes aOb${j}{0%,${at(t0)}{transform:none;${io}}${at(t1)},100%{transform:${carry(a, b)}}}` +
      `@keyframes aNb${j}{0%,${at(t0)}{transform:${carry(b, a)};${io}}${at(t1)},100%{transform:none}}` +
      `.an-ob${j}{opacity:0;animation:aOb${j} ${T}s linear,aCool2 ${T}s linear}` +
      `.an-nb${j}{animation:aNb${j} ${T}s linear,aWarm2 ${T}s linear}`;
  });
  css +=
    `@keyframes aCool2{0%,${at(0.9)}{opacity:1;${io}}${at(1.5)},100%{opacity:0}}` +
    `@keyframes aWarm2{0%,${at(0.9)}{opacity:0;${io}}${at(1.5)},100%{opacity:${pal.barOpacity}}}`;
  // the six that do not continue fold down into the line, drifting inward
  old.bars.forEach((_, i) => {
    if (KEPT.includes(i)) return;
    const a = oldBar(i);
    const shift = (G.CX - (a.x0 + a.x1) / 2) * 0.25;
    const folded: Rect = { x0: a.x0 + shift, x1: a.x1 + shift, y0: a.y1 - 1, y1: a.y1 };
    css +=
      `@keyframes aX${i}{0%,${at(0.45)}{transform:none;opacity:1;${io}}${at(1.05)},100%{transform:${carry(a, folded)};opacity:0}}` +
      `.an-x${i}{opacity:0;animation:aX${i} ${T}s linear}`;
  });
  const style = `<style>${css}@media (prefers-reduced-motion: reduce){*{animation:none!important}}</style>`;
  return svgDoc(G.CANVAS, G.CANVAS, style + ground + e.body, defs + e.defs, `${n(TILE.x)} ${n(TILE.y)} ${n(TILE.w)} ${n(TILE.w)}`);
}
