#!/usr/bin/env bash
# Regenerates scripts/dmg/background.png and background@2x.png (Retina) from background.svg.
# Needs Google Chrome.
set -euo pipefail

dir="$(cd "$(dirname "$0")" && pwd)"
chrome="${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}"

# Both made in a temp folder first: a failed run leaves the committed pair as it was.
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
for name in background.png background@2x.png; do
  scale=1; [ "$name" = background@2x.png ] && scale=2
  out="$tmp/$name"
  "$chrome" --headless=new --hide-scrollbars --window-size=640,480 --force-device-scale-factor="$scale" \
    --screenshot="$out" "file://$dir/background.svg" 2>/dev/null || true
  # Chrome can exit non-zero after writing the file (slow teardown), so check the file instead.
  [ -s "$out" ] || { echo "No screenshot from $chrome (set CHROME to another path)" >&2; exit 1; }
done
mv "$tmp/background.png" "$tmp/background@2x.png" "$dir/"
ls "$dir"/background*.png
