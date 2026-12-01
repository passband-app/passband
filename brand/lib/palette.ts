// The palette, by role. README.md's palette table restates these; change them
// here and the table by hand.

export type Stop = [offset: number, color: string];

/** The envelope body: a deep blue, lighter at the top edge. */
export const DEEP: Stop[] = [
  [0, "#3d8fbd"],
  [1, "#16577a"],
];

/** The passband: peach at the bell's crest, rose at the floor. */
export const SUN: Stop[] = [
  [0, "#ffcf9e"],
  [0.6, "#fb9f84"],
  [1, "#ef8a8a"],
];

/** The bars: a pale peach laid over the band at partial opacity. */
export const BAR = "#ffe1c8";
export const BAR_OPACITY = 0.35;

/** The flap's tint in the light icon. The glass renderer lightens it further. */
export const ICE = "#d8eef9";
/** The flap's ice in the flat SVGs: the tint as the glass renders it, which is
    paler than the layer's own fill. */
export const ICE_FLAT = "#e0f2fb";

/** The tile. Icon Composer derives its gradient from this one colour. */
export const TILE_SRGB = "srgb:0.96,0.95,0.92,1.0";
/** The tile as ictool renders it, sampled, for the flat SVG icons. */
export const TILE: Stop[] = [
  [0, "#f4f2eb"],
  [0.3, "#f4f2eb"],
  [0.91, "#dddad2"],
  [1, "#dddad2"],
];
/** The dark tile as ictool renders it, sampled. */
export const TILE_DARK: Stop[] = [
  [0, "#323233"],
  [0.88, "#131414"],
  [1, "#131414"],
];

// ---- dark ------------------------------------------------------------------
// Dark is its own palette, dusk rather than the day envelope on a black card:
// the brand blue taken to its deep end, the band turned from day peach to a
// warm orange-to-pink glow, and the glass a smoked steel blue that keeps the
// flap cool against it. Dark fills in Icon Composer take exactly two stops.

/** The body in dark: top and bottom of a vertical gradient. */
export const DUSK_DEEP: [string, string] = ["#1f5d86", "#0b2a44"];
/** The band in dark: crest and floor. */
export const DUSK_SUN: [string, string] = ["#ffa35e", "#ef5f8c"];
/** The bars in dark: a warmer peach, a little more opaque than by day. */
export const DUSK_BAR = "#ffd8b6";
export const DUSK_BAR_OPACITY = 0.45;
/** The glass flap's fill in dark, and its translucency. */
export const DUSK_FLAP = "#7d9ab2";
export const DUSK_FLAP_TRANSLUCENCY = 0.85;
/** The dark flap as the glass renders it, sampled, for the flat SVGs. */
export const DUSK_ICE_FLAT = "#809db5";

/** The name in the lockups and wordmark: the body's own ramp, top to
    baseline, so the name reads as the envelope's material. On dark grounds
    the same ramp lifted. */
export const NAME_RAMP = { light: ["#3d8fbd", "#16577a"], dark: ["#a6d8f2", "#5aa8d6"] } as const;

/** Type colours, the site's: ink on light surfaces, ink on dark. */
export const INK = "#1d2430";
export const INK_ON_DARK = "#e9eef5";

/** A flat tint: k of `hex` over `ground`. The same as `hex` at opacity k. */
export function tint(hex: string, ground: string, k: number): string {
  const c = (h: string, i: number) => parseInt(h.slice(i, i + 2), 16);
  return "#" + [1, 3, 5].map((i) => Math.round(c(hex, i) * k + c(ground, i) * (1 - k)).toString(16).padStart(2, "0")).join("");
}

/** The dark ground the on-dark variants are tuned for (the site's night). */
export const DARK_GROUND = "#0e141d";

// ---- single-hue variants ---------------------------------------------------
/** mark-mono: four flat tones of the ink. Dark is tuned, not a re-tint: there
    the body is the darker tone and the flap the palest. */
export const MONO_TONES = {
  light: { body: INK, band: tint(INK, "#ffffff", 0.3), bars: tint(INK, "#ffffff", 0.62), flap: tint(INK, "#ffffff", 0.1) },
  dark: {
    body: tint(INK_ON_DARK, DARK_GROUND, 0.3),
    band: tint(INK_ON_DARK, DARK_GROUND, 0.8),
    bars: tint(INK_ON_DARK, DARK_GROUND, 0.5),
    flap: tint(INK_ON_DARK, DARK_GROUND, 0.95),
  },
};

/** mark-blue: the full drawing (gradients, frosted flap) in the body's blue. */
export const BLUE = {
  light: { body: ["#3d8fbd", "#16577a"], band: ["#d6ecf8", "#a9d2ea"], bars: "#16577a", barOpacity: 0.4, ice: "#eef7fc", edge: "#ffffff" },
  dark: { body: ["#3d8fbd", "#1f5d86"], band: ["#cfe9f8", "#94c9e8"], bars: "#0b2a44", barOpacity: 0.42, ice: "#e3f2fa", edge: "#eef7fc" },
} as const;

/** mark-frost: the full drawing (gradients, frosted flap) in tints of the
    ink, for screens. Dark is tuned: a lifted body, a pale band, bars in the
    ground colour, and a pale frosted flap. */
const inkT = (k: number) => tint(INK, "#ffffff", k);
const darkT = (k: number) => tint(INK_ON_DARK, DARK_GROUND, k);
export const FROST = {
  light: {
    body: [inkT(0.8), INK], band: [inkT(0.2), inkT(0.34)], bars: INK, barOpacity: 0.42,
    ice: inkT(0.07), frost: { lo: 0.45, hi: 0.85, max: 0.8 }, edge: { color: "#ffffff", opacity: 0.9 },
  },
  dark: {
    // Tuned to hold at header size on a near-black page: a paler, more opaque
    // flap (it keys out more of the body) and a little more spread between
    // body and band.
    body: [darkT(0.4), darkT(0.2)], band: [darkT(0.95), darkT(0.76)], bars: DARK_GROUND, barOpacity: 0.42,
    ice: darkT(0.93), frost: { lo: 0.45, hi: 0.85, max: 0.65 }, edge: { color: INK_ON_DARK, opacity: 0.7 },
  },
} as const;
