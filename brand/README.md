# Passband brand assets

Everything under `svg/`, `png/`, `icon/` and `motion/` is generated. The
geometry and the palette live in `lib/`, `generate.ts` writes the vectors and
the Icon Composer bundles, and `build.sh` rasterizes them. Edit the
generator, never the output.

```sh
./brand/build.sh             # regenerate everything under brand/
./brand/build.sh --install   # also copy into the site and the app (reviewed step)
```

Needs macOS with Xcode 26 (`ictool`, inside Icon Composer, renders the app
icon with the system glass), Google Chrome (the vectors use SVG filters and
transparency), `ffmpeg`, and `bun`. `bun install` in this directory fetches the
two dev dependencies: `fontkit` (outlines the name from the site's font) and
`polygon-clipping` (the single-colour marks are polygon booleans).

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

### Single colour

`mark-mono.svg` and `mark-line.svg` use `currentColor` only, with nothing
translucent, so they take any colour on any ground. Both use one weight for
every cut and stroke (`GAP` in `lib/mono.ts`, about 1.5px at 24px tall).

- **mono**: a solid envelope; the passband is a window cut out of the lower
  half, the bars stand in it growing out of the floor, and the flap is solid,
  set off by a cut along its lower edge. The bell shows as its two flanks
  rising beside the flap, as it does beside the glass in the icon.
- **line**: the same drawing in even strokes: outline, flap edge, the bell's
  flanks, and the bars as teeth on the floor.

Each is one evenodd path of about 3KB, small enough to paste inline.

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
| ink, on light | `#1d2430` | the site's ink; the single-colour marks |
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
| `svg/mark-mono.svg`, `png/mark-mono[-white]-N.png` | single colour, filled | signup masthead, tinted contexts, print, stamps |
| `svg/mark-line.svg`, `png/mark-line[-white]-N.png` | single colour, even strokes | as above, where a lighter mark suits |
| `svg/wordmark[-on-dark].svg` | the name, outlined | |
| `svg/lockup-horizontal[-on-dark].svg` | mark left, name right | headers, email, the site's nav |
| `svg/lockup-stacked[-on-dark].svg` | mark over name | splash, about pages, print |
| `png/wordmark*`, `png/lockup*` | the above at 512, 1024, 2048 wide | email and anywhere SVG is not rendered |
| `motion/*.svg` | the animations | see below |
| `motion/preview.html` | the four animations at two sizes on light and dark | open from disk |

The `ictool` renders are Display P3; `build.sh` matches every PNG to sRGB.
Mono PNGs come in ink (`#1d2430`) and white.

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
single-colour marks hold down to about 20px tall; below that use the icon.

## Motion

Four animated SVGs, each self-contained (CSS keyframes, no script, nothing
external), built from the same geometry. Only the bars move, sliding through
the floor rather than scaling, so their rounded tops keep their shape. With
reduced motion turned on, each rests on its finished frame. All motion eases
gently with small amplitudes: no bounces, spins or glows.

| file | length | what happens | use it for |
|---|---|---|---|
| `intro.svg` | once, about 1.1s | the bars rise from the floor, centre first, then outward | first launch, onboarding, the site hero |
| `tuning.svg` | loops every 2.8s | each bar breathes on its own phase, dipping a little and returning; never above its resting height, so never outside the bell | loading, syncing, working |
| `received.svg` | once, about 0.9s | the centre bar brightens and the pulse travels outward, then settles | new mail, success |
| `quiet.svg` | once, about 1s | the bars sink into the floor, outer ones first; the band stays lit | all clear, inbox empty |

## Installed copies

Applied by `./build.sh --install` only. Do not edit the copies.

| destination | source | why |
|---|---|---|
| `passband-site/icon.svg` | `svg/icon-small.svg` | favicon; favicons render at 16 to 32px |
| `passband-site/icon-dark.svg` | `svg/icon-small-dark.svg` | favicon on dark |
| `passband-site/mark.svg` | `svg/mark.svg` | the nav and footer mark; also read by `og/build.sh` |
| `passband-site/mark.png` | `png/mark-512.png` | email. No mail client renders SVG |
| `passband-site/mark-light.png` | `png/mark-512.png` | the name the current invite email uses; the new mark reads on light and dark |
| `passband-site/icon-180.png` | `png/icon-square-180.png` | `apple-touch-icon` |
| `passband-site/icon-512.png` | `png/icon-square-512.png` | link unfurls |
| `passband/Passband.icon/` | `icon/Passband.icon/` | the app icon, Mac and iOS (replaced whole) |

Not automatic: the signup masthead in `crates/squelch-control/src/pages.rs`
(`MARK`) inlines a single-colour mark, because those pages serve under
`default-src 'none'`. Paste `svg/mark-mono.svg`'s path there by hand.

The site's social card is separate: `og/` renders `passband-site/og.png` from
the site's copy of `mark.svg` (`./brand/og/build.sh`). Link unfurlers cache
hard, so after replacing an image, re-scrape or bump the URL.
