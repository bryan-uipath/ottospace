# The conversation in a web view

Status: decided by the owner 2026-12-06; shipped behind the flag `web_conversation` (Preview, on by default), retired 2026-12-11: the web build always draws the page, the lite build natively.
Mockup: `ottospace-conversation.html` (the conversation design pass), sections 1 to 5.

The conversation drawer is drawn by Chromium (the web build's CEF, `web.rs`), from a page bundled
in the app. The terminal, the explorer and the editor stay native. The lite build and its
native transcript are gone (#1062).

Why: the mockup's look (phosphor glows, the shimmer, scanlines, raised cards, the composer's glow
ring and its glowing block caret) is CSS. Native GPUI drew none of it, and each would be a renderer
of its own.

## Hosting

- One page, `CHAT` in `web.rs`'s `cef_pages`, beside the web panes: windowless (OSR), its frames
  IOSurfaces drawn by GPUI's `surface`, a paint rings `PAINTED` as for web panes. Opened warm while
  the flag is on, its first paint off show; never `was_hidden` (Chromium drops a hidden page's
  tiles), sent no begin frames while the drawer is closed, and kept at its size: a reopen draws its
  last frame. Its frames are the app's (below).
- Its size is the transcript's place in the drawer (slice 1: everything above the composer). The
  page lays out to its viewport; the shell never measures its content.
- The page owns scrolling: stick to the bottom while it is there, and the row a click opens stays
  where it was (no jump). Wheel and pointer go to it only from `Origin::User` and while nothing is
  annotated.
- Keys: slice 1 gives the page none; the composer stays native and keeps the keyboard. Slice 2
  routes keys to the page while the composer is the page's (below), the shell's ⌘ bindings first.
- Over the city (`city_behind`): a conversation pane is see-through at `opacity`, as a terminal
  (`Model::see_through`). The push's `clear` makes the page's body and header transparent (Chromium's
  windowless pages paint transparent where the page does not); the window's background under it is
  the dim, as under a terminal; the transcript's cards (messages, groups, code) take a faint
  lift the city shows through, the composer stays raised. GPUI makes the IOSurface's premultiplied colour
  straight before its blend (in the fork's `main`), so glows and text edges keep their
  brightness. The native drawer in its pane drops its ground alike.
- Reduce Motion: the shell sends `still` with every push; `body.still` and
  `prefers-reduced-motion` stop the spinner, the shimmer, the caret's blink and every transition.
- Controls: after each render, scroll and resize the page reports its controls' rects
  (`[id, x, y, w, h]`, at most 2000) with the native ids (`chat-group:<key>:<id>`,
  `chat-row:<key>:<id>`). The shell registers them (`sneak::Controls::marks`), so sneak labels and
  the e2e state's `drawn` find them as they find native ones.

## The bridge

- **Core → page:** a view-model, `ottospace_core::chat_page::View` (rows: `you`, `say`, `group`,
  `call`, `note`, `notice`, `uses`, `denied`; the working line; `still`), made by `chat_page::view` from the
  transcript and the drawer's look. The shell pushes it on change (`window.chat(patch)`): a
  signature gates it, rows are diffed by id, only changed rows are sent (`reset`, `order`, `rows`).
  `uses`: a task's uses of one app pane in a row, one line (`transcript::uses`),
  under the calls that made them (`transcript::drawn`).
  A reply's markdown is the shell's own parse (`markdown::Block`), sent as plain spans.
- **Page → core:** `console.log("ottospace-chat:" + json)`, heard only from this page's handler
  (`Shapes { chat: true }`), at most 256 queued. A closed set, parsed by `chat_page::ask`:
  `ready`, `group {id}`, `row {id}`, `link {id, n, cmd}`, `controls {rects}`. Each carries its
  conversation's key and the transcript revision the page drew. Anything else, another
  conversation's key, an id not on show, a link on a row that is not a reply's, a click on an entry
  added since that revision under the same id (a watched file read anew), or more than 256 KB is
  refused and logged. Clicks are read against the model as it is (the view is pushed first). A
  reply's links are read from the push the page drew (the last 16 are kept): one that grew since,
  its links renumbered or not, opens what was clicked.
- **Revisions:** `Transcript::revision` bumps on every change to an entry's content; each entry keeps
  its own (`Item::rev`) and the one it was added at (`Item::born`). A watched file read anew starts
  its ids again, never its revisions. The native parse cache and the page's pushes are keyed on them.
- Each ask becomes what the native control does: a group or row's toggle is the drawer's look
  (`toggle_group`, `toggle_row`); a link is the native link's `open_link`, as `Origin::User`, by
  index into the shell's own targets, never a URL from the page. In slice 2 the composer's asks map
  to their `Action`s the same way, as `Origin::User`, with the core's refusals as they are.

## Security

- The page is bundled (`crates/ottospace/assets/conversation/`, `include_str!`), loaded as a
  `data:` URL. Its CSP: `default-src 'none'`, script and style by a per-launch nonce, images and
  fonts `data:` only. No network: the local page's handlers (`local_allows`) refuse every other
  URL, and it has no fetch, socket or navigation of its own.
- Model and tool text goes in by `textContent` only, never `innerHTML` or `eval`; a test fails on
  either in `page.js`.
- Links open only through the native link rules (`open_link`): the page names a link by index.
- Only the user's input reaches the page; a socket client's events do not.

## Without Chromium

There is no native conversation (#1062). Where Chromium did not start, or its page stopped, its place
says why, with Relaunch or Reload where it may help, and whether a request waits. The header stays,
native: Terminal is the way out. No key answers a request, or types or sends a message, that nothing
draws (`chat_key`).

## Decided (Bryan, 2026-12-06)

- A group's title: the first sentence of the agent's prose just before it (cut), else its first
  call's description, else "N calls" (`transcript::groups`, `transcript::lead`): native and page alike.
- Edit diffs and local image thumbnails in the page: slice 2.
- Call durations: core call timing (#808); the page shows them as the native rows do (`CallRow::time`, `Group` `time`): none while a call runs and the glyphs are still.
- Clicks carry the revision drawn; the core refuses one on an entry replaced since.
- The web e2e runs in CI with `cargo e2e`.

## Decided (Bryan, 2026-12-07, #817)

- A page selection over 256 KiB copies in parts (`Ask::Copied`, 32 K characters each, at most
  `MAX_COPY_PARTS`); past that, or a part lost, the error bar says so: never a silent miss
  (`a_selection_over_256_kib_copies_whole_from_the_page`).
- The stale brief row shows the previous brief (the mockup's ▴) open unless the user folded it
  (`Model::brief_act`, `a_folded_brief_opens_again_with_the_next`); no refresh or copy on it.
- No folder in the foot: the drawer's header shows it.
- Image chips carry their thumbnail, as the native chips (PNG, JPEG, WebP; none for a GIF)
  (`an_image_pasted_into_the_page_composer_shows_its_thumbnail`).
- An ended agent's "Show details" stays native under the page until slice 3.
- Duplication between the core and native view-models stays until the web drawer is proven.

## Phasing

1. **Slice 1 (this):** the transcript (everything above the composer) is the page: replies as
   markdown, the user's messages, tool groups as cards with the braille meter and a row per call
   with its icon, the working line (spinner, shimmer, time, `↓ 2.1k tokens`, esc to stop; the
   latest thought when the model has it). Clicks act as the native drawer's. Composer native.
2. **Slice 2:** the composer, queue, brief and suggested reply in the page; edit diffs and local image thumbnails in the transcript. The composer keeps the
   mockup's glowing block caret (a caret element of its own, not the system's) and its cyan glow
   ring. Then the acceptance criteria below, then the flag on by default.
3. **Then:** the cards (allow/deny, questions), the switcher; the lite build removed. btw is not
   ported: it is behind `side_questions`, off (Bryan, 2026-12-10), native only.

## Slice 2 as built

- **Keys stay native.** GPUI keeps the keyboard; the core's draft (`chat.draft`) is the source of
  truth. The page draws it (text, selection, caret, marked text, in UTF-16) with its own glowing
  block caret, and reports the caret's rect and the places ↑/↓ land (`Ask::Caret`). A press or drag
  in the field is `Ask::Press`/`Ask::Drag` → `Edit::Click`/`Edit::Drag`. IME: an input handler
  registered over the page's field rect; `bounds_for_range` answers with the page's caret. There
  is no focus handoff, so no keystroke can be lost on one.
- **The foot** (`chat_page::Foot`): the draft, placeholder, ghost suggestion, hint, chips, queue
  (Send now only with `queue_sends`), brief readout (`Brief`: ready, pending, stale with its age,
  failed), image chips, model chip, mic, Start/Resume, the done offer and unread count. Every
  ask about it is checked against what it shows (`ask`).
- **The permission card** (`chat_page::CardView`, mockup §8.1) docks over the page's composer,
  which stays the page's while it waits. ↵ does
  nothing on it (an Allow is never a reflex); `a`, `d`, `s`, `m` stay; Esc never denies. Deny with
  a message is typed in the card (`Chat::note`), the composer's draft untouched. "Why it asks"
  shows only what ottospace knows: a path outside the session's folders, or the same request
  allowed earlier in the task; else no line. No "Allow always". A click is `Ask::Card`, checked
  against the card on show (its ticket, a button it shows) and dispatched as the user's.
- **The question card** (`chat_page::AskView`, mockup §8.2) docks there too. One question: no
  tabs, no Review, Submit in place of Next. The recommended option is drawn without its
  "(Recommended)", wears `rec`, and has the cursor first; nothing is picked, and ↵ alone
  answers with it. The answer still goes back with
  the label as the agent wrote it. A click is `Ask::Question`: a row of the tab on show, a tab,
  Next/Submit or Decline all, checked against the card on show and dispatched as `TalkAsk`, the
  user's. On Other… the row is the field: letters type.
- **An edit's change** is drawn from the card's own request (the payload Allow approves), and only
  when it says all of it (Edit, MultiEdit, Write; no other field; plain text; nothing cut);
  else the whole request is. The request scrolls in a bounded box: the buttons stay in view.
- **Answered**, a card folds into a row (`Row::Answer`): Allowed, Denied (quoting its words),
  Answered (each question's answer), or Withdrawn; a question declined is a notice. One the agent
  took back while its turn runs is drawn stale (dashed, dim, one line),
  a Withdrawn row at the turn's end.
- The page has no btw button: ⌘⇧K opens the native column, behind `side_questions`.
- **No flash of the native drawer:** until the page drew the first push after it loaded
  (`Sent::shown`) its ground covers it, also while the page itself loads; past `COVER_WAIT` (1 s) the
  cover has the header (Terminal is the way out) and says it is loading (`chat_cover`). Past
  `SILENT_WAIT` (10 s) it counts as stopped (`RendererEnd::Silent`): Reload. Under the cover a waiting card takes no key: nobody saw it. Before, the
  native drawer drew at once, then the page (#235), and after #952 still while the page loaded.
- **Measured** (`drawer.page.echo`, `drawer.page.frames`, test runs only), 1024x674, 2026-12-06:
  a key's echo in release, page p50 24 ms, p95 30 ms; native p50 7 ms, p95 13 ms (dev build: page
  21–23 / 26–28, native 1–5 / 7–8). Native is timed to its render, the page to the first GPUI frame
  after Chromium painted the push. The gap is the OSR hand-off the latency study measures
  (`docs/ai/web-conversation-perf.md`, #809): Chromium's idle begin-frame, paint to app, the next GPUI
  frame; the core, bridge and DOM take 1–2 ms. Fixed by the app driving the page's frames (below).
  Scrolling 400
  kept replies with code: p50 16.7 ms, p95 16.8 ms (60 Hz) at rest; p95 33 ms under a load average of 30 (one missed refresh).

## The task header as built

Mockup §7 (`ottospace-conversation.html`): running, needs you, done, collapsed; the matrix's hover.

- **The core reads out** (`chat_page::Head`, `Readout`): state, the 3×3 station matrix (`MATRIX`;
  Other folds into MCP, Apps into Agents, Hooks into Skills), the line (the running station's
  icon, its text, time) and the context bar. Where the time went is `spent::Spent`, folded from the
  transcript's events with their record times: per station its calls, time in calls and top
  labels; the model's time between them; a prompt's wait (a permission, a question) is You's.
  The hover's `%` is a share of time in calls; its total the time calls ran (calls at once
  counted once), with no process running it counted to its newest event, never to now.
- **The page draws** it by `textContent` alone; a change of line flips (520 ms, instant under
  Reduce Motion), coalesced while one plays. ⇤ and ⇥ only in the side drawer.
- **Clicks** are `Ask::Head(id)`, checked against what the header shows (`head_control`).
- The native header and context dot are not drawn while the page's header shows
  (`chat_page_heads`); until the page painted, its cover has the header past `COVER_WAIT`.
- Not yet: Reopen on a done task (no action), a row's own calls in the hover.

## The page draws on the app's frames

`external_begin_frame_enabled`: Chromium paints only when the app sends a begin frame (`web.rs`,
`begin`, `pace_at`).

- A push is sent as soon as the model changes (`chat_page_soon`, deferred from `dispatch`), never in
  `render`, and a begin frame follows it. Each message from the page asks one too.
- **The tail's cause:** CEF serves one begin frame at a time, and one that begins before the
  renderer has the change paints nothing; Chromium's own scheduler then waits for the next. The
  study's 52 ms p95 and 344 ms stalls were that. So after a change the app sends one a refresh until
  a paint comes (at most 30), then a few more (`Frame::train`) for what settles after.
- The next paced begin frame goes as soon as the last painted, a refresh after it began at the
  soonest (`hold`): a frame slower than a refresh (a long transcript scrolled) is not left a refresh
  idle. A change's goes at once.
- While something moves (`moving`: the spinner, a transition) one a refresh; the page's clock asks
  one when its text changes. At rest none: no paint, no frame.
- A paint has the window drawn at once, presented at the next display-link tick (below).
- A group opens and closes on the click (`held`), its closed calls already in the page; the core's
  push confirms (`clicks`) and a refused click's row is sent again, reverting it.
- The warm page opens with the flag, sized from the drawer until laid out; its ground (the native
  drawer past `COVER_WAIT`) is drawn over it until it painted its rows at its size (`chat_page_shown`, `chat_fits`), once per
  conversation: a resize after draws its last frame stretched until the new one, as before. Off
  show its clock and spinners wait (`__shown`) and its messages draw nothing.

Measured with `scripts/chat-latency` (`OTTOSPACE_CHAT_TRACE`), release, 1024x674, 60 Hz, 40 clicks,
43 keys, 30 opens each, ms p50 / p95. On screen is modelled: a refresh after the frame's display
link began, a frame drawn outside it a refresh after the next. Native varies by run on this machine.

| | before (#817) | after | native |
|---|---|---|---|
| click on a group → on screen | 52.6 / 67.1 | 36.5 / 41.6 | 19.8–25.4 / 24.3–33.1 |
| key echo, app's measure (key → frame) | 24.3 / 30.8 | 11.4 / 15.5 | 0.6–6.7 / 3.4–14.0 |
| key → on screen | 40.7 / 47.2 | 35.2 / 38.6 | 22.8–28.9 / 30.9–31.5 |
| first open (shown → page on screen) | 120.3 / 125.6 | 97.4 / 108.6 | |
| warm reopen (page on screen) | 16.6 / 16.6, its fresh paint 33.2 | 16.6 / 16.6, no repaint | |
| at rest, per second | 2 renders, 0 paints | 2 renders, 0 paints, 0 begin frames | |

`--record` measures on screen instead: ScreenCaptureKit films the window, and each click or key is
timed to the first frame the window server showed (`displayTime`) with a pixel changed. Three runs
on main after #823, ms p50: page key 32.2–34.6 against native 25.2–28.0, page click 32.3–36.2
against native 26.7–32.2. The page's frame is ready about 6.5 ms after a key (paint 5.3, then the
draw), sooner than native's display-link frame (7.6–8.3), but `window.draw` presents only at the next
display-link tick, so a mid-refresh paint shows a refresh later. #853 had the drawer page's paint mark
GPUI's layer for display (`display_soon`): GPUI's `displayLayer:` drew and
presented it in that run loop pass's Core Animation commit. Before, it recreated the window's display
link on each call and leaked the old one (about 4.5 KB; the gpui fork's `main` (a6a1b07) pauses
and resumes it instead). Three runs each, interleaved, same machine, ms p50: page click 31.5–32.2 →
19.5–23.0 (native 16.6–25.4), page key 27.7–29.7 → 24.7–26.0 (native 17.1–20.4). Presenting from a
task (`presents_with_transaction` outside the commit, or a plain present) showed no sooner. #853
is undone: its presents at the commit, beside the display link's own (left running since #947),
froze the whole window until a resize gave the layer new drawables. One path again: a paint is drawn
at once and presented at the tick. The stall watcher counts frames presented, not renders:
a paint renders at once, so a dead link would otherwise pass for drawing.

### Beyond the drawer: a page per conversation pane

The drawer is expected to go (conversations in panes, `pane-tabs.md`). What is the page's own is
already per page: `web::Frame` (its size, scale, `laid`, `seq`, the begin-frame `train`, `waiting`,
`moving`) and the page's script, which knows only the conversation pushed to it. What is the
drawer's is a handful of singletons, each becoming keyed by the page's host (the drawer, or a
conversation pane's id):

- `CHAT` (one `Page`) → a small map or pool of pages, one per conversation pane on show plus one
  warm spare, the least recently shown closed past the pool's size (each page is a renderer).
- `PACE` (one timer) → still one timer: `paced` walks every page and sends each its due begin frame.
- `Sent` (`drawer.page`) → one per page: its pushes, rows, `held` clicks, `shown`.
- `chat_page_subject` / `chat_page_held` (from `model.talk`) → the subject of the pane that owns the
  page; `chat_sync`'s `shown` → that pane on show.
- The warm size hint (`drawer.body`) → the pane's rect, or the last size the spare was laid out at.
- `Ask` dispatch stays as it is: every ask is checked against the view that page was sent, and user
  acts only while its pane shows.

As built (first slice): `CHAT` is a map by `web::ChatHost`: `Talk` (the shown conversation's page,
in the drawer or its pane, kept warm) and `Pane(id)` for each other conversation pane on show
(`Model::talks_kept`), opened at first show and closed when its pane shows it no more. `paced` walks
them all. `drawer.kept` holds each kept page's `Sent`. A kept page draws its transcript, header and
composer (its draft unkeyed, no Start, mic or model menu: task 495), and hears only what changes how it reads (groups, rows, links, pictures, its rects and
paints). A press focuses its pane, so it becomes the shown conversation: `chat_kept_sync` swaps the
two pages and their `Sent`s, so each page stays with its conversation, already drawn, and the press
lands on the same page. Its click is heard after the swap (`chat_page_heard` runs
`chat_talk_follows` first), so a first click on Allow, Send now or Done acts at once. No warm spare yet: a kept page's first open shows the pane's ground until it
paints. State: `drawer.kept_pages`, each with its `pane`.

A kept conversation in Terminal view (#846; Codex's always) gets a page too: its transcript read
from its session's file (`Model::talks_kept_read`, `kept_transcript`), followed as a city's sessions
are (`session_follows`), read-only. Its view and agent are left alone: focused, it is its terminal
again, so no page swap. A session with no id known yet (Codex's, until found) or no folder says
"Not shown". Its messages' images are not kept (a city's follow keeps none).

First open is mostly the page laying out again at its real place (its warm size is the drawer's);
its ground covers it meanwhile. Each row's JSON is not cached: building a
push takes 0.2 ms, 2.6 ms over 400 replies and 1,200 calls (`--long 400`), and neither path waits
for it: a click shows before its push (8 ms there), a key's push carries the foot alone (1.4 ms).

## Acceptance criteria, before the flag is on by default

Each with a test that fails when it does not hold.

| Criterion | How it is measured |
|---|---|
| Typing latency | `the_page_composer_echoes_a_key_fast`: p95 < 40 ms; in a long transcript (400 entries of replies and calls) `a_keys_echo_in_the_page_is_about_as_fast_in_a_long_transcript`: p50 ≤ a short one's + 3 ms, on a runner that cannot draw the page at 60 Hz ≤ twice it (a key pushes the composer alone; the page measures only the controls in view). Done |
| Smooth scrolling at refresh, long transcripts | `a_long_transcript_scrolls_smoothly_in_the_page`: p50 ≤ 17.5 ms, p95 ≤ 34 ms over 400 kept replies (the core keeps 400 entries; 2,000 rows never reach the page). Done |
| Stick to the bottom while streaming; no jump when a group opens | `the_page_sticks_to_the_bottom_while_streaming_and_an_opened_group_stays_put`: the newest row drawn over the composer; scrolled up, a row's rect unchanged as rows come; an opened row's and group's head's before and after. Done |
| Selection and ⌘C across messages | `the_user_selects_across_the_pages_messages_and_copies_them`. Done |
| IME, dictation (Right Option), image paste | dictation: `dictating_into_the_page_composer_keeps_the_words_in_its_draft`; IME (the test request `input_method`): `the_page_composer_takes_the_input_method_cmd_keys_ctrl_g_and_esc`; image paste: `an_image_pasted_into_the_page_composer_shows_its_thumbnail`. Done |
| Every native key the same | the key table below, one e2e each |
| Focus handoff loses no keystroke | none: keys never leave GPUI (above). `the_page_composer_types_queues_and_sends_now` types right after the click |
| First paint fast, no flash of the native drawer | page kept warm (below), its ground over it until it drew its rows: `scripts/chat-latency --first` |
| Sneak labels and e2e rects | the page's reported rects (slice 1 does this) |

Dictation is kept exactly: Right Option, the mic, strip, cancel and keep controls, the ⇧ variant,
`dictate_rects`, `OTTOSPACE_DICTATE_FIXTURE`.

## Inventory: every native control and key

Web equivalent: the same id, reported by the page. Slice 1 covers the transcript's.

| Native | What | Slice | Test |
|---|---|---|---|
| `chat-group:<k>:<id>` | open a tool group | 1 | `the_conversation_page_draws_its_groups_and_the_users_click_opens_one` |
| `chat-row:<k>:<id>` | open a call's input and output; on a message between agents, whom it is from or to: opens that conversation | 1 | `chat_page::ask` unit tests; `the_page_sticks_to_the_bottom_while_streaming_and_an_opened_group_stays_put`, `the_pages_copy_controls_copy_a_reply_its_code_and_a_calls_input_and_output` |
| `chat-text:`, `chat-copy:`, `chat-copy-md:`, `chat-code:`, `chat-code-copy:`, `chat-table:`, `chat-picture:` | a reply's text, copy, code, tables, pictures | 1 (draw), 2 (copy: a message's Copy and Copy as Markdown, a code block's Copy, `chat-code-copy:<k>:<id>:<n>` by its place, lit while hovered; `Ask::Copy`, the shell copying its own text) | `the_pages_copy_controls_copy_a_reply_its_code_and_a_calls_input_and_output`; `chat_page` unit tests |
| `chat-diff:`, `chat-diff-path:`, `chat-io`, `chat-io-copy:`, `chat-out:`, `chat-row-body:` | a call's diff, path, input/output | 1 (draw), 2 (copy, path) | `chat-io-copy:` (an open call's input and output): `the_pages_copy_controls_copy_a_reply_its_code_and_a_calls_input_and_output`; a diff has no Copy, natively neither |
| `chat-note:`, `chat-divider:`, `chat-unread`, `chat-latest`, `chat-scroll:` | notes, dividers, unread, jump to latest | done: notes, dividers and unread drawn (`rows.notes`, `rows.dividers`, `foot.unread`; a click lists unread kinds), `chat-latest` over the stream while scrolled away (nothing moves) | `the_page_draws_notes_unread_and_a_divider_and_its_stop_and_jump_to_latest_work` |
| `chat-stop` | stop the turn | done | `the_page_draws_notes_unread_and_a_divider_and_its_stop_and_jump_to_latest_work` |
| `chat-allow`, `chat-deny`, `chat-deny-note`, `chat-show-all`, `chat-card-payload`, `deny-note`, `chat-deny-send` | permission card | 3, done (`chat-details` to add) | `the_page_draws_the_permission_card_and_answers_it_as_the_user_does`; `chat_page` unit tests |
| `chat-ask*` (rows, tabs, send, decline), `ask-other` | question card | 3, done | `the_page_draws_the_question_card_and_answers_it_as_the_user_does`; `chat_page` unit tests |
| `chat-context`, `chat-summary`, `chat-take-over`, `talk-watching` | context dial, summary, take over | 2 | e2e |
| `compose-*` (attach, image, editor, sheet, edge, tags, pen, folder, switch, start) | the composer and its pickers | 2: field `talk:field`, `talk:composer`, `talk:caret`, image chips `talk-image:` with thumbnails, `talk-start` done; attach, editor to add (no folder: the header shows it) | `the_page_composer_types_queues_and_sends_now`, `an_image_pasted_into_the_page_composer_shows_its_thumbnail` |
| `talk-model`, `row-menu:N`; mode and effort pickers | model, mode, effort | 3: model menu in the page done (a pick mid-turn waits for the turn's end, the menu says so); mode, effort not built (no switch the app makes yet) | `the_page_model_menu_switches_from_the_next_turn`; `chat_page` and `model::chat` unit tests |
| `queue-now`, `queue-edit`, `queue-remove` | queued messages | 2, done | `the_page_composer_types_queues_and_sends_now` |
| `suggest`, `suggestion` | suggested reply, chips | 2, done | `the_page_brief_comes_open_folds_on_the_users_click_and_its_suggestion_is_taken` |
| `brief`, `brief-toggle`, `brief-refresh`, `brief-copy`, `brief-link:` | the brief | 2, done | `the_page_brief_comes_open_folds_on_the_users_click_and_its_suggestion_is_taken`; stale: `a_brief_of_the_reply_before_is_stale_while_the_next_is_asked`, `a_folded_brief_opens_again_with_the_next` (core) |
| `handoff-continue` | the opened handoff card's Continue with the other runner (`Action::HandoffContinue`), the user's alone | done | `a_handoff_continues_with_the_other_runner_on_the_users_word_alone` (core), `a_handoffs_continue_hands_the_task_to_the_other_runner_on_the_users_click_alone` (native), `the_page_handoff_card_comes_folded_and_opens_on_the_users_click_alone` (page: offered) |
| `handoff-toggle` | the handoff card (`task_handoff`), folded until the user's click | done | `a_handoff_card_comes_folded_and_only_the_users_click_opens_it` (core), `a_handoff_card_comes_folded_and_opens_on_the_users_click_alone` (native), `the_page_handoff_card_comes_folded_and_opens_on_the_users_click_alone` (page) |
| `btw`, `chat-btw`, `btw-*` | by the way | not ported: `side_questions` flag, off; native | `without_side_questions_cmd_shift_k_opens_no_column` |
| `dictate-mic`, `dictate-chip`, `dictate-cancel`, `dictate-keep`, `dictate-card` | dictation | 2, done (mic in the page; strip, ring, keep native over it) | `dictating_into_the_page_composer_keeps_the_words_in_its_draft` |
| `talk-*` header (title, status, stop, done, snooze, hide, wide, close, back, switch, pr, where, face) | the drawer's header | header slice, done: `talk-snooze`, `talk-adopt`, `talk-hide`, `chat-stop`, `talk-done`, `talk-wide` (⇤), `talk-close` (⇥), `talk-pr`, `view-chat`/`view-terminal`, `dial` (the face), the sub-agents' `face:N`, `faces-more` and its list's `switch:N`; a sub-agent's view (back) stays native | `the_page_header_reads_out_the_turn_and_its_matrix_says_where_the_time_went`, `the_page_header_shows_running_sub_agents_as_faces_and_a_face_opens_one`; `chat_page` unit tests |

| Key | Native | Slice | Test |
|---|---|---|---|
| ↵ | send (`TalkSend`); on a permission card nothing; on a question card its answer, the cursor's row (first the recommendation) | 2, native key | `the_page_composer_types_queues_and_sends_now` |
| ⇧↵, ⌥↵ | new line | 2, native key | `scripts/shots/chat-page-queue.jsonl` |
| ⌘↵ | send now (`TalkSendNow`) | 2, native key | native e2e; Send now's click: `the_page_composer_types_queues_and_sends_now` |
| ⇥ | take the suggestion | 2, native key | `the_page_brief_comes_open_folds_on_the_users_click_and_its_suggestion_is_taken` |
| ⌥1–3 | take a choice | 2, native key | `the_page_brief_comes_open_folds_on_the_users_click_and_its_suggestion_is_taken` |
| ↑ (empty draft) | edit the last queued | 2, core `queue_key` | `the_page_composer_types_queues_and_sends_now`; `up_on_an_empty_composer_edits_the_last_queued` |
| esc | leave, or stop the turn while one runs | 2, native key | `the_page_composer_takes_the_input_method_cmd_keys_ctrl_g_and_esc` |
| ⌃G | draft in the editor (`EditorOpen`) | 2, native key; the page's composer says the editor has it | `the_page_composer_takes_the_input_method_cmd_keys_ctrl_g_and_esc` |
| ⌘A, ⌘C | select all, copy | 2: ⌘C of the page's selection done, in parts past 256 KiB | `the_user_selects_across_the_pages_messages_and_copies_them`, `a_selection_over_256_kib_copies_whole_from_the_page` |
| a, d, s, m on a card | allow, deny, show all, deny with a message | 3, done (permission card) | `the_page_draws_the_permission_card_and_answers_it_as_the_user_does` |
| ↑↓ j k, space, 1–9, ⇥ ⇧⇥, ↵, esc on a question | the question card | 3, done, native keys | `the_page_draws_the_question_card_and_answers_it_as_the_user_does` |
| Right Option, ⇧ Right Option | dictation, as said | 2, done | `dictating_into_the_page_composer_keeps_the_words_in_its_draft` |
| ⌘ anything else | goes on to its binding | 2, native key | ⌘/: `the_page_composer_takes_the_input_method_cmd_keys_ctrl_g_and_esc` |

## Tests

- Core: `chat_page` (the view-model, `ask` and its refusals). Shell: the document's CSP, no
  `innerHTML`/`eval`, link numbering.
- E2E: under `OTTOSPACE_E2E_WEB`, in `cargo e2e`.
- Pictures: `scripts/shot chat-page --bin <web bundle binary>` (page, a group opened);
  `chat-page-queue` (§3: a draft, the queue docked, hovered) and `chat-page-brief` (§4, §5: the
  readout with ghost text, opened, choices); `chat-page-head` (§7: running, needs you, collapsed) and `chat-page-head-hover` (the matrix hovered).
