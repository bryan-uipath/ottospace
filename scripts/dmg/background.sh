#!/usr/bin/env bash
# Regenerates scripts/dmg/background.png and background@2x.png (Retina) from background.svg.
# Needs Google Chrome.
set -euo pipefail

dir="$(cd "$(dirname "$0")" && pwd)"
chrome="${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}"

for scale in 1 2; do
  out="$dir/background.png"; [ "$scale" = 2 ] && out="$dir/background@2x.png"
  rm -f "$out"
  "$chrome" --headless=new --hide-scrollbars --window-size=640,480 --force-device-scale-factor="$scale" \
    --screenshot="$out" "file://$dir/background.svg" 2>/dev/null || true
  # Chrome can exit non-zero after writing the file (slow teardown), so check the file instead.
  [ -s "$out" ] || { echo "No screenshot from $chrome (set CHROME to another path)" >&2; exit 1; }
  echo "$out"
done
