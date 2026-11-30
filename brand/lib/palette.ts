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
/** The flap's fill in the dark icon (Icon Composer srgb). */
export const ICE_DARK_SRGB = "srgb:0.80,0.91,0.97,1.0";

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

/** Type colours, the site's: ink on light surfaces, ink on dark. */
export const INK = "#1d2430";
export const INK_ON_DARK = "#e9eef5";
