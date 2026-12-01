// Polygon booleans for the single-colour marks. Shapes are sampled finely,
// combined with polygon-clipping, then simplified back down (Ramer-Douglas-
// Peucker) so the result is one small path that pastes inline anywhere.

import pc from "polygon-clipping";
import type { Pt } from "./geometry";

export type Ring = Pt[];
export type Shape = Ring[][]; // multipolygon: polygons of rings (outer, holes...)

/** Quadratic and cubic samplers. */
export function quad(p0: Pt, c: Pt, p1: Pt, k = 48): Pt[] {
  const out: Pt[] = [];
  for (let i = 1; i <= k; i++) {
    const t = i / k,
      u = 1 - t;
    out.push([u * u * p0[0] + 2 * u * t * c[0] + t * t * p1[0], u * u * p0[1] + 2 * u * t * c[1] + t * t * p1[1]]);
  }
  return out;
}

export function cubicPts(p0: Pt, p1: Pt, p2: Pt, p3: Pt, k = 200): Pt[] {
  const out: Pt[] = [];
  for (let i = 1; i <= k; i++) {
    const t = i / k,
      u = 1 - t;
    out.push([
      u * u * u * p0[0] + 3 * u * u * t * p1[0] + 3 * u * t * t * p2[0] + t * t * t * p3[0],
      u * u * u * p0[1] + 3 * u * u * t * p1[1] + 3 * u * t * t * p2[1] + t * t * t * p3[1],
    ]);
  }
  return out;
}

/** A rounded rectangle with quadratic corners, matching geometry.rrect. */
export function rrectRing(x0: number, y0: number, x1: number, y1: number, r: number, rb = r): Ring {
  const pts: Pt[] = [[x0 + r, y0], [x1 - r, y0]];
  pts.push(...quad([x1 - r, y0], [x1, y0], [x1, y0 + r]));
  pts.push([x1, y1 - rb]);
  if (rb > 0) pts.push(...quad([x1, y1 - rb], [x1, y1], [x1 - rb, y1]));
  else pts.push([x1, y1]);
  pts.push([x0 + rb, y1]);
  if (rb > 0) pts.push(...quad([x0 + rb, y1], [x0, y1], [x0, y1 - rb]));
  else pts.push([x0, y1]);
  pts.push([x0, y0 + r]);
  pts.push(...quad([x0, y0 + r], [x0, y0], [x0 + r, y0]));
  return pts;
}

/** A polyline thickened to width w (square ends), as a ring. */
export function band(pts: Pt[], w: number): Ring {
  const off = (d: number) =>
    pts.map((p, i) => {
      const a = pts[Math.max(0, i - 1)];
      const b = pts[Math.min(pts.length - 1, i + 1)];
      const dx = b[0] - a[0],
        dy = b[1] - a[1];
      const l = Math.hypot(dx, dy) || 1;
      return [p[0] + (dy / l) * d, p[1] - (dx / l) * d] as Pt;
    });
  return [...off(w / 2), ...off(-w / 2).reverse()];
}

const geom = (s: Ring | Shape): any => (typeof (s as any)[0][0] === "number" ? [[s]] : s);

export const union = (...s: (Ring | Shape)[]): Shape => pc.union(geom(s[0]), ...s.slice(1).map(geom)) as Shape;
export const diff = (a: Ring | Shape, ...b: (Ring | Shape)[]): Shape => pc.difference(geom(a), ...b.map(geom)) as Shape;
export const inter = (a: Ring | Shape, ...b: (Ring | Shape)[]): Shape => pc.intersection(geom(a), ...b.map(geom)) as Shape;

export function rdp(pts: Pt[], eps: number): Pt[] {
  if (pts.length < 3) return pts;
  let idx = 0,
    dmax = 0;
  const [a, b] = [pts[0], pts[pts.length - 1]];
  const dx = b[0] - a[0],
    dy = b[1] - a[1];
  const l = Math.hypot(dx, dy) || 1;
  for (let i = 1; i < pts.length - 1; i++) {
    const d = Math.abs(dy * pts[i][0] - dx * pts[i][1] + b[0] * a[1] - b[1] * a[0]) / l;
    if (d > dmax) (dmax = d), (idx = i);
  }
  if (dmax <= eps) return [a, b];
  return [...rdp(pts.slice(0, idx + 1), eps).slice(0, -1), ...rdp(pts.slice(idx), eps)];
}

/** One path, evenodd, with every ring simplified to within eps units. */
export function toPath(s: Shape, eps = 0.3, places = 1): string {
  const f = (v: number) => {
    const m = 10 ** places;
    return (Math.round(v * m) / m).toString();
  };
  let d = "";
  for (const poly of s)
    for (const ring of poly) {
      const open = ring.slice(0, -1); // polygon-clipping closes rings
      // RDP on a closed ring: split at the point farthest from the first.
      let far = 0,
        fd = 0;
      for (let i = 0; i < open.length; i++) {
        const dd = Math.hypot(open[i][0] - open[0][0], open[i][1] - open[0][1]);
        if (dd > fd) (fd = dd), (far = i);
      }
      const a = rdp(open.slice(0, far + 1), eps);
      const b = rdp([...open.slice(far), open[0]], eps);
      const pts = [...a.slice(0, -1), ...b.slice(0, -1)];
      d += pts.map(([x, y], i) => `${i ? "L" : "M"}${f(x)} ${f(y)}`).join("") + "Z";
    }
  return d;
}
