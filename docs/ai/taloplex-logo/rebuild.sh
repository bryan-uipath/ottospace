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
# The app's two get ids of their own: a page can hold them beside another drawing.
def app(svg):
    svg = re.sub(r'\bid="', 'id="tp-', svg).replace('url(#', 'url(#tp-').replace('href="#', 'href="#tp-')
    return svg.replace('fill="none">', 'fill="none"><!-- Drawn by docs/ai/taloplex-logo/rebuild.sh. -->', 1)
A = '../../../crates/ottospace/assets/'
for f, svg in ((A + 'icon', app(o['main'])), (A + 'icon-small', app(o['small'])), ('taloplex-night', o['night']), ('mono', o['mono'])): open(f + '.svg', 'w').write(svg)
P
python3 word.py
../../../scripts/icon.sh
