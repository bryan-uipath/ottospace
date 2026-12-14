# Desktop tools: agents reach windows without hosting them

A design. 2026-12-14. Nothing here is built.

The owner, after OpenAI's Skydive (2026-12-14): "i'm actually thinking of deprecating our 'app
windows' and just having ottospace have tools to manage windows, like (can you please tile zoom on
my open screen, can you open slack, etc)?" And: "i don't really like the way we embed app tiles in
ottospace currently, but i love that tasks can interact with them via the accessibility tree."

Consulted: Claude Fable and Codex gpt-6.3-astra, read-only. They agreed on what follows.

## Skydive, in short

ChatGPT's Mac app (GPT-6 family): voice or text to actions on the real desktop. A live video feed
of the whole desktop instead of screenshot loops; audio streamed as tokens; starts acting while
you still talk; an overlay that explains and circles where to click; your input always wins; Esc
Esc stops; a few seconds' pause for review before a send or a permanent delete; a real-time
safety classifier. One agent, in the foreground, on your cursor.

## What to take, what to leave

Take (each answers to the principles in `CLAUDE.md`):

1. **Act through accessibility, not the cursor.** Agent mode's stage (c), designed and not built:
   `app_press` and `app_set` ([agent-mode.md §5](agent-mode.md#5-what-see-and-act-grants)), on
   sneak's checked press (`sneak_apps::check`, `ottospace-mac/src/ax_press.rs`). Today See and act
   grants only what See does.
2. **Review as a decision, not a timer.** A press on a control that sends, deletes, submits or
   pays is a needs-you item in ⌘J with the control's picture, never a countdown. Classified by a
   core rule (role, label), like dictation's `Risk` (`ottospace-core/src/dictation.rs`); an unknown
   control is risky.
3. **One stop.** Esc Esc (or ⌘.), `Origin::User` only: act is off on every window and every
   task's turn is interrupted. Ships with 1.
4. **Point, to teach.** An agent outlines an element and says why ("click here"), with
   comment-anywhere's overlay (`ottospace/src/comment.rs`, `ottospace-core/src/block.rs`). Only
   in reply to the user's own question; Esc clears it.
5. **Voice to a task.** Dictation into the new-task box, finished first.

Leave:

- **The cursor on the foreground desktop.** "Your input always wins" mitigates what ottospace
  does not do: it never acts on your screen, focus or keyboard to make you look.
- **A live feed of the whole desktop.** Access stays per window, granted.
- **Acting while you talk.** Dictation's release inserts, never sends.
- **The speed race** (video perception, audio tokens, pixel control of apps with poor trees).
  That is the model vendors'.

Where ottospace wins: many agents, any runner, in the background, on semantic refs (no vision
model in the loop), with grants you can see and decisions in one queue. Skydive is one agent
borrowing your hands; ottospace is many agents that never touch them.

## Hosting

What the owner likes is the accessibility layer, not the embedding. They are tied only because a
grant is a pane's (`Model::app_access`).

| Hosting gives | Tools give |
|---|---|
| A window as part of a task's workspace: layout, marks, restore, slots | The app as itself: no title-bar crop, no capture pill, no click replay ([hosting-windows.md](hosting-windows.md)) |
| A parked window's picture, for `app_look` while it is off screen | No window stranded by a crash: no guardian, no `ottospace rescue` |
| The pane as the grant's anchor and the robot as its sign | Any window on the desktop, once granted |

Would go, once hosting does: `ottospace-core`'s `hosted.rs`, `titlebar.rs`, `restore.rs`,
`fill.rs`, `new_window.rs`, parts of `rules.rs` and `slot.rs`; `ottospace-mac`'s `recovery.rs`
and `live_layer.rs`; the shell's `give_back.rs`, `freeze.rs`, `slot_panes.rs` and the guardian;
`cargo e2e-apps` and its canary. Stays: AX reads and presses, capture, displays, overlays, slot
selectors (as saved arrangements).

## Grants without a pane

- **Content per app** (bundle id), in settings: Off, See, Act. A window not yet granted is Off:
  `agent_mode`'s default `act` was for windows the user put in a pane, and the whole desktop by
  default would widen access silently.
- **Any task reads any granted window** (decided 2026-12-14), as panes today ("Every window, every
  task", agent-mode.md). Without hosting no window is in a workspace, so this is every window.
- **Arrange is one switch, on** (decided 2026-12-14): every agent may open apps and place or tile
  any window, whatever its content grant. Off in settings closes it for all.
  The frontmost-window rule below still holds.
- **Granted by the user only**, from the status bar's list of granted apps (the robot's new
  place); a client's grant is refused, as today.
- **Every use shows**: a ring on the window while an agent reads or presses it (comment's
  overlay), and the event log.
- **Titles only at See.** A window list at Off gives id, app, display and frame.

## The tools (MCP and socket)

| Tool | Does | Needs |
|---|---|---|
| `windows` | each window: id, app, display, frame; title at See | none |
| `displays` | each display, its frame and free regions | none |
| `app_open {name}` | opens an app, not to the front unless asked this turn | Arrange |
| `window_place {window, display, region}` | `left`, `right`, `full` or a rect | Arrange |
| `window_tile {windows, display}` | tiles them | Arrange |
| `layout_undo` | puts back the last place or tile | none |
| `window_read`, `window_look` | its tree; its picture | See |
| `window_wait {window, condition, timeout}` | replies when its tree matches (a meeting ended) | See |
| `window_press`, `window_set` | as agent-mode §5's `app_press`, `app_set` | Act |
| `window_point {window, ref, note}` | outlines it, for the user's question | See |

Rules, in the core with tests: an agent never moves the user's frontmost window unless the user
asked this turn (else it offers); desktop moves are one at a time across agents; a ref comes from
the asker's last read of that window.

"Tile Zoom on my screen" and "open Slack" are the assistant's (a remote device's say, dictation's
commands, [agents.md](agents.md)): the user asked, so it acts.

## The front door: Ask

Decided 2026-12-14, as an experiment: quick asks get a key of their own, apart from ⌘N, and go
through the same dispatcher a voice device's `POST say` uses. One entry point, two ways in.

```
Ask key (typed, or Right ⌥ held) ─┐
                                   ├─> local match ─> dispatcher (assistant) ─> decision ─> core checks it by origin
POST say (a voice device) ────────┘
```

- **The key**: `ask_key`, as `capture_key` is set (modifiers and a key, `"off"`). Behind a flag
  (`ask`) until the owner is happy with it. Default `alt-space` (⌥Space, the owner's pick; not
  ⌘Space, Spotlight's). Global, from any app, as Capture's is: held, it no longer types a
  non-breaking space, and the ChatGPT app or Raycast may want it too (then set another).
- **A pop-up, wherever you are**: ⌥Space opens a small panel on the screen with the pointer,
  over the app in front, whether ottospace is in front, behind, hidden or minimized. One look
  everywhere; ottospace's window never comes forward for it. It takes the keyboard (you asked)
  without activating ottospace, as Spotlight does; Esc, or a click outside, closes it and gives the
  app you were in its keyboard back. An action closes it with one line (`Opened Slack · Undo`); an
  ephemeral task's answer streams into it, and closing it leaves the line under the assistant's
  row. Built on `float_panel.rs`, which never takes the keyboard today: a panel that can become
  key without activating the app is a spike (GPUI's `WindowKind` may not offer it).
- **⌘N is unchanged.** Ask can file real work too (below), but only on your ↵ to what it shows.
- **Local match first**, no model: open, tile, focus, undo, against installed apps and open
  windows. "Open Slack" is instant from the key or a headset.
- **The dispatcher** is the say router (`ottospace_agents::say`, the assistant persona), its
  decisions data the core checks (`model::remote_say`). It gains `arrange`, `open_app`, `point`
  and `ephemeral` beside `message`, `new_task`, `reply`, `none`.
- **Four outcomes**:

| Outcome | Example | What you get |
|---|---|---|
| Action | "open Slack", "tile Zoom left" | Done at once; a toast, `Opened Slack · Undo` |
| Ephemeral task | "what did Sam ask me in Slack?", "where do I set the layer mask?" | No repository or worktree, a private folder removed after (as the assistant's jobs run); listed under the assistant's row, not in Tasks; done when its turn ends, leaving a line (`Sam asked for the Q1 numbers · Open`). In ⌘J only when it needs you. **Keep as task** makes it a full one, its conversation kept |
| Full task | "fix the flaky e2e test in ottospace" | The dispatcher picks the repository (`>repo` in the words wins) and whether it needs a worktree; the pop-up shows the task as the new-task box would (title, repository, worktree or this checkout, agent), and ↵ files and starts it, Tab opens it in ⌘N to change. Never filed unseen: a worktree is a change on disk. From a device, a proposal the device shows |
| Proposal | words the dispatcher wrote, a message to another task | Shown, carried out on your ↵ (say's rule: only your own words run at once) |

### From a voice device

The same dispatcher, `Origin::Remote(grants)` instead of `Origin::User`.

| | Ask at the Mac | `POST say` |
|---|---|---|
| Action | At once | Needs a new grant, `arrange` (not `control`: typing into terminals is far stronger); `did` lets the device say "Tiled Zoom" |
| Point | On the window asked about | On the Mac's screen: useful only where it is seen (mirrored in a headset); the reply says where |
| Ephemeral | Runs, leaves a line | `say` answers within 30 s, so it returns the task's id at once; the answer reaches the device by the change feed (`ephemeral: true` on the task). Needs `start` |
| "this", "here" | The frontmost window | What the device looked at (`context.task`) |
| Window titles | Shown | Never to a device without `read` |

A device has no keys: the dispatcher decides ephemeral or full there, or `?quick=1` forces Ask's
path (a headset's quick button). One dispatcher at a time stays say's rule for devices; Ask at the
Mac has a slot of its own, never refused because a headset is mid-call.

## Stages

The owner's priorities (2026-12-14): managing layout and outlining a control on a real window
come first.

1. **Grants per app and the arrange tools**, beside hosting, behind a flag (`desktop_tools`):
   `windows`, `displays`, `app_open`, `window_place`, `window_tile`, `layout_undo`. Core first:
   `Action`s and `Effect`s, their tests and `MAKERS`; then the shell (AX frames, Launch Services).
2. **Point**: `window_read` and `window_point` at See, drawn with comment-anywhere's overlay
   (click-through, Esc clears, gone when the window moves or closes).
3. **Act**: `window_press`, `window_set`, the stop key, risky presses to ⌘J.
4. **Look without parking**: check that ScreenCaptureKit pictures a covered, unhosted window
   (neither consult tested it). Yes: `window_look` replaces the parked picture. No: hosting keeps
   that job.
Ask (the front door, above) goes beside stage 1, behind its own flag: its local match needs only
the arrange tools.

5. **A pane points at a window** instead of holding it (a slot as a reference); then live
   placement and parking go.

## Open questions for the owner

- After stage 5, does a workspace still restore its windows' places, or only list them?
