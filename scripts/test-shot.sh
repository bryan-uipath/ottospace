#!/usr/bin/env bash
# Tests scripts/shot against a debug build: one tiny scenario, its picture, and the compare path
# with the same build on both sides. Needs a screen that draws (not locked) and Screen Recording
# for the terminal: run it locally.
#   scripts/test-shot.sh [path/to/ottospace]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
shot="$root/scripts/shot"
image() { /usr/bin/osascript -l JavaScript "$root/scripts/shots/image.js" "$@"; }

# Short: the instance's socket lives under it (macOS caps a socket path near 104 bytes).
work="$(mktemp -d /tmp/ts.XXXX)"
trap 'rm -rf "$work"' EXIT

bin="${1:-}"
if [ -z "$bin" ]; then
  "$root/scripts/web-bundle" --cef
  cargo build -q --locked -p ottospace --bin ottospace --manifest-path "$root/Cargo.toml"
  bin="$(cargo metadata --format-version 1 --no-deps --manifest-path "$root/Cargo.toml" |
    /usr/bin/python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/debug/ottospace"
fi

# A made-up home, never the user's: scripts/shot reads the flags in its .ottospace/settings.json.
export HOME="$work/home"
unset OTTOSPACE_HOME OTTOSPACE_FEATURES
mkdir -p "$HOME"
# Its own TMPDIR: other shot runs' folders in the shared one are not ours to count.
export TMPDIR="$work/tmp"
mkdir -p "$TMPDIR"

passed=0
failed=0
out=""
status=0
ok() {
  passed=$((passed + 1))
  echo "ok    $1"
}
fail() {
  failed=$((failed + 1))
  echo "FAIL  $1"
  if [ -n "$out" ]; then printf '%s\n' "$out" | sed 's/^/      | /'; fi
}
check() {
  local name="$1"
  shift
  if "$@" >/dev/null 2>&1; then ok "$name"; else fail "$name"; fi
}
run() {
  status=0
  out="$("$@" 2>&1)" || status=$?
}
says() { printf '%s' "$out" | grep -qF -- "$1"; }
# field <png> <key>: a number from image.js stats.
field() { image stats "$1" | /usr/bin/python3 -c "import json,sys; print(json.load(sys.stdin)['$2'])"; }
# The instances' own folders: none may be left.
leftovers() { find "$TMPDIR" -maxdepth 1 -name 'ottospace-shot-*' | wc -l | tr -d ' '; }

echo "# key captions (pure: no instance)"
# py <expr>: the value of a Python expression over scripts/shot's functions.
py() {
  /usr/bin/python3 -c 'import importlib.machinery as m, sys
s = m.SourceFileLoader("shot", sys.argv[1]).load_module()
print(eval(sys.argv[2], vars(s)))' "$shot" "$1"
}
is() { [ "$(py "$1")" = "$2" ] || { out="$(py "$1") != $2"; return 1; }; }
check "⇧⌘↓: modifiers in macOS order" is 'key_glyph("cmd-shift-down")' "⇧⌘↓"
check "⌥→, PgDn, ⎋, ↩" is '" ".join(map(key_glyph, ["alt-right", "pagedown", "escape", "enter"]))' "⌥→ PgDn ⎋ ↩"
check "a letter as typed, ⌘ a capital" is '[key_glyph("g"), key_glyph("G"), key_glyph("cmd-s")]' "['g', 'G', '⌘S']"
check "three of a key in one request: ×3" is 'run_text(key_runs("down down down"))' "↓ ×3"
check "two: both" is 'run_text(key_runs("down down"))' "↓ ↓"
check "letters in one request: as typed (gg)" is 'run_text(key_runs("g g"))' "gg"
check "text typed in one request: as typed" is 'run_text(key_runs("h i space t"))' "hi t"
check "quick repeats are one caption, its stop after the last" \
  is 'captions([(100, "down"), (300, "down"), (600, "down")], 5000)' "[(100, 1300, '↓ ×3', True)]"
check "a slow repeat is a new caption" \
  is '[c[2] for c in captions([(100, "down"), (900, "down")], 5000)]' "['↓', '↓']"
check "the next key cuts a caption, unfaded" \
  is 'captions([(100, "cmd-down"), (400, "cmd-up")], 5000)' "[(100, 400, '⌘↓', False), (400, 1100, '⌘↑', True)]"
check "typed text and a named key: each its own run" is 'run_text(key_runs("g o space o n enter"))' "go on  ↩"
check "a long caption keeps its end, 32 long" is '(lambda t: len(t) == 32 and t[0] == "…" and t.endswith("ghij"))(run_text(key_runs(" ".join("abcdefghij" * 5))))' "True"
check "a key cut 10 ms after still shows a frame" is 'captions([(100, "down"), (110, "up")], 5000)[0][1] - 100 >= 1000 / FPS' "True"
check "the recording's end cuts the last" is 'captions([(100, "G")], 500)' "[(100, 500, 'G', True)]"
pill() { image pill "⇧⌘↓ ×3" "$work/pill.png" 26 >/dev/null && [ "$(field "$work/pill.png" w)" -gt 60 ]; }
check "a pill is drawn" pill

echo "# one scenario"
run "$shot" first-run --bin "$bin" --out "$work/out"
png="$work/out/first-run/empty.png"
check "it runs" [ "$status" = 0 ]
check "the picture is written" [ -s "$png" ]
check "more than one colour" [ "$(field "$png" colors)" -gt 1 ]
check "nothing see-through: the whole window drew" [ "$(field "$png" clear)" -le 128 ]
check "its temp folder is gone" [ "$(leftovers)" = 0 ]
check "no settings: no flags, said" says "flags: none of yours ($HOME/.ottospace/settings.json missing or unreadable)"

echo "# the user's flags"
mkdir -p "$HOME/.ottospace"
cat >"$HOME/.ottospace/settings.json" <<'EOF'
{"theme": "made-up", "features": {"whisper": true, "change_dots": false, "side_questions": false, "no_such_flag": true, "marks": true, "apps_section": true}}
EOF
run "$shot" first-run --bin "$bin" --out "$work/flags"
check "it runs" [ "$status" = 0 ]
check "read from the settings" says "flags: from your settings"
check "one the build lacks, left out; retired and orphaned ones (marks, apps_section), quietly" \
  sh -c 'printf "%s\n" "$1" | grep -qx "flags not in this tree, left out: no_such_flag"' _ "$out"
check "true ones on; false and unset ones off" says "  flags: whisper"
check "nothing else of the settings copied" sh -c '! printf "%s" "$1" | grep -q made-up' _ "$out"
run "$shot" city-changes-zoom --bin "$bin" --out "$work/flags"
check "a scenario's env flag on top of them, even one set false" says "  flags: change_dots, whisper"
check "and it runs with both" [ "$status" = 0 ]
run "$shot" btw --bin "$bin" --out "$work/flags"
check "a scenario's settings flag on top of them, even one set false" says "  flags: side_questions, whisper"
check "and it runs" [ "$status" = 0 ]
run env OTTOSPACE_FEATURES=whisper "$shot" first-run --bin "$bin" --out "$work/flags"
check "OTTOSPACE_FEATURES wins" says "flags: from OTTOSPACE_FEATURES"
check "the instance's flags, its alone" says "  flags: whisper"
run env OTTOSPACE_FEATURES=whisper,side_rail "$shot" changes --bin "$bin" --out "$work/flags"
check "one a scenario turns off is off" says "  flags: whisper"
run "$shot" first-run --no-my-flags --bin "$bin" --out "$work/flags"
check "--no-my-flags: none" says "flags: none of yours (--no-my-flags)"
check "the instance's flags: none" says "  flags: none"
run "$shot" btw --no-my-flags --bin "$bin" --out "$work/flags"
check "--no-my-flags: the scenario's own flags kept" says "  flags: side_questions"
echo '{"features": ' >"$HOME/.ottospace/settings.json"
run "$shot" first-run --bin "$bin" --out "$work/flags"
check "unreadable settings: runs" [ "$status" = 0 ]
check "unreadable settings: no flags, said" says "missing or unreadable"
check "no temp folder left" [ "$(leftovers)" = 0 ]
rm -rf "$HOME/.ottospace"

echo "# compare, the same build on both sides"
run "$shot" --compare HEAD first-run --bin-before "$bin" --bin-after "$bin" --out "$work/cmp"
check "it runs" [ "$status" = 0 ]
before="$work/cmp/before/first-run/empty.png"
after="$work/cmp/after/first-run/empty.png"
check "before and after are written" test -s "$before" -a -s "$after"
check "the same size" [ "$(field "$before" w)x$(field "$before" h)" = "$(field "$after" w)x$(field "$after" h)" ]
check "one side-by-side" [ -s "$work/cmp/compare/first-run-empty.png" ]
check "a snippet for the body" says "![first-run/empty](<url of compare/first-run-empty.png>)"
check "no temp folder left" [ "$(leftovers)" = 0 ]

echo "# refusals"
run "$shot" no-such-scenario --bin "$bin" --out "$work/none"
check "an unknown scenario fails, naming the others" says "no scenario no-such-scenario"
check "and leaves nothing" [ "$(leftovers)" = 0 ]
run "$shot" first-run --fps 60 --bin "$bin" --out "$work/none"
check "--fps without --record is refused" says "--fps: with --record, 1 to 120"
run "$shot" first-run --record --fps 0 --bin "$bin" --out "$work/none"
check "--fps out of range is refused" says "--fps: with --record, 1 to 120"
run "$shot" first-run --no-keys --bin "$bin" --out "$work/none"
check "--no-keys without --record is refused" says "--no-keys: with --record"

echo
echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
