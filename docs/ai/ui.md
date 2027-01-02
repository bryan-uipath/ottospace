# UI components

The shell's small design system: `crates/ottospace/src/ui/`. One builder per component, its
variants an argument. Colours, spacing (`SPACE_*`), type sizes (`TEXT_*`), radii (`RADIUS_*`) and
control sizes (`CONTROL`, `ICON*`) are named in `crates/ottospace-core/src/theme.rs`; a component
takes those, not GPUI's `px_2`/`text_xs`.

A builder draws the look only. The caller adds the control mark (`self.controls.mark(..)`: its
sneak label and its rect in the state), the tooltip and the click.

## States

`ui::State`, shared by every control:

| State | Look |
|---|---|
| `Rest` | live: hover and press show as the pointer makes them |
| `Hover`, `Pressed` | that look, drawn still (the gallery) |
| `Focus` | the keys are on it (list mode, a rail's keys): list mode's colour, a ring or outline |
| `Disabled` | 40 % opacity, no hover, no pointer cursor |

## Colours

A colour is a `theme::Token`, by what it says, not how it looks; `look::rgb` draws it. Two that look
the same today may not under another theme.

| Token | Says |
|---|---|
| `PRIMARY`, `ON_ACCENT` | the accent: what a pane is for, what is picked; words on a filled button. Never a state |
| `NEEDS_YOU` | it waits for the person |
| `WARNING` | something is off, or not there yet; nothing waits for the person |
| `RUNNING`, `SLEEPING`, `DONE` | an agent's or a task's state; `DONE` also what is well (a passed check, a machine online) |
| `ERROR` | it failed |
| `ADDED`, `REMOVED`, `MODIFIED` | a change's lines and files |
| `Token::Syntax*` | code alone |
| `Token::Skyline*` | the commits behind a city: lines grown, shrunk or even, the wall's old and new ends, the commits' row, the mark |
| `Token::CityTenanted` | the dark a city's building is tinted from while an agent is at it |
| `SNEAK`, `PICK`, `APP` and the other modes' | that mode's accent, and its marks (an annotation is `SNEAK`). Never a state |

A colour written by value (`0x18181b`, `black()`) is one no theme can change: a test in `look.rs`
counts them by file, and the counts only go down.

A shadow or a dim is `look::veil()`, black, weaker under a light theme; the light on a top edge is
`look::sheen()`. The code city draws with `look::on_dark::rgb`: under a light theme it keeps our dark.

## Components

| Builder | For | Variants |
|---|---|---|
| `button` | an action | `Primary(label)`: what the pane is for, the accent fill. `Secondary(label)`: outlined and filled, beside a primary. `Icon(svg)`: outlined, reads as a button (the rails' collapse arrows). `Ghost(Face)`: no outline at rest, a header's small words (`Stop`, `Resume`) and icons (`+`). `Danger(label)`: a destructive act beside others, red words, no fill. `DangerPrimary(label)`: what a dialog that exists to destroy is for, red-filled |
| `pill` | a short label in a fill | `Key { lit, small }`: a key cap, lit while held. `Mode(accent)`: the status bar's mode |
| `lifted` | a dialog over the panes (the new-task box) | none: a faint ring, a close and a deep shadow, a light along its top |
| `well` | a field set into a `lifted` dialog | none: a quiet edge, as a dialog's `text_box` |
| `chip` | a small label, as a transcript's | an accent for its text, or none |
| `list_row` | a row of a list | `Normal`: a sidebar row, full colour. `Dim`: a row under a heading (a checkout), muted until hover or the keys |
| `section_heading` | a group's heading in a list | open (▾) or folded (▸), its name and count; a click folds it |
| `nested` | a row or heading down a level of a tree (a repository on a machine, its worktrees) | its depth, `NEST` points each; the hover fill still spans the list. A leaf takes its heading's depth: its mark under the chevron |
| `panel_header` | the top of a panel (the sidebar) | its title in capitals; the caller adds its actions |
| `rail_cell` | a cell of the left or right rail | `Side::Left`/`Right`; `open`: raised in the panel's background with an accent bar on the window's edge and no line toward the panel, joined to it |
| `tooltip` | text under the pointer | `Hint`: a tooltip. `Drag`: what a dragged pane or tab carries |
| `notice_line` | a toast card's line | a neutral card; by `notice::Level`: its left edge's and glyph's colour. The caller adds `button`s (`Secondary`; × `Ghost`) |
| `divider` | the grab of the line between two panes | by `Axis`: `Right` a vertical line, `Down` a horizontal one. `DIVIDER_GRAB` across (a pane's border and padding each side), the resize pointer; hover lights a line down its middle, `Pressed` (dragging) brighter |
| `shimmer` | an agent's working words (the drawer's working line, a running task's row) | by `phase`: a brighter band sweeping across, or none (still: Reduce Motion, waiting on the user). Colours only, `MUTED` to `TEXT`, never amber; `Sweep` asks for its frames while one is drawn |

## In an app of the user's

The same looks as CSS, for the pages in Apps: `crates/ottospace/assets/applet/parts.css`, its sizes and colours printed from
`theme.rs` (`applets::sizes`, `applets::css`). A change to `button`, `chip`, `list_row`, `section_heading`, `notice_line`,
`segments` or `text_box` is made there too. `scripts/shot apps-gallery` draws every part, `scripts/shot ui-gallery` the shell's.

## Long sidebar lists

Use `Workspace::virtual_row` for rows whose height you know before shaping text.
Pass the keyboard list index (including headings) or `None` for a nonselectable row, an optional geometry mark, and the
height in points. Leave scroll tracking, grouping and headings in the parent.

```rust
rows.push(self.virtual_row(Some(at), None, crate::ROW, cx, move |this, cx| {
    sidebar_row(("task", id as usize), this.model.list == Some(at))
        .child(cut_text(title))
        .on_click(open_task(id, cx))
}));
```

Each row reserves its height and records its bounds for keyboard reveal. The closure runs
during prepaint for rows intersecting the clip. Capture an ID or index and build expensive
content inside the closure. Put click targets and hover controls there too. See
`agents_section.rs` for a fixed row and `Workspace::task_row` for extra detail lines.
Rows that wrap unpredictably still need normal layout.

Compare `scripts/typing-latency --tasks 12 --no-record` with `--tasks 200`. Check layout,
prepaint and total render time together. Test a jump to the last row and back, then click
a newly visible control.

## Sidebar sections

One pattern for every section, from an audit of all eleven (2026-12-24,
[sidebar-audit.md](beyond-repos/sidebar-audit.md): what each does today). New sections follow it; old ones
move to it.

- **Header**: `bar_header`. What a section can create, its + creates; + on a heading creates inside it.
- **Adding a thing an agent makes** (a task, routine, agent, app): the new-task box, never a dialog or field of the
  section's own. Its line, ⌃G and `@` are the same; a choice it needs is one of the box's pickers.
- **Scope** has one pair of names: `Global` (the user's, everywhere) or the repository's. Not "yours", "just you".
- **Heading**: `section_heading`: the chevron left, `· n`, a click or ↵ folds, drawn also over a lone group
  (`Workspace::group_heading`). `sub_heading` is a caption inside one, never folds; where it holds rows enough to fold, a machine's repository is the pattern: a full row, its chevron, name, and count at the right (`own_line`). The repository's first, then `Global`.
- **Nested**: what a heading opens is in one `well`; a heading inside it is `nested`, at most three levels (a folder in a folder, as a file tree: eight). No box, no lines
  between rows, no `gap` on the list: it shows between a well's rows as lines.
- **Row**: `sidebar_row` in `virtual_row`, no gap between rows. At its left what state it is in, at its right one fact, then the icons of the agents it is of, if any.
- **A click is ↵.** Both do the same on every row; a row that does nothing has no hover and no pointer. What
  opens a pane takes ⇧ for below, by mouse and key.
- **Actions** show on hover over the right-hand fact, built with `words.rs`: two at most, then ⋯. The ⋯ and a
  right click open the same menu.
- **Every row is a `ListRow`**: the keys reach all that is drawn.
- **Hover** gives at least the whole title.
- **Empty**: one short line, or its + as rows (`empty_add`: `+ New routine`), each a `ListRow` too. **Broken**: the name in `ERROR`, why on hover.

## Dialogs

`ui::dialog`: every centred dialog is one `frame` (`QUESTION` 360 or `FORM` 520 wide): a title (a
question or a verb phrase, 14/600), one muted sentence of purpose, × top right, the body, then the
action row.

| Builder | For |
|---|---|
| `frame` | the dialog: title, purpose, × (`close`), body, `actions` |
| `close` | × top right: the same as Esc and Cancel; never drawn with a key |
| `actions` | the row: a destructive act alone at the left, a status line (what ↵ does, what matches), the buttons, the primary right-most |
| `action` | a `button`, 26 high, its keys as caps after its label in its own ink. A question with a second, lesser yes (`Confirm::less`): `Secondary`, between Cancel and the primary, ⌘⇧↵, the dialog `FORM` wide |
| `segments`, `segment` | two to four options, one chosen (a lifted fill, white), each with its letter |
| `consequence` | the line under a choice: what the chosen option does |
| `choice_row` | a checkbox or radio row: the box is the control, the value it acts on muted |
| `switch_row` | a yes or no of its own, kept by the dialog's button: the label over one muted sentence, the switch at the right |
| `text_box` | a field in a dialog; beside `segments` of is / contains / starts with, a title test |
| `row` | a form's row: a muted label right-aligned in a 96 column, the value on one left edge |
| `summary` | the rule or question in one sentence (15/500), first in the body |
| `window_list` | the windows open now, those a rule takes ticked |

- **One primary**, filled in the accent, right-most, with its key. The accent in a dialog is the primary's alone:
  never selection (a lifted fill), never information.
  - **None in an app's permissions dialog** (`render_applet_card`): the user says what something else may do, so both answers are
    `Secondary` and neither is pressed for its looks. They have no key and no sneak label: a click alone answers. Allow is
    `Disabled` until each line was whole on show, and the status line says why.
- **Focus is a ring** in list mode's colour; selection is a fill. Both can sit on one control.
- **Destructive**: red words, no fill, at the far left, never the default. A dialog that exists to
  destroy (delete a worktree) has a red primary that asks ⌘↵; ↵ alone does nothing there.
- **× and Esc** close every dialog and mean Cancel. Neither is drawn as a key. A question keeps its
  Cancel button (the answers are its content); a form drops it.
- **Letters on options** work only while no text field has the keys.
- **Words**: sentence case; a button names its result (`Keep slot`, `Quit`), never `OK`.
- **Backdrop**: one dim, 0.45 (`DIM`), under every centred dialog and panel (the palette, the
  key reference, the clone dialog); 0.2 (`DIM_ANCHORED`) under a list anchored to its place (⌘E).

The new-task box is the page's (`docs/ai/web-new-task.md`), not on this system.

## Consistent UX

Before you build, find the nearest UI there is and start from it:

| New | Start from |
|---|---|
| a sidebar section, its heading, rows, + or empty state | "Sidebar sections", then Routines; where they differ, the rules win |
| adding a thing an agent makes | the new-task box and its pickers (`model/pickers.rs`) |
| a question or a form | `ui::dialog` ("Dialogs") |
| a list to pick from | a picker's list (`picker_list`), or the palette |
| an action on a row | `words.rs`, and the row's menu (`row_menu.rs`) |
| commenting | the comment mode (`model/comment.rs`) |

When it does not fit, change it for both; a second one beside it is the last resort.

### Reviewing UX

For a diff that changes what a person sees or does (look, word, key, click, order). The reviewer opens the UI named in
`Compared with:` and its code (`none`: checks the why), looks for a nearer one, then asks, of it and of this page's rules:

1. **Component**: is one drawn by hand that `ui/`, or the nearest UI, has?
2. **Words**: is the same thing called by another name, or a button's verb of another form? e.g. `Create app`
   beside `Start` for a routine.
3. **Keys and clicks**: do ↵, Esc, ⇧, a click, a right click and the list's keys do what they do there?
4. **Order**: are groups, pickers, menu items and buttons in the same order?
5. **States**: are empty, broken, folded, selected and hovered drawn as there?
6. **Siblings**: list every UI of the same kind (e.g. each section with a +, each kind the new-task box makes), not
   only the one named. Does one have a control, word, order or empty state another lacks or does otherwise? Fixed here,
   or named in the pull request.

A difference the pull request does not state is a finding: it names both places (`file:line`) and what a person sees
differ. One it states, with why, is none, unless it breaks a rule of this page the pull request does not change.

## Rules

- **One primary button per pane.** It is what the pane is for. Everything else is secondary,
  ghost or icon.
- **Keys appear in tooltips**, `Collapse into the rail · ⌘⇧R`, never on the control; except in a
  dialog, where each key sits on the control it presses as a cap (`ui::dialog::action`), and no
  footer line repeats them.
- **No explanatory sentences.** Make it clear up front: a label, an icon, a state's look. A
  tooltip names what a control does, in a few words. A dialog has its one sentence of purpose, and
  a choice its one consequence line.
- **Untrusted text is marked.** Text a model, a meeting or another app wrote is drawn as data
  (quoted, labelled or in its own muted style), never as ottospace's own words or instructions.
- **One menu.** A new menu is a `MenuOf` with its `Item`s (core `row_menu.rs`), drawn by `render_row_menu`,
  by the page while it holds the composer, or by the side rail in its own window (`on_rail`). Its words are in sentence case, `…` on an item that always asks
  first, the destructive item last. Older menus of their own: the robot button's (`agent_mode.rs`), the
  side rail's pinned apps (`side_rail/panel.rs`) and the new-task box's (core `model/pickers.rs`). AppKit's
  `NSMenu` is for a web page's right click, the web profile menu and the menu bar.
- **Every button is a real control with a sneak label.** A clickable element has an id, a
  control mark and a click; sneak mode reaches it as a hand would. But one that gives or refuses a permission,
  as `sneak::permission` lists, has none: a click answers it, or a key it shows, so no letters typed for something else do.

## Gallery

`{"cmd":"ui_gallery","on":true}` (a test run only, `control::test_refusal`) draws every component
in every state over the window; with `"page":"dialogs"` the dialogs' parts, `"examples"` a question
and a form whole. `scripts/shot ui-gallery`
and `scripts/shot ui-dialogs` picture them, so `scripts/shot --compare` compares a change to any component. A new
component or variant goes in `ui/gallery.rs`.
