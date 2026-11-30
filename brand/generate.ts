// Source of truth for the Passband mark. Writes every vector asset and the
// Icon Composer bundles; build.sh then rasterizes them. Edit the modules in
// lib/, never the output.
//
//   lib/geometry.ts  the envelope, the passband, the bars, the flap
//   lib/palette.ts   colours by role
//   lib/icon.ts      the layered app icon (system glass)
//   lib/flat.ts      the envelope drawn flat, frosted flap included
//   lib/mono.ts      single-colour marks
//   lib/type.ts      the name, outlined from the site's Newsreader
//   lib/marks.ts     marks and lockups
//   lib/motion.ts    the animated SVGs
//
// Run via ./build.sh.

import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { writeIcon } from "./lib/icon";
import { flatIcon } from "./lib/icons-flat";
import {
  FRAME,
  lockupHorizontal,
  lockupStacked,
  mark,
  markLine,
  markMono,
  wordmark,
} from "./lib/marks";
import { intro, quiet, received, tuning } from "./lib/motion";
import { previewPage } from "./lib/preview";

const here = import.meta.dir;
const out = (...p: string[]) => join(here, ...p);

for (const d of ["svg", "icon", "motion"]) {
  rmSync(out(d), { recursive: true, force: true });
  mkdirSync(out(d), { recursive: true });
}

// ---- app icon ----------------------------------------------------------------
writeIcon(out("icon", "Passband.icon"));
// The small-size drawing: no bars. Below ~48px they are noise.
writeIcon(out("icon", "Passband-small.icon"), { bars: false });

// ---- vectors -----------------------------------------------------------------
const svg: Record<string, string> = {
  "icon.svg": flatIcon(),
  "icon-dark.svg": flatIcon({ dark: true }),
  "icon-small.svg": flatIcon({ bars: false }),
  "icon-small-dark.svg": flatIcon({ dark: true, bars: false }),
  "mark.svg": mark(),
  "mark-mono.svg": markMono(),
  "mark-line.svg": markLine(),
  "wordmark.svg": wordmark("light"),
  "wordmark-on-dark.svg": wordmark("dark"),
  "lockup-horizontal.svg": lockupHorizontal("light"),
  "lockup-horizontal-on-dark.svg": lockupHorizontal("dark"),
  "lockup-stacked.svg": lockupStacked("light"),
  "lockup-stacked-on-dark.svg": lockupStacked("dark"),
};
for (const [f, s] of Object.entries(svg)) writeFileSync(out("svg", f), s);

// ---- motion ------------------------------------------------------------------
const motion: Record<string, string> = {
  "intro.svg": intro(),
  "tuning.svg": tuning(),
  "received.svg": received(),
  "quiet.svg": quiet(),
};
for (const [f, s] of Object.entries(motion)) writeFileSync(out("motion", f), s);
writeFileSync(out("motion", "preview.html"), previewPage(FRAME.w / FRAME.h));

// Sizes build.sh needs for the PNG exports, one "name width height" per line.
const dims = (s: string) => {
  const m = s.match(/width="([\d.]+)" height="([\d.]+)"/)!;
  return [parseFloat(m[1]), parseFloat(m[2])];
};
writeFileSync(
  out("svg", ".sizes"),
  Object.entries(svg)
    .map(([f, s]) => `${f} ${dims(s).join(" ")}`)
    .join("\n") + "\n",
);

console.log(`wrote ${Object.keys(svg).length} svgs, 2 icon bundles, ${Object.keys(motion).length} animations`);
