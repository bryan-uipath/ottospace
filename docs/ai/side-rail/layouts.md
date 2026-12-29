# Window layouts: learned from what you save

2026-12-28. Built (`window_layout.rs`, `side_rail/panel.rs`, `projector.rs`). Replaces the ranked roles of 2026-12-23 (`layouts.html` is
that mock), which named Zoom's, Slack's and Chrome's windows in code. Bryan: "seems unsustainable to have to special case every app";
"ideally i could have a layout when the chat window is there and one when it is just two windows".

## The rule

- Arrange an app's windows on the rail's display, right-click its icon, **Save layout**. That set of windows has that layout: all the app
  has open. One on another display is part of the set, and left alone there.
- A click on the icon puts them there. Placed once; Put back undoes it. Nothing moves as windows come and go.
- Another set of windows, another layout. The same set saved again: in place of the old one. The last 8 are kept.
- Nothing saved, or one window alone: the front window fills the display.

No app's name is in the code.

## Which window is which

macOS does not say what a window is for. In turn:

1. The very window saved, while it stays open and ottospace runs, whatever its title is by then.
2. The app's own name for it (`AXIdentifier`): Zoom's meeting is `zm.meeting.window.main`.
3. Its kind and title, digits aside: `Participants (4)`. A blank title says nothing.
4. What is left, of the same kind (a dialog never stands in for a window, nor for another dialog), in the order they opened: Slack's titles are what they show.

## Which layout

The one with the most windows known (1 to 3); then the fewest places left empty; then the fewest windows left out; then the last
saved. So a set never saved goes by its nearest: a place may stay empty, a window may be left alone, and the panel shows both first.

## Seeing it

Right-click the icon: the map, each window a click places, by its title, and what is left alone. The same core function as the click draws
it. The pointer on a row lights that window.

**The projector** (Bryan: "almost like the sidebar is a projector shining a virtual blueprint with the positions"): while that panel is
open, the rail shines each place at full size on its display, from the app's icon, over the windows as they are; the row under the
pointer is the bright one. It takes no click and goes with the panel. It flickers on once; under Reduce Motion it is there at once.

## Measured in a real meeting

2026-12-28, someone sharing: the meeting (`zm.meeting.window.main`) and the share (no id), both titled `Zoom Meeting`, and the meeting's
chat in `Zoom Workplace`, Zoom's home window; no `Meeting chat`. 2026-12-29, someone sharing: `Meeting chat` popped out,
over the others. It floats (not the window server's layer 0), so the desktop's read passed it over and the panel did not name it. Now such a
window is read, marked `floats`: layouts and Undo alone use it, no tool of an agent's. 2026-12-23, Zoom 7.3.0: a meeting titled by its topic, with no id.

## Weakest points

- **Titles that change, no id.** Reopened, two Slack pop-outs are told apart by the order they opened alone; and a
  layout saved under other titles may come back when those titles do.
- **A window saved with its title keeps that title in `settings.json`** (none if it has an id). Never given to agents.
- A `windows` rule that ignores a window keeps it out of every layout.
- An app opened by the click fills the display with its first window, saved or not: that may be its splash. Click again.
- The first click does less than the roles did: Zoom's windows are placed only once saved.
