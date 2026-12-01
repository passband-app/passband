// Small SVG string helpers shared by every generator.

import type { Stop } from "./palette";
import { n } from "./geometry";

export function svgDoc(w: number, h: number, body: string, defs = "", viewBox?: string, extra = ""): string {
  const vb = viewBox ?? `0 0 ${w} ${h}`;
  const d = defs ? `<defs>${defs}</defs>` : "";
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${vb}" width="${n(w)}" height="${n(h)}"${extra}>${d}${body}</svg>\n`;
}

/** A vertical (or any) linear gradient in user space. */
export function linear(id: string, stops: Stop[], x1: number, y1: number, x2: number, y2: number): string {
  const s = stops.map(([o, c]) => `<stop offset="${o}" stop-color="${c}"/>`).join("");
  return `<linearGradient id="${id}" gradientUnits="userSpaceOnUse" x1="${n(x1)}" y1="${n(y1)}" x2="${n(x2)}" y2="${n(y2)}">${s}</linearGradient>`;
}
