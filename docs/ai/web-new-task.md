# The new-task box in a web view

Status: design C chosen by the owner 2026-12-10 (task 211); its rows became dropdowns 2026-12-12. Redesigned 2026-12-22 ("One box", below). Built (`chat_page/task_box.rs`): the page draws every new-task box (⌘N, comment, capture, quick note, new routine, new agent, beside the side rail); the native one is gone (#1062). While ⌃G has its line, the user's editor is in its place; where no page draws it (it stopped, or Chromium does not run), a notice says why, with Reload or Relaunch, and its keys write and start nothing. Prototypes: `web-new-task/prototypes.html` (open it served, e.g.
`python3 -m http.server` at the checkout's top; it loads the conversation page's `mockup.css`).
Scope: the empty tab's box (`settle_place_box`) and ⌘N's box over the panes (`compose_centred`).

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

## C · Readout, as dropdowns

- **Idle**: the empty tab's foot while the box is not open (before ⌘N, or after Esc put it aside):
  one line, the kept line (`kept_line`) or "What needs doing?", and `⌘N`. No rows, no tools.
  Arriving at an empty tab still opens the box, empty and typing (`settle_place_box`): idle is not
  "empty".
- **Open** (rows replaced by dropdowns, the owner, 2026-12-12): the field, then one row: the tools
  (+, comment, ?, mic; ✎ is ⌘⇧M, the editor ⌃G), then the dropdowns, then Start ↵; the hint line under it (`compose_status`).
  - No room here (`max-running.md`): a line under the field with the place it would have, and Start on `<machine>` ⌃↵ and
    Start now ⌘↵ at its right; the button reads Wait in line ↵, quiet.
  - Dropdowns, each what ↵ uses (`compose_choices`), a click opens its
    picker's list (`picker_menu`, native over the page until slice 3): where (`>`, `no repository`
    its list's first row), `this checkout ⇄ new worktree` or `this workspace ⇄ new workspace` (a toggle, `ComposeWorktree`, ⌥⌘N, where
    offered), who (`@`), and project (`#`) only while some task has one (`compose_offers_project`).
  - When (Later, `later.md`) joins them once built.
  - Tab and ⇧Tab step through the lists (`ComposePickerStep`). A tag typed in the line still wins.
- **Motion**: the page is laid out at one height (`PAGE_HEIGHT`), clipped to the box, so opening,
  closing or growing never resizes it; until it painted the state on show (open or idle) the box is
  not drawn (no native look, no stale picture). Esc's fade and ↵'s grow take the page's border.

## One box

The owner, 2026-12-22, in place of C's one crowded row:

- In the field: +, mic, 💬 (`CommentStart`, the snapshot comes back to the box), at most `BOX_CHIPS` attachments, "+N"
  (`&`: the list of all, a row taken or its × leaves it out), Start.
- Under it the pickers (`compose_shown`, `compose_pickers`' order, Tab's too): where with its workspace in one, who with
  its colour, effort, permission mode, when, machine (paired workers only), project (once one is). `set` (the user's
  choice) is white.
- No room: the page hides the hint, then folds pickers into "…" (`fitBox`: defaults before the user's
  choices, where never) and says which (`ComposeMore`); its menu is the core's.
- Only the user's click picks the workspace or a machine; a client's does nothing.

## See-through

- The page paints transparent where it does not paint (as the drawer over the city, `clear`). The
  box's surface is opaque, `--raised`: a tint (`a` .86) let the text under
  it through and was hard to read.
- **Blur is the shell's, not the page's.** A windowless Chromium page never sees what GPUI draws
  under it, so CSS `backdrop-filter` blurs nothing. A frosted look needs the shell to draw a blurred
  copy of what is under the box's rect first (the city's picture is ours; panes are not), or no blur:
  opaque. The prototype's Blur slider shows what is lost without it.
- Esc: at the empty tab's foot the box is put aside, idle (`put_compose_aside`, `compose_placed`);
  centred over panes it closes and its line is gone, as today (`ComposeEscape`).

## Hosting

As the conversation page: one more `cef_pages` page (or the conversation page in a `new` state:
one page warm, not two), windowless, the shell's ⌘ bindings first, keys never leave GPUI (the
core's draft drawn by the page, as the conversation's slice 2). A windowless page draws only inside its own surface:
its rect is the box's, grown by an open list's room (the shell knows it from the core's
`Dropdown`: rows × row height, above or below where there is room). Until slice 3 the lists stay
native overlays over the page. Controls' rects are reported for sneak labels and `compose_rects`. 

## Slices

No native readout first (the owner, 2026-12-10): C is built in the page alone.

1. Core: the `Readout` (each row's options, the lit one, `more ▾`), an explicit `no repository`
   pick the plan honours; unit tests and a property-test maker for any new action. No UI.
2. Page: idle bar, field, readout, tools, Start, and what the box holds before Start (file chips,
   pasted images, marked-up snapshots, each with its ×) in the page; the tag
   dropdown and `more ▾` lists native over it. Before and after with
   `scripts/shot place-box new-task-centred`. Tests: `compose_rects`, typing
   (`the_page_composer_*` as model).
3. The tag dropdown and `more ▾`'s lists in the page, its rect grown for them.
4. `^` references' chips and the tags sheet (⌘/).

## Not in this

- Bug report mode puts the box aside (blurs it) like any mode that takes the keyboard. Keeping it
  drawn under the report's overlay is a general question (what a report pictures), separate.
