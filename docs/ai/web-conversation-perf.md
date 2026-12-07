# Where the web drawer's latency goes

Status: measured 2026-12-06 on `feat/web-conversation` (#805) at `271f35ac3`; nothing shipped.
Design note: `web-conversation.md`.

#805 reported, polling the socket on a dev web bundle: flag on → page loaded 433 ms; loaded →
rows painted 22 ms; click on a group → open 66 ms. This note times each stage instead.

## Verdict

Not the core, hardly the bridge: **the hand-off of frames between Chromium (OSR) and GPUI.**

In release, a click on a group is on screen in 53 ms (p50) on the page against 20 ms on the
native drawer: two 60 Hz frames more. Of the page's 53 ms, the core's view-model, its JSON and
the push take 0.4 ms; the bridge's hops (page → app, app → page) under 1 ms; the page's DOM
0.5 ms. The rest is waiting: for GPUI's frame (the push runs in `render`), for Chromium to begin
a frame (14.5 ms: with nothing animating its begin frames have stopped and must start again),
Chromium's raster, GPUI's next frame for the IOSurface, then presentation.

A close shows sooner than its push: the page's `<details>` closes itself on the click (its
default action is not prevented), on screen at 37 ms (p50), 17 ms after native. An open shows its
chevron then; its calls come with the push.

The 66 ms of #805 was a dev build (64 ms here) read by polling the socket.

## How it was measured

- A measurement branch, `perf/web-conversation-measure` (`49cde83fa`, not for merge):
  `OTTOSPACE_CHAT_TRACE=<file>` appends each stage, app and page, as epoch microseconds. The page
  writes `performance.timeOrigin + performance.now()`, the app `SystemTime`. The offset between
  the clocks is bounded both ways: a line the page wrote is heard after it, and each push carries
  the app's time stamped before it was sent. In the click runs the bounds cross by up to 0.15 ms
  (timer resolution): the offset is under 0.35 ms. In first-paint-only runs (no pushes but the
  first) the bound is loose, up to ±5 ms.
- `scripts/chat-latency` (on that branch) runs scripts/shot's private instance with the chat-page
  scenario's turn, ended (idle) or running (busy), window 1400×1000, a 60 Hz display. 40 clicks on
  group 9's head, opening and closing it in turn, about 800 ms apart: first on the native drawer,
  then with `web_conversation` on, on the page. Clicks are the user's (`mouse`, `as:user`), timed
  from GPUI's mouse-up handler; the socket is not in the times.
- Injected clicks draw nothing extra (`OTTOSPACE_INJECT_NO_DRAW` on that branch): `inject` normally
  draws before and after each event, which real input does not, and which put a frame of main-thread
  work in front of CEF's pump. The first version of this note measured with those draws; its native
  baseline was a refresh slow and its dev pump hop 10 ms.
- "On screen" is modelled, not observed: a frame GPUI's display link drew is presented with it and
  shows a refresh later (+16.7 ms). The refresh grid comes from the display link's renders.
- The page's stage is matched by the push's own report (`p_chat`: script in, DOM done, rAF) and the
  first IOSurface after that rAF. A surface carries no patch id, so on a busy page (spinners paint
  10 times a second) the match is the first surface after the right frame began, not a verified one.
- Release: `scripts/web-bundle --release`; dev: `scripts/web-bundle`. Apple silicon, macOS 26.

## Click on a group → on screen (ms)

Release: two runs, 78 page clicks, 80 native. Dev: one run, 39 and 40. Each row is that stage's
own time per click; totals are per click too.

| Stage | Who | release p50 | p95 | dev p50 | p95 |
|---|---|---:|---:|---:|---:|
| mouse-up → page's click handler | CEF | 0.3 | 0.6 | 0.2 | 0.6 |
| page's `console.log` → app hears it (pump) | bridge / CEF pump | 0.6 | 2.6 | 2.4 | 2.8 |
| → GPUI task takes it (`PAINTED`) | bridge | 0.1 | 2.1 | 0.2 | 9.6 |
| toggle (the drawer's look) | shell | 0.1 | 0.2 | 0.2 | 0.2 |
| wait for GPUI's frame (the push is in `render`) | bridge | 4.7 | 15.5 | 9.8 | 11.8 |
| view-model + JSON + `execute_java_script` | core + bridge | 0.4 | 0.8 | 1.1 | 1.3 |
| → `window.chat` runs (IPC) | CEF | 0.1 | 0.4 | 0.1 | 0.3 |
| page's DOM update (one row) | page | 0.5 | 0.8 | 0.5 | 0.8 |
| wait for Chromium's begin frame (rAF) | CEF | 14.5 | 16.8 | 13.6 | 15.6 |
| rAF → IOSurface in the app (raster, pump) | CEF | 7.1 | 10.5 | 10.5 | 13.0 |
| IOSurface → GPUI frame painted (next vsync) | CEF ↔ GPUI | 9.7 | 14.8 | 15.1 | 16.1 |
| → on screen (modelled) | display | 15.2 | 15.3 | 8.7 | 9.0 |
| **page: click → on screen** | | **53.0** | **66.4** | **64.0** | **68.7** |
| page: Chromium's own toggle on screen (first surface after the click) | | 37.4 | 52.3 | 37.7 | 50.5 |
| native: click → frame painted | | 5.1 | 14.9 | 24.8 | 27.3 |
| **native: click → on screen** | | **19.8** | **29.7** | **30.3** | **32.1** |

The stages trade time with each other from run to run (when the click falls in the refresh
decides which wait is long); the totals hold. Opens and closes take the same time to their push's
frame (release p50 53.2 and 53.2 in one run, 50.8 and 50.7 in the other).

Per push (release): view-model 0.1 ms, JSON 0.1 ms, `execute_java_script` 0.1 ms; 0.2 KB for a
close, 1.2 KB for an open (one row: the diff works, the whole transcript is not sent).

Other cases, release, click → on screen, p50 (p95):

| Case | Page (push's frame) | Native |
|---|---|---|
| idle turn (above) | 53.0 (66.4) | 19.8 (29.7) |
| busy turn (working line, spinners) | 40.1 (50.9) | 25.1 (30.8) |

Busy is faster: Chromium is already painting (spinners, 10 a second), so a frame begins in 5 ms
instead of 14.5. Idle, its begin frames have stopped and the first after a change waits about a
refresh.

A long turn (an earlier run, with the drawn-around clicks): 300 replies and 900 calls, which this
fixture's grouping keeps as 200 rows (the transcript keeps 400 entries, `MAX_ITEMS`; without
groups up to 400 rows). Each push serializes every row's JSON to diff it: 1.06 ms in release at
200 rows, about double at 400. The first push was 61 KB, its DOM 26 ms in Chromium. Per push, and a
streaming reply pushes on every change.

## First paint

From the page made (`chat_sync` → `open_ours`) to its rows on screen, release, idle turn, four
cold instances (Chromium's renderer started for it):

| Stage | p50 | range |
|---|---:|---:|
| `open_ours` returns | 14 | 14–15 |
| page's script runs (renderer up, document parsed) | 65 | 55–68 |
| `ready` heard | 66 | 56–69 |
| first push sent (5 rows) | 70 | 56–73 |
| its DOM done | 92 | 81–94 |
| first IOSurface with the rows | 115 | 110–117 |
| GPUI painted it | 123 | 120–134 |

With the turn running it took 401 ms; in earlier runs with a build running, 300–900 ms. Before it,
the flag reaches the app through `settings.json`'s watcher, 300–450 ms (a stamp polled on the slow
tick, held one look): that, not the page, is most of #805's 433 ms, and only the flag's first turn
on pays it.

From `ready` the page body replaces the native rows before Chromium has painted them: 48–60 ms of
frames without the rows (284 ms with the turn running).

The drawer reopened with the page warm (`was_hidden(false)`, an earlier run): its next IOSurface in
3.9 ms (p95 6.5), on GPUI 11.5 ms.

## Ruled out

- **Frame rate cap.** `windowless_frame_rate` is already 60, the display's rate. Set to 120 (an
  earlier run, push at once both sides) the wait from DOM done to rAF was 9.25 ms against 9.20:
  no change measured. Whether it helps on a 120 Hz display is not measured.
- **Whole transcript pushed.** No: rows are diffed; a click sends one row.
- **Markdown re-render on a click.** A reply's parse is cached by its text's length; a group's
  toggle rebuilds one row's DOM (0.5 ms). A streaming reply is parsed again as it grows (as the
  native drawer's).
- **GPUI redrawing on a timer.** No: a paint rings `PAINTED`, the task wakes in 0.1 ms; it then
  waits for the display link, as any `notify`.
- **JSON size.** 0.2–1.2 KB a click; 61 KB for 200 rows at first.
- **Polling.** Not in these times; it does make the socket's numbers worse.

Dev is 11 ms slower on the page and 10 ms on native: GPUI's frames take longer on the main thread.
Measure in release.

## Fixes, ranked by gain for effort

Prototyped on the measurement branch behind env vars (`OTTOSPACE_CHAT_PUSH_NOW`,
`OTTOSPACE_CHAT_EXT_BF`), release, idle turn, group 9, 40 clicks each, click → on screen:

| Variant | push's frame p50 | p95 | Chromium's own toggle p50 | native p50 |
|---|---:|---:|---:|---:|
| as is (two runs) | 53.2, 50.7 | 57.6, 66.5 | 37.8, 35.7 | 19.5, 24.5 |
| push at once | 47.5 | 53.2 | 39.7 | 19.8 |
| push at once + external begin frames | **33.6** | 52.1 | **33.1** | 24.5 |

1. **Begin the page's frames from the app, and push at once.** `external_begin_frame_enabled` on
   the page; `send_external_begin_frame` after a push, a pointer event, and each GPUI frame while it
   shows. Gain: about −17 ms p50 (52 → 33.6); a frame begins at once instead of after Chromium's
   restart (rAF wait 14.5 → 0.4 ms). Pushing at once alone gains about 4 ms. Effort: medium. The
   prototype's p95 is no better, and its tail is not explained (in an earlier run one click's surface came 195 ms
   after its rAF); a missing begin frame stalls the page (begin frames on GPUI's frames alone:
   p95 344 ms, an earlier run). The page's animations need begin frames at the display's rate while
   they run.
2. **Open groups in the page at once.** The page already closes a group itself (its `<details>`);
   it opens one with no calls to show. With a closed group's calls in the page, and the core's push
   confirming, an open shows as a close does: 37 ms p50 as is (−16 ms), 33 ms with fix 1. Effort:
   medium (the calls of closed groups pushed, hidden; the push then replaces what the page drew).
3. **Keep the page warm, and show it once it painted its rows.** Today the page is made at the
   drawer's first show (Chromium's renderer starts: 120 ms to rows, 400 ms with a turn running),
   and its body replaces the native rows before its first painted rows (48–284 ms of frames
   without them). Showing the native rows until the first IOSurface after the first push's rAF
   (`p_chat`) removes that. Making the page earlier needs more than `chat_sync`'s condition: the
   page gets its size and its pushes from `chat_page_body`, drawn only while the drawer shows, so a
   warm page needs a size and a subject of its own. Gain: up to the 120–400 ms of a cold start on
   the first open. Effort: small for the gate, medium for the warm page.
4. **Cache each row's JSON** instead of serializing all to diff. The key must change when anything
   the row shows does: a group's every call (state, bytes), a reply's parse. Gain: up to ~1–2 ms a
   push at 200–400 rows, more while streaming pushes every frame. Effort: small to medium.
5. **Draw a fresh IOSurface in the frame it arrives.** GPUI draws on its display link; a surface
   that lands mid-frame waits for the next (IOSurface → painted 9.7 ms p50). Effort: large; not
   recommended now.

With 1 and 2 the page is about a refresh behind native (33 against 20–25 ms p50).

## The composer (slice 2)

Not on this branch: the composer is native, so typing is as `typing_time` measures, and no key
reaches the page here. A key into a page composer would take the same frame hand-off (begin frame,
raster, GPUI's next frame) without the bridge's round trip. Measure it with the
key-to-painted-echo criterion when the composer exists.
