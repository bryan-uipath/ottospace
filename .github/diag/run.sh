#!/bin/bash
# DIAG #869 round 2: the scale fix on dev, then the same tests on a release bundle. $1: output folder.
set -u
out="$1"; mkdir -p "$out"
app="$PWD/target/web/ottospace.app"
export OTTOSPACE_E2E_WEB_BIN="$app/Contents/MacOS/ottospace" OTTOSPACE_E2E_WINDOW=1024x674
( while true; do date +%T; ps -Ao pid,pcpu,rss,comm | grep -E "ottospace|Helper|WindowServer" | grep -v grep; sleep 2; done ) > "$out/ps.txt" 2>&1 &
pspid=$!
run() { # name filter extra-env...
  local name="$1" filter="$2"; shift 2
  env "$@" OTTOSPACE_E2E_OUT="$out/e2e-$name" OTTOSPACE_CHAT_TRACE="$out/$name-trace" cargo nextest run -p ottospace --test e2e --run-ignored only \
    --profile e2e --locked --no-fail-fast --retries 0 -E "test(=$filter)" > "$out/$name.log" 2>&1
  echo "== $name"; grep -E "PASS|FAIL|frame ms|echo ms|timed out" "$out/$name.log" | sort -u | head -6
}
for p in dev release; do
  if [ $p = release ]; then
    start=$(date +%s); scripts/web-bundle --release > "$out/release-build.log" 2>&1; echo "release build $(( $(date +%s) - start )) s"
  fi
  for i in 1 2 3; do run $p-panes$i web_conversation_in_two_panes_on_show_draws_a_page_and_header_each; done
  for i in 1 2; do run $p-scroll$i a_long_transcript_scrolls_smoothly_in_the_page; done
  for i in 1 2; do run $p-echo$i the_page_composer_echoes_a_key_about_as_fast_as_the_native_field; done
  run $p-queues the_page_composer_types_queues_and_sends_now
done
kill $pspid
