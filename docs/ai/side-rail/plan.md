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
| Code panel | City, files, changes of the front workspace. Side, half or full. Hold stops following |
| Apps | Click: open if needed, front, to its place. Right click: choose the place |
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
- **A click on the second display answers there.** A file opens in the panel; "Open in ottospace" is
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
- **What a layout is**: `layout::Node` (the panes' split tree: ids and ratios, already pure) over
  places, each a `Selector`. No pane, header, parking or slot.
- **At a snap**: a place with no window gives its room to its neighbours; a window with no place is
  left alone; other apps are never moved. Unsnap is `LayoutUndo`, as built.
- **One tree per set of open windows**: with a share and without are two arrangements, each
  starting from the default. No variants or conditions to configure.
- **Editing** is in a map in the rail's flyout (right click): drag a gap; drop a place on another's
  middle to swap, on its edge to split (`layout::Zone`, as panes). Each edit snaps.
- **Snapshot makes one** (Bryan: "drag to arrange the windows ourselves, and then take a 'snapshot'
  and adjust the slot filters to persist the layout"). The windows' frames become splits, cut where
  they overlap least. A list then shows each window with its filter, to loosen or leave out.
  - The filter proposed is the tightest that takes one of the windows open now: window id, then
    title, then title with no id (`"identifier": ""`, Zoom's share), then any window of the app.
  - The form is the slot dialog's (`Dialog::count`, `Dialog::listed`), a row a window.
  - The windows of one app, or of the whole display: mixed layouts come free.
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
2. **Apps.** Up to four pinned icons, then the grid. A click opens the app, brings it to the front and fills
   the display's usable area.
3. **Layouts.** Snap, unsnap, snapshot and the map, for any app. Built first: a pinned app's right-click menu
   (Save layout, Put windows back, Forget layout), and a click that snaps. Kept as each window's share of
   the display, as it lay: no split tree, so nothing is straightened and a missing window's place stays empty.
   One arrangement for each number of windows. Not yet: the key, the map, changing a filter by hand (but in
   `window_layouts`), mixed apps.
4. **Zoom.** Its built-in arrangements, and hiding while its display is shared. First measured by hand in a
   real meeting: minimum sizes, the shared-display signal.
5. **City** that follows the front workspace, with Hold. A new task then opens no city pane of its own
   (below). Built: the Code button, a panel of 36% of the display's width, city over changed files; no Hold, no file list, no larger sizes.
6. **Files and changes** in the panel, and its half and full sizes.
7. **App panes and slots retired** (below).

After 2, a week's use: stop there if the rail goes unused.

### Limits of slice 1

- Its display and pin are not kept across a restart.
- ottospace dragged across by its title bar swaps once macOS says it is on the other display (most of
  the window is over it), not on release.
- A drop that swaps puts a filled window into the other display's usable area.
- New task's box opens centred on the rail's display (Bryan, 2026-12-23) and takes the keyboard without bringing
  ottospace forward; closed, the app in front before has it back. The native box, also in the web build.
  Its ⌃G editor and ✎ still open in ottospace's window.
- It does not hide while its display is shared (slice 4): the flag is off by default.

### The city beside a new task

Bryan, 2026-12-23: "we could skip having a code city pane open automatically with a task - we'd get
that 'for free' - if you have the code city open, it would switch to the new task".

- `city_beside_task` (on by default) opens that pane today. From slice 5 it opens none while there is a
  rail: starting a task brings its workspace to the front, and the rail's city follows.
- On one display there is no rail: the setting works as today.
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

## Decided

1. Up to four pinned icons, then the grid.
2. On a swap, apps the rail placed stay.
3. A city pane can still be opened by hand.
