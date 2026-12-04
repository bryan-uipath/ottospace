# Pane tabs and task panes (proposed)

The hierarchy goes from **space → tabs → panes** (`spaces.md`) to **space → panes → tabs**, and a
task's conversation moves from the drawer into a pane. Behind a flag, `pane_tabs`, until every
stage is in.

The owner (bug report, task 135, 2026-12-03): "the tabs at the top just aren't working. I'd
prefer to move the tabs to the _panes_ - so each pane could have tabs. that means command+t
would now create a tab _in a pane_"; "tasks in a workspace / worktree should also be panes,
instead of sidebar right rails. This will affect our 'auto-close' behavior - we only want to
auto-close a workspace if it was initiated as a task and then all panes closed. in addition,
when starting a new task, we should animate the 'task' into a full pane". On the top row: "just
show details about the current workspace (title, task icons, and maybe some contextual options
on the right)"; "this would also mean the right rail goes away. I'd like to move the 'tools'
like transcribe over to the left rail, on the bottom (and they would slide out from the left)".

## Decisions (the owner, 2026-12-03)

- **A pane is a stack of contents.** Each pane tab holds one content: a terminal, an app window,
  a viewer, a web page, a task's conversation. Splits stay one level, the space's. No nested
  trees.
- **One layout per space.** A space has one split tree; the top row's tabs go.
- **The top row is the workspace's header**: its title, its tasks' badges, contextual controls
  on the right (split, fill, bug, as today). No list of tabs.
- **A new task fills its workspace.** Its conversation is the workspace's first pane, filling it;
  the task animates from the new-task box into that pane.
- **Auto-close only a task's workspace.** A workspace closes by itself only when it was started
  as a task and its last pane closed.
- **The right rail goes.** Tasks are panes; tools (for now the transcript) move to the foot of the
  left rail, under a divider, and slide out from the left as its sections do.

## The model

- `Pane` gains `tabs: Vec<PaneId>` (the contents, in order) and `shown`: the layout's `Leaf(id)`
  names the pane (the stack); each content keeps its own `PaneId`, so everything that talks to a
  content (terminals, hosted windows, marks, `capture`, `wait`) is unchanged.
- A stack has at least one content. Closing its last closes the pane, and the split around it
  as closing a pane does now.
- Focus is a content: the focused pane's shown one. Moving focus (⌘⌥ arrows, a click) lands on a
  pane's shown content.
- `Tab` goes. A space owns `layout` and `focused` directly. `Tab::folder` (the empty state's
  city) and `Tab::display` (a tab folded out to a display) move to the space.
- **A task's conversation is a content** (`Kind::Task(id)`), drawn as the drawer draws it today.
  Several tasks in one workspace (`spaces.md`, "Several tasks in one workspace") are several
  contents: tabs of one pane by default, split by the user. `Space::front` becomes the focused
  task content; the drawer rail goes.

## Tools on the left rail

- The drawer rail's `everywhere` part (`model/rail.rs`, now only the transcript) moves to the foot
  of the left rail (`rail:transcript`), under a divider, always in view while the sections above
  scroll. Its look as now: grey idle, the accent while on, a red dot while it records.
- A click slides the tool out from the left as a section's overlay does (`overlays.rs`, its
  slide, `counts.overlay_frames`); a click again, or Esc, slides it back. One overlay at a time:
  a tool replaces an open section, as sections replace each other.
- The transcript's view (idle: "Transcribe a window…" and Today) is drawn in that overlay. Its
  status bar item opens it the same way.
- Who: as now (`ListenShow` the user's alone).

## Keys

| Key | Now | With `pane_tabs` |
|---|---|---|
| ⌘T | new tab in the space | new tab in the focused pane: an empty content (the empty state's choices) |
| ⌘W | close pane | close the shown content; the last closes the pane |
| ⌘⇧W | close tab | close the pane, all its contents |
| ⌘⇧] / ⌘⇧[, ⌃Tab | next / previous tab | next / previous content in the focused pane |
| ⌘⌃] / ⌘⌃[ | next / previous space | unchanged |
| ⌘⌥] / ⌘⌥[ | cycle the rail | next / previous task content in the workspace |
| ⌘⇧R | collapse the drawer | the transcript's overlay, open or closed |

Drag a pane tab onto another pane: it joins that stack; onto a pane's edge: a split.

## Drawing

- A pane with more than one content shows a strip of tabs in its header: title, ×, the shown
  one lifted. One content: the header as today, no strip (no layout change for a single pane).
- A task content's tab carries its badge and state dot.

## Auto-close

- Now: a temporary workspace closes when its last tab closes (`spaces.md`, "Temporary
  workspaces"), with Undo.
- With `pane_tabs`: a workspace closes by itself only if it was **started as a task**
  (`Space::from_task`, set when ⌘N made it, never later) and its last pane closed. Then as now:
  hidden with Undo for `NOTICE_MS`, then gone.
- Any other workspace whose last pane closes stays on show, empty (the empty state, its city).
  The user's × or ⌘⌃W still closes a temporary one, as now.
- Home never closes.

## The new task's animation

- The user's ↵ in the new-task box: the model has already made the workspace and its task pane
  (input never waits). The shell draws the box's frame growing into the pane's bounds over
  ~200 ms (`ui::ease`), the conversation drawn inside it from the first frame.
- Under Reduce Motion it is at once. `counts.task_fill_frames` counts its frames (none at rest).

## Kept between runs

- `layout.json` version 2: each space's `layout` and its panes' `tabs`.
- Version 1 read: a space's first tab's tree is its layout; every other tab's contents join the
  focused pane of that tree as tabs, in order. A task's space gets its conversation as a content
  at the front of its first pane. Nothing is lost; no window moves.

## Who may do what

As now: a client may make, close and focus contents (`split`, `close_pane`, `focus`, and new
`pane_tab_new`, `pane_tab_select`); only the user's step closes a workspace by itself, starts the
new task's animation, or moves a task content between workspaces.

## Stages (stacked pull requests, each shippable, flag off until the last)

1. This note.
2. Core: `Pane::tabs`, `Action::PaneTabNew`, `PaneTabSelect`, `PaneTabClose`, `PaneTabMove`; ⌘T
   and ⌘W under the flag; property-test makers and the rule "every content is in one stack".
3. Shell: the pane's tab strip, its clicks and drags; state `panes[n].tabs`; e2e.
4. Top row as the workspace header; `Tab` removed under the flag; `layout.json` version 2 and the
   version 1 migration.
5. Task conversations as contents; the drawer and its rail removed under the flag, the
   transcript at the left rail's foot; auto-close by `from_task`.
6. The new task's animation.
7. Flag on by default; the old top-row tabs and drawer deleted.

## Open questions

- **Switching workspaces.** With the top row a header, where does the list of open workspaces
  live? Proposed: the Tasks and Workspaces sections and ⌘P (as today), plus ⌘⌃] / ⌘⌃[ (next space,
  as now) to step through open ones. Or keep the workspace pills at the left of the header, the header for the
  selected one.
- **Tear-off.** ⌘⇧O folds a tab out to another display today. Proposed: it folds out a pane.
