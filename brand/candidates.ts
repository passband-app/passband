// Writes candidate assets to a folder for review, without touching the
// generated defaults. bun run candidates.ts <out-dir>

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const out = process.argv[2];
if (!out) throw new Error("usage: bun run candidates.ts <out-dir>");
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
for (const [id, { mark }] of Object.entries(LOCKUPS))
  for (const s of ["light", "dark"] as Surf[])
    writeFileSync(join(out, `${id}-mark${s === "dark" ? "-on-dark" : ""}.svg`), svgDoc(FRAME.w, FRAME.h, mark(s), "", `${FRAME.x} ${FRAME.y} ${FRAME.w} ${FRAME.h}`));
const index: string[] = [];
for (const [id, { label, mark }] of Object.entries(LOCKUPS)) {
  writeFileSync(join(out, `${id}.svg`), lockupWith(mark("light"), "", ink("light"), FLAT));
  writeFileSync(join(out, `${id}-on-dark.svg`), lockupWith(mark("dark"), "", ink("dark"), FLAT));
  index.push(`${id}\t${label}`);
}
writeFileSync(join(out, "index.tsv"), index.join("\n") + "\n");
console.log("wrote lockup candidates");

// ---- the full-colour mark with the name blended to it (G) --------------------
// The rich flat mark as it is; the name takes colour from it. Gradients run
// over the word's own bounds: vertical from the ascenders to the baseline, or
// horizontal along the word from the end nearest the mark.
import { DUSK_FLAT, flatEnvelope } from "./lib/flat";

const RICH_LOCKUP = { ratio: 1.45, gap: 0.5 };
type Ramp = { dir: "v" | "h"; stops: [number, string][] } | string;
const grad = (r: Exclude<Ramp, string>) => {
  const [x2, y2] = r.dir === "v" ? [0, 1] : [1, 0];
  return `<linearGradient id="tg" x1="0" y1="0" x2="${x2}" y2="${y2}">${r.stops.map(([o, c]) => `<stop offset="${o}" stop-color="${c}"/>`).join("")}</linearGradient>`;
};
const G_SET: Record<string, { label: string; light: Ramp; dark: Ramp }> = {
  G1: { label: "vertical, the body's own ramp", light: { dir: "v", stops: [[0, "#3d8fbd"], [1, "#16577a"]] }, dark: { dir: "v", stops: [[0, "#a6d8f2"], [1, "#5aa8d6"]] } },
  G2: { label: "vertical, ink easing into deep blue", light: { dir: "v", stops: [[0, P.INK], [1, "#16577a"]] }, dark: { dir: "v", stops: [[0, P.INK_ON_DARK], [1, "#9cc8e6"]] } },
  G3: { label: "horizontal, body blue at the mark warming to rose at the end", light: { dir: "h", stops: [[0, "#16577a"], [1, "#c0605c"]] }, dark: { dir: "h", stops: [[0, "#7cc4e8"], [1, "#ffa58a"]] } },
  G4: { label: "vertical, blue above warming to the band's rose at the baseline", light: { dir: "v", stops: [[0, "#16577a"], [0.45, "#2b6488"], [1, "#c8645f"]] }, dark: { dir: "v", stops: [[0, "#8cc8ea"], [0.45, "#a9c3d8"], [1, "#ff9f8a"]] } },
  G5: { label: "flat deep body blue (control)", light: "#16577a", dark: "#7cc4e8" },
  G6: { label: "horizontal, body blue at the mark resolving into ink by the middle", light: { dir: "h", stops: [[0, "#1f6690"], [0.5, P.INK], [1, P.INK]] }, dark: { dir: "h", stops: [[0, "#7cc4e8"], [0.5, P.INK_ON_DARK], [1, P.INK_ON_DARK]] } },
};
// On a dark page the day mark reads better than the dusk one: dusk's deep
// body sinks into the ground at nav size. G_DARK_MARK=dusk to compare.
const darkMark = process.env.G_DARK_MARK === "dusk" ? DUSK_FLAT : undefined;
const gIndex: string[] = [];
for (const [id, g] of Object.entries(G_SET)) {
  for (const s of ["light", "dark"] as Surf[]) {
    const ramp = g[s];
    const env = flatEnvelope({ id: "m", pal: s === "dark" ? darkMark : undefined });
    const fill = typeof ramp === "string" ? ramp : "url(#tg)";
    const defs = env.defs + (typeof ramp === "string" ? "" : grad(ramp));
    writeFileSync(join(out, `${id}${s === "dark" ? "-on-dark" : ""}.svg`), lockupWith(env.body, defs, fill, RICH_LOCKUP));
  }
  gIndex.push(`${id}\t${g.label}`);
}
writeFileSync(join(out, "index-g.tsv"), gIndex.join("\n") + "\n");
