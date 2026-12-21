# Typing latency

Aim for less than 10 ms from dispatch to visible text in the terminal and New Task. Keep input responsive during animation, output floods and display changes. Limit native editing to ottospace-owned controls. Leave other web content alone.

## New Task on a 60 Hz display

A private GPUI build sampled pixels from test drawables and matched alternating insertions and deletions to Metal presentation timestamps. Six loaded runs on a 60 Hz Mac used the Tasks sidebar, city and web conversation. Each field had 24 keys per run. The table shows New Task milliseconds, median / p95.

| Window | Chromium | GPUI field over Chromium |
| --- | --- | --- |
| Corner, two runs each | 50.3 / 67.3 | 30.0 / 51.4 |
| Centered, one run each | 48.3 / 71.5 | 30.8 / 48.2 |

Median dispatch to submission fell from 26.0 to 7.6 ms. GPU completion to presentation still took about 18 ms. Both windows were inactive. Machine load varied, sampling adds work, and one native echo took 112 ms. This excludes hardware delivery and scanout. Treat the numbers as experimental.

## Display sync under load

On 20 December 2026, display sync accounted for most of the wait after GPU completion
in a loaded background window. Even with sync off, neither field met the 10 ms median
target. Keep sync on by default. Check for tearing and dropped frames before trading
smoothness for a lower median.

The private probe matched each echo to the first Metal presentation containing it.
The app runs did not log display identity or refresh rate. Compare settings within
these runs separately from the 60 Hz results above and the standalone probe below.
Both runs used Tasks, city, web conversation, native New Task and
`GPUI_MAC_SKIP_CLEAN=1`. Each field received 48 synthetic keys per run, 253 ms apart.
In blocks of 12 keys, sync ran on/off/off/on in run A and off/on/on/off in run B.
Each row pools 48 keys. Times are median / p95 in ms, excluding hardware input and scanout.

| Field | Sync | Dispatch → submission | GPU completion → presentation | Dispatch → presentation | Under 10 ms |
| --- | --- | ---: | ---: | ---: | ---: |
| Terminal | On | 8.27 / 13.07 | 23.70 / 26.19 | 33.18 / 41.48 | 0/48 |
| Terminal | Off | 7.95 / 13.17 | 3.48 / 15.81 | 14.54 / 27.10 | 1/48 |
| New Task | On | 3.58 / 5.92 | 21.96 / 23.72 | 27.58 / 31.09 | 0/48 |
| New Task | Off | 2.87 / 7.18 | 3.90 / 21.73 | 11.32 / 26.44 | 17/48 |

- **Older presentations did not explain the full wait.** With sync on, 36 of 96 keys had no
  older frame observed presenting after GPU completion. Their median remaining wait
  was 21.79 ms, versus 23.33 ms for the other 60. The probe cannot see inside WindowServer.
- **Fixed settings reproduced the difference.** In two more runs (32 keys per field, one run per setting),
  median GPU-to-presentation fell from 23.23 to 4.59 ms in Terminal and from 23.34 to
  3.36 ms in New Task. Switching sync mid-run was unnecessary to see the effect.
- **Early drawing left much of the tail.** Repeating both orders with prefetch and
  guarded early draw together gave unsynced dispatch-to-presentation times of
  13.06 / 27.83 ms in Terminal and 10.11 / 23.17 ms in New Task.
- **Every key matched, but some frames never presented.** Across all six runs (512 keys),
  Metal reported no presentation for 1 of 3,223 submitted frames with sync on and
  83 of 3,165 with sync off. These counts include animation. No matched key took over
  100 ms. This sample cannot rule out rare freezes.

The [standalone comparison](#comparing-display-sync) also showed a long wait without GPUI.
Across four runs on the built-in display (120 Hz maximum), median GPU-to-presentation
ranged from 19.65 to 20.53 ms with sync on and 4.42 to 15.90 ms with sync off.
Save the standalone CSVs for both orders. A single run can overstate the gain.

Next, repeat both settings in a focused ProMotion window on the same display and power
source. Inspect scrolling for tearing and record actual presentation intervals.
Separately, split the
terminal's roughly 8 ms before submission into PTY echo, scheduling and rendering.

## Landing order

1. Add frame timing and a repeatable typing benchmark. Log aggregate durations and counts, never text, paths or keys. Separate key dispatch, page readiness, scheduling and paint. Use pixel matches to verify echoes. Recording can change presentation, so compare against runs without recording.
2. Reduce background chat draws and city pulse requests. Move routine layout sync off the UI thread. Preserve the final save and recovery after display changes.
3. Build expensive sidebar rows only when visible. Preserve keyboard positions and reveal, including variable-height tasks, Git lists, agents and skills.
4. Add experimental `native_editing`, off by default. Start with New Task in a web build. Chromium draws the surrounding controls and reserves a field slot. The existing core field remains authoritative. GPUI draws text, caret, selection and marked text. Use one input handler and one pointer owner. Fall back to the existing path when the flag is off or the page is unavailable.
   Keep draft-only edits local. The page reports slot geometry for the open box. Ignore stale replies after a close or change of renderer. Retain the core draft and marked range across handoffs.
5. Verify wrapping, scroll, resize, marked text, candidate placement, pointer selection, tags, attachments, dictation, keyboard navigation and accessibility. Let native measurement determine field height. Bound feedback between the page and native layout. Test delayed messages, closing and reopening, and toggling with a draft in progress.
6. Extend to the conversation composer only after New Task passes. Keep the same ownership rules and test streaming, queued messages and IME.

## Validation and rollout

Run `scripts/web-bundle --release`, then `scripts/typing-latency --loaded --no-record` and repeat with recording. Repeat both with `--native-editing` on the same build. The native run checks that the page has no draft and omits the Chromium scheduling estimate for New Task. Alternate order and report matched keys, median, p95, worst case, dropped frames and freezes. The stock benchmark measures render stages and recorded echoes. Per-drawable GPU timings above required the private probe.

Require the unchanged flag-off behavior, lower median and p95 under load, no lost input and no new freezes before expanding. Check burst typing against the final draft and caret. Check pointer drags across the field boundary, VoiceOver, live resize, occlusion, display sleep and wake. Disable the flag to roll back. A default change needs a separate decision.

Keep immediate submission, disabled display sync, uncapped Chromium and independent Metal layers out of this stack. Some improved medians but worsened tails or dropped frames. A page's draw acknowledgement precedes paint, so it cannot prove which draft a texture contains.

## Guarded macOS scheduling experiment

The GPUI fork keeps CVDisplayLink, display sync and three drawables. All three environment switches default off. Presence enables a switch, even a value of 0. Unset them to restore the original path. Run each mode on the same web release build, then repeat in reverse order.

```sh
scripts/typing-latency --loaded --native-editing --keys 24 --no-record
GPUI_MAC_SKIP_CLEAN=1 scripts/typing-latency --loaded --native-editing --keys 24 --no-record
GPUI_MAC_PREFETCH=1 scripts/typing-latency --loaded --native-editing --keys 24 --no-record
GPUI_MAC_PREFETCH=1 GPUI_MAC_EARLY_DRAW=1 scripts/typing-latency --loaded --native-editing --keys 24 --no-record
```

Set `GPUI_MAC_SKIP_CLEAN=1` before launch to skip the one-second active-window keepalive independently. Dirty frames and required presents still run. Both suppression modes retry a dropped latest drawable during the active keepalive interval. This may let a variable-refresh display slow down. The background typing harness does not normally exercise the active keepalive. Compare the flag in a focused window too.

Prefetch moves normal drawable acquisition to a per-window worker. A cold draw waits up to 2 ms. A late result leaves the scene pending for a subsequent tick. Startup before the link and live resize still acquire synchronously. Drawable wait now measures time on the UI thread. A smaller wait alone cannot establish a faster echo.

Early drawing requires prefetch. It skips clean repeats during the one-second input keepalive. After key handling or visible output from the terminal just typed into, a dirty scene can use an interval with no presentation yet. Only the first matching output within 50 ms qualifies. This is a scheduling hint, since output can be unrelated to the key. Socket keys in tests bypass AppKit and request the same guarded draw after dispatch. Animation callbacks still run on the display link.

The port adapts [GPUI's acquisition worker](https://github.com/zed-industries/gpui/pull/728) and [Zed's input guard](https://github.com/zed-industries/zed/pull/67486). Compare visible echoes separately and check recovery from a stalled worker before considering a default change.

## Standalone Metal timing

On macOS 14 or later, run `scripts/metal-latency --csv /tmp/metal-a.csv`, then `scripts/metal-latency --reverse --csv /tmp/metal-b.csv` with fresh filenames. A failed run keeps partial CSV data. A 12×12 point nonactivating window sits on the first display. The probe requests a 1400×900 point drawable at that display’s scale. A synthetic change alternates a clear color. The next change waits for presentation and varies its phase. Each mode discards four warmups and measures 64 updates.

| Mode | How the probe gets a drawable |
| --- | --- |
| direct | Immediately after a change |
| display | At the next NSScreen CADisplayLink callback |
| 1, 2 | From CAMetalDisplayLink with the requested frame latency |

Times use the Core Animation clock. The CSV records seconds. The summary reports milliseconds for shown frames. The shown fraction exposes drops. Late counts calls to present at or after targetTimestamp. Miss counts presentations more than 1 ms past targetPresentationTimestamp. A frame can hit its target and still have high latency. See [Apple’s frame latency notes](https://developer.apple.com/documentation/quartzcore/cametaldisplaylink/preferredframelatency).

This measures sparse updates without GPUI, hardware input or panel scanout. Display selection, occlusion and refresh rate matter. The app still uses CVDisplayLink.

### Main window display sync

To try lower latency, set `"display_sync": false` inside `developer` in `~/.ottospace/settings.json`. Keep any other developer keys.

```json
{ "developer": { "display_sync": false } }
```

Changes apply live to the main GPUI layer. Set it to `true` or remove the key to restore synchronized presentation. Check the `display_sync` event in the app log for the resulting value after a change. Unsynchronized presentation can tear or skip frames. Compare scrolling and typing on the same display. The city's separate live layers keep their own timing.

### Comparing display sync

Keep the same main display, refresh settings, power source and workload for both runs. Use a new directory per revision to preserve the raw samples.

```sh
set -o pipefail
out=$(mktemp -d)
echo "$out"
git rev-parse HEAD > "$out/revision"
scripts/metal-latency --compare-sync --csv "$out/forward.csv" 2>&1 | tee "$out/forward.log"
scripts/metal-latency --compare-sync --reverse --csv "$out/reverse.csv" 2>&1 | tee "$out/reverse.log"
```

The paired modes draw immediately on a fixed 79 ms schedule. The CSV records actual callback times. The probe rejects an update that overlaps a pending presentation. Only `unsynced` disables [CAMetalLayer display synchronization](https://developer.apple.com/documentation/quartzcore/cametallayer/displaysyncenabled). Compare GPU→shown and input→shown p50 and p95, plus drops, within each order. Check the display name and maximum refresh rate in the logs. Maximum Hz describes the display's capability. Metal's reported presentation time excludes physical scanout. Use a normal foreground window for tearing checks and typing tests. This switch affects only the probe.
