# The new-task box in a web view

Status: proposed (task 211). Prototypes: `web-new-task/prototypes.html` (open it served, e.g.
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
| C · Readout | A one-line bar while idle; on focus WHERE and WHO as the brief's mono rows, one click or ⌥1…9 each | Middle: new rows, keys for ⌥n |

Recommendation: A first (one slice, ships alone), B's header after it if the handoff to the drawer
should read as one object.

## See-through

- The page paints transparent where it does not paint (as the drawer over the city, `clear`). The
  box's surface is `rgba(24,24,27,a)`: the city or the panes show through it.
- **Blur is the shell's, not the page's.** A windowless Chromium page never sees what GPUI draws
  under it, so CSS `backdrop-filter` blurs nothing. A frosted look needs the shell to draw a blurred
  copy of what is under the box's rect first (the city's picture is ours; panes are not), or no blur:
  tint only. The prototype's Blur slider shows what is lost without it.
- Put aside (Esc): the page dims its own box; the kept line stays the core's (`kept_line`).

## Hosting

As the conversation page: one more `cef_pages` page (or the conversation page in a `new` state:
one page warm, not two), windowless, its size the box's rect, the shell's ⌘ bindings first, keys
never leave GPUI (the core's draft drawn by the page, as slice 2). The dropdown and picker lists
are the page's, drawn above or below the box where there is room; their rects are reported for
sneak labels and `compose_rects`. Behind the flag `web_conversation`, web build only; the lite
build keeps the native box.

## Slices

1. Frame, field, tools and Start in the page; pickers and the tag dropdown still native, drawn
   over it. Tests: the box's `compose_rects` and typing (`the_page_composer_*` as model).
2. The tag dropdown and the three pickers in the page.
3. File chips, `^` references, marked-up snapshots, the tags sheet (⌘/).
4. (B only) the pre-flight header and its fly into the drawer.

## Not in this

- Bug report mode puts the box aside (blurs it) like any mode that takes the keyboard. Keeping it
  drawn under the report's overlay is a general question (what a report pictures), separate.
