// The app icon as an Icon Composer bundle: two layers, the flat envelope
// underneath and the glass flap on top. The system renderer supplies the
// glass, blur, specular and shadow, so the SVGs here are plain fills.

import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import * as G from "./geometry";
import * as P from "./palette";
import { linear, svgDoc } from "./svg";

export function envelopeLayer({ bars = true } = {}): string {
  const defs =
    linear("b", P.DEEP, 0, G.TOP, 0, G.BOT) + linear("h", P.SUN, 0, G.BELL_TOP, 0, G.BOT);
  const shapes = [`<path d="${G.BODY_PATH}" fill="url(#b)"/>`, `<path d="${G.BAND_PATH}" fill="url(#h)"/>`];
  if (bars) {
    for (const b of G.BARS) shapes.push(`<path d="${G.barPath(b)}" fill="${P.BAR}" opacity="${P.BAR_OPACITY}"/>`);
  }
  return svgDoc(G.CANVAS, G.CANVAS, shapes.join(""), defs);
}

export const flapLayer = () => svgDoc(G.CANVAS, G.CANVAS, `<path d="${G.FLAP_PATH}" fill="${P.ICE}"/>`);

/** Icon Composer's document. Group order is top to bottom. */
export const iconJson = () => ({
  fill: { "automatic-gradient": P.TILE_SRGB },
  groups: [
    {
      layers: [
        {
          "image-name": "flap.svg",
          name: "flap",
          glass: true,
          "fill-specializations": [{ appearance: "dark", value: { solid: P.ICE_DARK_SRGB } }],
        },
      ],
      shadow: { kind: "neutral", opacity: 0.5 },
      translucency: { enabled: true, value: 0.92 },
      "blur-material": 0.8,
      specular: true,
    },
    {
      layers: [{ "image-name": "envelope.svg", name: "envelope", glass: false }],
      shadow: { kind: "none", opacity: 0.0 },
      translucency: { enabled: false, value: 0.5 },
    },
  ],
  "supported-platforms": { circles: ["watchOS"], squares: "shared" },
});

export function writeIcon(dir: string, { bars = true } = {}) {
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(join(dir, "Assets"), { recursive: true });
  writeFileSync(join(dir, "Assets", "envelope.svg"), envelopeLayer({ bars }));
  writeFileSync(join(dir, "Assets", "flap.svg"), flapLayer());
  writeFileSync(join(dir, "icon.json"), JSON.stringify(iconJson(), null, 2) + "\n");
}
