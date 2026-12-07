# The conversation in a web view

Status: decided by the owner 2026-12-06; slice 1 behind the Experimental flag `web_conversation`.
Mockup: `ottospace-conversation.html` (the conversation design pass), sections 1 to 5.

The conversation drawer is drawn by Chromium (the web build's CEF, `web.rs`), from a page bundled
in the app. The terminal, the explorer and the editor stay native. The lite build (no Chromium)
keeps the native drawer; it is removed later, not by this work.

Why: the mockup's look (phosphor glows, the shimmer, scanlines, raised cards, the composer's glow
ring and its glowing block caret) is CSS. Native GPUI drew none of it, and each would be a renderer
of its own.

## Hosting

- One page, `CHAT` in `web.rs`'s `cef_pages`, beside the web panes: windowless (OSR), its frames
  IOSurfaces drawn by GPUI's `surface`, a paint rings `PAINTED` as for web panes. Opened the first
  time the drawer shows with the flag on; hidden (`was_hidden`) while the drawer is.
- Its size is the transcript's place in the drawer (slice 1: everything above the composer). The
  page lays out to its viewport; the shell never measures its content.
- The page owns scrolling: stick to the bottom while it is there, and the row a click opens stays
  where it was (no jump). Wheel and pointer go to it only from `Origin::User` and while nothing is
  annotated.
- Keys: slice 1 gives the page none; the composer stays native and keeps the keyboard. Slice 2
  routes keys to the page while the composer is the page's (below), the shell's ⌘ bindings first.
- Reduce Motion: the shell sends `still` with every push; `body.still` and
  `prefers-reduced-motion` stop the spinner, the shimmer, the caret's blink and every transition.
- Controls: after each render, scroll and resize the page reports its controls' rects
  (`[id, x, y, w, h]`, at most 2000) with the native ids (`chat-group:<key>:<id>`,
  `chat-row:<key>:<id>`). The shell registers them (`sneak::Controls::marks`), so sneak labels and
  the e2e state's `drawn` find them as they find native ones.

## The bridge

- **Core → page:** a view-model, `ottospace_core::chat_page::View` (rows: `you`, `say`, `group`,
  `call`, `note`, `notice`, `denied`; the working line; `still`), made by `chat_page::view` from the
  transcript and the drawer's look. The shell pushes it on change (`window.chat(patch)`): a
  signature gates it, rows are diffed by id, only changed rows are sent (`reset`, `order`, `rows`).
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

## The lite build

No Chromium: `chat_page_on()` is false, the native drawer draws as today. The flag on without
Chromium (lite, or the web build with Chromium not started) changes nothing
(`web_conversation_without_chromium_keeps_the_native_drawer`).

## Decided (Bryan, 2026-12-06)

- A group's title: the first sentence of the agent's prose just before it (cut), else its first
  call's description, else "N calls" (`transcript::groups`, `transcript::lead`): native and page alike.
- Edit diffs and local image thumbnails in the page: slice 2.
- Call durations: core call timing (#808); the page shows them as the native rows do (`CallRow::time`, `Group` `time`): none while a call runs and the glyphs are still.
- Clicks carry the revision drawn; the core refuses one on an entry replaced since.
- The web e2e runs in CI by the label `pr-e2e-web` (`.github/workflows/e2e-web.yml`).

## Decided (Bryan, 2026-12-07, #817)

- A page selection over 256 KiB copies in parts (`Ask::Copied`, 32 K characters each, at most
  `MAX_COPY_PARTS`); past that, or a part lost, the error bar says so: never a silent miss
  (`a_selection_over_256_kib_copies_whole_from_the_page`).
- The stale brief row opens the previous brief (the mockup's ▴) on the user's toggle
  (`Model::brief_act`, `the_stale_brief_opens_on_the_users_toggle`); no refresh or copy on it.
- No folder in the foot: the drawer's header shows it.
- Image chips carry their thumbnail, as the native chips (PNG, JPEG, WebP; none for a GIF)
  (`an_image_pasted_into_the_page_composer_shows_its_thumbnail`).
- An ended agent's "Show details" stays native under the page until slice 3.
- Duplication between the core and native view-models stays until the web drawer is proven.

## Phasing

1. **Slice 1 (this):** the transcript (everything above the composer) is the page: replies as
   markdown, the user's messages, tool groups as cards with the braille meter and a row per call
   with its icon, the working line (spinner, shimmer, time, `↓ 2.1k tokens`, esc esc to stop; the
   latest thought when the model has it). Clicks act as the native drawer's. Composer native.
2. **Slice 2:** the composer, queue, brief and suggested reply in the page; edit diffs and local image thumbnails in the transcript. The composer keeps the
   mockup's glowing block caret (a caret element of its own, not the system's) and its cyan glow
   ring. Then the acceptance criteria below, then the flag on by default.
3. **Then:** the cards (allow/deny, questions), btw, the switcher; the lite build removed.

## Slice 2 as built

- **Keys stay native.** GPUI keeps the keyboard; the core's draft (`chat.draft`) is the source of
  truth. The page draws it (text, selection, caret, marked text, in UTF-16) with its own glowing
  block caret, and reports the caret's rect and the places ↑/↓ land (`Ask::Caret`). A press or drag
  in the field is `Ask::Press`/`Ask::Drag` → `Edit::Click`/`Edit::Drag`. IME: an input handler
  registered over the page's field rect; `bounds_for_range` answers with the page's caret. There
  is no focus handoff, so no keystroke can be lost on one.
- **The foot** (`chat_page::Foot`): the draft, placeholder, ghost suggestion, hint, chips, queue
  (Send now only with `queue_sends`), brief readout (`Brief`: ready, pending, stale with its age,
  failed), image chips, model chip, mic, btw, Start/Resume, the done offer and unread count. Every
  ask about it is checked against what it shows (`ask`).
- A waiting card (permission, question) keeps the native composer under the page; btw stays native.
- **No blank flash:** the native drawer draws until the page drew the first push after it loaded
  (`Sent::shown`).
- **Measured** (`drawer.page.echo`, `drawer.page.frames`, test runs only), 1024x674, 2026-12-06:
  a key's echo in release, page p50 24 ms, p95 30 ms; native p50 7 ms, p95 13 ms (dev build: page
  21–23 / 26–28, native 1–5 / 7–8). Native is timed to its render, the page to the first GPUI frame
  after Chromium painted the push. The gap is the OSR hand-off the latency study measures
  (`docs/ai/web-conversation-perf.md`, #809): Chromium's idle begin-frame, paint to app, the next GPUI
  frame; the core, bridge and DOM take 1–2 ms. Its fix (the app drives Chromium's begin-frames, the
  push sent at once, not in `render`) is the next step before the flag defaults on. Scrolling 400
  kept replies with code: p50 16.7 ms, p95 16.8 ms (60 Hz) at rest; p95 33 ms under a load average of 30 (one missed refresh).

## Acceptance criteria, before the flag is on by default

Each with a test that fails when it does not hold.

| Criterion | How it is measured |
|---|---|
| Typing latency no worse than native | `the_page_composer_echoes_a_key_about_as_fast_as_the_native_field`: p95 ≤ native's + 33 ms (two frames) and < 100 ms. Done |
| Smooth scrolling at refresh, long transcripts | `a_long_transcript_scrolls_smoothly_in_the_page`: p50 ≤ 17.5 ms, p95 ≤ 34 ms over 400 kept replies (the core keeps 400 entries; 2,000 rows never reach the page). Done |
| Stick to the bottom while streaming; no jump when a group opens | e2e: a row's rect before and after |
| Selection and ⌘C across messages | `the_user_selects_across_the_pages_messages_and_copies_them`. Done |
| IME, dictation (Right Option), image paste | dictation: `dictating_into_the_page_composer_keeps_the_words_in_its_draft`. Done. IME: no socket request types marked text; to add. Image paste: native path, page chip; e2e to add |
| Every native key the same | the key table below, one e2e each |
| Focus handoff loses no keystroke | none: keys never leave GPUI (above). `the_page_composer_types_queues_and_sends_now` types right after the click |
| First paint fast, no blank flash | page kept warm, state pushed before it shows; flag-on → first rows painted |
| Sneak labels and e2e rects | the page's reported rects (slice 1 does this) |

Dictation is kept exactly: Right Option, the mic, strip, cancel and keep controls, the ⇧ variant,
`dictate_rects`, `OTTOSPACE_DICTATE_FIXTURE`.

## Inventory: every native control and key

Web equivalent: the same id, reported by the page. Slice 1 covers the transcript's.

| Native | What | Slice | Test |
|---|---|---|---|
| `chat-group:<k>:<id>` | open a tool group | 1 | `the_conversation_page_draws_its_groups_and_the_users_click_opens_one` |
| `chat-row:<k>:<id>` | open a call's input and output | 1 | `chat_page::ask` unit tests; e2e to add |
| `chat-text:`, `chat-copy:`, `chat-copy-md:`, `chat-code:`, `chat-code-copy:`, `chat-table:`, `chat-picture:` | a reply's text, copy, code, tables, pictures | 1 (draw), 2 (copy) | e2e to add |
| `chat-diff:`, `chat-diff-path:`, `chat-io`, `chat-io-copy:`, `chat-out:`, `chat-row-body:` | a call's diff, path, input/output | 1 (draw), 2 (copy, path) | e2e to add |
| `chat-note:`, `chat-divider:`, `chat-unread`, `chat-latest`, `chat-scroll:` | notes, dividers, unread, jump to latest | 1 (notes, dividers), 2 | e2e to add |
| `chat-stop` | stop the turn | 2 | e2e |
| `chat-allow`, `chat-deny`, `chat-deny-note`, `chat-show-all`, `chat-details`, `chat-card-payload` | permission card | 3 | e2e |
| `chat-ask*` (rows, tabs, send, decline, show all) | question card | 3 | e2e |
| `chat-context`, `chat-summary`, `chat-take-over`, `talk-watching` | context dial, summary, take over | 2 | e2e |
| `compose-*` (attach, image, editor, sheet, edge, tags, pen, folder, switch, start) | the composer and its pickers | 2: field `talk:field`, `talk:composer`, `talk:caret`, image chips `talk-image:` with thumbnails, `talk-start` done; attach, editor to add (no folder: the header shows it) | `the_page_composer_types_queues_and_sends_now`, `an_image_pasted_into_the_page_composer_shows_its_thumbnail` |
| `talk-model`, mode and effort pickers | model, mode, effort | 2: model chip done (its picker native); mode, effort to add | `chat_page::ask` unit tests; e2e to add |
| `queue-now`, `queue-edit`, `queue-remove` | queued messages | 2, done | `the_page_composer_types_queues_and_sends_now` |
| `suggest`, `suggestion` | suggested reply, chips | 2, done | `the_page_brief_opens_on_the_users_click_and_its_suggestion_is_taken` |
| `brief`, `brief-toggle`, `brief-refresh`, `brief-copy`, `brief-link:` | the brief | 2, done | `the_page_brief_opens_on_the_users_click_and_its_suggestion_is_taken`; stale: `a_brief_of_the_reply_before_is_stale_while_the_next_is_asked`, `the_stale_brief_opens_on_the_users_toggle` (core) |
| `btw`, `chat-btw`, `btw-*` | by the way | 3 | e2e |
| `dictate-mic`, `dictate-chip`, `dictate-cancel`, `dictate-keep`, `dictate-card` | dictation | 2, done (mic in the page; strip, ring, keep native over it) | `dictating_into_the_page_composer_keeps_the_words_in_its_draft` |
| `talk-*` header (title, status, stop, done, snooze, hide, wide, close, back, switch, pr, where, face) | the drawer's header | stays native | as today |

| Key | Native | Slice | Test |
|---|---|---|---|
| ↵ | send (`TalkSend`); on a card nothing | 2, native key | `the_page_composer_types_queues_and_sends_now` |
| ⇧↵, ⌥↵ | new line | 2, native key | `scripts/shots/chat-page-queue.jsonl` |
| ⌘↵ | send now (`TalkSendNow`) | 2, native key | native e2e; Send now's click: `the_page_composer_types_queues_and_sends_now` |
| ⇥ | take the suggestion | 2, native key | `the_page_brief_opens_on_the_users_click_and_its_suggestion_is_taken` |
| ⌥1–3 | take a choice | 2, native key | `the_page_brief_opens_on_the_users_click_and_its_suggestion_is_taken` |
| ↑ (empty draft) | edit the last queued | 2, core `queue_key` | `the_page_composer_types_queues_and_sends_now`; `up_on_an_empty_composer_edits_the_last_queued` |
| esc, esc esc | leave; stop the turn | 2 | e2e |
| ⌃G | draft in the editor (`EditorOpen`) | 2 | e2e |
| ⌘A, ⌘C | select all, copy | 2: ⌘C of the page's selection done, in parts past 256 KiB | `the_user_selects_across_the_pages_messages_and_copies_them`, `a_selection_over_256_kib_copies_whole_from_the_page` |
| a, d, s, m on a card | allow, deny, show all, deny with a message | 3 | e2e |
| ↑↓ j k, space, 1–9, ⇥ ⇧⇥, ↵, esc on a question | the question card | 3 | e2e |
| Right Option, ⇧ Right Option | dictation, as said | 2, done | `dictating_into_the_page_composer_keeps_the_words_in_its_draft` |
| ⌘ anything else | goes on to its binding | 2 | e2e |

## Tests

- Core: `chat_page` (the view-model, `ask` and its refusals). Shell: the document's CSP, no
  `innerHTML`/`eval`, link numbering.
- E2E: under `OTTOSPACE_E2E_WEB` with `OTTOSPACE_FEATURES=web_conversation`, the web bundle's binary
  named by `OTTOSPACE_E2E_WEB_BIN` (skipped without it; CI's `cargo e2e` is the lite build, and the
  label `pr-e2e-web` runs them on a pull request).
- Pictures: `scripts/shot chat-page --bin <web bundle binary>` (native, page, a group opened);
  `chat-page-queue` (§3: a draft, the queue docked, hovered) and `chat-page-brief` (§4, §5: the
  readout with ghost text, opened, choices).
