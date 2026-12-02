#!/usr/bin/env bash
# Regenerates every brand asset under brand/: the Icon Composer bundles, the
# vectors, the motion set, and the PNGs.
#
#   ./brand/build.sh                  generate and rasterize, touching only brand/
#   ./brand/build.sh --video          also export the motion set as mp4 and gif
#                                     into brand/motion/video/ (not committed)
#   ./brand/build.sh --install        also copy into the site
#   ./brand/build.sh --install-app    also copy the icon document into the app
#   ./brand/build.sh --install-email  also copy the raster marks the emails use
#
# Flags combine. Needs macOS with Xcode 26 (ictool renders the app icon with
# the real glass), Google Chrome (the vectors, which use filters and alpha),
# ffmpeg, and bun; --video also needs node.
set -euo pipefail
cd "$(dirname "$0")"

install=0 install_app=0 install_email=0 video=0
for arg in "$@"; do
  case "$arg" in
    --install) install=1 ;;
    --install-app) install_app=1 ;;
    --install-email) install_email=1 ;;
    --video) video=1 ;;
    *) echo "usage: $0 [--video] [--install] [--install-app] [--install-email]" >&2; exit 2 ;;
  esac
done

IC="/Applications/Xcode.app/Contents/Applications/Icon Composer.app/Contents/Executables/ictool"
CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
SRGB="/System/Library/ColorSync/Profiles/sRGB Profile.icc"
command -v bun >/dev/null || { echo "bun not on PATH" >&2; exit 1; }
command -v ffmpeg >/dev/null || { echo "ffmpeg not on PATH" >&2; exit 1; }
[ -x "$IC" ] || { echo "ictool not found (Xcode 26 with Icon Composer)" >&2; exit 1; }
[ -x "$CHROME" ] || { echo "Google Chrome not found" >&2; exit 1; }

[ -d node_modules ] || bun install >/dev/null
bun run generate.ts

rm -rf png && mkdir -p png
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# ---- app icon rasters --------------------------------------------------------
# ictool renders a Display P3, 16-bit PNG. Everything here is for the web or
# for documents, so it is matched to sRGB and written as 8-bit.
to_srgb() { # in out
  sips --matchTo "$SRGB" "$1" --out "$tmp/srgb.png" >/dev/null
  ffmpeg -v error -y -i "$tmp/srgb.png" -pix_fmt rgba "$2"
}
render() { # bundle rendition size out
  "$IC" "$1" --export-image --output-file "$tmp/ic.png" --platform iOS \
    --rendition "$2" --width "$3" --height "$3" --scale 1 >/dev/null
  to_srgb "$tmp/ic.png" "$4"
}

# ictool always draws the rounded tile edge to edge, with the tile's own rim
# light on the edge. A full-bleed square (apple-touch-icon, unfurls, avatars,
# anywhere a platform applies its own mask) is made from that render: the
# middle of the tile, which holds the whole envelope, is kept as rendered, and
# the edges and corners are filled by stretching a column of plain tile from
# just inside the rim. The tile is a vertical gradient, so the seam is
# invisible.
square() { # rendered-tile out size
  local N=$3
  local M=$(( N * 12 / 100 )) X=$(( N * 98 / 1000 )) Y=$(( N / 10 ))
  local H=$(( N - 2 * Y )) C=$(( N - 2 * M ))
  # Kept in RGB throughout: filters that only take YUV shift the tile's colour.
  ffmpeg -v error -y -i "$1" -filter_complex \
    "[0]format=rgba,split[a][b];\
     [a]crop=1:$H:$X:$Y,split=3[t][m][u];\
     [t]crop=1:1:0:0,scale=$N:$Y:flags=neighbor[t2];\
     [m]scale=$N:$H:flags=neighbor[m2];\
     [u]crop=1:1:0:$(( H - 1 )),scale=$N:$Y:flags=neighbor[u2];\
     [t2][m2][u2]vstack=3[bg];\
     [b]crop=$C:$C:$M:$M[c];[bg][c]overlay=$M:$M:format=rgb,format=rgb24" "$2"
}

for size in 16 32 48 64 128 180 256 512 1024; do
  # The small-size rule: at 32px and under the seven bars are a few pixels of
  # stripes, so those sizes render the drawing without them.
  bundle=icon/Passband.icon
  [ "$size" -le 32 ] && bundle=icon/Passband-small.icon
  render "$bundle" Default "$size" "png/icon-${size}.png"
  render "$bundle" Dark "$size" "png/icon-dark-${size}.png"
done
for size in 180 512 1024; do
  square png/icon-${size}.png png/icon-square-${size}.png "$size"
  square png/icon-dark-${size}.png png/icon-square-dark-${size}.png "$size"
done

# ---- vectors to PNG ------------------------------------------------------------
# Chrome, not qlmanage: the flat flap is an SVG filter, and the marks need a
# transparent ground. Each SVG is shown in a page at exactly the target size.
shoot() { # svg out width height [color]
  local src="$PWD/$1" color="${5:-}"
  if [ -n "$color" ]; then
    # currentColor marks: inline the SVG so the page's colour reaches it.
    { printf '<!doctype html><body style="margin:0;color:%s">' "$color"
      sed -E "s/ width=\"[0-9.]+\" height=\"[0-9.]+\"/ width=\"$3\" height=\"$4\" style=\"display:block\"/" "$src"
      printf '</body>'; } > "$tmp/p.html"
  else
    printf '<!doctype html><body style="margin:0"><img src="file://%s" width="%s" height="%s" style="display:block"></body>' \
      "$src" "$3" "$4" > "$tmp/p.html"
  fi
  # Headless Chrome now and then exits without writing; try a few times.
  rm -f "$2"
  for _ in 1 2 3; do
    "$CHROME" --headless --disable-gpu --hide-scrollbars --force-device-scale-factor=1 \
      --default-background-color=00000000 --allow-file-access-from-files \
      --window-size="$3,$4" --screenshot="$PWD/$2" "file://$tmp/p.html" >/dev/null 2>&1 || true
    [ -s "$2" ] && return 0
  done
  echo "Chrome did not render $2" >&2
  return 1
}
size_of() { awk -v f="$1" '$1 == f { print $2, $3 }' svg/.sizes; }
height_for() { # file width
  set -- $(size_of "$1") "$2"
  awk -v w="$1" -v h="$2" -v t="$3" 'BEGIN { printf "%d", t * h / w + 0.5 }'
}

for w in 256 512 1024; do
  h=$(height_for mark.svg "$w")
  for m in mark mark-blue mark-blue-on-dark mark-frost mark-frost-on-dark mark-mono mark-mono-on-dark; do
    shoot "svg/$m.svg" "png/${m}-${w}.png" "$w" "$h"
  done
  # The stamp is currentColor: ink and white.
  shoot svg/mark-stamp.svg "png/mark-stamp-${w}.png" "$w" "$h" "#1d2430"
  shoot svg/mark-stamp.svg "png/mark-stamp-white-${w}.png" "$w" "$h" "#ffffff"
done
for f in wordmark wordmark-on-dark; do
  for w in 512 1024 2048; do
    shoot "svg/$f.svg" "png/${f}-${w}.png" "$w" "$(height_for "$f.svg" "$w")"
  done
done
for kind in horizontal stacked; do
  for v in "" -blue -frost -mono; do
    for g in "" -on-dark; do
      f="lockup-${kind}${v}${g}"
      for w in 512 1024 2048; do
        shoot "svg/$f.svg" "png/${f}-${w}.png" "$w" "$(height_for "$f.svg" "$w")"
      done
    done
  done
done

echo "rasterized $(ls png | wc -l | tr -d ' ') PNGs"

# ---- motion as video ----------------------------------------------------------
# Social posts and release notes cannot play SVG. export-motion.ts seeks each
# animation frame by frame in Chrome and encodes with ffmpeg: 1080 square mp4s
# of the tile dressings, both announce versions, and a 480 gif of announce.
if [ "$video" -eq 1 ]; then
  command -v node >/dev/null || { echo "node not on PATH (needed for --video)" >&2; exit 1; }
  mkdir -p motion/video
  m="$PWD/motion"; v="$PWD/motion/video"
  cat > "$tmp/jobs.json" <<JOBS
[
  {"mode":"video","input":"$m/announce.svg","output":"$v/announce.mp4","seconds":3.5,"hold":[0.6,1.2],"ground":"#ffffff"},
  {"mode":"video","input":"$m/announce-dusk.svg","output":"$v/announce-dusk.mp4","seconds":3.5,"hold":[0.6,1.2],"ground":"#0e141d"},
  {"mode":"gif","input":"$m/announce.svg","output":"$v/announce.gif","seconds":3.5,"hold":[0.6,1.2],"ground":"#ffffff"},
  {"mode":"video","input":"$m/intro-tile.svg","output":"$v/intro.mp4","seconds":1.4,"hold":[0.5,1],"ground":"#ffffff"},
  {"mode":"video","input":"$m/tuning-tile.svg","output":"$v/tuning.mp4","seconds":8,"hold":[0,0],"ground":"#ffffff"},
  {"mode":"video","input":"$m/received-tile.svg","output":"$v/received.mp4","seconds":1.25,"hold":[0.5,1],"ground":"#ffffff"},
  {"mode":"video","input":"$m/quiet-tile.svg","output":"$v/quiet.mp4","seconds":1.5,"hold":[0.5,1],"ground":"#ffffff"}
]
JOBS
  node export-motion.ts "$tmp/jobs.json" 2>&1 | grep -v -i "warning" || true
fi

# ---- install -----------------------------------------------------------------
# Off unless asked for: rolling a new mark into the site is a reviewed step of
# its own. See README.md, "Installed copies".
if [ "$install" -eq 1 ]; then
  site=../passband-site
  # Favicons render at 16 to 32px, so they get the drawing without bars.
  cp svg/icon-small.svg                 "$site/icon.svg"
  cp svg/icon-small-dark.svg            "$site/icon-dark.svg"
  cp svg/mark.svg                       "$site/mark.svg"
  # apple-touch-icon and link unfurls want a full-bleed square.
  cp png/icon-square-180.png            "$site/icon-180.png"
  cp png/icon-square-512.png            "$site/icon-512.png"
  # The site's header lockups. The header wears the blue set: one hue with the
  # soft flap. Full colour is a lot at the top of every page, and ink is flat.
  cp svg/lockup-horizontal-blue.svg         "$site/lockup.svg"
  cp svg/lockup-horizontal-blue-on-dark.svg "$site/lockup-on-dark.svg"
  # The footer's quiet envelope.
  cp svg/mark-frost.svg                 "$site/mark-foot.svg"
  cp svg/mark-frost-on-dark.svg         "$site/mark-foot-on-dark.svg"
  echo "installed into passband-site/ (re-render the social card: ./brand/og/build.sh)"
  echo "not automatic: the signup masthead's inline mark in crates/squelch-control/src/pages.rs, and crates/squelch-mcp/src/draft_card.html"
fi

# ---- install for the app -------------------------------------------------------
# The app's Icon Composer document, Mac and iOS. Separate from the site so each
# surface can change in its own reviewed step.
if [ "$install_app" -eq 1 ]; then
  rsync -a --delete icon/Passband.icon/ ../passband/Passband.icon/
  # The mark in the first-run intro and the iPhone ad, for light and dark.
  cp png/mark-512.png ../passband/Sources/Passband/Resources/Brand/passband-mark.png
  cp png/mark-512.png ../passband/Sources/Passband/Resources/Brand/passband-mark-light.png
  echo "installed passband/Passband.icon and Resources/Brand"
fi

# ---- install for email ------------------------------------------------------------
# Separate from --install, so each surface can change in its own reviewed step.
# Both files keep the old mark's 512x279 canvas: mail already sent, and servers
# not yet updated, draw them in a 45x24 slot, which would squash a 3:2 image.
# The envelope fills the height, at the left, and the rest is clear.
if [ "$install_email" -eq 1 ]; then
  site=../passband-site
  # No mail client renders SVG. The mark reads on light and dark mail alike,
  # so both published names carry it.
  ffmpeg -v error -y -i png/mark-1024.png \
    -vf "scale=-1:279:flags=lanczos,format=rgba,pad=512:279:0:0:color=black@0" \
    -frames:v 1 -update 1 "$site/mark.png"
  cp "$site/mark.png" "$site/mark-light.png"
  echo "installed passband-site/mark.png and mark-light.png"
fi
