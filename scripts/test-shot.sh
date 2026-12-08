#!/usr/bin/env bash
# Tests scripts/shot against a debug build: one tiny scenario, its picture, and the compare path
# with the same build on both sides. Needs a screen that draws (not locked) and Screen Recording
# for the terminal: run it locally.
#   scripts/test-shot.sh [path/to/ottospace]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
shot="$root/scripts/shot"
image() { /usr/bin/osascript -l JavaScript "$root/scripts/shots/image.js" "$@"; }

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

bin="${1:-}"
if [ -z "$bin" ]; then
  cargo build -q -p ottospace --bin ottospace --manifest-path "$root/Cargo.toml"
  bin="$(cargo metadata --format-version 1 --no-deps --manifest-path "$root/Cargo.toml" |
    /usr/bin/python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/debug/ottospace"
fi

# A made-up home, never the user's: scripts/shot reads the flags in its .ottospace/settings.json.
export HOME="$work/home"
unset OTTOSPACE_HOME OTTOSPACE_FEATURES
mkdir -p "$HOME"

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
leftovers() { find "${TMPDIR:-/tmp}" -maxdepth 1 -name 'ottospace-shot-*' -newer "$work/start" | wc -l | tr -d ' '; }
touch "$work/start"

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
{"theme": "made-up", "features": {"skills": true, "ax_mode": false, "pane_tabs": false, "no_such_flag": true, "marks": true, "apps_section": true}}
EOF
run "$shot" first-run --bin "$bin" --out "$work/flags"
check "it runs" [ "$status" = 0 ]
check "read from the settings" says "flags: from your settings, and the previews it leaves unset"
check "one the build lacks, left out; retired and orphaned ones (marks, apps_section), quietly" \
  sh -c 'printf "%s\n" "$1" | grep -qx "flags not in this tree, left out: no_such_flag"' _ "$out"
check "true ones and unset previews (place_box) on; false ones, a preview too (pane_tabs), off" says "  flags: place_box, skills"
check "nothing else of the settings copied" sh -c '! printf "%s" "$1" | grep -q made-up' _ "$out"
run "$shot" routines-empty --bin "$bin" --out "$work/flags"
check "a scenario's env flag on top of them" says "  flags: place_box, routines, skills"
check "and it runs with both" [ "$status" = 0 ]
run "$shot" pane-tabs --bin "$bin" --out "$work/flags"
check "a scenario's settings flag on top of them, even one set false" says "  flags: pane_tabs, place_box, skills"
check "and it runs, with place_box on" [ "$status" = 0 ]
run env OTTOSPACE_FEATURES=routines "$shot" first-run --bin "$bin" --out "$work/flags"
check "OTTOSPACE_FEATURES wins" says "flags: from OTTOSPACE_FEATURES"
check "the instance's flags, its alone (no previews)" sh -c 'printf "%s\n" "$1" | grep -qx "  flags: routines"' _ "$out"
run "$shot" first-run --no-my-flags --bin "$bin" --out "$work/flags"
check "--no-my-flags: none" says "flags: none of yours (--no-my-flags)"
check "the instance's flags: none" says "  flags: none"
run "$shot" pane-tabs --no-my-flags --bin "$bin" --out "$work/flags"
check "--no-my-flags: the scenario's own flags kept" says "  flags: pane_tabs"
check "and pane-tabs runs without place_box" [ "$status" = 0 ]
echo '{"features": ' >"$HOME/.ottospace/settings.json"
run "$shot" first-run --bin "$bin" --out "$work/flags"
check "unreadable settings: runs" [ "$status" = 0 ]
check "unreadable settings: no flags, said" says "missing or unreadable"
echo 'null' >"$HOME/.ottospace/settings.json"
run "$shot" first-run --bin "$bin" --out "$work/flags"
check "settings not an object (as the app refuses it): no previews either" says "  flags: none"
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

echo
echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
