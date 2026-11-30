// Flat vector icons: the full-bleed square tile with the envelope, for
// favicons and anywhere a vector is required. Platforms that want a rounded
// tile apply their own mask.

import * as G from "./geometry";
import * as P from "./palette";
import { DUSK_FLAT, flatEnvelope, type FlatPalette } from "./flat";
import { linear, svgDoc } from "./svg";

export function flatIcon({ dark = false, bars = true, pal }: { dark?: boolean; bars?: boolean; pal?: FlatPalette } = {}): string {
  const tile = linear("t", dark ? P.TILE_DARK : P.TILE, 0, 0, 0, G.CANVAS);
  const env = flatEnvelope({ bars, pal: pal ?? (dark ? DUSK_FLAT : undefined) });
  return svgDoc(
    G.CANVAS,
    G.CANVAS,
    `<rect width="${G.CANVAS}" height="${G.CANVAS}" fill="url(#t)"/>${G.onTile(env.body)}`,
    tile + env.defs,
  );
}
