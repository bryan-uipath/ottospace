# Comment anywhere: pick a block of any window and delegate it

Asked by Bryan (2026-12-03): "a comment button that lets me select _anywhere_ on the screen, and
use the a11y tree to select a block to delegate a task". Decided with him:

| Question | Answer |
|---|---|
| Where | Any window on screen, hosted or not |
| How a block is picked | Hover outlines the accessibility block under the pointer; ↑ widens, ↓ narrows; click takes it. Drag still draws a box |
| The button | 💬 in the top bar (left of the splits) and a menu-bar item, plus a key |
| Then | The new-task box opens with the block as a pill (as ✎ does); type the ask, ↵ files the task |

The rule for every surface ("we should have a single unified comment experience", Bryan, 2026-12-26):
`AGENTS.md`, "One comment experience".

It builds [pick-and-app-profiles.md](pick-and-app-profiles.md) §1–2 (Pick on screen, the box
rules), unbuilt there, for the whole screen instead of ottospace's panes.

**Supersedes** for comments only: [capture.md](capture.md) Trust, "Only ottospace's own panes are
captured … never the screen, never a window it does not host". Capture itself is unchanged.

## The flow

1. 💬 (top bar or menu bar) or the key. Only the user's own click or key starts it
   (`Origin::User`; the core refuses `Socket` and `System`, as `CaptureStart`).
2. A clear overlay covers every display. A pill: "Comment · click a block or drag a box · ↑↓ size · Esc".
3. **Hover**: the frontmost window under the pointer (never the overlay) is found, its tree read
   once (cached per window, read again when it moves or resizes), and `ottospace_core::block::Pick::at` chooses
   the block. Its outline is drawn. ↑/↓ widen or narrow it.
   ottospace's own main window too (Bryan, 2026-12-14: "i can comment on a open viewed file"):
   GPUI exposes no accessibility tree, so its tree is what it drew (`comment::own_tree`, nested by
   `block::nest`): each pane (not an app's window), an app's page (`~/.ottospace/apps`) by its elements under the pointer (`__ottoAt`), a viewed file's rows or markdown blocks on show and a
   terminal's rows, with their text, and its controls by id.
   The second display's windows too (Bryan, 2026-12-28): its rail while out, its grid, an app's menu and its
   code view where no app is over it (`side_rail_numbers`; the rest of the rail's windows let clicks
   through, and are looked through). Their tree is their controls and the diff's rows (`beside_tree`);
   anywhere else on the code view (its city has no parts) is all of it: drag a box for less.
4. **Click** takes it: the window's picture (ScreenCaptureKit, by window id), the block boxed on it,
   and the text under it (`capture::nodes_under`). **Drag** takes the box drawn instead,
   for an app whose tree has no good block (Bryan, 2026-12-23: "a click-and-drag gesture if there
   isn't a clean highlighting"): on the window it began on and cut to it, also where the tree is
   empty or not read yet. Under 6 points it is a click; a box thinner than 8 takes nothing.
5. The overlay closes; the new-task box opens with the pill. ↵ files the task with the brief,
   fenced untrusted exactly as capture's.
   Its repository is the listed one the window's title names as a whole word (a GitHub tab's
   `UiPath/app`), unless one is chosen already; the `>` picker lists repositories, not worktrees.
6. Esc ends it with nothing taken.

## The box rules (`ottospace_core::block`, built)

Over the chain from the window to the deepest node whose own frame holds the point (deepest,
then smallest; a node with no frame is passed through, never chosen):

1. Never a block: text runs, images, `AXUnknown`, the window, a web area, a scroll area, anything
   under 16×12 points.
2. From the deepest block up, within 4 levels: a cell (not a header) gives its row, also from a
   field inside it (Finder's name).
3. Else the nearest control (a text area too), header (`AXSortButton` cells too) or list, table or
   outline item.
4. Else the deepest block, unless the point is on a container's own blank space: nothing.

A `Pick` is a value of the tree it came from: a tree read again is picked again.

Not built yet: a big text area's paragraph (§2 rule 5 of the pick design: needs
`AXRangeForPosition`).

## Trust

- Only the user starts, hovers, takes and ends. A client cannot see what is under the pointer:
  the hovered block's text is never in the state, only its frame and role.
- Read-only: no accessibility action, no mode write except the existing `ax_mode` reason rules.
  Comment mode is one (`ax_mode::Reason::Comment`): an Electron or Chromium app
  (Slack) shows one web area until asked, so each such app whose window the pointer goes over has
  its mode turned on while comment mode lasts, and off when it ends (a take or Esc); a mode already
  on is never written. Such an app is not in the state's `ax_mode` (which windows the pointer
  visited is not a client's to see). Once the write's watch ends (`AxModeFilled`), the window under
  the pointer is read again (Bryan, 2026-12-06: "for slack, i can't pick a conversation - i can only pick the whole
  screen").
  Until then (the check, then the build: about 2 s in Chrome) no block is outlined or taken
  (a box drawn is, its text said to be cut): the thin tree's blocks are wrong (Chrome's page is one empty group). The state's `comment.refining`
  says so; the overlay frames the window, dashed, and a 🧐 follows the pointer (Bryan,
  2026-12-17: an emoji, not words).
- A window the window rules ignore is never picked, nor one that could not be read while a rule may
  be for it (`rules::may_ignore`); nor a secure text field's value (macOS gives
  none).
- Everything taken is untrusted input to the brief's reader (capture.md, Trust): fenced, prefixed,
  invisible characters removed.
- Needs Accessibility and Screen Recording, as hosting does; without them the pill says which.

## Slices

1. **Core box rules** (`block.rs`). Built.
2. **Core mode** (built): stable (Preview from 2026-12-12; its `comment_anywhere` flag retired 2026-12-20). `model::comment`:
   `CommentStart` (the shell's draft name and word), `CommentPoint { at, window }` (the window
   under the pointer; a new one asks `Effect::CommentRead`), `CommentTree` (the shell's answer,
   `System` only; a tree of a window no longer under is dropped), `CommentWiden`/`Narrow`,
   `CommentDraw { from, to }` (the drag, outlined in the block's place), `CommentTake`,
   `CommentEnd`; `Effect::CommentOverlay`. A take is a material with no pane
   (`Material.pane: None`), its block a box in 0..1 of the window's picture, the tree its text; it
   joins the box's ✎ draft (the box opens, centred) and asks `Effect::CommentShot`, answered by
   `CaptureTaken`. The state's `comment`: `outline` (window, frame, role) and `reading`, never
   text or a title.
3. **Platform** (built): `ottospace_mac::on_screen` (the windows on screen, the pointer),
   `block::front_at` (the frontmost window under a point, floating panels and system dialogs
   such as Force Quit too, up to `TOP_LAYER`: ottospace's main one, never another of its own;
   not the Dock, menus, notifications, a clear overlay that fills a display, or a raised window
   that cannot be read: those are looked through),
   `hotkey::comment_keys` (Esc, ↑, ↓ from any app while the mode is on), `rules::ignores`.
4. **Shell** (built): `comment.rs`. 💬 in the top bar and Tasks › Comment on Any Window; a clear non-activating panel over each display, the outline drawn on it;
   the pointer a cross over every app (`ottospace_mac::cursor`); the
   pointer polled each tick; the tree read off the main thread, again each second (each 300 ms for 2 s after a scroll:
   Chrome's frames were 123 points off as one ended, right within a second, 2026-12-24); a
   click takes it, a drag its box, a right click or Esc ends. A scroll is the
   app's: the panels let the pointer through until 250 ms after the last one, while an event tap
   (`guard.rs`) keeps the clicks for the mode, so none presses what is under it. The picture: ScreenCaptureKit, that
   window alone. A test run opens no panel and reads no window: `comment_fixture` and
   `comment_input` (test-only) stand for the screen and the hand.
   On a pane of one of the user's apps the take opens that app's Design about the part (`Model::app_pointed`), unless
   it was started from the new-task box or a conversation.
5. **In a conversation** (Bryan, 2026-12-18: "can i add a 'capture' comment button hr too", with
   "the pid, application, a11y tree if available, and image"): 💬 in the composer, where its agent
   takes images. `CommentStart { chat: true }` aims the take at the shown conversation; the take is
   `Effect::CommentPicture` with its note (`capture::comment_note`: app, bundle, pid, title, the
   block's place, the tree's text under it, fenced); the shell keeps the picture, the block boxed,
   in the images folder with `<id>.note.txt` beside it and answers `CommentPictured` (System): a
   comment's image (`Pasted::comment`) in the draft, a Comment chip. Sent, the notes follow the
   user's words (`capture::with_comments`), the transcript shows only the words and the picture.
   The draft counts a comment whose picture is still being kept (`Chat::commenting`): ↵ waits,
   told why, and a failed picture (`CommentPictured { image: None }`) ends the wait. None starts
   while `capture.keep_images` is off. Read back from its session file, a message drops its notes
   (`capture::without_comments`).
6. **On the task's first message** (Bryan, 2026-12-23: "it'd be useful to also show the attached
   artifact"): the marked picture of each capture the task was filed with (💬, ✎, a bug report), a
   thumbnail under the user's words, big on a click (`chat_page::pictures`). Drawn only: the agent
   reads the brief, as before.
7. **Not built yet**: a key from any app, saying a missing permission, e2e-apps
   on the canary.
