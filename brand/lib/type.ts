// The name, set in Newsreader as the site sets it (weight 500), converted to
// outlined paths so the lockups need no font. The font is the site's own
// variable woff2, read with fontkit; kerning comes from the font.

import * as fontkit from "fontkit";
import { join } from "node:path";

export const FONT_FILE = join(import.meta.dir, "..", "..", "passband-site", "newsreader-var.woff2");
/** The name as it is set. One constant: the site's nav sets it lowercase. */
export const NAME = "Passband";
/** Weight 500 as in the site's .brand; optical size 24, what the browser
    picks for the nav's 1.5rem, so the outlines match what the site shows. */
export const AXES = { wght: 500, opsz: 24 };

export type Word = {
  d: string;
  /** advance width, and the ink's left and right edges, at this size */
  advance: number;
  inkL: number;
  inkR: number;
  capHeight: number;
  xHeight: number;
  ascender: number;
  descender: number;
};

const round = (d: string) => d.replace(/-?\d*\.?\d+(e-?\d+)?/g, (m) => (Math.round(parseFloat(m) * 10) / 10).toString());

/** The name outlined at `size` units per em, baseline at y=0, pen starting at x=0. */
export function setWord(size: number, text = NAME): Word {
  const font: any = (fontkit as any).openSync(FONT_FILE);
  const v = font.getVariation(AXES);
  const s = size / v.unitsPerEm;
  const run = v.layout(text);
  let pen = 0;
  let d = "";
  let inkL = Infinity,
    inkR = -Infinity,
    desc = 0;
  run.glyphs.forEach((g: any, i: number) => {
    const pos = run.positions[i];
    const x = pen + pos.xOffset * s;
    d += g.path.scale(s, -s).translate(x, -pos.yOffset * s).toSVG();
    const bb = g.bbox;
    inkL = Math.min(inkL, x + bb.minX * s);
    inkR = Math.max(inkR, x + bb.maxX * s);
    desc = Math.min(desc, bb.minY * s);
    pen += pos.xAdvance * s;
  });
  return {
    d: round(d),
    advance: pen,
    inkL,
    inkR,
    capHeight: v.capHeight * s,
    xHeight: v.xHeight * s,
    ascender: run.glyphs.reduce((m: number, g: any) => Math.max(m, g.bbox.maxY), 0) * s,
    descender: desc,
  };
}
