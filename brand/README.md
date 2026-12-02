# Passband brand assets

Everything under `svg/`, `png/`, `icon/` and `motion/` is generated. The
geometry and the palette live in `lib/`, `generate.ts` writes the vectors and
the Icon Composer bundles, and `build.sh` rasterizes them. Edit the
generator, never the output.

```sh
./brand/build.sh                  # regenerate everything under brand/
./brand/build.sh --video          # also export the motion set as mp4 and gif (not committed)
./brand/build.sh --install        # also copy into the site (reviewed step)
./brand/build.sh --install-app    # also copy the icon document into the app
./brand/build.sh --install-email  # also copy the raster marks the emails use
```

Needs macOS with Xcode 26 (`ictool`, inside Icon Composer, renders the app
icon with the system glass), Google Chrome (the vectors use SVG filters and
transparency), `ffmpeg`, and `bun`; `--video` also needs `node`. `bun install`
in this directory fetches the dev dependencies: `fontkit` (outlines the name
from the site's font), `polygon-clipping` (the single-hue marks are polygon
booleans) and `playwright-core` (drives Chrome to step the animations for
video).

## The mark

A closed envelope with a passband inside it.

- **The tile** is a warm off-white. In the app icon the system derives its
  gradient from one colour.
- **The body** is a deep blue rounded rectangle, sitting a little below centre.
  On the app icon's tile the envelope spans 72% of the tile's width
  (`TILE_SPAN` in `lib/geometry.ts`); the tile-less marks use the same drawing
  in their own frame.
- **The passband** is a warm, flat-topped bell rising from the two lower
  corners, with its floor running the full width. It is the filter: the band
  of frequencies that gets through.
- **The bars** are seven pale peach columns standing on the floor inside the
  band, stepped 1-2-4-5-4-2-1 so their tops draw the bell. They are the signal
  the filter admits: the mail worth your attention.
- **The flap** is frosted glass over the top. In the app icon it is the only
  glass layer, and the tall bars and the warm crest of the band blur through
  it. The system renderer supplies the glass, blur, specular and shadow.

The geometry is in `lib/geometry.ts` as named constants: body size and
position, bell height, width and flatness, bar count, spacing, inset and
height profile, and the flap's depth and curvature.

### Drawing it without glass

SVG has no system glass, so every flat file draws the flap honestly: the
content under the flap is blurred inside a clip of the flap's shape and laid
over pale ice by its own lightness (light warm content shows through, the dark
body turns to ice), with one even pale outline all the way round. No drawn
highlights, sheens, bevels or shadows. Lighting is the renderer's job, and
baked into a flat file it looks cheap.

### Variants

The mark and the horizontal and stacked lockups come in three dressings, plus
a stamp. Each carries the same drawing in the same 3:2 frame, so swapping one
for another never shifts a layout.

| variant | what it is | when to use it |
|---|---|---|
| **colour** (`mark`, `lockup-*`) | the full drawing: gradients, frosted flap; the name in the body's blue ramp | the default, everywhere colour is available |
| **blue** (`*-blue`) | the full drawing in the body's one blue, the name in the same ramp | where one hue is wanted but colour is welcome: a blue-only layout, a tinted panel |
| **frost** (`*-frost`) | the monochrome with the soft flap: the full drawing (gradients, frosted blurred flap) in tints of the ink; the name in ink | screens, where a neutral mark is wanted: the site header and footer |
| **mono** (`*-mono`) | four flat tones of the ink (body, band, bars, flap), no gradient or blur; the flap set off by a cut; the name in ink | print and small sizes, anywhere a filter or blur cannot be relied on |
| **stamp** (`mark-stamp`) | a true single-ink cut-out in `currentColor`: solid envelope, a flap cut that thins to the corners, solid bars standing in a window, the band as the same ink at 40% | rubber stamps, one-colour print, and inline source (the signup masthead); takes any colour |

Frost and mono ship as a light and a dark file because the dark ones are
tuned, not re-tints: on dark the body is the darker tone and the flap the
palest. Frost's dark tones are set to hold at header size (about 28px tall) on
a near-black page. The
stamp is `currentColor` with one 40% region; a tint over a ground is the ink
at that opacity, so it matches on any ground. For screen-free printing, drop
the 40% region.

## Palette

| role | value | notes |
|---|---|---|
| body, top | `#3d8fbd` | vertical gradient down the envelope |
| body, bottom | `#16577a` | |
| band, crest | `#ffcf9e` | gradient from the bell's top to the floor |
| band, middle (0.6) | `#fb9f84` | |
| band, floor | `#ef8a8a` | |
| bars | `#ffe1c8` at 35% | laid over the band |
| flap, light icon | `#d8eef9` | the glass layer's fill; the renderer lightens it |
| flap, flat files | `#e0f2fb` | the flap as the glass renders it |
| tile | `srgb 0.96, 0.95, 0.92` | Icon Composer automatic gradient |
| tile, flat light | `#f4f2eb` to `#dddad2` | sampled from the render |
| tile, flat dark | `#323233` to `#131414` | sampled from the render |
| **dark (dusk)** | | |
| body | `#1f5d86` to `#0b2a44` | the brand blue at its deep end |
| band | `#ffa35e` to `#ef5f8c` | warm orange glowing to pink |
| bars | `#ffd8b6` at 45% | |
| flap | `#7d9ab2`, translucency 0.85 | smoked steel-blue glass |
| flap, flat files | `#809db5` | the dark flap as the glass renders it |
| name, on light | `#3d8fbd` to `#16577a` | the body's own ramp, ascenders to baseline |
| name, on dark | `#a6d8f2` to `#5aa8d6` | the same ramp lifted for dark grounds |
| ink, on light | `#1d2430` | the site's ink; mono and stamp |
| ink, on dark | `#e9eef5` | the site's ink on its night palette |

Dark is its own palette, not the day envelope on a dark tile. The scene goes
to dusk: the body deepens, the band turns from peach to a warm glow, and the
glass smokes over. In the bundle the envelope is three layers (body, band,
bars) so each takes its own dark fill; Icon Composer's dark gradients have
exactly two stops. The light appearance draws each layer's own SVG paint, so
it is unchanged by the split.

## Files

| file | what it is | use |
|---|---|---|
| `icon/Passband.icon` | the app icon: glass flap over body, band and bars layers, with the dusk dark appearance | Mac and iOS app |
| `icon/Passband-small.icon` | the same without bars | source of the 16 and 32px rasters |
| `png/icon-N.png`, `png/icon-dark-N.png` | rounded tile, rendered by `ictool` with the real glass, N = 16 to 1024 | documents, store listings, anywhere a finished icon is shown |
| `png/icon-square-N.png`, `png/icon-square-dark-N.png` | full-bleed square, N = 180, 512, 1024 | `apple-touch-icon`, link unfurls, social avatars: anything that applies its own mask |
| `svg/icon.svg`, `svg/icon-dark.svg` | full-bleed square tile, flat flap; dark in the dusk palette | where a vector is required |
| `svg/icon-small.svg`, `svg/icon-small-dark.svg` | the same without bars | favicons |
| `svg/mark.svg`, `png/mark-N.png` | the envelope alone, full colour, transparent ground | light and dark surfaces alike |
| `svg/mark-blue[-on-dark].svg`, `png/mark-blue*` | the blue variant | see Variants |
| `svg/mark-frost[-on-dark].svg`, `png/mark-frost*` | the frost variant | see Variants |
| `svg/mark-mono[-on-dark].svg`, `png/mark-mono*` | the mono variant | see Variants |
| `svg/mark-stamp.svg`, `png/mark-stamp[-white]-N.png` | the stamp, `currentColor` | see Variants |
| `svg/wordmark[-on-dark].svg` | the name, outlined, in the blue ramp | |
| `svg/lockup-horizontal[-blue\|-frost\|-mono][-on-dark].svg` | mark left, name right | headers, the site's nav |
| `svg/lockup-stacked[-blue\|-frost\|-mono][-on-dark].svg` | mark over name | splash, about pages, print |
| `png/wordmark*`, `png/lockup*` | the above at 512, 1024, 2048 wide | anywhere SVG is not rendered |
| `motion/*.svg` | the animations, in three dressings | see Motion |
| `motion/preview.html` | every animation in every dressing, with replay | open from disk |
| `motion/video/` | mp4 and gif exports, from `--video`; not committed | social posts, release notes |

The `ictool` renders are Display P3; `build.sh` matches every PNG to sRGB.
Stamp PNGs come in ink (`#1d2430`) and white. On-dark PNGs are transparent.

### Sizes and proportions

- Every mark shares one frame, the envelope plus a small margin: exactly
  **3:2** (739.2 x 492.8 units; PNGs 256x171, 512x341, 1024x683). The old
  mark was 1024x557.
- Horizontal lockup: about **5.4:1** (2667 x 492.8). Stacked: about
  **1.5:1** (1212.6 x 804.8). Wordmark: about **4.8:1** (1817 x 379.8).
- The lockups are sized against the name's cap height (the P). Horizontal:
  the envelope is 1.45 cap heights tall, its flat bottom sits on the baseline
  (the name has no descenders), and it sits 0.5 cap heights from the P.
  Stacked: the envelope is 2.2 cap heights tall, centred, 0.5 cap heights
  above the P.
- **Clear space**: one cap height on every side of a lockup, and a quarter of
  the envelope's height round a mark. The files carry only a small margin, not
  the clear space.
- The name is Newsreader at weight 500 and optical size 24, the site's own
  variable font, outlined, so no file needs the font. It is filled with the
  envelope body's own blue ramp, top to baseline, so the name reads as made of
  the same material as the mark (lifted for dark grounds). The day mark is
  used on both grounds; dusk is the app icon's dark appearance only. It is set as
  `Passband` (`NAME` in `lib/type.ts`); the site's nav currently sets it
  lowercase.

### The small-size rule

At 32px and under, the seven bars are a few pixels of stripes. Those sizes use
the drawing without them: `Passband-small.icon` for the rasters, and
`icon-small*.svg` for favicons. At 48px and up the bars stay. The
mono and stamp marks hold down to about 20px tall; below that use the icon.

## Motion

Self-contained animated SVGs (CSS keyframes, no script, nothing external),
built from the same geometry as everything else. With reduced motion turned
on, each rests on its finished frame. Motion stays quiet: gentle easing, small
amplitudes, overlapping starts; no bounces, spins, glows or overshoot.

The envelope's own parts move, each on its own timing: the bars slide through
the floor they stand on (clipped there, so their rounded tops keep their
shape); the band swells or settles a touch from the floor; the glow (the
band's copy under the frosted flap) brightens or dims; the flap lifts a few
units and settles, hinged on its top edge.

Each comes in three dressings: `name.svg` (the bare mark, transparent),
`name-tile.svg` (the app icon on its light tile) and `name-dusk.svg` (the dusk
icon on the dark tile). The flap there is the flat frosted flap: in motion it
reads as frosted glass, but it does not carry the glass's rim light or
refraction, which only the system renderer draws.

| file | length | what happens | use it for |
|---|---|---|---|
| `intro` | once, 1.4s | the band comes up from a little below; the bars rise centre first; the flap, lifted at the start, settles shut last as the glow under it comes up | first launch, onboarding, the site hero |
| `tuning` | loops | a live spectrum: each bar breathes on its own period (1.9 to 3.4s, no two alike, none a multiple of another), so it never falls into a wave and never shows a seam; the band and glow drift on slower periods; nothing rises above its resting height | loading, syncing, working |
| `received` | once, 1.2s | the flap eases open a few units as the centre bar lights; the light passes outward through the bars, the band swells a touch, and the flap settles shut | new mail, success |
| `quiet` | once, 1.4s | the bars sink into the floor, outer ones first; the flap lifts a hair and settles; the glow dims slightly and stays | all clear, inbox empty |
| `announce` | once, 3.5s | the old icon becomes the new one (below) | What's New, the site, social posts |

`announce.svg` (light tile) and `announce-dusk.svg` (dark tile) introduce the
new icon to people who know the old one, by transforming the old icon's own
parts rather than crossfading two pictures:

| time | beat |
|---|---|
| 0 to 0.45s | the old icon at rest: thirteen blue bars under the bandpass line on the grey-blue tile |
| 0.45 to 1.45s | seven of the bars travel and resize into the new seven, centre first; the other six fold down into the line, drifting inward |
| 0.7 to 1.8s | the tile warms from grey-blue to off-white |
| 0.8 to 1.3s | the line fills down beneath itself into a solid hill on its baseline |
| 1.3 to 1.9s | the hill draws in and reshapes into the band, warming from the line's blue to the band's peach as it goes |
| 1.9 to 2.45s | the blue body rises from the floor behind the band |
| 2.42 to 3.25s | the frosted flap swings down over the top and settles |
| 3.25s on | the new icon at rest, matching the static tile icon |

The line-to-band morph animates the path's `d` in CSS; browsers that cannot
(older Safari) show the band in its final shape during that beat, and the rest
of the story still plays.

`./build.sh --video` exports, into `motion/video/`: `announce.mp4` and
`announce-dusk.mp4` (1080 square, 30fps, held at start and end, about 250KB
each), `announce.gif` (480, about 2MB), and 1080 mp4s of the four others on the
light tile. `export-motion.ts` seeks every CSS animation to each frame's time
in Chrome and screenshots it, so frames are exact rather than sampled from a
playing animation.

## Installed copies

Applied by `./build.sh --install`, `--install-app` and `--install-email` only. Do not edit the
copies.

| destination | source | why |
|---|---|---|
| `passband-site/icon.svg` | `svg/icon-small.svg` | favicon; favicons render at 16 to 32px |
| `passband-site/icon-dark.svg` | `svg/icon-small-dark.svg` | favicon on dark |
| `passband-site/mark.svg` | `svg/mark.svg` | the mark on its own |
| `passband-site/icon-180.png` | `png/icon-square-180.png` | `apple-touch-icon` |
| `passband-site/icon-512.png` | `png/icon-square-512.png` | link unfurls |
| `passband-site/lockup.svg` | `svg/lockup-horizontal-blue.svg` | the site header. The header wears the blue set |
| `passband-site/lockup-on-dark.svg` | `svg/lockup-horizontal-blue-on-dark.svg` | the site header on dark; also read by `og/build.sh` |
| `passband-site/mark-foot.svg` | `svg/mark-frost.svg` | the site footer |
| `passband-site/mark-foot-on-dark.svg` | `svg/mark-frost-on-dark.svg` | the site footer on dark |
| `passband/Passband.icon/` (`--install-app`) | `icon/Passband.icon/` | the app icon, Mac and iOS (replaced whole) |
| `passband/Sources/Passband/Resources/Brand/passband-mark*.png` (`--install-app`) | `png/mark-512.png` | the app's first-run intro and iPhone ad, light and dark |
| `passband-site/mark.png` (`--install-email`) | `png/mark-1024.png`, padded | email. No mail client renders SVG |
| `passband-site/mark-light.png` (`--install-email`) | `png/mark-1024.png`, padded | the name the invite email uses; the new mark reads on light and dark |

The email copies keep the old mark's 512x279 canvas, with the envelope at the
left and the rest clear. Mail already sent draws them in a 45x24 slot, which
would squash a 3:2 image. Do not change the canvas.

Not automatic: the mark drawn into markup in
`crates/squelch-control/src/pages.rs` (`MARK`, whose pages serve under
`default-src 'none'`) and `crates/squelch-mcp/src/draft_card.html`. Paste
`svg/mark-stamp.svg`'s paths into both. `inline_marks_are_the_brands` in
`pages.rs` fails until they match.

The site's social card is separate: `og/` renders `passband-site/og.png` from
the site's copy of `mark.svg` (`./brand/og/build.sh`). Link unfurlers cache
hard, so after replacing an image, re-scrape or bump the URL.
