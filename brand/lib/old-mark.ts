// The previous icon, kept only so announce.svg can start from it: thirteen
// blue bars standing under a thin bandpass line on a grey-blue tile, all in
// the 1024 tile's own coordinates. Values are the old generated icon's.

export const OLD = {
  /** bars: left edges step by PITCH from X0; all stand on BASE */
  X0: 129.8,
  PITCH: 60,
  W: 44.4,
  R: 22.2,
  BASE: 772,
  TOPS: [697.3, 600.7, 550.1, 420.4, 297.4, 370.0, 253.1, 329.5, 356.3, 362.2, 555.9, 619.1, 699.3],
  /** the bandpass line: y = BASE - H * exp(-(|x/1024 - 0.5| / W)^3), drawn
      from x = -12 to 1036 at STROKE wide */
  LINE: { H: 545, W: 0.3, P: 3, STROKE: 12, from: -12, to: 1036 },
  light: {
    ground: [[0, "#c9d3db"], [0.4, "#dbe1e4"], [0.66, "#e3dcdc"], [0.754, "#ece0dc"], [0.87, "#d5d5d6"], [1, "#b8c0c6"]],
    line: [[0, "#82b2c8"], [0.22, "#2f7ca0"], [0.5, "#0b3b57"], [0.78, "#2f7ca0"], [1, "#82b2c8"]],
    under: null as null | [number, string][],
    bars: [
      ["#7aa8be", "#4f7e98", "#2b4d5f"], ["#70a8c2", "#437b98", "#244a5f"], ["#66a8c6", "#367799", "#1b4760"],
      ["#5da8ca", "#2a7399", "#134560"], ["#57a8cd", "#227199", "#0e4360"], ["#54a8ce", "#1f7099", "#0c4260"],
      ["#54a8ce", "#1f7099", "#0c4260"], ["#54a8ce", "#1f7099", "#0c4260"], ["#57a8cd", "#227199", "#0e4360"],
      ["#5da8ca", "#2a7399", "#134560"], ["#66a8c6", "#367799", "#1b4760"], ["#70a8c2", "#437b98", "#244a5f"],
      ["#7aa8be", "#4f7e98", "#2b4d5f"],
    ],
  },
  dark: {
    ground: [[0, "#1a1b21"], [1, "#0a0a0c"]],
    line: [[0, "#2b5f78"], [0.22, "#6fb4d4"], [0.5, "#e6f8ff"], [0.78, "#6fb4d4"], [1, "#2b5f78"]],
    /** the dark icon filled the area under the line */
    under: [[0, "#2c3a44"], [1, "#060d12"]] as null | [number, string][],
    bars: [
      ["#85b3ca", "#558fad", "#25556e"], ["#9bc3d7", "#5f9ebd", "#285f7c"], ["#b4d5e6", "#6bafd0", "#2a6b8d"],
      ["#cae5f3", "#75bfe1", "#2d769b"], ["#d8effb", "#7cc8eb", "#2e7ca4"], ["#def3ff", "#7fccef", "#2f7fa7"],
      ["#dff4ff", "#7fcdf0", "#2f7fa8"], ["#def3ff", "#7fccef", "#2f7fa7"], ["#d8effb", "#7cc8eb", "#2e7ca4"],
      ["#cae5f3", "#75bfe1", "#2d769b"], ["#b4d5e6", "#6bafd0", "#2a6b8d"], ["#9bc3d7", "#5f9ebd", "#285f7c"],
      ["#85b3ca", "#558fad", "#25556e"],
    ],
  },
} as const;

export const oldLineY = (x: number) =>
  OLD.BASE - OLD.LINE.H * Math.exp(-Math.pow(Math.abs(x / 1024 - 0.5) / OLD.LINE.W, OLD.LINE.P));
