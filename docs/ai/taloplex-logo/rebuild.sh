#!/bin/bash
# Rebuilds the logo files from DEF, the settings in editor.html. Usage: rebuild.sh
set -euo pipefail
cd "$(dirname "$0")"
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
chrome() { perl -e 'alarm 40; exec @ARGV' "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --headless=new --hide-scrollbars "$@" 2>/dev/null || true; } # It can fail on exit after a good render: check the output instead.
# The editor draws the SVGs; a fresh profile has no saved edits, so it uses DEF.
python3 - "$W/p.html" <<'P'
import sys
js = """<script>document.title='SVGS '+btoa(JSON.stringify({main:svg('main'),small:svg('small'),night:svg('main',{finish:'night'}),
mono:`<svg xmlns="http://www.w3.org/2000/svg" viewBox="192 216 640 640"><path fill-rule="evenodd" d="${helmet(S.main)}${tee(S.main)}"/></svg>`}))</script></html>"""
open(sys.argv[1], 'w').write(open('editor.html').read().replace('</html>', js))
P
chrome --user-data-dir="$W/a" --dump-dom "file://$W/p.html" > "$W/dom"
python3 - "$W/dom" <<'P'
import base64, json, re, sys
o = json.loads(base64.b64decode(re.search(r'<title>SVGS ([^<]+)', open(sys.argv[1]).read())[1]))
for k, f in (('main', 'taloplex'), ('small', 'taloplex-small'), ('night', 'taloplex-night'), ('mono', 'mono')): open(f + '.svg', 'w').write(o[k])
P
python3 word.py
# 16 and 32 pixels use the small drawing.
mkdir "$W/t.iconset"
for f in taloplex taloplex-small; do chrome --user-data-dir="$W/$f" --default-background-color=00000000 --window-size=1024,1024 --screenshot="$W/$f.png" "file://$PWD/$f.svg" & done; wait
for f in taloplex taloplex-small; do [ -s "$W/$f.png" ] || { echo "no picture of $f" >&2; exit 1; }; done
for z in 16 32 128 256 512; do for x in 1 2; do
  p=$((z * x)); f=taloplex; [ $p -le 32 ] && f=taloplex-small
  n=icon_${z}x${z}; [ $x = 2 ] && n=$n@2x
  sips -z $p $p "$W/$f.png" --out "$W/t.iconset/$n.png" >/dev/null
done; done
iconutil -c icns "$W/t.iconset" -o taloplex.icns
