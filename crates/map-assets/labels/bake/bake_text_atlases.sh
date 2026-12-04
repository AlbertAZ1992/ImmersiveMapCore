#!/usr/bin/env bash
# Bakes the label text atlases the map's ports draw with,
# crates/map-assets/labels/atlas.{json,webp} (bold) and
# atlas_thin.{json,webp} (thin): multi-channel signed distance fields of
# the glyphs in charsets/labels-basic.txt, rendered by Viktor Chlumsky's
# msdf-atlas-gen, the images losslessly encoded by cwebp. Moved here from
# the Swift repository's Tools/TextAtlas/generate_text_atlas.sh, with WebP
# in place of its raw BGRA.
# Not part of any build: the atlases are committed, and this is how they are
# made again when the fonts or the glyphs change. A new atlas changes how
# every port lays text out, so text-layout's PREPARED_TILE_TEXT_REVISION goes
# up with it, and ../README.md takes the new sizes and digests, which the
# crate's tests check. Swift converts its .bgra from the new WebP.
#
# Usage:
#   crates/map-assets/labels/bake/bake_text_atlases.sh --font Bold.ttf --thin-font Regular.ttf [options]
#
# Options:
#   --charset PATH         defaults to charsets/labels-basic.txt beside this script
#   --output-dir PATH      defaults to crates/map-assets/labels
#   --msdf-atlas-gen PATH  defaults to msdf-atlas-gen on PATH
#   --pxrange PIXELS       defaults to 24
#   --width PIXELS, --height PIXELS   default to 2048
#
# Requires msdf-atlas-gen (brew install msdf-atlas-gen, or built from
# https://github.com/Chlumsky/msdf-atlas-gen) and cwebp (brew install webp,
# apt install webp). The fonts are not kept in the repository: ../README.md
# names the ones the committed atlases were made from.
set -euo pipefail

fail() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

here="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
font=""
thin_font=""
charset="$here/charsets/labels-basic.txt"
output_dir="$(cd "$here/.." && pwd -P)"
generator="msdf-atlas-gen"
pxrange=24
width=2048
height=2048

while [[ $# -gt 0 ]]; do
  [[ $# -ge 2 ]] || fail "$1 needs a value"
  case "$1" in
    --font) font="$2" ;;
    --thin-font) thin_font="$2" ;;
    --charset) charset="$2" ;;
    --output-dir) output_dir="$2" ;;
    --msdf-atlas-gen) generator="$2" ;;
    --pxrange) pxrange="$2" ;;
    --width) width="$2" ;;
    --height) height="$2" ;;
    *) fail "unknown option: $1" ;;
  esac
  shift 2
done

[[ -f "$font" ]] || fail "--font names no file: '$font'"
[[ -f "$thin_font" ]] || fail "--thin-font names no file: '$thin_font'"
[[ -f "$charset" ]] || fail "no charset: $charset"
[[ -d "$output_dir" ]] || fail "no output directory: $output_dir"
for value in "$pxrange" "$width" "$height"; do
  [[ "$value" =~ ^[1-9][0-9]*$ ]] || fail "not a positive integer: $value"
done
command -v "$generator" >/dev/null || fail "msdf-atlas-gen not found; pass --msdf-atlas-gen"
command -v cwebp >/dev/null || fail "cwebp not found"

work="$(mktemp -d)"
trap 'rm -rf -- "$work"' EXIT

# The charset may carry comments; msdf-atlas-gen takes it without them.
sed -E 's/[[:space:]]*#.*$//' "$charset" | awk 'NF { print }' >"$work/charset.txt"
[[ -s "$work/charset.txt" ]] || fail "the charset is empty without its comments: $charset"

bake() {
  local font="$1" name="$2"
  "$generator" -font "$font" -charset "$work/charset.txt" -type mtsdf -format png -size 64 \
    -pxrange "$pxrange" -dimensions "$width" "$height" -yorigin bottom \
    -imageout "$work/$name.png" -json "$work/$name.json"
  # -exact keeps the colour under a clear alpha: every channel is a distance.
  cwebp -quiet -lossless -exact -z 9 "$work/$name.png" -o "$work/$name.webp"
  cp "$work/$name.json" "$work/$name.webp" "$output_dir/"
}

bake "$font" atlas
bake "$thin_font" atlas_thin

for file in atlas.json atlas.webp atlas_thin.json atlas_thin.webp; do
  printf '%s  %s bytes  %s\n' "$file" "$(wc -c <"$output_dir/$file" | tr -d ' ')" "$(shasum -a 256 "$output_dir/$file" | cut -d' ' -f1)"
done
printf 'The digests of the decoded pixels: cargo test -p map-assets prints them when they differ from the README.\n'
