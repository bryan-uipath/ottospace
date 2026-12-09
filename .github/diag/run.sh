#!/bin/bash
# DIAG #869: machine facts, GPU info over CDP and traced runs of the timing tests. $1: output folder.
set -u
out="$1"; mkdir -p "$out"
app="$PWD/target/web/ottospace.app"
export OTTOSPACE_E2E_WEB_BIN="$app/Contents/MacOS/ottospace" OTTOSPACE_E2E_WINDOW=1024x674 OTTOSPACE_E2E_OUT="$out/e2e"
{
  sysctl -n machdep.cpu.brand_string hw.ncpu hw.memsize
  sw_vers
  system_profiler SPDisplaysDataType SPHardwareDataType 2>&1
  swift .github/diag/display.swift 2>&1 | grep -v -i deprecat
  node --version
  for b in "$app" "$app/Contents/Frameworks/ottospace Helper (GPU).app" "$app/Contents/Frameworks/Chromium Embedded Framework.framework"; do
    codesign -dvvv "$b" 2>&1 | grep -E "Identifier|Signature|flags|Info.plist"
  done
  codesign --verify --deep --strict -v "$app" 2>&1 | tail -2
  codesign --verify -v "$OTTOSPACE_E2E_WEB_BIN" 2>&1 | tail -2
} > "$out/machine.txt" 2>&1
cat "$out/machine.txt"
# Processes' CPU while the tests run.
( while true; do date +%T; ps -Ao pid,pcpu,rss,comm | grep -E "ottospace|Helper|WindowServer" | grep -v grep; sleep 2; done ) > "$out/ps.txt" 2>&1 &
pspid=$!
run() { # name filter extra-env...
  local name="$1" filter="$2"; shift 2
  env "$@" OTTOSPACE_CHAT_TRACE="$out/$name-trace" cargo nextest run -p ottospace --test e2e --run-ignored only \
    --profile e2e --locked --no-fail-fast --retries 0 -E "test(=$filter)" > "$out/$name.log" 2>&1
  grep -E "PASS|FAIL|frame ms|echo ms|panicked|67030|timed out" "$out/$name.log" | head -20
}
node .github/diag/gpuinfo.mjs 9333 "$out/gpu.json" > "$out/gpu.txt" 2>&1 &
run scroll a_long_transcript_scrolls_smoothly_in_the_page \
  "OTTOSPACE_CEF_DIAG=remote-debugging-port=9333 enable-logging=stderr"
cat "$out/gpu.txt"
run scroll2 a_long_transcript_scrolls_smoothly_in_the_page
run echo the_page_composer_echoes_a_key_about_as_fast_as_the_native_field
run panes web_conversation_in_two_panes_on_show_draws_a_page_and_header_each
run panes2 web_conversation_in_two_panes_on_show_draws_a_page_and_header_each
run queues the_page_composer_types_queues_and_sends_now
kill $pspid
