# Design brief: app windows stay native, agents still reach them

2026-12-14. Proposed. The design: [desktop-tools.md](desktop-tools.md).

## The problem

Today an app window joins ottospace by being hosted: parked off screen, streamed into a pane,
moved back over the pane when clicked ([reference](../reference.md#how-app-windows-are-hosted)).
The owner likes what that enables, agents reading an app through its accessibility tree (pressing
is designed, not built), and not the embedding itself: the app is never quite itself, and every way out has to put
windows back.

## The idea

Windows stay where macOS keeps them. ottospace manages them as tools (open, place, tile) and
grants agents access by app, not by pane. You ask ("tile Zoom on my open screen", "open Slack"),
an agent does it, and any task can read a window you granted.

## The experience, today and proposed

### 1. Open Slack

| Today | Proposed |
|---|---|
| ⌘E, pick Slack, pick its window. It fills the focused pane or splits one; Slack's window is parked off screen and its pane shows a stream of it. | Press the Ask key (⌥Space) from any app and type or say "open Slack", or say it to a headset. No task is made. It opens as a normal window where Slack opens it, in front only because you asked; "open Slack on the left" places it too, and Undo puts that back. |
| Click the pane: the real window moves over it, the status bar says `APP`, F18 or a click returns to ottospace (⌘⌘ is Ask). | Slack is just Slack: ⌘Tab, its Dock icon, its own title bar. No `APP` mode, no return key. |

### 2. A meeting: Zoom beside my notes

| Today | Proposed |
|---|---|
| Zoom in a pane. Its meeting window is a new window: a chip offers it (`Zoom opened “Zoom Meeting” · ◫ ⊟ ×`), or a slot you set up takes it. Zoom remaking its window shows `Zoom replaced its window · Bring it here`. | Ask: "tile Zoom left, my notes right." One request, done, without leaving Zoom. Zoom's new windows open where Zoom puts them; ask again to tile them. |
| A window that refuses its pane's size is cut off or leaves a gap; `fit` moves the splits. | The window keeps its own size; the tile fits around it. |

### 3. An agent reads a Slack thread

| Today | Proposed |
|---|---|
| Slack must be in a pane. The robot in its header sets Off / See / Act; any task reads it (`app_read`, `app_look` of the parked picture). Not in a pane: no agent can read it. | Grant Slack See once, from the status bar's Apps list (every running app, Off included). Any task reads any Slack window, wherever it is. |
| The robot in the pane header shows the grant; each read is a row in the task's conversation. | A ring on the window while an agent reads it; each read still a row in the task's conversation. |

### 4. An agent presses a button

| Today | Proposed |
|---|---|
| Not possible in an app pane: See and act grants only what See does (stage (c), not built). A web pane's agent clicks and types today. | At Act, an agent presses a control by its accessibility ref, never the cursor or keyboard. |
| — | A press that sends, deletes, submits or pays waits for you in ⌘J, with what you need to decide: the window with the control outlined, its label, what the agent says it does and why, the text it would send. Allow or Deny; a control that changed since asks again. |
| — | A stop (Esc Esc in ottospace or the Ask panel; a chord from other apps while an agent acts) drops every pending press and interrupts their turns. A press already handed to the app may finish. |

### 5. "Where do I click?"

| Today | Proposed |
|---|---|
| Nothing; the agent describes it in words. | The agent outlines the control on the real window with a note ("Layer mask: here"), on your question only; Esc clears it. |

### 6. Wait for something in an app

| Today | Proposed |
|---|---|
| The agent reads again and again (one read a second). | `window_wait`: "tell me when the meeting ends" replies once Zoom's tree says so. |

### 7. ottospace quits or crashes

| Today | Proposed |
|---|---|
| Hosted windows sit off screen; `hosted.json`, the guardian process and the next start put them back; `ottospace rescue` for strays. | Nothing to put back: no window was ever moved off screen. The guardian keeps one job, turning off an app's accessibility mode after a crash; `ottospace rescue` stays for windows anything else stranded. |

### 8. Switching workspaces

| Today | Proposed |
|---|---|
| A tab carries its app panes; switching tabs parks the live window and shows the other tab's panes (as previews until clicked); a restart fills each app pane again with a window of its app, when one is open. | Open question: a workspace remembers an arrangement of windows to restore on request, or only lists them. |

## What the person sees that is new

- **The Ask key** (⌥Space; `ask_key`; its `ask` flag retired 2026-12-21): a pop-up over the app you are in, ottospace in
  front or not, through the same dispatcher a voice device uses. An action, an ephemeral task
  with no repository, a full task (a worktree or this checkout) shown first and filed on your ↵,
  or a proposal of what the dispatcher wrote, carried out on your ↵.
- **Apps**, in the status bar: every running app's level (Off, See, Act). Only your own click
  changes one.
- **A ring** on a window while an agent reads or presses it.
- **Decisions in ⌘J** for risky presses, never a countdown.
- **Undo** after any move or tile an agent made; yours needs no grant.

## What goes away

Once stage 4 shows a covered window can be pictured without parking it (else hosting stays):

- App panes, `APP` mode, the parked stream, click and scroll replay, `fit`.
- The new-window chip and slots, as they are now (a slot may come back as a saved arrangement).
- `hosted.json` and the guardian's putting windows back.
- The `cargo e2e-apps` suite.

## Rules that hold

- **Arrange is on for every app** (one switch, in settings; the owner's call over "nothing moves
  unless you asked"), but an agent never moves your frontmost window unless you asked this turn;
  otherwise it offers.
- **Content starts Off**: an app is read only once you grant it See.
- **Any task reads any granted window**, in any workspace.
- **Never your cursor or keyboard.** Agents act through accessibility, in the background, several
  at once.
- **Web panes stay panes**: ottospace's own browser, not hosted.

## Open questions

- After hosting goes, does a workspace restore its windows' places, or only list them?
- ⌘E's "Open an app": open it natively and tile it beside ottospace, or retire it for asking?
- Sneak mode labels the focused app pane today: does it label the frontmost app window instead?
