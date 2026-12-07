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

## Phasing

1. **Slice 1 (this):** the transcript (everything above the composer) is the page: replies as
   markdown, the user's messages, tool groups as cards with the braille meter and a row per call
   with its icon, the working line (spinner, shimmer, time, `↓ 2.1k tokens`, esc esc to stop; the
   latest thought when the model has it). Clicks act as the native drawer's. Composer native.
2. **Slice 2:** the composer, queue, brief and suggested reply in the page; edit diffs and local image thumbnails in the transcript. The composer keeps the
   mockup's glowing block caret (a caret element of its own, not the system's) and its cyan glow
   ring. Then the acceptance criteria below, then the flag on by default.
3. **Then:** the cards (allow/deny, questions), btw, the switcher; the lite build removed.

## Acceptance criteria, before the flag is on by default

Each with a test that fails when it does not hold.

| Criterion | How it is measured |
|---|---|
| Typing latency no worse than native | key → painted echo, as `typing_time` measures, in the page's composer; an e2e that fails past a threshold over native's |
| Smooth scrolling at refresh, long transcripts | frame times while scrolling 2,000 rows (virtualize if needed) |
| Stick to the bottom while streaming; no jump when a group opens | e2e: a row's rect before and after |
| Selection and ⌘C across messages | e2e: select, copy, the clipboard stand-in |
| IME, dictation (Right Option), image paste | e2e: marked text; `OTTOSPACE_DICTATE_FIXTURE`; `OTTOSPACE_CLIPBOARD_IMAGE` |
| Every native key the same | the key table below, one e2e each |
| Focus handoff loses no keystroke | e2e: keys sent across the handoff all arrive |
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
| `compose-*` (attach, image, editor, sheet, edge, tags, pen, folder, switch, start) | the composer and its pickers | 2 | e2e each |
| `talk-model`, mode and effort pickers | model, mode, effort | 2 | e2e each |
| `queue-row`, `queue-edit`, `queue-remove` | queued messages | 2 | e2e |
| `suggest`, `suggestion` | suggested reply, chips | 2 | e2e |
| `brief`, `brief-toggle`, `brief-refresh`, `brief-copy`, `brief-link:` | the brief | 2 | e2e |
| `btw`, `chat-btw`, `btw-*` | by the way | 3 | e2e |
| `dictate-mic`, `dictate-chip`, `dictate-cancel`, `dictate-keep`, `dictate-card` | dictation | 2 | e2e with the fixture |
| `talk-*` header (title, status, stop, done, snooze, hide, wide, close, back, switch, pr, where, face) | the drawer's header | stays native | as today |

| Key | Native | Slice | Test |
|---|---|---|---|
| ↵ | send (`TalkSend`); on a card nothing | 2 | e2e |
| ⇧↵, ⌥↵ | new line | 2 | e2e |
| ⌘↵ | send now (`TalkSendNow`) | 2 | e2e |
| ⇥ | take the suggestion | 2 | e2e |
| ⌥1–3 | take a choice | 2 | e2e |
| ↑ (empty draft) | edit the last queued | 2 | e2e |
| esc, esc esc | leave; stop the turn | 2 | e2e |
| ⌃G | draft in the editor (`EditorOpen`) | 2 | e2e |
| ⌘A, ⌘C | select all, copy | 2 | e2e |
| a, d, s, m on a card | allow, deny, show all, deny with a message | 3 | e2e |
| ↑↓ j k, space, 1–9, ⇥ ⇧⇥, ↵, esc on a question | the question card | 3 | e2e |
| Right Option, ⇧ Right Option | dictation, as said | 2 | e2e with the fixture |
| ⌘ anything else | goes on to its binding | 2 | e2e |

## Tests

- Core: `chat_page` (the view-model, `ask` and its refusals). Shell: the document's CSP, no
  `innerHTML`/`eval`, link numbering.
- E2E: under `OTTOSPACE_E2E_WEB` with `OTTOSPACE_FEATURES=web_conversation`, the web bundle's binary
  named by `OTTOSPACE_E2E_WEB_BIN` (skipped without it; CI's `cargo e2e` is the lite build, and the
  label `pr-e2e-web` runs them on a pull request).
- Pictures: `scripts/shot chat-page --bin <web bundle binary>` (native, page, a group opened).
