// The motion set: four animated SVGs built from the same geometry as every
// other asset. CSS keyframes inside the SVG, no scripts, no external files.
//
// Only the bars move. They move by sliding through the floor (clipped at the
// line they stand on) rather than by scaling, so their rounded tops keep
// their shape at every frame. Each bar is drawn twice, sharp and in the
// blurred copy under the flap, with the same classes, so the glow behind the
// glass follows the bars.
//
// Under prefers-reduced-motion every animation is removed and the bars rest
// on the finished frame, which is also what the un-animated style describes.

import * as G from "./geometry";
import * as P from "./palette";
import { flatEnvelope } from "./flat";
import { FRAME } from "./marks";
import { svgDoc } from "./svg";

const n = G.n;
// Hidden means a few units past the floor, so no antialiased sliver shows on the line.
const H = G.BARS.map((b) => b.base - b.top + 4);
const MID = (G.BAR_COUNT - 1) / 2;
const dist = (i: number) => Math.abs(i - MID); // 0 at the centre bar, 3 at the ends

/** Gentle ease out: decelerates into place, never overshoots. */
const EASE_OUT = "cubic-bezier(0.22, 0.61, 0.36, 1)";
const EASE_IN_OUT = "cubic-bezier(0.45, 0, 0.55, 1)";

function bars(id: string) {
  return (layer: "sharp" | "blur") =>
    `<g clip-path="url(#${id}floor)">` +
    G.BARS.map(
      (b) => `<path class="b b${b.i}" d="${G.barPath(b)}" fill="${P.BAR}" opacity="${P.BAR_OPACITY}"/>`,
    ).join("") +
    `</g>`;
}

function doc(id: string, css: string): string {
  const e = flatEnvelope({ id, drawBars: bars(id) });
  // The floor: bars are visible above the line they stand on, hidden below.
  const floor = `<clipPath id="${id}floor"><rect x="${n(G.X0)}" y="${n(G.TOP - 200)}" width="${n(G.BOX.w)}" height="${n(G.BAR_BASE - G.TOP + 200)}"/></clipPath>`;
  const style =
    `<style>.b{transform-box:view-box}${css}` +
    `@media (prefers-reduced-motion: reduce){.b{animation:none!important}}</style>`;
  return svgDoc(FRAME.w, FRAME.h, style + e.body, e.defs + floor, `${n(FRAME.x)} ${n(FRAME.y)} ${n(FRAME.w)} ${n(FRAME.h)}`);
}

const ty = (v: number) => `translateY(${n(v)}px)`;

/** intro: plays once, ~1.2s. The bars rise from the floor, centre first. */
export function intro(): string {
  const DUR = 0.66,
    STEP = 0.11,
    LEAD = 0.12;
  let css = "";
  G.BARS.forEach((b, i) => {
    css += `@keyframes ir${i}{from{transform:${ty(H[i])}}to{transform:none}}`;
    css += `.b${i}{animation:ir${i} ${DUR}s ${EASE_OUT} ${(LEAD + dist(i) * STEP).toFixed(2)}s both}`;
  });
  return doc("mi", css);
}

/** tuning: a seamless loop. Each bar breathes on its own phase, dipping a
    little below its full height and coming back. It never rises above its
    resting height, so it never leaves the bell. */
export function tuning(): string {
  const PERIOD = 2.8;
  const STEPS = 16;
  let css = "";
  G.BARS.forEach((b, i) => {
    // Two harmonics of the period, so every bar loops exactly but no two move
    // alike. Phases come from golden-ratio stepping: varied, deterministic.
    const p1 = (i * 0.618034) % 1;
    const p2 = (i * 0.381966 + 0.25) % 1;
    const depth = 0.16 + 0.05 * dist(i); // the short outer bars move a touch more, relatively
    let frames = "";
    for (let s = 0; s <= STEPS; s++) {
      const t = s / STEPS;
      const a = (1 - Math.cos(2 * Math.PI * (t + p1))) / 2;
      const c = (1 - Math.cos(4 * Math.PI * (t + p2))) / 2;
      const d = depth * (0.6 * a + 0.4 * c);
      frames += `${Math.round(t * 1000) / 10}%{transform:${ty(d * H[i])}}`;
    }
    css += `@keyframes tn${i}{${frames}}`;
    css += `.b${i}{animation:tn${i} ${PERIOD}s linear infinite}`;
  });
  return doc("mt", css);
}

/** received: plays once, ~0.9s. The centre bar brightens and the brightness
    travels outward through the bars, then settles. */
export function received(): string {
  const DUR = 0.5,
    STEP = 0.09,
    LEAD = 0.08,
    PEAK = 0.78;
  let css = `@keyframes rv{0%{opacity:${P.BAR_OPACITY}}35%{opacity:${PEAK}}100%{opacity:${P.BAR_OPACITY}}}`;
  G.BARS.forEach((b, i) => {
    css += `.b${i}{animation:rv ${DUR}s ${EASE_IN_OUT} ${(LEAD + dist(i) * STEP).toFixed(2)}s both}`;
  });
  return doc("mr", css);
}

/** quiet: plays once, ~1s. The bars sink to the floor, the outer ones first,
    and the band stays lit. The resting style is the sunk state. */
export function quiet(): string {
  const DUR = 0.62,
    STEP = 0.08,
    LEAD = 0.1;
  let css = "";
  G.BARS.forEach((b, i) => {
    css += `@keyframes qt${i}{from{transform:none}to{transform:${ty(H[i])}}}`;
    css += `.b${i}{transform:${ty(H[i])};animation:qt${i} ${DUR}s ${EASE_IN_OUT} ${(LEAD + (MID - dist(i)) * STEP).toFixed(2)}s both}`;
  });
  return doc("mq", css);
}
