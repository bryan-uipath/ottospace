# The ghost cursor

One cursor for every agent's act on a pane, a web page's or an app's. Built 2026-12-23, after flow-workbench #7418's `AgentCursor` (a coloured
pointer, a name, a status under it). `ottospace_core::act` decides where it is; `ghost.rs` draws it.

## Why it jumped

- It stayed 0.7 s after each act, then went back to the robot. An agent takes longer than that
  between two acts, so nearly every act was a trip down and a trip up.
- A click that takes its own button away (a menu's item, a link) sent it to the header, for want of a box.
- An act that came mid-glide restarted from the last target, not from where the cursor was.
- `app_press` and `app_set` drew none.

## Now

| | |
|---|---|
| Path | From the robot once. Then from where it is to the next target, mid-glide too |
| Between acts | It waits where it acted: 4 s from its mark's end or the task's last use of the pane (a read, a wait as long as it lasts), then fades there in 0.3 s |
| After it faded | The next act fades it in at its last place, not at the robot |
| Another task's act | Its own cursor, from the robot; the other's fades where it was |
| A use of the whole page (a read, a look, a wait, a scroll, `web_eval`..) | The page outlined, just inside its edge. The cursor stays where it is; none there, it comes in at the top right corner. One after another keep one outline; one right after an act (under 1 s) leaves the act's mark and words |
| The clicked thing gone | A point where it clicked. Typed text's field gone: the header, as before |
| `web_go` | The header's address, as before |
| App panes | The same cursor: the control's box as last read, over the mirrored window, less its cropped title bar. Partly past what shows: the part that does; wholly: the header |
| Reduce Motion | There at once, gone at once |

Its pointer is a plain triangle in the task's colour, rounded, with a soft shadow, a faint glow of
its colour and no rim: not the user's own pointer. A trail follows its glide, as the editor's caret's (`glide.rs`): a
streak back to where it was 110 ms before, caught up at the end; none under Reduce Motion.

Its tag is centred under it (over it at the pane's foot), light words on the task's colour in every theme,
deepened where they would not read (`Theme::light_on`), with a dialog's shadow. Two lines, each cut to fit, never wrapped:

```
✳ T1 Finding a flight      whose, and its status (none: the task's title)
     typed “Lisbon”        what it just did
```

A right click says "right-clicked". Nothing jumps: a mark fades in as its outline settles on the control (160 ms) and
out (220 ms), the last act's going as the cursor leaves; the tag's width and side ease and its old words go before the new come
(200 ms). Reduce Motion: each at once.

- **Icon:** the runner's (`RunnerSpec::icon`), or a saved agent's own: `icon: 🦊` in its file, one character.
- **Number:** `T12`, not `#12`: that is a pull request's in the same header. The conversation's title starts with it too.
- **Status:** `status`, optional on `app_press`, `app_set` and the `web_*` acts, so it costs no call of its
  own. One line, 60 characters, for 30 s or until the next. It is the
  agent's text on the user's screen, so it is drawn as plain text and is never in the state.

- **Typed text:** quoted on the second line, its first 40 characters.
  A wash in the task's colour crosses the field once (0.5 s): it all lands at once, so it is not replayed letter by
  letter. A credential field (a page's password or one-time code, an app's password) takes no typing, and an act that failed
  shows none. An app does not say which field is a one-time code: one set there is shown, as the field shows it. The
  text is never in the state.

Its reactions, moments of delight (`small-wins/plan.md`): 👋 floats up as a task's cursor first comes to a pane, 🥂 as
its turn ends well while the cursor is still there. Once each, never per act; no sound, none under Reduce Motion.

## Over a desktop window

A window in no pane (`window_read`, `window_press`, `window_set`): the same `act` (`Model::window_acts`, by window
id), drawn by the same `Workspace::cursor` in a click-through `float_panel` over the whole window, cut to the parts
under nothing (`Model::window_clear`), so never over another window. The cursor keeps to the largest that holds the
act's control (`Model::window_part`).

- **The window is its task's** from the first read or act until 60 s after the last (`IN_USE_MS`), or the user goes
  into it (then the task's next use): a bold frame in the task's colour, all round. As a task takes it, sparks run round it once
  (`surge.rs`, as at a layout's save); under Reduce Motion the lit border alone.

- It comes in from the window's top right, there being no robot, and rests on its title bar with no target.
- A read lights the frame as it starts; an act rings or washes its control. The tag says `window` for `pane`.
- While it is its task's, the window is looked for ten times a second (`WINDOW_TICK`): moved, the panel follows;
  its control or most of it covered, on another Space, under the Curtain or behind Taloplex filling the display, the cursor hides. None shows: once a second. None in use: no timer, no frames.
- The panel is one level over what counts as covering a window (`block::TOP_LAYER`), so an agent's own
  cursor never makes its window "covered".
- A test run opens no panel: it is drawn in ottospace's window where the made-up window would be.

## Not done

- A live app window (the user is in it) covers ottospace's drawing. No loss today: an act is refused then.
- `act_fixture` and `ghost_app` go with the app pane.
- The icon in the conversation and on the task's row.
- One cursor a pane: two tasks on one page take turns.
