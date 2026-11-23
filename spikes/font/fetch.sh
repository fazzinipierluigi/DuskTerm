#!/bin/sh
# Fetches JetBrains Mono Nerd Font v3.5.1 by pinned URL and SHA-256. Fonts are not committed.
set -eu
URL=https://github.com/ryanoasis/nerd-fonts/releases/download/v3.5.1/JetBrainsMono.tar.xz
SHA=04d5e8f903693f9dd13e16f867e994834e681eb3c72c0d337a770dcda09010cf
DIR=$(dirname "$0")/assets
mkdir -p "$DIR"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
curl -fsSL -o "$TMP/font.tar.xz" "$URL"
echo "$SHA  $TMP/font.tar.xz" | sha256sum -c - >/dev/null
tar -xJf "$TMP/font.tar.xz" -C "$TMP" --no-same-owner
for style in Regular Bold Italic BoldItalic; do
  cp "$TMP/JetBrainsMonoNerdFontMono-$style.ttf" "$DIR/$style.ttf"
  zstd -19 -q -f "$DIR/$style.ttf" -o "$DIR/$style.ttf.zst"
done
cp "$TMP/OFL.txt" "$DIR/OFL.txt"
