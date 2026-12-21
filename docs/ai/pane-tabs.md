# Pane tabs and task panes (proposed)

The hierarchy goes from **space → tabs → panes** (`spaces.md`) to **space → panes → tabs**, and a
task's conversation moves from the drawer into a pane. Behind a flag, `pane_tabs`, until 7d2
retired it.

Replaces, once built: `spaces.md` ("The model", "Several tasks in one workspace" (`Space::front`),
"The drawer's rail", "Collapse", "Kept between runs"); `task-conversation.md` ("Three zones": the
drawer in no tab and no split); `ux-simplification.md` §1.7, §3. Those docs then point here.

The owner (bug report, task 135, 2026-12-03): "the tabs at the top just aren't working. I'd
prefer to move the tabs to the _panes_ - so each pane could have tabs. that means command+t
would now create a tab _in a pane_"; "tasks in a workspace / worktree should also be panes,
instead of sidebar right rails. This will affect our 'auto-close' behavior - we only want to
auto-close a workspace if it was initiated as a task and then all panes closed. in addition,
when starting a new task, we should animate the 'task' into a full pane". On the top row: "just
show details about the current workspace (title, task icons, and maybe some contextual options
on the right)"; "this would also mean the right rail goes away. I'd like to move the 'tools'
like transcribe over to the left rail, on the bottom (and they would slide out from the left)";
"switching workspaces will be done primarily through the command p and tasks tab. Let's remove
those other shortcut keys for now and remove the workspace pills in the top header pane. The
command+shift+o moving to another pane - we can remove that functionality for now, it snot used".

## Decisions (the owner, 2026-12-03)

- **A pane is a stack of contents.** Each pane tab holds one content: a terminal, an app window,
  a viewer, a web page, a conversation. Splits stay one level, the space's. No nested trees.
- **One layout per space.** A space has one split tree; the top row's tabs go.
- **The top row is the workspace's header**: its title, its tasks' badges, contextual controls
  on the right (split, fill, bug, as today). No list of tabs, no workspace pills.
- **Switching workspaces is ⌘P and the Tasks section.** The space keys (⌘⌃] / ⌘⌃[, ⌘⌃1–9) go.
- **Tear-off goes.** ⌘⇧O (fold a tab out to another display), ⌘⇧⌥O (a pane to the other
  display) and Move Tab to Display are removed (`multi-monitor.md`'s tab outs): unused.
- **The brief's view goes.** Opening a captured task no longer shows its brief in the drawer
  (the owner: "The brief isn't used"). The brief's file and `task_brief` stay: the agent reads
  them.
- **A new task fills its workspace.** Its conversation is the workspace's first pane, filling it;
  the task animates from the new-task box into that pane.
- **Auto-close only a task's workspace.** A workspace closes by itself only when it was started
  as a task and its last pane closed.
- **The right rail goes.** Tasks are panes; tools (for now the transcript) move to the foot of the
  left rail, under a divider, and slide out from the left as its sections do.

## The model

- **A stack** (`Stack { id: StackId, tabs: Vec<PaneId>, shown: PaneId }`, owned by the space) is
  what a layout leaf names: `Node::Leaf(StackId)`. `Pane` stays the content record (`id`, `kind`,
  `cwd`, ...), unchanged. Two types: a stack inside a stack cannot be written.
- A pane's id keeps naming a content everywhere it does now: the socket's `close`, `focus`,
  `capture`, `wait`, terminals, hosted windows, marks to a pane. Finding a content's place asks
  the stacks (`Model::stack_of`), not the leaves.
- A stack has at least one content. Closing its last removes the stack and the split around it,
  as closing a pane does now.
- Focus is a content: a stack's shown one. Moving focus (⌘⌥ arrows, a click) lands on a stack's
  shown content.
- `Tab` goes. A space owns `layout`, its stacks and `focused`. `Tab::folder` (the empty state's
  city) moves to the space. `Tab::display` goes with tear-off.
- **A conversation is a content**: `Kind::Conversation(Subject)`, the existing subject (a task, or
  a session that is no task's), drawn as the drawer draws it today. Adopting a session as a task
  changes the subject in place. Decisions' card keeps its own lifecycle (`model/decisions.rs`).
- **Several tasks in one workspace** are several conversation contents, tabs of one stack by
  default, split by the user.
- **The front task** (`Space::front`: the dial's, the chip's, ⌘J's) is the conversation the user
  last selected, kept when focus moves to a terminal. Only the user's step changes it, as now
  (`FRONT_USERS`): a client's focus or tab select of a conversation shows it but leaves the front.
- **Closing a conversation is closing a view.** The task, its agent and its place in needs you
  stay. Its Tasks row, ⌘J and a needs-you click open it again as a tab of the focused stack.

## Starting a task

The core picks the destination; the shell animates to it.

- **A space made for the task** (from Home or a session's, the user's ↵, a filed task started,
  a task in a new worktree): its conversation is the space's only stack, filling it.
- **A workspace bound or joined** (`spaces.md`, "A task started in a workspace", "Several tasks
  in one workspace"): the conversation is a new tab of the focused stack. No other content moves,
  nothing closes.
- ↵ on a dropdown row starts nothing, so nothing animates.

## Tools on the left rail

- The drawer rail's `everywhere` part (`model/rail.rs`, now only the transcript) moves to the foot
  of the left rail (`rail:transcript`), under a divider, always in view while the sections above
  scroll. Its look as now: grey idle, the accent while on, a red dot while it records.
- A click slides the tool out from the left as a section's overlay does (`overlays.rs`, its
  slide, `counts.overlay_frames`); a click again, or Esc, slides it back. One overlay at a time:
  a tool replaces an open section, as sections replace each other.
- The transcript's view (idle: "Transcribe a window…" and Today) is drawn in that overlay.
- Who: as now (`ListenShow` the user's alone).

## Keys

| Key | Now | With `pane_tabs` |
|---|---|---|
| ⌘T | new tab in the space | new tab in the focused stack: an empty content (the empty state's choices). In an empty workspace, its first stack. On Home: as now, a new workspace |
| ⌘W | close pane | close the shown content; the last closes the stack |
| ⌘⇧W | close tab | close the stack, all its contents |
| ⌘} / ⌘{, ⌃Tab / ⌃⇧Tab | next / previous tab | next / previous content in the focused stack |
| ⌘1–9 | tab n of the space | content n of the focused stack |
| ⌘⇧⌥1–9 | move the pane to tab n | move the content to stack n, in reading order |
| ⌘⌃] / ⌘⌃[, ⌘⌃1–9 | next / previous / nth space | gone: ⌘P and the Tasks section |
| ⌘⇧O, ⌘⇧⌥O | fold a tab out, a pane to the other display | gone (separate pull request, below) |
| ⌘⌥] / ⌘⌥[ | cycle the drawer rail | next / previous conversation in the workspace (the user's: puts it in front) |
| ⌘⇧R | toggle the drawer (transcript, box line, conversation) | the transcript's overlay, open or closed |
| ⌘L, ⌘⌥R, ⌘↵, ⌘⇧A | the drawer's composer, wide, go, dial | the front conversation's, wherever it is shown; ⌘⌥R fills its stack (as ⌘⌃F) |
| ⌘⇧S | save the tab into the workspace | save the space's layout into it |
| ⌘⇧B | a web page below (#690) | unchanged |
| Mark Tab (menu, no key) | mark the tab | mark the stack |
| ⌘\| | zoom out to every tab | zoom out to every space |

Drag: the header drag (`Action::MovePane`) gains tabs. Onto a stack's edge: a split, as now. Onto
its centre: the content joins that stack (now: a swap). A pane tab drags the same way.

## Drawing

- A stack with more than one content shows a strip of tabs in its header: title, ×, the shown
  one lifted. One content: the header as today, no strip (no layout change for a single pane).
- A conversation's tab carries its badge and state dot.

## Auto-close

- Now: any space's last tab closed takes it off the row; a kept one stays listed, a temporary one
  is discarded with Undo (`spaces.md`, "Temporary workspaces").
- With `pane_tabs`: a workspace closes by itself only if it was **made for a task**
  (`Space::from_task`, set by the core step that makes a space for a task, above; never by a
  bind) and the **user's** step closed its last content. A client's `close`, or a shell that
  exited (`Origin::System`), leaves it on show, empty.
- Closing it is today's temporary close: asked first while a terminal runs a program, its
  contents kept (not ended) until `NOTICE_MS` passes, Undo brings it back whole. Then its
  terminals and windows end; the task stays listed, its agent running, and its Tasks row opens
  it again in a new space.
- Any other workspace whose last content closes stays on show, empty (the empty state, its city).
  A change for kept workspaces, which now leave the row. The user's × or ⌘⌃W closes one as now.
- Home never closes. Decisions ends as now, with its card.

## The new task's animation

- Started by the core step that made the conversation (an effect carrying its content id), never
  by the key. Input never waits: the model has already moved.
- The shell draws the box's frame growing into the bounds the core gave that content (a filled
  space or a stack) over ~200 ms, an easing of its own, the conversation drawn inside from the
  first frame.
- Under Reduce Motion it is at once. `counts.task_fill_frames` counts its frames (none at rest).

## Kept between runs

- `layout.json` version 2: each space's `layout`, its stacks (`tabs`, `shown`), `focused`,
  `front`, `from_task`. Workspace files (`workbooks/<id>.json`) the same.
- Version 1 read (and the old file kept as `layout.v1.json`):
  - The selected tab's tree is the space's layout, with its focus. Every other tab's contents
    join, in order, the stack that holds that focus; their splits are not kept. All tabs empty:
    an empty space.
  - A task's space: its own task, then its joined ones, each a conversation tab in that stack,
    the saved front shown. Put-away tasks get none.
  - `from_task`: an `Owner::Task` space with no kept workspace linked. A bound one: false.
  - A mark to a tab points to the stack holding that tab's focused pane.
  - No content and no window is lost; other tabs' splits are.

## Who may do what

As now: a client may make, close and focus contents (`split`, `close`, `focus`, and new
`pane_tab_new`). Only the user's step closes a workspace by itself, changes
the front task, or moves a conversation between workspaces. The animation follows the core step,
never an origin of its own.

## Stages (stacked pull requests, each shippable, flag off until the last)

1. This note.
1b. Tear-off and the brief's view removed, flag or not: ⌘⇧O, ⌘⇧⌥O, Move Tab to Display, tab outs and their state;
   `multi-monitor.md` marked replaced there. The main window on
   any display, its fill and display plug/unplug stay; a tab out's hosted windows go with it.
2. Core: `Stack`, `Action::PaneTabNew`, `PaneTabStep`, `PaneTabAt`; a drop
   (`DropPane`) onto a centre joins; ⌘T, ⌘}/⌘{, ⌘1–9 under the flag; `Action::feature`;
   property-test makers and the rule "every content is in at most one stack, its shown one a
   leaf, the rest in no tree". As built (`model/stacks.rs`), simpler than above:
   - A leaf still names a content: the shown one of its stack. `Model::stacks` lists only stacks
     of two or more (`Stack { tabs, shown }`); a pane of one content has none. No `StackId`: every
     path that names a pane (layout, focus, the socket, marks) is unchanged. Stage 4 may give
     stacks an id when `Tab` goes.
   - No `PaneTabClose`: ⌘W (`Close`) closes the shown content and its next tab (else the one
     before) takes its leaf. Closing a tab or workspace closes its stacks' hidden contents too.
   - No `PaneTabSelect`: `Focus` of a hidden content shows it (as anything that shows its tab),
     with `Focus`'s refusals. A pane opened beside one goes beside its stack's shown one.
   - The flag turned off: every hidden content becomes a split beside its stack's shown one.
   - Hidden contents are not kept between runs yet (`layout.json`, workspace files): stage 4.
3. Shell: the stack's tab strip, its clicks and drags; state `panes[n].stack`, `stacks`; the
   requests in `control.rs`, `skill/guide.md`, `sdk/` (`client.ts`, `types.ts`, `parse.ts`,
   `requests.jsonl`); e2e.
   As built (`crates/ottospace/src/pane_tabs.rs`): the strip takes the title's place in the
   header; a tab's press shows and focuses it (`Focus`), its × closes it as the header's does, a
   drag carries it as a header drag carries its pane. State: `stacks` alone (no `panes[n].stack`:
   a pane's stack is the one listing it). Request: `pane_tab_new`.
4. Split in three:
   - 4a, as built: the top row draws Home's icon and the selected workspace alone (its title,
     badges, ×), no "+N"; ⌘⌃] / ⌘⌃[ / ⌘⌃1–9 do nothing and are not listed, in the palette or the
     menus (`Command::retired_by`, `Model::binding_on`). Top-row tabs stay until 4c.
   - 4b, as built: a tab record (`TabRecord`, `layout.json`'s and a workbook's alike) keeps
     `stacks`, each pane's tabs by id, and those kept behind in `panes`, in no tree. No version
     2: an older build reads `panes` by the tree, so it opens the shown tabs alone. A stack that
     does not hold together (a file edited by hand) is left out (`TabRecord::stacked`). Restored,
     a tab behind starts at once: its terminal runs, its app's window is parked, as a tab's
     not on show. The flag off
     at the restore: splits, as when it is turned off. A tab's mark keeps the shown tabs only,
     until marks move to stacks (4c).
   - 4c, as built: one top-row tab per workspace under the flag (`settle_one_layout`, after
     every step). A workspace's other tabs (a file of before, or the flag just turned on) fold
     behind the kept tab's focused pane, in order, each pane a tab there; their splits go, their
     marks stand for the kept tab. Kept: the tab on show, else the workspace's last that holds
     panes. ⌘T, New Tab or a client's `new_tab` in a workspace makes a tab in the focused pane
     (`pane_tab_new`); at Home it starts a workspace, as before. Reopening a workspace that is
     open builds none of its tabs. The core's unit tests run with `pane_tabs` off: its
     tests turn it on.
   The whole:
   Top row as the workspace header, no pills; the space keys removed under the flag; `Tab` removed under the flag (`HOME_TAB` with it), marks,
   zoom-out and workspace files moved to stacks and spaces; `layout.json` version 2 and the
   version 1 migration.
5. Split in three:
   - 5a, as built: auto-close. A space made for a task (`Space::from_task`: true for a space
     made as a task's, a new worktree's too; a workspace a task binds stays false) closes once
     the user's step closed a pane of it and left it none, as its last tab's close does
     (`close_emptied_task_spaces`); a pane moved out closes none. The task stays listed, its row
     opens it again. A client's close, a shell's exit or a timer's leaves it on show, empty, as
     does any step emptying another space. No Undo: what it held is closed already.
     Not while a task of it is pending (not done, snoozed or held: `space_pending`): ⌘W on its
     only conversation left the user nowhere (task 183). It stays on show, empty: the empty
     state's row in New task's place, "Reopen conversation" (⌘⇧R, also with the box at its foot), or a click on
     the header, puts it back in a pane. No agent chip beside the header: its badge is the chip.
     `layout.json` keeps `from_task` per task space; an older file's: no workspace bound.
   - 5b, as built: a conversation is a pane (`Kind::Conversation`, `talk_panes.rs`). The shown
     conversation, open in a workspace (not Home's or Decisions'), has its pane in the tab on show:
     it fills a lone empty pane, else is a new tab of the focused pane. Closing that pane collapses
     the conversation; its agent goes on. The user's focus on one puts it in front with the
     keyboard; a client's move of a pane while the chat has the keys is refused. The drawer does
     not draw it. A new task filling its space is stage 6's.
   - 5c, as built: no drawer rail under the flag (`rail_of` empty, `drawer_rail_width` 0). The
     transcript is a tool at the left rail's foot (`rail:transcript`), under a divider; its click
     shows the transcript over the panes from the left rail, sliding as a section does, and hides
     it again, as its header's ← does, without bringing up its source pane's tab. A section
     opened takes its place, and it the section's, pinned or not (`settle_overlays`); a click
     outside hides it. The conversation's keys in its pane hide it no longer (`listen_hidden`).
     The sections scroll in a short window, the tool stays in view. ⌘⇧R and ⌘⌥] / ⌘⌥[ keep their
     meaning for now: they pick from what the rail held (`rail_items_of`).
6. The new task's animation.
   - As built: the step that starts a task's agent anew and puts its conversation in a pane says so
     (`Effect::TaskFill`). The shell grows the box's ghost (centred, or at an empty place's foot)
     into that pane as last drawn, over 200 ms (`fly::fill`), its clock starting at the pane's first
     frame (it ends if the pane closes, or is not drawn in 500 ms); it fades into the conversation
     under it. A task in a new worktree grows at the ↵ too. Reopening a conversation, or a task
     started with no box open, grows nothing. `counts.task_fill_frames`.
7. Flag on by default; the old top-row tabs and drawer deleted. Split:
   - 7a, as built: the top row's selected workspace is its header, not a tab: its title and
     badges, no raised fill, no colour line, no divider, no × (⌘⌃W still hides it). The + stays,
     with ⌘T at Home, to make a blank workspace once the Workspaces section goes.
   - 7b, as built: the capture key's draft is the new-task box's, as ✎'s (`capture_start`): the box
     opens centred if closed, no bar opens, ↵ after marking is the box with the capture a pill.
   - 7b', as built: the inspector is a pane beside the one it reads (`Kind::Inspector`,
     `settle_inspector_pane`), not a tab of it: a tab would hide the app it outlines. Focused, its
     rows take the keys; closing its pane closes it; the drawer never shows it under the flag.
   - 7c, as built: the flag a preview, on by default (`features.pane_tabs: false` turns it off).
     With the box at an empty place's foot, a task's space is an empty place only until its
     conversation's pane fills it: the box opened there is put aside (`settle_place_box`).
   - 7d: the old top-row tabs and the drawer deleted, in three:
     - 7d1, as built: nothing the drawer still showed under the flag needs it. A session opened at
       Home or Decisions has a space of its own, its conversation a pane (no look in place there).
       Decisions opens on its card alone; ⌘L splits the card's conversation beside it, which
       Decisions' end closes (the talk going on in its workspace). Every box is centred: a client's,
       ⌃G's editor in its frame; the fresh start opens no drawer.
     - 7d2, as built: the flag retired (`RETIRED`), its off branches deleted, the e2e tests on top-row
       tabs or the drawer moved onto pane tabs and conversation panes. The core's unit tests run with
       it. The space keys (⌘⌃1–9, ⌘⌃] / ⌘⌃[) and the top row's + are gone; ⌘⌥] / ⌘⌥[ (the drawer's
       rail, empty now) wait for 7d3.
     - 7d3: the drawer's and the top row's tabs' code, state fields, SDK and guide deleted.
