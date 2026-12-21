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
{"theme": "made-up", "features": {"whisper": true, "pane_tabs": false, "no_such_flag": true, "marks": true, "apps_section": true}}
EOF
run "$shot" first-run --bin "$bin" --out "$work/flags"
check "it runs" [ "$status" = 0 ]
check "read from the settings" says "flags: from your settings"
check "one the build lacks, left out; retired and orphaned ones (marks, apps_section), quietly" \
  sh -c 'printf "%s\n" "$1" | grep -qx "flags not in this tree, left out: no_such_flag"' _ "$out"
check "true ones on; false and unset ones off" says "  flags: whisper"
check "nothing else of the settings copied" sh -c '! printf "%s" "$1" | grep -q made-up' _ "$out"
run "$shot" rail-tools --bin "$bin" --out "$work/flags"
check "a scenario's env flag on top of them, even one set false" says "  flags: pane_tabs, whisper"
check "and it runs with both" [ "$status" = 0 ]
run "$shot" pane-tabs --bin "$bin" --out "$work/flags"
check "a scenario's settings flag on top of them, even one set false" says "  flags: pane_tabs, whisper"
check "and it runs" [ "$status" = 0 ]
run env OTTOSPACE_FEATURES=whisper "$shot" first-run --bin "$bin" --out "$work/flags"
check "OTTOSPACE_FEATURES wins" says "flags: from OTTOSPACE_FEATURES"
check "the instance's flags, its alone" says "  flags: whisper"
run "$shot" first-run --no-my-flags --bin "$bin" --out "$work/flags"
check "--no-my-flags: none" says "flags: none of yours (--no-my-flags)"
check "the instance's flags: none" says "  flags: none"
run "$shot" pane-tabs --no-my-flags --bin "$bin" --out "$work/flags"
check "--no-my-flags: the scenario's own flags kept" says "  flags: pane_tabs"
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

echo
echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
