#!/usr/bin/env bash
# Tests scripts/e2e-for's selection: fixture changes in a temp git repo holding this e2e.rs, and the
# table against the tests that exist; and --run's slot with a stand-in cargo. No build, no screen,
# no network: git and python3 only.
#   scripts/test-e2e-for.sh
set -euo pipefail
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1

root="$(cd "$(dirname "$0")/.." && pwd)"
for_="$root/scripts/e2e-for"

work="$(mktemp -d)"
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$work"' EXIT

# --run's slot, screen and other runs are the test's own, never the machine's. cargo is a stand-in
# that logs each build and run.
export E2E_FOR_LOCK_DIR="$work/slot" E2E_FOR_POLL=0.2 E2E_FOR_LOCKED="$work/locked"
export E2E_FOR_RUNNING="e2e-for-fake-run-$$" FAKE_LOG="$work/cargo.log"
mkdir -p "$work/bin"
cat >"$work/bin/cargo" <<'EOF'
#!/bin/sh
case "$*" in
  "nextest --version") exit 0 ;;
  *--no-run*) echo "build ${FAKE_NAME:-run}" >>"$FAKE_LOG"; exit 0 ;;
esac
echo "start ${FAKE_NAME:-run} $*" >>"$FAKE_LOG"
# Held until the test lets it end.
if [ -n "${FAKE_UNTIL:-}" ]; then while [ ! -e "$FAKE_UNTIL" ]; do sleep 0.1; done; fi
echo "end ${FAKE_NAME:-run}" >>"$FAKE_LOG"
echo "     Summary [   0.100s] 5 tests run: 5 passed, 0 skipped"
EOF
chmod +x "$work/bin/cargo"
export PATH="$work/bin:$PATH"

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
  out="$(cd "$repo" && "$@" 2>&1)" || status=$?
}
# Never `printf | grep -q`: grep ends at its match, and under load printf then fails (pipefail).
says() { grep -qF -- "$1" <<<"$out"; }
# picks <test>: the test is listed (a line of its own, two spaces in).
picks() { grep -qx "  $1" <<<"$out"; }
# A change on a branch off the fixture's main, then back to main for the next case.
change() {
  git -C "$repo" checkout -q -b "case-$1" main
  shift
  "$@"
  git -C "$repo" add -A
  git -C "$repo" commit -qm case
}
edit() { /usr/bin/python3 -I -c 'import sys; p,a,b=sys.argv[1:]; s=open(p).read(); assert a in s, a; open(p,"w").write(s.replace(a,b,1))' "$@"; }

repo="$work/repo"
mkdir -p "$repo/crates/ottospace/tests" "$repo/crates/ottospace/src" "$repo/docs"
cp "$root/crates/ottospace/tests/e2e.rs" "$repo/crates/ottospace/tests/e2e.rs"
for f in calendar.rs terminal.rs; do echo "// $f" >"$repo/crates/ottospace/src/$f"; done
echo "# docs" >"$repo/docs/zz-notes.md"
# The app's build, a stand-in too: logged beside cargo's.
mkdir -p "$repo/scripts"
printf '#!/bin/sh\necho "bundle ${FAKE_NAME:-run}" >>"$FAKE_LOG"\n' >"$repo/scripts/web-bundle"
chmod +x "$repo/scripts/web-bundle"
git -C "$repo" init -q -b main
git -C "$repo" -c user.name=t -c user.email=t@t add -A
git -C "$repo" -c user.name=t -c user.email=t@t commit -qm base
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t
e2e="$repo/crates/ottospace/tests/e2e.rs"

echo "# the table"
out="$(cd "$root" && "$for_" --check 2>&1)" && status=0 || status=$?
check "matches this repository's tests and source files" [ "$status" = 0 ]
run "$for_" --check
check "and the fixture's" [ "$status" = 0 ]

echo "# docs only: no test"
change docs sh -c "echo more >>'$repo/docs/zz-notes.md'"
run "$for_" main
check "exits 0" [ "$status" = 0 ]
check "lists no test" [ "$(printf '%s\n' "$out" | grep -cE '^  [a-z_]+$')" = 0 ]
check "says none is affected" says "no e2e test is affected"
run "$for_" main --run
check "--run runs none: exits 0" [ "$status" = 0 ]
check "--run: the summary says so" says "## e2e-for summary"

echo "# docs and a source file: the smoke set too"
git -C "$repo" checkout -q main
change docs-and-area sh -c "echo more >>'$repo/docs/zz-notes.md'; echo '// more' >>'$repo/crates/ottospace/src/calendar.rs'"
run "$for_" main
check "the smoke set" picks splits_are_drawn_where_the_layout_says
check "says why" says "smoke"
check "and the area's" picks the_calendar_says_it_loads_what_failed_and_tries_again

echo "# built, though no test reads it: the smoke set"
for f in crates/ottospace-mac/swift/listen/zz.swift docs/reference.md; do
  git -C "$repo" checkout -q main
  change "built-${f//\//-}" sh -c "mkdir -p '$repo/$(dirname "$f")'; echo x >>'$repo/$f'"
  run "$for_" main
  check "$f: the smoke set" picks splits_are_drawn_where_the_layout_says
done
git -C "$repo" checkout -q main
run "$for_" main --head main
check "no change: the smoke set" picks splits_are_drawn_where_the_layout_says

echo "# a test changed in e2e.rs"
git -C "$repo" checkout -q main
change test edit "$e2e" 'fn terminal_runs_a_typed_command() {' $'fn terminal_runs_a_typed_command() {\n    let _ = 1;'
run "$for_" main
check "picks it" picks terminal_runs_a_typed_command
check "because it changed" says "changed in e2e.rs"
check "not the calendar's" sh -c "! printf '%s' \"\$1\" | grep -q calendar" _ "$out"

echo "# a helper changed in e2e.rs: the tests that name it"
git -C "$repo" checkout -q main
change helper edit "$e2e" 'fn transcript_header(name: &str' $'// more\nfn transcript_header(name: &str'
run "$for_" main
check "a test that uses it" picks a_transcript_with_no_meeting_on_has_no_calendar_block
check "says so" says "uses transcript_header, changed in e2e.rs"

check "not one that does not" sh -c "! printf '%s' \"\$1\" | grep -q '^  the_calendar_says'" _ "$out"

echo "# a helper whose signature wraps"
git -C "$repo" checkout -q main
change wrapped edit "$e2e" '    let (bin, repos, record, dir) = (root.join("bin")' $'    let _ = 1;\n    let (bin, repos, record, dir) = (root.join("bin")'
run "$for_" main
check "a test that uses it" picks tool_rows_show_what_ran_and_the_clis_other_words_are_rows
check "says so" says "uses native_setup, changed in e2e.rs"

echo "# a file a test names: that test, whatever its row"
git -C "$repo" checkout -q main
mkdir -p "$repo/crates/ottospace/skill"
change named sh -c "echo '# guide' >'$repo/crates/ottospace/skill/guide.md'"
run "$for_" main
check "picks it" picks no_feed_no_timeline
check "says why" says "names guide.md"

echo "# the harness, or a helper it uses, changed: the full suite"
git -C "$repo" checkout -q main
change harness edit "$e2e" '    fn launch(name: &str) -> Self {' $'    fn launch(name: &str) -> Self {\n        let _ = 1;'
run "$for_" main
check "exits 0" [ "$status" = 0 ]
check "says it reaches every test" says "(Otto, not a test) reaches every test"
check "prints the full suite" says "cargo nextest run -p ottospace --test e2e --run-ignored only --profile e2e"
check "lists no test" [ "$(printf '%s\n' "$out" | grep -cE '^  [a-z_]+$')" = 0 ]
run "$for_" main --smoke
check "--smoke: the smoke set, not the full suite" picks splits_are_drawn_where_the_layout_says
check "--smoke: no full suite" sh -c "! printf '%s' \"\$1\" | grep -q 'full suite'" _ "$out"
git -C "$repo" checkout -q case-docs-and-area
run "$for_" main --smoke
check "--smoke: not the area's" sh -c "! printf '%s' \"\$1\" | grep -q '^  the_calendar_says'" _ "$out"
git -C "$repo" checkout -q case-docs
run "$for_" main --smoke
check "--smoke, docs alone: no test" says "no e2e test is affected"
run "$for_" --main
check "--main, docs alone: main's set all the same" picks tasks_are_kept_between_runs
check "--main: smoke" picks splits_are_drawn_where_the_layout_says
check "--main: broad" picks focus_and_close_follow_the_layout
check "--main: not the rest" sh -c "! printf '%s' \"\$1\" | grep -q '^  the_calendar_says'" _ "$out"
run "$for_" --main main
check "--main <base>, docs alone: no more" says "and 0 of 0 affected"
run "$for_" --main no-such-commit
check "--main, no such base: its set alone" picks tasks_are_kept_between_runs
check "--main, no such base: exits 0" [ "$status" = 0 ]
git -C "$repo" checkout -q case-docs-and-area
run "$for_" --main main
check "--main <base>: the area's too" picks the_calendar_says_it_loads_what_failed_and_tries_again
# Past runs: one test failed every try, an affected one flaked, a broken Mac failed nine; one is slow.
mkdir -p "$work/past/1" "$work/past/2"
{ echo '<testsuites><testsuite name="e2e">'
  echo '<testcase name="cmd_k_clears_a_terminal_and_its_history" time="1"><failure/></testcase>'
  echo '<testcase name="the_calendar_says_it_loads_what_failed_and_tries_again" time="1"><flakyFailure/></testcase>'
  echo '<testcase name="the_calendar_band_keeps_its_room_while_it_loads_fails_and_reads" time="9999"/>'
  echo '</testsuite></testsuites>'; } >"$work/past/1/junit.xml"
{ echo '<testsuites><testsuite name="e2e">'
  for n in no_feed_no_timeline page_down_retargets_jump rapid_file_end_reversals same_goal_restores_follow 1 2 3 4 5; do echo "<testcase name=\"$n\"><failure/></testcase>"; done
  echo '</testsuite></testsuites>'; } >"$work/past/2/junit.xml"
run "$for_" --main main --history "$work/past"
check "--history: what failed every try" picks cmd_k_clears_a_terminal_and_its_history
check "--history: says why" says "failed lately"
check "--history: not an affected test that flaked" sh -c "! printf '%s' \"\$1\" | grep -q '^  the_calendar_says'" _ "$out"
check "--history: a test past the time is left to the nightly run" says "left to the nightly run: the_calendar_band_keeps"
check "--history: nothing of a broken Mac's" sh -c "! printf '%s' \"\$1\" | grep -q '^  page_down_retargets_jump'" _ "$out"
mkdir "$work/past/3"
echo "<half" >"$work/past/2/junit.xml"
echo '<?xml version="1.0" encoding="none-such"?><testsuites/>' >"$work/past/3/junit.xml"
run "$for_" --main main --history "$work/past"
check "--history, two unreadable: exits 0" [ "$status" = 0 ]
check "--history, two unreadable: the first's failure all the same" picks cmd_k_clears_a_terminal_and_its_history
git -C "$repo" checkout -q case-harness
run "$for_" --main main
check "--main <base>, every test reached: never the full suite" sh -c "! printf '%s' \"\$1\" | grep -q 'the full suite'" _ "$out"
git -C "$repo" checkout -q main
change harness-helper edit "$e2e" 'fn rect(value: &Value) -> [f64; 4] {' $'fn rect(value: &Value) -> [f64; 4] {\n    let _ = 1;'
run "$for_" main
check "a helper the harness uses: every test" says "(rect, not a test) reaches every test"

echo "# a source file, by area"
git -C "$repo" checkout -q main
change area sh -c "echo '// more' >>'$repo/crates/ottospace/src/calendar.rs'"
run "$for_" main
check "a calendar test" picks the_calendar_says_it_loads_what_failed_and_tries_again
check "says which path and what matched" says 'crates/ottospace/src/calendar.rs ("calendar")'
check "not a transcript's own" sh -c "! printf '%s' \"\$1\" | grep -q '^  a_transcript_starts'" _ "$out"

echo "# a fixture with a row of its own: that row, not the full suite"
git -C "$repo" checkout -q main
mkdir -p "$repo/crates/ottospace/tests/fixtures"
change fixture sh -c "echo '[]' >'$repo/crates/ottospace/tests/fixtures/mcp-tools.json'"
run "$for_" main
check "picks its row's test" picks the_mcp_server_answers_a_tasks_agent_on_the_sockets_terms
check "not the full suite" sh -c "! printf '%s' \"\$1\" | grep -q 'full suite'" _ "$out"
git -C "$repo" checkout -q main
change fixture-other sh -c "mkdir -p '$repo/crates/ottospace/tests/fixtures'; echo x >'$repo/crates/ottospace/tests/fixtures/zz-other.txt'"
run "$for_" main
check "another fixture: the full suite" says "fixtures/zz-other.txt reaches every test"

echo "# ottospace-mac, by module"
git -C "$repo" checkout -q main
mkdir -p "$repo/crates/ottospace-mac/src"
change mac-speech sh -c "echo '//' >'$repo/crates/ottospace-mac/src/speech.rs'"
run "$for_" main
check "speech: a transcript's test" picks a_transcript_starts_pauses_and_stops_by_the_users_hand_alone
check "not the full suite" sh -c "! printf '%s' \"\$1\" | grep -q 'full suite'" _ "$out"
for f in window.rs zz_new.rs; do
  git -C "$repo" checkout -q main
  change "mac-$f" sh -c "mkdir -p '$repo/crates/ottospace-mac/src'; echo '//' >'$repo/crates/ottospace-mac/src/$f'"
  run "$for_" main
  check "$f: the full suite" says "crates/ottospace-mac/src/$f reaches every test"
done

echo "# the app every test runs"
git -C "$repo" checkout -q main
change web-bundle sh -c "echo '# made up' >>'$repo/scripts/web-bundle'"
run "$for_" main
check "scripts/web-bundle reaches every test" says "scripts/web-bundle reaches every test"

echo "# a file the table does not know"
git -C "$repo" checkout -q main
change unknown sh -c "echo '//' >'$repo/crates/ottospace/src/zz_new_thing.rs'"
run "$for_" main
check "exits 0" [ "$status" = 0 ]
check "says so" says "the table does not know crates/ottospace/src/zz_new_thing.rs"
check "prints the full suite" says "run the full suite instead"
run "$for_" main --ci-size
check "--ci-size names the window" says "OTTOSPACE_E2E_WINDOW=1024x674 cargo nextest run"

echo "# the working tree, untracked files too"
git -C "$repo" checkout -q main
mkdir -p "$repo/crates/ottospace-core/src"
echo '//' >"$repo/crates/ottospace-core/src/vim.rs"
run "$for_" main
check "an untracked file counts" picks capture_and_wait_read_one_pane
check "against the working tree" says "to the working tree"
rm "$repo/crates/ottospace-core/src/vim.rs"

echo "# a path with a space"
git -C "$repo" checkout -q main
echo x >"$repo/docs/my notes.md"
run "$for_" main
check "is one path, docs: no test" says "no test reads the 1 changed paths"
rm "$repo/docs/my notes.md"

echo "# --head"
run "$for_" main --head case-area
check "the diff to that revision" picks the_calendar_says_it_loads_what_failed_and_tries_again
run "$for_" main --head case-area --run
check "--run with --head is refused" [ "$status" = 2 ]
run "$for_" --head
check "--head with no revision is a usage error" [ "$status" = 2 ]

echo "# an include_str! of a file outside crates/ that BUILT does not name"
git -C "$repo" checkout -q main
echo 'const X: &str = include_str!("../../../docs/zz-notes.md");' >"$repo/crates/ottospace/src/terminal.rs"
run "$for_" --check
check "fails" [ "$status" = 1 ]
check "names it" says "includes docs/zz-notes.md, not in BUILT"
git -C "$repo" checkout -q -- crates/ottospace/src/terminal.rs

# --run in the background: bg <name> <out> <dir> <e2e-for args>, its exit in <out>.rc.
bg() {
  local name="$1" o="$2" dir="$3"
  shift 3
  (cd "$dir" && FAKE_NAME="$name" "$for_" "$@" >"$o" 2>&1; echo $? >"$o.rc") &
}
# Waits up to 30 s for a line in cargo's log, or (said <file> <text>) in a run's output.
said() { for _ in $(seq 300); do grep -q "$2" "$1" 2>/dev/null && return 0; sleep 0.1; done; return 1; }
logged() { said "$FAKE_LOG" "$1"; }
# before <a> <b>: a's line comes before b's in cargo's log.
before() { [ "$(grep -n "$1" "$FAKE_LOG" | head -1 | cut -d: -f1)" -lt "$(grep -n "$2" "$FAKE_LOG" | head -1 | cut -d: -f1)" ]; }
fresh() {
  : >"$FAKE_LOG"
  rm -f "$work/go"
}

echo "# --run, the slot free"
# A built doc: the smoke set (docs alone would pick none, and run nothing).
git -C "$repo" checkout -q case-built-docs-reference.md
fresh
run "$for_" main --run --ci-size
check "exits 0" [ "$status" = 0 ]
check "builds the app before the tests" before "^bundle" "^build"
check "builds, then runs the picked tests" before "^build" "^start run .*-E test(="
check "the summary" says "5 tests picked against main"
check "--wait needs --run" sh -c "cd '$repo' && ! '$for_' main --wait"

echo "# --main --run"
fresh
run "$for_" --main --run
check "exits 0" [ "$status" = 0 ]
check "runs main's set" sh -c "grep '^start run' '$FAKE_LOG' | grep -q 'test(=tasks_are_kept_between_runs)'"
check "its summary" says "main's set ("

echo "# --run, every test reached: the full suite, itself"
git -C "$repo" checkout -q case-unknown
fresh
run "$for_" main --run
check "exits 0" [ "$status" = 0 ]
check "runs it" sh -c "grep -q '^start run' '$FAKE_LOG' && ! grep -q -- '-E' '$FAKE_LOG'"
check "says so" says "the full suite ("

echo "# another e2e-for holds the slot"
git -C "$repo" checkout -q case-built-docs-reference.md
fresh
FAKE_UNTIL="$work/go" bg a "$work/a.out" "$repo" main --run
logged "^start a"
run "$for_" main --run
check "without --wait: exits 2" [ "$status" = 2 ]
check "says what holds it" says "another e2e run is on, one at a time (5 tests, pid"
check "and builds nothing" sh -c "! grep -q '^build run' '$FAKE_LOG'"
bg b "$work/b.out" "$repo" main --run --wait
said "$work/b.out" "waiting:"
touch "$work/go"
wait
check "--wait: exits 0" [ "$(cat "$work/b.out.rc")" = 0 ]
check "after the holder ends" before "^end a" "^start b"
check "says it waits, once" [ "$(grep -c 'waiting:' "$work/b.out")" = 1 ]

echo "# waiters: the smallest selection first, unless one has waited too long"
git -C "$repo" worktree add -q "$work/repo2" case-unknown
for age in "" 0; do
  fresh
  E2E_FOR_AGE=$age FAKE_UNTIL="$work/go" bg a "$work/a.out" "$repo" main --run
  logged "^start a"
  E2E_FOR_AGE=$age bg big "$work/big.out" "$work/repo2" main --run --wait
  said "$work/big.out" "waiting:"
  E2E_FOR_AGE=$age bg small "$work/small.out" "$repo" main --run --wait
  said "$work/small.out" "waiting:"
  # The later in line has seen its place before the holder ends.
  if [ -z "$age" ]; then said "$work/big.out" "(2 of 2 in line)"; else said "$work/small.out" "(2 of 2 in line)"; fi
  touch "$work/go"
  wait
  out="$(cat "$work/big.out" "$work/small.out")"
  check "both ran (age ${age:-default})" [ "$(cat "$work/big.out.rc")$(cat "$work/small.out.rc")" = 00 ]
  if [ -z "$age" ]; then
    check "the 5 tests before the full suite, which came first" before "^start small" "^start big"
    check "each says its place" sh -c "grep -q '(1 of 2 in line)' '$work/small.out' && grep -q '(2 of 2 in line)' '$work/big.out'"
  else
    check "past the age: by arrival" before "^start big" "^start small"
  fi
done

echo "# a holder that died, a ticket whose waiter died"
fresh
mkdir -p "$E2E_FOR_LOCK_DIR/queue"
/usr/bin/python3 -I -c 'import fcntl, os, sys, time
fd = os.open(sys.argv[1], os.O_RDWR | os.O_CREAT)
fcntl.flock(fd, fcntl.LOCK_EX)
os.ftruncate(fd, 0)
open(sys.argv[2], "w").write("held")
time.sleep(60)' "$E2E_FOR_LOCK_DIR/lock" "$work/held" &
holder=$!
said "$work/held" held
run "$for_" main --run
check "a live holder: exits 2" [ "$status" = 2 ]
kill -9 "$holder"
wait "$holder" 2>/dev/null || true
sleep 0 &
dead=$!
wait "$dead"
echo "{\"pid\": $dead, \"tests\": 1, \"since\": 0, \"dir\": \"/gone\"}" >"$E2E_FOR_LOCK_DIR/queue/$dead"
run "$for_" main --run
check "once it died, the slot is free" [ "$status" = 0 ]
check "the dead ticket is gone" [ ! -e "$E2E_FOR_LOCK_DIR/queue/$dead" ]

echo "# an e2e run outside e2e-for"
fresh
/usr/bin/python3 -I -c 'import os, sys, time
while not os.path.exists(sys.argv[1]): time.sleep(0.1)' "$work/go" "$E2E_FOR_RUNNING" &
until pgrep -f "$E2E_FOR_RUNNING" >/dev/null; do sleep 0.1; done
run "$for_" main --run
check "without --wait: exits 2" [ "$status" = 2 ]
check "says so" says "outside e2e-for"
bg after "$work/after.out" "$repo" main --run --wait
said "$work/after.out" "waiting:"
check "--wait: has not run yet" sh -c "! grep -q '^start after' '$FAKE_LOG'"
touch "$work/go"
wait
check "--wait: runs once it ends" [ "$(cat "$work/after.out.rc")" = 0 ]

echo "# a locked screen"
fresh
touch "$work/locked"
run "$for_" main --run
check "without --wait: exits 2" [ "$status" = 2 ]
check "says so" says "the screen is locked"
bg unlocked "$work/u.out" "$repo" main --run --wait
said "$work/u.out" "waiting:"
check "--wait: has not run yet" sh -c "! grep -q '^start unlocked' '$FAKE_LOG'"
rm "$work/locked"
wait
check "runs once it unlocks" [ "$(cat "$work/u.out.rc")" = 0 ]
check "says it waits, once" [ "$(grep -c 'waiting: the screen is locked' "$work/u.out")" = 1 ]
fresh
touch "$work/locked"
bg big "$work/big.out" "$work/repo2" main --run --wait
said "$work/big.out" "waiting: the screen is locked"
bg small "$work/small.out" "$repo" main --run --wait
said "$work/big.out" "(2 of 2 in line)"
rm "$work/locked"
wait
check "a smaller selection that came meanwhile goes first" before "^start small" "^start big"
check "no ticket left" [ -z "$(ls "$E2E_FOR_LOCK_DIR/queue")" ]

echo "# a ticket pruned while its waiter slept comes back, same arrival"
fresh
FAKE_UNTIL="$work/go" bg a "$work/a.out" "$repo" main --run
logged "^start a"
bg b "$work/b.out" "$repo" main --run --wait
said "$work/b.out" "waiting:"
ticket="$(ls "$E2E_FOR_LOCK_DIR/queue")"
since="$(/usr/bin/python3 -I -c 'import json, sys; print(json.load(open(sys.argv[1]))["since"])' "$E2E_FOR_LOCK_DIR/queue/$ticket")"
rm "$E2E_FOR_LOCK_DIR/queue/$ticket"
for _ in $(seq 300); do [ -e "$E2E_FOR_LOCK_DIR/queue/$ticket" ] && break; sleep 0.1; done
check "same arrival" grep -qF "\"since\": $since" "$E2E_FOR_LOCK_DIR/queue/$ticket"
touch "$work/go"
wait

echo "# what counts as a run outside e2e-for"
runs="$(/usr/bin/python3 -I -c 'import importlib.machinery as m, importlib.util as u, sys
sys.dont_write_bytecode = True
l = m.SourceFileLoader("e", sys.argv[1]); e = u.module_from_spec(u.spec_from_loader("e", l)); l.exec_module(e)
print("\n".join(e.runs(sys.stdin.read())))' "$for_" <<'EOF'
11 /Users/a b/target/debug/deps/e2e-0123abcd --exact x
12 /Users/a/.cargo/bin/cargo-nextest nextest run -p ottospace --test e2e --profile e2e
13 /bin/zsh -c while pgrep -x cargo-nextest; do sleep 1; done; cargo-nextest nextest run --test e2e
14 /Users/a/.cargo/bin/cargo-nextest nextest run -p ottospace --test e2e --no-run
15 /tmp/fix--no-run/target/debug/deps/e2e-0123abcd
EOF
)"
check "a test binary, a path with a space too" sh -c "printf '%s\n' \"\$1\" | grep -q '^11 '" _ "$runs"
check "nextest" sh -c "printf '%s\n' \"\$1\" | grep -q '^12 '" _ "$runs"
check "a path with --no-run in it" sh -c "printf '%s\n' \"\$1\" | grep -q '^15 '" _ "$runs"
check "not a shell that names one, nor a build" [ "$(printf '%s\n' "$runs" | grep -c .)" = 3 ]

echo "# a table that names a test there is not"
mkdir -p "$work/bad"
cp "$for_" "$work/bad/e2e-for"
{ cat "$root/scripts/e2e-for.areas"; echo "smoke: no_such_test"; } >"$work/bad/e2e-for.areas"
run "$work/bad/e2e-for" --main
check "--main fails too" [ "$status" = 1 ]
check "--main names it" says "the table names no_such_test"
run "$work/bad/e2e-for" --check
check "fails" [ "$status" = 1 ]
check "names it" says "no test no_such_test"

echo
echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
