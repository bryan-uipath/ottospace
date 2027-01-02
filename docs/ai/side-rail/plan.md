# Side rail: ottospace on the second display

Agreed with Bryan, 2026-12-23; slice 1 built. Mock: [mock.html](mock.html).

Bryan: use the second display to "control app layouts that aren't in ottospace, or provide
complementary visuals and data". Pop-out panes and app panes did not do it.

**Why this one could differ.** Those two put ottospace's panes elsewhere, or other apps into its
panes. The rail does neither: apps stay themselves, ottospace only places them and shows what
belongs beside them. It is the user's side of [desktop-tools.md](../desktop-tools.md), which
already gives agents placing without hosting. Tear-off was removed on 2026-12-04 as unused, so
each slice here must earn the next.

## Shape

| Part | Does |
|---|---|
| Sliver | 5 pt, on a display ottospace's window is not on. Lets clicks through. The pointer resting 150 ms at the edge slides the rail out; 400 ms after it leaves, back |
| Rail | Code, pinned apps, app grid, Comment, New task; pin at the foot |
| Code backdrop | City, files, changes of the front workspace, the whole display (behind the menu bar and Dock too), under every app; its button brings it over them. Hold stops following |
| Apps | Click: open if needed, front, to its place. Right click: choose the place |
| Agents' apps | At the foot, over the pin: each app a task uses in no pane (`Model::apps_in_use`), ringed in the task's colour, for 60 s after its last use, the last four. Its words: app, task, what it is doing. Click: the task |
| Layout | Several windows of an app, each with a place. Zoom's is built in |

- **Always on the edge far from ottospace** (Bryan, 2026-12-23: "i alternate moving displays"). No
  left or right setting: worked out again when ottospace or the displays move. ottospace right of the
  rail's display: its left edge. The near edge is the shared border, crossed all day and with no
  stop for the pointer. Displays stacked one above the other have no far side: the last side stays,
  right at first.
- **Drag to move, and swap** (Bryan, same day). The rail dropped on another display goes there. On
  ottospace's, the two swap: ottospace's window takes the display the rail left. ottospace dropped
  on the rail's display: the rail takes the one ottospace left. So the two never share a display.
  - The rail moves on release, never mid-drag.
  - ottospace keeps its share of the display (filled stays filled). A drop by the user's hand keeps
    the spot they chose.
  - Only these two move. Other apps stay; a click in the rail brings one to its new display.
  - A third display: the rail stays put unless ottospace lands on it. Far is away from ottospace,
    even if that edge borders the third display.
  - The core decides (`SetDisplays` and ottospace's display in, the rail's display and edge out).
    Remembered by the set of displays, so docking at another desk brings back that desk's choice.
- **A click on the second display answers there.** A file opens on the backdrop; "Open in ottospace" is
  the explicit way across.
- **Reuse a slot's `Selector`, not the slot.** A slot is a pane waiting for a window. A place is
  a selector and a region of a display, with no pane, no parking and no picture.
- **A window held by a pane is the pane's.** The rail goes to that pane instead of taking it.

## Zoom

Measured in [zoom-ax.md](../1-initial-brainstorm/zoom-ax.md) on one Zoom version. Read "3/4 pane
layout" as three or four panes: share, meeting, chat, participants.

| Phase | Told by | Placed (1920 pt wide) |
|---|---|---|
| Before | only `Zoom Workplace` | nothing |
| Talking | `zm.meeting.window.main` | meeting ⅔; popped-out chat over participants ⅓ |
| They share | a second `Zoom Meeting`, no identifier | share 1224, column 696: meeting over chat and participants |
| You share | `zoom share toolbar window` | the small meeting window and chat, on the display not shared |

- The phase is read when the user snaps, never watched to move anything.
- Zoom's share controls and annotation layers are never moved (the built-in ignore rules).
- Chat and participants are panels in the main window until the user pops them out. The fourth
  pane is therefore participants only when popped out (its window is not measured).

## Layouts: a mini window manager that places once

Bryan, 2026-12-23: "essentially i want a mini window manager. like zoom sprawls out to 4 windows
that i'd like to control"; then "i'd like layout to 'place once' (which is different than how the
existing app panes / slots work). we could potentially have a button or shortcut to resnap".

- **Snap** puts an app's open windows in their places, once. After it they are ordinary windows:
  ottospace watches nothing and pulls nothing back.
- **Ways to snap**: click the app in the rail; or a global key, which snaps the app in front. No
  button of its own: the app's icon is it. Key: `snap_key`, ⌃⌥S proposed.
- **Unsnap**: the same key while the windows are still in place returns each to its frame before the
  snap. Once the user has moved one, the key snaps again.
- **What a layout is, seeing and changing it**: learned from what the user saves, `layouts.md`. No split tree, pane, header,
  parking or slot. Other apps are never moved. Unsnap is `LayoutUndo`, as built.
- **A window that refuses its size** keeps what it took, and may overlap.
- **Mixed apps** (Slack ⅓, Outlook ⅔): a snapshot of the display, under a name, with its own icon.

Rejected: a layout that stays in charge. It must tell the user's drag from the app moving its own
window, correct drift without fighting, and coexist with other window managers. Snap needs none.

## Caveats

1. **Screen sharing.** Sharing the second display shows the rail, file names and all. It must hide
   there, sliver too. Likely signal: Zoom's `Annotation - Zoom` layer covers the shared display.
   Not verified; other meeting apps need their own signal. Until then: a "hide while in a call"
   setting.
2. **macOS reserves no edge.** A pinned rail insets only windows ottospace places. Others lie
   under it.
3. **Native full screen** is a Space of its own. "Fill" is the usable area instead; an app already in full screen
   has to leave it first. The Curtain's panels already join every Space, so the rail can show there.
4. **The sliver covers 5 pt of the app**, where scrollbars are on a right edge. Hence
   click-through and the dwell.
5. **Keyboard.** The rail never takes it. The file filter and the new-task box must, then give it
   back, as Ask's panel does (`take_keys`, `give_keys`).
6. **Zoom's minimum size** is unknown: 696 is the narrowest seen, not a limit.
7. **Unplugging**: the rail goes; windows are left to macOS, not chased. Places are kept by display UUID.
8. **A second live city** costs GPU while it shows. Draw only when visible, swap after the user
   settles on a workspace.

## What exists

| Have | Need |
|---|---|
| `WindowPlace`, `AppOpen`, `WindowTile`, `LayoutUndo` (core and shell) | thirds, remembered places, layouts |
| `Selector`, Zoom's identifiers and ignore rules | a tree per set of windows, the map |
| `float_panel` (non-activating), `Slide` (140 ms) | the rail's window, pointer at the edge |
| City, explorer, review list, drawn in the main window | drawing them in a second window |
| Comment mode over every display | its box opening on that display |
| Displays by UUID, plug and unplug, ottospace's own | the far edge, the swap |

## Slices (flag `side_rail`)

Each a pull request of its own.

1. **The rail.** Sliver, slide, pin, far edge, drag and swap; Comment and New task.
2. **Apps.** Pinned icons, as many as the user pins, then the grid. A click opens the app, brings it to the front and fills
   the display's usable area.
3. **Layouts.** Snap, unsnap, the map, for any app: see `layouts.md`. Not yet: the key, mixed apps.
4. **Zoom.** Hiding while its display is shared. First measured by hand in a
   real meeting: minimum sizes, the shared-display signal.
5. **City** that follows the front workspace, with Hold. A new task then opens no city pane of its own
   (below). Built: the Code button, a backdrop: the city fills the display under every app (Bryan, 2026-12-23: "i
   expected code city to take the full screen and switching apps to go on top of that"), its changed files in a card. No Hold, no file list.
6. **Files and navigation** on the backdrop.
7. **App panes and slots retired** (below).

After 2, a week's use: stop there if the rail goes unused.

### Limits of slice 1

- Its display and pin are not kept across a restart.
- ottospace dragged across by its title bar swaps once macOS says it is on the other display (most of
  the window is over it), not on release.
- A drop that swaps puts a filled window into the other display's usable area.
- New task's box opens centred on the rail's display (Bryan, 2026-12-23) and takes the keyboard without bringing
  ottospace forward; closed, the app in front before has it back.
  Its editor (⌃G) and mark-up (⌘⇧M) still open in ottospace's window.
- It does not hide while its display is shared (slice 4): the flag is off by default.

### The city beside a new task

Bryan, 2026-12-23: "we could skip having a code city pane open automatically with a task - we'd get
that 'for free' - if you have the code city open, it would switch to the new task".

- `city_beside_task` (on by default) opens that pane today. From slice 5 it opens none while there is a
  rail on a second display: starting a task brings its workspace to the front, and the rail's city follows.
- On one display the setting works as today, a rail there or not.
- Held, the city stays where it is; a new task does not end a Hold.

### App panes and slots, retired last

Bryan, 2026-12-23: "as part of this, we could deprecate the old 'app panes' and potentially the slot
concept too". Yes to both, once nothing stands on them:

| Stands on them | Replaced by |
|---|---|
| An app beside your terminals | slices 2 and 3 |
| A slot's rule for which window | a layout's `Selector` (moved, not removed) |
| Agents' `app_read`, `app_look`, `app_press`, `app_set`, their grants (See, Act) by pane | the same by window, granted by app: [desktop-tools.md](../desktop-tools.md), stages 2 to 5 |
| A picture of a covered window | to verify: ScreenCaptureKit of a window ottospace does not host |

- Order: new app panes and slots off by default behind a flag, a release's notice, then removal. A user's
  saved slots become layouts where their rule allows.
- Goes: `hosted.rs`, `titlebar.rs`, `slot_panes.rs`, the hosted halves of `restore.rs`, `recovery.rs` and
  `give_back.rs`, most of `slots.rs` and `rules.rs`, `cargo e2e-apps`.
- Stays: accessibility reads and presses, capture, displays, selectors, `ottospace rescue` while any
  window parked by an older build may exist.

## Review on the second display

Bryan, 2026-12-24: "using that second-screen real estate to review code changes". The mock:
[review.html](review.html). One design: the code backdrop's city becomes a map over the file list, the
diff beside them, in one column as ottospace's own diffs.

| PR | What | State |
|---|---|---|
| 1. Reading | A changed file or lit building opens its diff there. The map has ✕ (hide) and Expand; hidden, a City button beside Tree and List brings it back. Tree first. Both remembered | Building |
| 2. Keys and the beam | `j`/`k`, Space (read, next) and Esc: built. `t`; "changed since you read it"; held when the workspace changes, with Switch or Stay; the beam from the building to its diff | Next |
| 3. Comments and threads | A line's comment to its agent or the pull request; replies; resolve | |
| 4. Sign off | Submit from there: Comment, Approve or Request changes, with a note on the whole change | |

- **The camera follows the file** (PR 2): the city turns and moves, eased, so the file's building stands
  clear and near the diff's edge, and the beam crosses nothing. At once under Reduce Motion. The user's own
  turn of the city wins until the next file.
- **The diff is the rail's own** (`model/rail_review.rs`), no pane's: ottospace's window is as it was. It reads,
  folds and draws as a pane's does. White space is always shown (`gw` is for panes).
- **The rail's change is the branch's committed one**, from its base, and above it **what is not committed**: one row
  a file, the commit to the working tree, staged or not, a new file whole. A file in both is listed in both, each with
  its own diff and tick; its building is lit once, and a click there opens what is not committed. Headings show only
  while something is uncommitted. Read every 3 s while the code view is open, else every 10 s for its button's count
  (`side_rail/local.rs`), by no filter the repository names; another commit checked out, the branch's change is read
  again.
- **Its commits** are under the files (`model/rail_commits.rs`): All changes, then each from the base that shows, merges
  left out, the newest first, 200 at most. One picked, the files, diffs, ticks and lit buildings are what it alone changed
  (its parent to it); the button still counts the whole. Another pull request picked has its own, all of them; one amended
  away, the whole change shows. `]k` `[k` go up and down their list, `‹ ›` too. One `git log` reads them all, once
  each time the change is read, only while the code view is open. The whole stack's are
  under their pull requests' headings, the top one first: a commit is of the lowest that has it (`review::commit_prs`, by
  a `git rev-list --parents` to each one's commit), and over them those of none. A heading folds; `]k` into it opens it.
  One of the stack not on this Mac: no headings.
- **Sign off needs new core rules**: `pr_post` submits as `COMMENT` alone, with no words of its own. A verdict
  and a note join `Submission`; the question before it says both. On the user's own pull request only Comment
  (GitHub refuses the rest). New commits since it was read: refused, as today. Never an agent's act.

### Its moments

By [small-wins](../small-wins/plan.md)'s rules: each marks something the user just did, under a second, over a
screen already live; the commoner, the smaller. Each comes with the PR that brings its act.

| The user | What plays | PR |
|---|---|---|
| Marks a file read | Its tick draws; its building turns from its change's colour to lit cyan | 2 |
| Reads a folder's last file | The folder's row folds with a ✓, its district's edge glows once | 2 |
| Reads the last file | A sweep of light across the city from that building; the foot offers Sign off | 2 |
| Comments on a line | The comment lands on its line, and a spark runs up the beam: a pin stands on the building | 3 |
| Resolves a thread | It folds into a ✓, its pin goes out | 3 |
| Signs off, once GitHub has it | Done's ✓ and confetti, the city lit in the verdict's colour; an approval the brightest | 4 |

The map is the progress: how much is read is how much of it is lit, so there is no score or streak.

## With one display

Bryan, 2027-01-01: "an option for the right rail to show in a single screen too, as a setting". `rail_one_display`, off by
default. There it is a way between Taloplex and other apps, not more room to look at.

- Always at the right edge: Taloplex's own rail is at the left. A second display plugged in, the rail goes there.
- Its first button brings Taloplex forward, on a second display too: an app it opens covers Taloplex.
- Code turns the panes over, as the top row's button, and brings Taloplex forward. No backdrop: Taloplex would cover it.
- No pin yet: it would cover the right of a filled Taloplex, which makes no room for it. No drag: nowhere to go.
- A mouse button held at the edge does not call it: a scrollbar is there. Whether 150 ms is too short there: to try.
- It does not hide while the display is shared (slice 4), and here that is the only one.

## Decided

1. Pinned icons, then the grid. Four at most until 2026-12-27 (Bryan: "maybe no limit for pinned apps? but have an overflow
   experience and a way to drag/reorder priority"): now no limit. More than the rail has room for scroll between the Code
   button and the grid's, fading at the edge; an icon dragged up or down takes that place, so the top ones always show.
2. On a swap, apps the rail placed stay.
3. A city pane can still be opened by hand.

### After trying the first slice (Bryan, 2026-12-24)

"the overall ia for the diff though is great, i love the experience for when i have a worktree and want to look at results".

Built with it: the city rises as the backdrop opens and glides into the map and back (its picture never stretched); a clicked
file's old diff fades while the new one is read, code rains if that takes over 280 ms, and the next file and the one under the
pointer are read ahead; the mountain line behind the city; square edges and a deeper shadow beside the rail.

Then (Bryan, 2026-12-25: "make the diff tree/list full height", "it should just fully fill up the screen", "i don't see the
layers UI", "the reset vs expand icon is confusing"): the files are a full-height column with the city beside it, never
under it; the backdrop reaches the display's edges, its page clear of the menu bar and Dock; the city there has its Layers
button; Reset view is a turning arrow, not a frame. "Still improve the transition from the main to mini mode": one picture, the whole
city's, both ways, then a fade into the map's own; the list makes room under it.

A workspace with no checkout (Home, a routine's report) keeps the last one's city there, its open file too, and says so by its
name; a repository's routine shows that repository.

The name opens a list of worktrees and repositories (`rail_places`), by itself where there is nothing to keep: those an agent
works in or needs you in, those with changes (+/− from their base), the other repositories, then worktrees with nothing
committed. Its order is set as it opens; one listed later goes last. A pick changes the second display alone; it gives way to the next workspace
with a checkout of its own, unless pinned.

The diff there is the native viewer (Bryan, 2026-12-27: "we can reuse our native editor"): its caret, vim's keys, and its
comments, to an agent, as a note or on the pull request. It is a view with no pane (`rail_review::RAIL`), so every rule of a
diff in a pane holds there. A click gives its window the keyboard; Esc gives it back to the app it came from. ⌃⌘C gives it
to the files (`rail_rows`): ↵ takes it on to the diff, Esc back a step at a time.

With one display (Bryan, 2026-12-27: "in the title bar we could have a button for the diff city view, so we could flip between
it"; [options](one-display.html), the flip chosen): the top row's Code button turns the workspace's panes over to the same view
and back. The split tree is untouched, as under zen. With a second display it is the rail's own Code button. A long task title
is cut before the button is; with little room the button is its icon alone.

Review is folded in (Bryan, 2026-12-28: "lets make the code view the only review view"; on one display "I'll ahve to switch to
the 'Code' tab on a singel screen, but i think thats fine", so no side by side): Review Changes, from the palette or a Repos
row, opens the code view on that checkout (`Model::code_show`) and never closes it. The review list is only where `side_rail`
is off, or one that was open already.

## A pane on the rail's display

Bryan, 2026-12: "a general mechanism to extract a pane out to the second screen". ⌃⌘O moves the focused terminal, conversation or
web page there, in the city's place, and back ([mock](watch.html)). `model/stage.rs`:

- The pane keeps its place in its workspace's split tree; the main window draws the tree without it. So back is exact.
- One at a time. The city comes back when it goes home, if it was open.
- It goes home when its display goes, when another tab shows in its place, when any pane is in zen, and to be drawn on (a capture).
- Going to it (a click, ⌘J, the line's name) brings its workspace forward. Switching workspaces leaves it there.
- A web page there is seen (`Model::seen`: drawn in either window), so it paints, has the keys and shows an agent's cursor.
- An app that comes over it covers it alone: it stays over the windows behind (Bryan, 2026-12-28: under them all, as
  the city goes, it "just kind of disappeared").

Next: files, diffs and the explorer; then app panes, with an eye button on the rail that moves the app an agent is using.
Not built: dragging a header there.

Next for the code view, each a pull request, in this order:

1. **Faster and steadier.** Built: the rail's city draws straight to a live layer under its window, as the main window's; for its
   glide it is an image. The mountain line stays where it is in the picture as the city turns, also about a point panned to.
2. **Another base** (stacked pull requests): the Changes section's `vs … ▾` menu in the files' head: this one alone, with each
   parent, the whole stack, the last commit. The diffs, ticks and lit buildings follow it.
3. **What the change touches** ([mock](roads.html)). Built for one function, the one the diff's caret is in (Bryan, 2026-12-27:
   "i'd rather have it be automatic, when i navigate to a function"): named over the files, a click lists them; it
   shows who calls it (gold) and what it uses (violet), listed in the files' place and as beams over the city, a
   folder's files sharing one from the lit folder. By name, off each file's tree (`uses.rs`; no compiler): a name several
   functions have and nothing tells apart is counted as "perhaps", with no beam. Only in languages
   whose calls it reads (`uses::reads`: not Go, C or C++). Of 400 functions here, 96.9% of the sure
   ones were rustc's too. Next: a click on one opens it, every function a file changes at once, tests and perhaps listed.
4. **Colours that tell files apart.** Hot spots mark a file from 10 commits on, a fixed count: in a busy repository most of the
   big ones. Mark the top tenth of the repository's files instead.

Everything at once, on main, is built: every worktree's agents (#1592) and the open pull requests (#1604) on a repository's own
city.

Two cities, one in each window, stay: nothing better to show in the empty tab was found.
