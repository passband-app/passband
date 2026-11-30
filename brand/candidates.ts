// Writes candidate assets to a folder for review, without touching the
// generated defaults. bun run candidates.ts <out-dir> <N|M>

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const out = process.argv[2];
const set = process.argv[3];
if (!out || !["N", "M"].includes(set)) throw new Error("usage: bun run candidates.ts <out-dir> <N|M>");
mkdirSync(out, { recursive: true });

// ---- the filled mono mark with more hand (N), beside the name ----------------
// Flat fills only. A flat mark carries less weight than the full-colour one,
// so it sits a little smaller against the cap height.
import { lockupWith } from "./lib/marks";
import { monoPath } from "./lib/mono";
import { richBandTone, richFlapTone, richOneTone, richParts, RICH } from "./lib/mono-rich";
import { toPath, type Shape } from "./lib/poly";
import * as P from "./lib/palette";

const FLAT = { ratio: 1.35, gap: 0.5 };
const PEACH = "#fb9f84";
type Surf = "light" | "dark";
const ink = (s: Surf) => (s === "light" ? P.INK : P.INK_ON_DARK);
const p = (d: string, fill: string) => `<path fill="${fill}" fill-rule="evenodd" d="${d}"/>`;
// A flat tint of the ink toward the ground: a solid colour, not opacity.
const tint = (hex: string, ground: string, k: number) => {
  const c = (h: string, i: number) => parseInt(h.slice(i, i + 2), 16);
  return "#" + [1, 3, 5].map((i) => Math.round(c(hex, i) * k + c(ground, i) * (1 - k)).toString(16).padStart(2, "0")).join("");
};
const GROUND = { light: "#ffffff", dark: "#0e141d" };
const tone = (s: Surf) => tint(ink(s), GROUND[s], 0.6);
// The band tint sits behind ink bars, so it needs to be lighter to keep them apart.
const bandTone = (s: Surf) => tint(ink(s), GROUND[s], 0.4);
const sh = (x: Shape, fill: string) => p(toPath(x), fill);
const parts = richParts(RICH);
const partsStanding = richParts({ ...RICH, cutMax: 36, cutMin: 8, rimFloor: 42, barGap: 18, standing: true });
const partsHatched = richParts({ ...RICH, hatch: [6, 20] });

const LOCKUPS: Record<string, { label: string; mark: (s: Surf) => string }> = {
  L2: { label: "the current filled mono mark, for comparison", mark: (s) => p(monoPath(), ink(s)) },
  N1: { label: "stroke contrast: tapered flap cut, light side rim, heavy floor, hairline bar gaps", mark: (s) => sh(richOneTone(parts), ink(s)) },
  N2: { label: "fidelity: bars stand on a floor band, rounded both ends, true stepped heights", mark: (s) => sh(richOneTone(partsStanding), ink(s)) },
  N3: { label: "N1 with the flap in a 60% tint of the ink", mark: (s) => { const t = richFlapTone(parts); return sh(t.ink, ink(s)) + sh(t.tone, tone(s)); } },
  N4: { label: "N1 with the band in a 40% tint behind ink bars", mark: (s) => { const t = richBandTone(parts); return sh(t.ink, ink(s)) + sh(t.tone, bandTone(s)); } },
  N5: { label: "N1 with engraved hairlines across the flap", mark: (s) => sh(richOneTone(partsHatched), ink(s)) },
  N6: { label: "N4 in two colours: peach band behind ink bars", mark: (s) => { const t = richBandTone(parts); return sh(t.ink, ink(s)) + sh(t.tone, PEACH); } },
};
// The marks alone, for the one that replaces mark-mono.
import { FRAME } from "./lib/marks";
import { svgDoc } from "./lib/svg";
for (const [id, { mark }] of set === "N" ? Object.entries(LOCKUPS) : [])
  for (const s of ["light", "dark"] as Surf[])
    writeFileSync(join(out, `${id}-mark${s === "dark" ? "-on-dark" : ""}.svg`), svgDoc(FRAME.w, FRAME.h, mark(s), "", `${FRAME.x} ${FRAME.y} ${FRAME.w} ${FRAME.h}`));
const index: string[] = [];
for (const [id, { label, mark }] of set === "N" ? Object.entries(LOCKUPS) : []) {
  writeFileSync(join(out, `${id}.svg`), lockupWith(mark("light"), "", ink("light"), FLAT));
  writeFileSync(join(out, `${id}-on-dark.svg`), lockupWith(mark("dark"), "", ink("dark"), FLAT));
  index.push(`${id}\t${label}`);
}
if (set === "N") writeFileSync(join(out, "index.tsv"), index.join("\n") + "\n");

// ---- the full drawing in one hue (M) -----------------------------------------
// The real envelope (gradients, frosted flap, bars) remapped onto one hue,
// beside the name. M1 is the literal answer: the default lockup through a
// luminance greyscale filter, nothing tuned.
import { flatEnvelope, type FlatPalette } from "./lib/flat";
import { lockupHorizontal } from "./lib/marks";
import * as G from "./lib/geometry";

const mix = (a: string, b: string, k: number) => tint(a, b, k); // k of a, rest b
const W = "#ffffff";
type MDef = {
  label: string;
  pal?: Record<Surf, FlatPalette>;
  flat?: Record<Surf, { body: string; band: string; bars: string; flap: string; edge: string }>;
  name: Record<Surf, string | [string, string]>;
};
const inkT = (k: number) => mix(P.INK, W, k);
const darkT = (k: number) => mix(P.INK_ON_DARK, GROUND.dark, k);
const M_SET: Record<string, MDef> = {
  M2: {
    label: "monotone in ink, tuned: dark body, light band, mid bars, pale frosted flap",
    pal: {
      light: {
        deep: [[0, inkT(0.8)], [1, P.INK]], sun: [[0, inkT(0.2)], [1, inkT(0.34)]],
        bar: P.INK, barOpacity: 0.42,
        frost: { ice: inkT(0.07), lo: 0.45, hi: 0.85, max: 0.8 }, edge: { color: W, width: 5, opacity: 0.9 },
      },
      dark: {
        deep: [[0, darkT(0.36)], [1, darkT(0.2)]], sun: [[0, darkT(0.92)], [1, darkT(0.74)]],
        bar: GROUND.dark, barOpacity: 0.42,
        frost: { ice: darkT(0.82), lo: 0.3, hi: 0.75, max: 0.75 }, edge: { color: P.INK_ON_DARK, width: 5, opacity: 0.7 },
      },
    },
    name: { light: P.INK, dark: P.INK_ON_DARK },
  },
  M2b: {
    label: "M2 with the name in a subtle ink ramp",
    name: { light: [inkT(0.78), P.INK], dark: [P.INK_ON_DARK, darkT(0.72)] },
  },
  M3: {
    label: "monotone in the brand blue, name in the body's ramp",
    pal: {
      light: {
        deep: [[0, "#3d8fbd"], [1, "#16577a"]], sun: [[0, "#d6ecf8"], [1, "#a9d2ea"]],
        bar: "#16577a", barOpacity: 0.4,
        frost: { ice: "#eef7fc", lo: 0.45, hi: 0.85, max: 0.8 }, edge: { color: W, width: 5, opacity: 0.9 },
      },
      dark: {
        deep: [[0, "#3d8fbd"], [1, "#1f5d86"]], sun: [[0, "#cfe9f8"], [1, "#94c9e8"]],
        bar: "#0b2a44", barOpacity: 0.42,
        frost: { ice: "#e3f2fa", lo: 0.3, hi: 0.75, max: 0.75 }, edge: { color: "#eef7fc", width: 5, opacity: 0.8 },
      },
    },
    name: { light: ["#3d8fbd", "#16577a"], dark: ["#a6d8f2", "#5aa8d6"] },
  },
  M4: {
    label: "M2 posterised: four flat tones, no gradient, no blur",
    flat: {
      light: { body: P.INK, band: inkT(0.3), bars: inkT(0.62), flap: inkT(0.1), edge: W },
      dark: { body: darkT(0.3), band: darkT(0.8), bars: darkT(0.5), flap: darkT(0.95), edge: GROUND.dark },
    },
    name: { light: P.INK, dark: P.INK_ON_DARK },
  },
  M5: {
    label: "inverted: a pale envelope with the band as the dark signal",
    pal: {
      light: {
        deep: [[0, inkT(0.1)], [1, inkT(0.2)]], sun: [[0, inkT(0.85)], [1, P.INK]],
        bar: W, barOpacity: 0.3,
        frost: { ice: "#f6f7f9", lo: 0.2, hi: 0.6, max: 0.55 }, edge: { color: inkT(0.45), width: 3, opacity: 1 },
      },
      dark: {
        deep: [[0, darkT(0.3)], [1, darkT(0.18)]], sun: [[0, darkT(1)], [1, darkT(0.85)]],
        bar: GROUND.dark, barOpacity: 0.35,
        frost: { ice: darkT(0.42), lo: 0.3, hi: 0.8, max: 0.6 }, edge: { color: darkT(0.7), width: 3, opacity: 1 },
      },
    },
    name: { light: P.INK, dark: P.INK_ON_DARK },
  },
};
M_SET.M2b.pal = M_SET.M2.pal;

/** The posterised drawing: the real shapes as flat fills, the flap set off
    by a cut in the ground colour. */
function posterMark(c: { body: string; band: string; bars: string; flap: string; edge: string }) {
  return (
    `<path d="${G.BODY_PATH}" fill="${c.body}"/><path d="${G.BAND_PATH}" fill="${c.band}"/>` +
    G.BARS.map((b) => `<path d="${G.barPath(b)}" fill="${c.bars}"/>`).join("") +
    `<path d="${G.FLAP_PATH}" fill="${c.flap}" stroke="${c.edge}" stroke-width="14" stroke-linejoin="round"/>`
  );
}

function nameGrad(n: string | [string, string]) {
  if (typeof n === "string") return { def: "", paint: n };
  return {
    def: `<linearGradient id="nm" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${n[0]}"/><stop offset="1" stop-color="${n[1]}"/></linearGradient>`,
    paint: "url(#nm)",
  };
}

if (set === "M") {
  const mIndex: string[] = ["M1\tliteral: the default lockup through a luminance greyscale filter"];
  const frame = `${FRAME.x} ${FRAME.y} ${FRAME.w} ${FRAME.h}`;
  // M1: the default lockup and mark, filtered.
  const grey = (svg: string) =>
    svg.replace(/(<svg[^>]*>)/, `$1<filter id="gs" color-interpolation-filters="sRGB"><feColorMatrix type="luminanceToAlpha"/></filter>`)
      .replace(/<filter id="gs"[^]*?<\/filter>/, `<filter id="gs" color-interpolation-filters="sRGB"><feColorMatrix type="saturate" values="0"/></filter>`)
      .replace(/(<\/filter>)([^]*)(<\/svg>)/, (_m, a, body, c) => `${a}<g filter="url(#gs)">${body}</g>${c}`);
  for (const s of ["light", "dark"] as Surf[]) {
    const sfx = s === "dark" ? "-on-dark" : "";
    writeFileSync(join(out, `M1${sfx}.svg`), grey(lockupHorizontal(s)));
    const e = flatEnvelope();
    writeFileSync(join(out, `M1-mark${sfx}.svg`), grey(svgDoc(FRAME.w, FRAME.h, e.body, e.defs, frame)));
  }
  for (const [id, m] of Object.entries(M_SET)) {
    for (const s of ["light", "dark"] as Surf[]) {
      const sfx = s === "dark" ? "-on-dark" : "";
      let body: string, defs: string;
      if (m.flat) {
        body = posterMark(m.flat[s]);
        defs = "";
      } else {
        const e = flatEnvelope({ id: "m", pal: m.pal![s] });
        body = e.body;
        defs = e.defs;
      }
      const nm = nameGrad(m.name[s]);
      writeFileSync(join(out, `${id}${sfx}.svg`), lockupWith(body, defs + nm.def, nm.paint, { ratio: 1.45, gap: 0.5 }));
      writeFileSync(join(out, `${id}-mark${sfx}.svg`), svgDoc(FRAME.w, FRAME.h, body, defs, frame));
    }
    mIndex.push(`${id}\t${m.label}`);
  }
  writeFileSync(join(out, "index.tsv"), mIndex.join("\n") + "\n");
}
console.log(`wrote ${set} candidates`);
