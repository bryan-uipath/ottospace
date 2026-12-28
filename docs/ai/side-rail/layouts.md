# Window layouts: ranked windows

2026-12-23. Slice 1 is built (`window_layout.rs`, `side_rail/panel.rs`, `projector.rs`). Clickable mock: `layouts.html`. Bryan: "i'd like to be able to visualize the layout and slots, and make
sure the filtering is right and general enough"; "for slack - i might want it fullscreen _unless_ i pop out a window, and then have
it side-by-side"; "similar for chrome in popping out devtools"; for Zoom "i'd want the share screen to be the larget when visible".

Three independent proposals (GPT 6.3 astra, Opus 5.6, Fable 5.2) agreed: which windows are open decides, never how many, as today. Each
wanted an arrangement saved per combination, and each named the same weak point: Zoom's eight. Ranking removes it.

## The rule

An app has **roles**, ranked, and one number: how wide the big area is.

- The highest role with an open window takes the **big area**. The rest share the column beside it, top to bottom by rank.
- One window: it fills the display.
- A window of no role is left alone.

Placed once, when the icon is clicked; Put back undoes it. Nothing moves as windows come and go.

| App | Rank |
|---|---|
| Zoom | shared screen, meeting, chat, participants |
| Slack | main window (the one opened first), pop-outs |
| Any other app, once saved | as Slack's; until then its front window fills the display |
| Chrome | browser (the frontmost), DevTools |

## Which window has which role

A role has a filter: an id, a title (is, starts with, contains), or **any other window**, one no filter names. Slack's and Chrome's
main windows are that: their titles follow what is in them.

**Zoom's roles are built in**, told by elimination:

1. `Zoom Workplace`: home. In a meeting it is the chat (Zoom shows the meeting's chat there), unless `Meeting chat` is open: then
   left alone. Alone, it fills the display. Close it for the layout with no chat.
2. `Meeting chat`: chat.
3. The id `zm.meeting.window.main`: the meeting. None has it: the ordinary window left that opened first.
4. The next ordinary window left: the shared screen, which starts after its meeting.

Read 2026-12-23, Zoom 7.3.0: a window titled by the meeting's topic, no id, beside the home window. So neither the title `Zoom Meeting`
nor the id can be counted on alone. Not known: whether it was a meeting in full or one still starting.

Read 2026-12-28, someone sharing: the meeting (`zm.meeting.window.main`) and the share, both `Zoom Meeting`, and the meeting's chat in
`Zoom Workplace`, an ordinary window; no `Meeting chat`. A `windows` rule that ignores `Zoom Workplace` keeps it out of the layout.

## Seeing and changing it

Right-click the icon: the map, the ranked roles with the real window each has now, and what is left alone. The same core function as the
click draws it. The pointer on a row lights that window. Drag a row to rank it, the divider to size the big area. Slice 2: a filter's
choices each say how many windows they match now.

**The projector** (Bryan: "almost like the sidebar is a projector shining a virtual blueprint with the positions"): while that panel is
open, the rail shines each place at full size on its display, from the app's icon, over the windows as they are; the row under the
pointer is the bright one. It takes no click and goes with the panel. It flickers on once; under Reduce Motion it is there at once.

Save layout stays, as the quick way in: the windows as they lie give the ranks (by size) and the width, not their exact places.

## Slices

1. The rule, Zoom's, Slack's and Chrome's roles built in, the panel read-only but for ranks and width,
   the projector.
2. Filters: the choices, a role of one's own, leave alone.
3. The snap key.

Today's `window_layouts` (exact places by number of windows) are on no released build: dropped in slice 1, not converted.

## To measure in a real meeting, before Zoom's roles are fixed

- Someone shares: both windows' ids, titles and least widths. The column is about 600 points of 1920; a meeting window has been seen no
  narrower than 696.
- The settings window: ordinary or a dialog, and its title. Whether the popped-out chat floats (a window over the desktop's own
  layer is not moved).
- Chat and participants popped out. You share: which window is left.

## Weakest points

- **One shape.** A big area and a column: no two rows, no equal thirds.
- **Frontmost is a guess** for Chrome: macOS does not say which window DevTools belongs to. Bring the right one forward, click again.
