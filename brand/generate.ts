// Source of truth for the Passband mark. Writes every vector asset and the
// Icon Composer bundles; build.sh then rasterizes them. Edit the modules in
// lib/, never the output.
//
//   lib/geometry.ts  the envelope, the passband, the bars, the flap
//   lib/palette.ts   colours by role
//   lib/icon.ts      the layered app icon (system glass)
//   lib/icons-flat.ts the flat tile icons (favicons, vectors)
//   lib/flat.ts      the envelope drawn flat, frosted flap included
//   lib/mono.ts      the mono and stamp marks
//   lib/poly.ts      polygon booleans and simplification for mono and stamp
//   lib/type.ts      the name, outlined from the site's Newsreader
//   lib/marks.ts     marks and lockups, in each variant
//   lib/motion.ts    the animated SVGs, in each dressing
//   lib/old-mark.ts  the previous icon, which announce.svg starts from
//   lib/preview.ts   motion/preview.html
//
// Run via ./build.sh. export-motion.ts (run by build.sh --video) turns the
// animations into mp4 and gif.

import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { writeIcon } from "./lib/icon";
import { flatIcon } from "./lib/icons-flat";
import { FRAME, lockupHorizontal, lockupStacked, mark, markStamp, wordmark, type Variant } from "./lib/marks";
import { announce, intro, quiet, received, tuning } from "./lib/motion";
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
  // The colour mark reads on light and dark alike: one file.
  "mark.svg": mark(),
  "mark-blue.svg": mark("blue", "light"),
  "mark-blue-on-dark.svg": mark("blue", "dark"),
  "mark-frost.svg": mark("frost", "light"),
  "mark-frost-on-dark.svg": mark("frost", "dark"),
  "mark-mono.svg": mark("mono", "light"),
  "mark-mono-on-dark.svg": mark("mono", "dark"),
  "mark-stamp.svg": markStamp(),
  "wordmark.svg": wordmark("light"),
  "wordmark-on-dark.svg": wordmark("dark"),
};
// Lockups: colour is the default name; blue and mono carry a suffix.
for (const v of ["colour", "blue", "frost", "mono"] as Variant[]) {
  const sfx = v === "colour" ? "" : `-${v}`;
  svg[`lockup-horizontal${sfx}.svg`] = lockupHorizontal(v, "light");
  svg[`lockup-horizontal${sfx}-on-dark.svg`] = lockupHorizontal(v, "dark");
  svg[`lockup-stacked${sfx}.svg`] = lockupStacked(v, "light");
  svg[`lockup-stacked${sfx}-on-dark.svg`] = lockupStacked(v, "dark");
}
for (const [f, s] of Object.entries(svg)) writeFileSync(out("svg", f), s);

// ---- motion ------------------------------------------------------------------
// Each animation in three dressings: the bare mark, the light tile, the dusk
// tile. announce plays on the tiles only.
const motion: Record<string, string> = {};
for (const [name, make] of Object.entries({ intro, tuning, received, quiet })) {
  motion[`${name}.svg`] = make("mark");
  motion[`${name}-tile.svg`] = make("tile");
  motion[`${name}-dusk.svg`] = make("dusk");
}
motion["announce.svg"] = announce(false);
motion["announce-dusk.svg"] = announce(true);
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
