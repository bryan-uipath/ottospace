# Where the web drawer's latency goes

Status: measured 2026-12-06 on `feat/web-conversation` (#805) at `271f35ac3`; nothing shipped.
Design note: `web-conversation.md`.

#805 reported, polling the socket on a dev web bundle: flag on → page loaded 433 ms; loaded →
rows painted 22 ms; click on a group → open 66 ms. This note times each stage instead.

## Verdict

Not the core, hardly the bridge: **the hand-off of frames between Chromium (OSR) and GPUI.**
In release a click on a group is on screen in 44 ms (p50) against the native drawer's 26 ms: one
60 Hz frame more. Of the page's 44 ms, the core's view-model, its JSON and the push take 0.4 ms;
the bridge's hops (page → app, app → page) 2.5 ms; the page's DOM 0.7 ms; Chromium's raster
3.6 ms. The rest, about 37 ms, is waiting for three refreshes: GPUI's frame (the push runs in
`render`), Chromium's begin frame (its rAF), GPUI's frame again (the IOSurface is drawn at the next
vsync), then presentation.

The 66 ms of #805 was a dev build (58 ms here) read by polling the socket.

## How it was measured

- A measurement branch, `perf/web-conversation-measure` (`40dafd402`, not for merge):
  `OTTOSPACE_CHAT_TRACE=<file>` appends each stage, app and page, as epoch microseconds. The page
  writes `performance.timeOrigin + performance.now()`; the app `SystemTime`. The offset between
  the clocks is bounded by both directions (a line the page wrote is heard after it; a script the
  app ran runs after it): offset < 0.25 ms ± 0.12 ms in every run.
- `scripts/chat-latency` (on that branch) runs scripts/shot's private instance with the chat-page
  scenario's turn, ended (idle) or running (busy), at CI's window (1024×674), on a 60 Hz display.
  40 clicks on the last group's head (opening and closing), 800 ms apart: first on the native
  drawer, then with `web_conversation` on, on the page. Clicks are the user's (`mouse`, `as:user`),
  timed from GPUI's mouse-up handler; the socket is not in the times.
- "On screen": a frame the display link drew is presented with it and shows a refresh later; a
  frame an injected event forced (`inject` draws without presenting) is presented at the next
  refresh, then shows a refresh later. The vsync grid comes from the display link's renders.
  A real click is drawn and presented at the next refresh, an injected one drawn at once and
  presented at the next refresh: both show at the same refresh, so the native baseline is fair.
- Release: `scripts/web-bundle --release`; dev: `scripts/web-bundle`. Apple silicon, macOS 26.

## Click on a group → on screen (ms, 40 clicks)

Each row is that stage's own time, per click; the totals are per click too.

| Stage | Who | release p50 | p95 | dev p50 | p95 |
|---|---|---:|---:|---:|---:|
| mouse-up → page's click handler | CEF | 0.3 | 0.4 | 0.3 | 0.4 |
| page's `console.log` → app hears it (pump) | bridge / CEF pump | 1.9 | 2.6 | 10.3 | 10.7 |
| → GPUI task takes it (`PAINTED`) | bridge | 0.2 | 0.5 | 1.1 | 1.3 |
| toggle (the drawer's look) | shell | 0.1 | 0.1 | 0.1 | 0.1 |
| wait for GPUI's frame (the push is in `render`) | bridge | 8.2 | 13.3 | 8.9 | 15.0 |
| view-model + JSON + `execute_java_script` | core + bridge | 0.4 | 0.5 | 1.0 | 1.3 |
| → `window.chat` runs (IPC) | CEF | 0.2 | 0.3 | 0.2 | 0.2 |
| page's DOM update (one row) | page | 0.7 | 0.9 | 0.7 | 0.9 |
| wait for Chromium's begin frame (rAF) | CEF | 5.5 | 7.4 | 10.5 | 11.8 |
| rAF → IOSurface in the app (raster, pump) | CEF | 3.6 | 3.9 | 3.7 | 13.5 |
| IOSurface → GPUI frame painted (next vsync) | CEF ↔ GPUI | 7.9 | 10.0 | 10.1 | 15.9 |
| → on screen | display | 15.2 | 15.3 | 8.8 | 9.1 |
| **page: click → on screen** | | **43.9** | **53.8** | **58.5** | **78.7** |
| native: click → frame painted | | 2.1 | 2.6 | 11.1 | 13.1 |
| **native: click → on screen** | | **26.4** | **34.9** | **37.9** | **44.4** |

Per push (release): view-model 0.07 ms, JSON 0.09 ms, `execute_java_script` 0.06 ms; 0.9 KB sent
(one row: the diff works, the whole transcript is not sent).

Other cases, release, page / native click → on screen, p50 (p95):

| Case | Page | Native |
|---|---|---|
| idle turn (above) | 43.9 (53.8) | 26.4 (34.9) |
| busy turn (working line, spinner, shimmer) | 51.8 (68.2) | 26.8 (34.8) |
| long turn: 300 replies and 900 calls (the transcript keeps 200 rows) | 49.1 (58.8) | 29.0 (38.6) |

Busy: Chromium paints about 10 times a second for the spinners, so a click often waits a
whole begin frame (p95 16 ms) and the IOSurface lands just after GPUI's frame (13 ms).
Long: each push serializes every row's JSON to diff it, 1.06 ms in release at 200 rows (the first
push 61 KB; its DOM 26 ms in Chromium). Bounded by the transcript's cap, but it is per push, and a
streaming reply pushes on every change.

## First paint

From the page made (`chat_sync`) to its rows on screen, release, a quiet machine, six cold
instances (Chromium's renderer started for it):

| Stage | p50 | range |
|---|---:|---:|
| `create_browser_sync` returns | 17 | 16–44 |
| page's script runs (renderer up, document parsed) | 65 | 60–105 |
| `ready` heard | 68 | 64–112 |
| first push sent (5 rows, 1.2 KB) | 70 | 66–117 |
| first IOSurface | 118 | 104–186 |
| GPUI painted it | 134 | 119–201 |

Dev is about the same (114–191 ms): this is Chromium's start, not our code. With other work running
(a turn streaming, a build) it went to 300–900 ms. Before it the flag reaches the app through
`settings.json`'s watcher, 245–480 ms (a stamp polled on the slow tick, held one look): that, not
the page, is most of #805's 433 ms, and only the flag's first turn on pays it.

The drawer reopened with the page warm (`was_hidden(false)`): its next IOSurface in 3.9 ms (p95
6.5), on GPUI 11.5 ms. Warm is cheap.

A blank frame: the page body replaces the native rows at `ready`, before the first IOSurface (a
frame of `chat_gpaint` with no surface, ~15–40 ms).

## Ruled out

- **Frame rate cap.** `windowless_frame_rate` is already 60. 120 on a 60 Hz display changed
  nothing (rAF wait 12.6 vs 13.3 ms p50, total 27.8 vs 28.4 to painted): Chromium's begin frames
  follow the display. On a 120 Hz display both GPUI and Chromium wait half as long; not measured.
- **Whole transcript pushed.** No: rows are diffed; a click sends one row.
- **Markdown re-render.** Replies are parsed once (the native drawer's cache); a click rebuilds one
  row's DOM (0.7 ms).
- **GPUI redrawing on a timer.** No: a paint rings `PAINTED`, the task wakes in 0.2 ms; it then
  waits for the display link, as any `notify`.
- **JSON size.** 0.9 KB a click; 61 KB for 200 rows at first.
- **Polling.** Not in these times; it does make the socket's numbers worse.

The dev build's extra 15 ms is the shell: its frames take ~9 ms on the main thread, and CEF's pump
(a main run-loop timer, `schedule(0)`) fires only after them: the page's message waits 10 ms to be
heard. Measure in release.

## Fixes, ranked by gain for effort

Prototyped on the measurement branch behind env vars (`OTTOSPACE_CHAT_PUSH_NOW`,
`OTTOSPACE_CHAT_EXT_BF`), release, idle turn, 40 clicks, click → on screen:

| Variant | p50 | p95 |
|---|---:|---:|
| as is | 43.9 | 53.8 |
| push at once | 43.9 | 50.7 |
| push at once + external begin frames | **32.5** | 55.1 |
| native | 26.4 | 34.9 |

1. **Keep the page warm and show it only once it painted** (first-paint criterion). Open the page
   when the flag is on and Chromium runs, not at the drawer's first show; draw the native rows until
   the page's first IOSurface after its first push. Gain: 120–900 ms off the first open, and no
   blank frame. Effort: small (`chat_sync`'s condition; `chat_page_body` waits for a surface).
2. **Push at once, and begin the page's frame then** (`external_begin_frame_enabled` on the page,
   `send_external_begin_frame` after a push, a pointer event, and each GPUI frame while it shows).
   Gain: −11 ms p50 (44 → 32.5), the page within half a frame of native. Pushing at once alone gains
   nothing: the time saved is spent waiting for Chromium's next begin frame. Effort: medium. The
   prototype's p95 is no better: a begin frame sent right after `execute_java_script` sometimes
   reaches the compositor before the script ran, and the next one comes a GPUI frame later. Send
   it when the page says its DOM changed (or a second one on the next pump), and keep sending them
   at the display's rate while the page animates (spinners, shimmer): without them the page stalls
   (the variant without the immediate push: p95 314 ms).
3. **Cache each row's JSON by its look** (id, bytes, state, open) instead of serializing all to
   diff. Gain: ~1 ms a push at 200 rows (release), more while streaming pushes every frame.
   Effort: small.
4. **Open groups in the page at once** (optimistic; the core's push confirms). Gain: ~3 ms in
   release (the round trip is cheap), ~13 ms in dev. Needs a closed group's calls in the page.
   Effort: medium. Do after 2, if at all.
5. **Draw a fresh IOSurface in the frame it arrives** (GPUI draws only on its display link; the
   page's frames land mid-frame and wait for the next). Would save up to a frame in every case, but
   needs GPUI to draw off its display link or Chromium to paint before GPUI's frame (2 gets most
   of it). Effort: large; not recommended now.

The floor with 1 and 2: a click on screen about half a frame after native's at 60 Hz (the
IOSurface misses GPUI's vsync about half the time). Below that needs 5.

## The composer (slice 2)

Not on this branch: the composer is native, so typing is as `typing_time` measures. A key into a
page composer takes the same path minus the bridge's round trip (the page owns its text): key →
`send_key_event` (0.3 ms) → DOM → begin frame → IOSurface → GPUI's next frame. Expect native + one
frame (~17 ms at 60 Hz) as is, native + about half a frame with fix 2: the "no worse than native"
criterion needs fix 2 first, and the begin frame sent on the key.
