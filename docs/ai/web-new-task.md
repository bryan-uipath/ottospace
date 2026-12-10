# The new-task box in a web view

Status: design C chosen by the owner 2026-12-10 (task 211). Prototypes: `web-new-task/prototypes.html` (open it served, e.g.
`python3 -m http.server` at the checkout's top; it loads the conversation page's `mockup.css`).
Scope: the empty tab's box (`place_box`) and ⌘N's box over the panes (`compose_centred`). Not the
drawer's new-task state, nor the bar's draft.

## Why

The task pane is a page now (`web-conversation.md`): glows, the block caret, raised cards, mono
caps labels. The new-task box is still native (`new_task.rs`, `field.rs`): another look for the
thing that becomes that task pane a moment later. One composer, one look, before and after ↵.

## The designs

All three use the page's own parts (`.composer`, `.field`, `.cfoot`, `.hdr`, `.brief` rows) and
keep today's keys and tags (`#`, `>`, `@`, `^`, ⌘O, ⌘⇧M, ⌃G, Right ⌥).

| | What it is | Build cost |
|---|---|---|
| A · Composer twin | The conversation's composer as is; where and who as chips in its foot, a click opens the picker | Least: the page composer exists |
| B · Pre-flight | The task header to be (badge, title as typed, place line, Later/Start) over the composer; on ↵ it becomes the task's header | Most: the header in a not-started state, and the fly into the drawer |
| C · Readout | A one-line bar while idle; open, WHERE and WHO as the brief's mono rows, one click each | Middle: new rows, an explicit "no repository" |

Chosen: C.

## C · Readout

- **Idle**: the empty tab's foot while the box is not open (before ⌘N, or after Esc put it aside):
  one line, the kept line (`kept_line`) or "What needs doing?", and `⌘N`. No rows, no tools.
  Arriving at an empty tab still opens the box, empty and typing (`settle_place_box`): idle is not
  "empty".
- **Open**: the field; under it mono rows, as the brief's `k`/`v` grid. The core says what each row
  offers and which option is lit (a `Readout`, slice 1); the page draws it.
  - `WHERE`: the first listed repositories (`compose_picks().wheres`, at most `PICKS` = 4), then
    `no repository`, then `more ▾` (today's `>` list, `picker_menu`) when more are listed. Beside
    them one toggle, `this checkout ⇄ new worktree` (`ComposeWorktree`, ⌥⌘N), where offered.
  - `WHO`: the default agent and up to three more of `compose_picks().whos`, then `more ▾`.
  - `PROJECT`: only while some task has a project (`#`'s candidates): up to four, `more ▾`.
  - The lit option is the destination ↵ uses, not a display string: `compose_choices().place` is
    `app · main` or a folder, and `ComposePick { name: None }` only clears the pick (`compose_plan`
    may then inherit the workspace's checkout). So `no repository` needs a pick of its own, an
    explicit none the plan honours, and the `Readout` names which option the plan resolved to.
  - A click is the user's `ComposePick` / `ComposeWorktree`. Tab and ⇧Tab step through the rows'
    lists as they step the pickers today (`ComposePickerStep`).
  - No number keys: ⌥ digits type characters some layouts need (British: ⌥3 is `#`). The
    conversation's ⌥1–3 is taken only while a brief's choices show (`suggestion_key`); the box's
    rows show whenever it is open. Open question for the owner, below.
- A tag typed in the line still wins; its row lights what it chose.
- Then the tools row (+, ✎, ⌃G, mic, Start ↵) and the hint line (`compose_status`: what ↵ does now,
  the list's row while one is open).

## See-through

- The page paints transparent where it does not paint (as the drawer over the city, `clear`). The
  box's surface is `rgba(24,24,27,a)`: the city or the panes show through it.
- **Blur is the shell's, not the page's.** A windowless Chromium page never sees what GPUI draws
  under it, so CSS `backdrop-filter` blurs nothing. A frosted look needs the shell to draw a blurred
  copy of what is under the box's rect first (the city's picture is ours; panes are not), or no blur:
  tint only. The prototype's Blur slider shows what is lost without it.
- Esc: at the empty tab's foot the box is put aside, idle (`put_compose_aside`, `compose_placed`);
  centred over panes it closes and its line is gone, as today (`ComposeEscape`).

## Hosting

As the conversation page: one more `cef_pages` page (or the conversation page in a `new` state:
one page warm, not two), windowless, the shell's ⌘ bindings first, keys never leave GPUI (the
core's draft drawn by the page, as slice 2). A windowless page draws only inside its own surface:
its rect is the box's, grown by an open list's room (the shell knows it from the core's
`Dropdown`: rows × row height, above or below where there is room). Until slice 4 the lists stay
native overlays over the page. Controls' rects are reported for sneak labels and `compose_rects`. Behind the flag `web_conversation`, web build only; the lite
build keeps the native box.

## Slices

1. Core: the `Readout` (each row's options, the lit one, `more ▾`), an explicit `no repository`
   pick the plan honours; unit tests and a property-test maker for any new action. No UI.
2. Native: the readout rows in today's box, behind a new flag (`compose_readout`, named in
   `Action::feature`), so C can be used before the page. Before and after with
   `scripts/shot place-box new-task-centred`.
3. Page: idle bar, field, readout, tools, Start, and what the box holds before Start (file chips,
   pasted images, marked-up snapshots, each with its ×) in the page (`web_conversation`); the tag
   dropdown and `more ▾` lists native over it. Tests: `compose_rects`, typing
   (`the_page_composer_*` as model).
4. The tag dropdown and `more ▾`'s lists in the page, its rect grown for them.
5. `^` references' chips and the tags sheet (⌘/).

## Open

- Keys for the rows' options, if any: ⌃1…9 (types nothing in the line, but macOS may use it for
  Spaces), numbers only while the line is empty, or none (clicks and Tab).
- Slice 2 is optional: it lets C be used before the page lands, at the cost of a second renderer
  for one release.

## Not in this

- Bug report mode puts the box aside (blurs it) like any mode that takes the keyboard. Keeping it
  drawn under the report's overlay is a general question (what a report pictures), separate.
