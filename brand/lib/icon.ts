// The app icon as an Icon Composer bundle. The glass flap is one group; the
// envelope under it is another, as three plain layers (body, band, bars). The
// system renderer supplies the glass, blur, specular and shadow, so the SVGs
// are plain fills.
//
// The envelope is three layers so the dark appearance can repaint each with
// its own fill (palette.ts, DUSK_*). Light draws each layer's own SVG paint,
// so splitting the layers changes nothing in the light rendition.

import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import * as G from "./geometry";
import * as P from "./palette";
import { linear, svgDoc } from "./svg";

const C = G.CANVAS;

const srgb = (hex: string) => {
  const v = [1, 3, 5].map((i) => Math.round((parseInt(hex.slice(i, i + 2), 16) / 255) * 1000) / 1000);
  return `srgb:${v.join(",")},1.0`;
};

/** A solid fill, or a two-stop vertical gradient over the layer's own bounds. */
const fill = (f: string | [string, string]) =>
  typeof f === "string"
    ? { solid: srgb(f) }
    : { "linear-gradient": [srgb(f[0]), srgb(f[1])], orientation: { start: { x: 0.5, y: 0 }, stop: { x: 0.5, y: 1 } } };

const inDark = (value: unknown) => [{ appearance: "dark", value }];

// Every layer is drawn at the tile scale (geometry.ts, TILE_SPAN).
const layers = (span: number) => ({
  "flap.svg": () => svgDoc(C, C, G.onTile(`<path d="${G.FLAP_PATH}" fill="${P.ICE}"/>`, span)),
  "body.svg": () =>
    svgDoc(C, C, G.onTile(`<path d="${G.BODY_PATH}" fill="url(#b)"/>`, span), linear("b", P.DEEP, 0, G.TOP, 0, G.BOT)),
  "band.svg": () =>
    svgDoc(C, C, G.onTile(`<path d="${G.BAND_PATH}" fill="url(#h)"/>`, span), linear("h", P.SUN, 0, G.BELL_TOP, 0, G.BOT)),
  // The bars' opacity stays in the SVG for light. A dark fill replaces the
  // SVG's paint, opacity included, so dark sets the layer's own.
  "bars.svg": () =>
    svgDoc(C, C, G.onTile(G.BARS.map((b) => `<path d="${G.barPath(b)}" fill="${P.BAR}" opacity="${P.BAR_OPACITY}"/>`).join(""), span)),
});

/** Icon Composer's document. Group and layer order is top to bottom. */
function iconJson({ bars }: { bars: boolean }) {
  const envelope: object[] = [];
  if (bars) {
    envelope.push({
      "image-name": "bars.svg",
      name: "bars",
      glass: false,
      "fill-specializations": inDark(fill(P.DUSK_BAR)),
      "opacity-specializations": inDark(P.DUSK_BAR_OPACITY),
    });
  }
  envelope.push({ "image-name": "band.svg", name: "band", glass: false, "fill-specializations": inDark(fill(P.DUSK_SUN)) });
  envelope.push({ "image-name": "body.svg", name: "body", glass: false, "fill-specializations": inDark(fill(P.DUSK_DEEP)) });
  return {
    fill: { "automatic-gradient": P.TILE_SRGB },
    groups: [
      {
        layers: [{ "image-name": "flap.svg", name: "flap", glass: true, "fill-specializations": inDark(fill(P.DUSK_FLAP)) }],
        shadow: { kind: "neutral", opacity: 0.5 },
        translucency: { enabled: true, value: 0.92 },
        "translucency-specializations": inDark({ enabled: true, value: P.DUSK_FLAP_TRANSLUCENCY }),
        "blur-material": 0.8,
        specular: true,
      },
      { layers: envelope, shadow: { kind: "none", opacity: 0.0 }, translucency: { enabled: false, value: 0.5 } },
    ],
    "supported-platforms": { circles: ["watchOS"], squares: "shared" },
  };
}

/** Writes the bundle. bars: false is the small-size drawing; span overrides
    how much of the tile the envelope covers (for comparisons). */
export function writeIcon(dir: string, { bars = true, span = G.TILE_SPAN } = {}) {
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(join(dir, "Assets"), { recursive: true });
  for (const [f, draw] of Object.entries(layers(span))) {
    if (f === "bars.svg" && !bars) continue;
    writeFileSync(join(dir, "Assets", f), draw());
  }
  writeFileSync(join(dir, "icon.json"), JSON.stringify(iconJson({ bars }), null, 2) + "\n");
}
