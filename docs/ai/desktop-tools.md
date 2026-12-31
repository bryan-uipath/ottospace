# Desktop tools: agents reach windows without hosting them

A design. 2026-12-14. Built so far: stage 1's core, its `windows` and `displays` (2026-12-20), and agents'
`window_place` (a region or a rect, clamped to the display's visible area), `window_tile`,
`layout_undo` and `app_open` (2026-12-21), and the grants' UI: the status bar's robot, kept in
`desktop_grants` (2026-12-21). Not yet: `displays`' free regions, app panes on these levels (the robot in a pane stays its own grant).

`window_read` (stage 2's first half) and `window_look` are behind the `desktop_apps` flag, `window_press` and
`window_set` (stage 3's) behind `desktop_act` too (2026-12-29).

The owner, after OpenAI's Skydive (2026-12-14): "i'm actually thinking of deprecating our 'app
windows' and just having ottospace have tools to manage windows, like (can you please tile zoom on
my open screen, can you open slack, etc)?" And: "i don't really like the way we embed app tiles in
ottospace currently, but i love that tasks can interact with them via the accessibility tree."

Consulted: Claude Fable and Codex gpt-6.3-astra, read-only.

## Skydive, in short

ChatGPT's Mac app (GPT-6 family): voice or text to actions on the real desktop. A live video feed
of the whole desktop instead of screenshot loops; audio streamed as tokens; starts acting while
you still talk; an overlay that explains and circles where to click; your input always wins; Esc
Esc stops; a few seconds' pause for review before a send or a permanent delete; a real-time
safety classifier. One agent, in the foreground, on your cursor.

## What to take, what to leave

Take (each answers to the principles in `CLAUDE.md`):

1. **Act through accessibility, not the cursor.** Agent mode's stage (c), built on app panes
   (2026-12-19): `app_press` and `app_set` ([agent-mode.md §5](agent-mode.md#5-what-see-and-act-grants)), on
   sneak's checked press (`sneak_apps::check`, `ottospace-mac/src/ax_press.rs`); a web pane's
   acts are `web_click` and the rest.
2. **Review as a decision, not a timer.** A press on a control that sends, deletes, submits or
   pays is a needs-you item in ⌘J, never a countdown. Classified by a core rule (role, label), like
   dictation's `Risk` (`ottospace-core/src/dictation.rs`); an unknown control is risky. The card
   carries its context: the window's picture with the control outlined, its label, what the agent
   says it does and why, and the text it would send, where the tree shows it. An Allow is bound to
   that control and its label: before the press the window is read again and the control
   classified again (`sneak_apps::check` compares role, place and state, not the label); a changed
   one asks again.
3. **One stop.** `Origin::User` only: act is off on every window, pending presses and their cards
   are dropped, and every task's turn is interrupted. A press already handed to macOS may still
   finish. Esc Esc in ottospace's window and the Ask panel; from another app, a chord registered
   only while an agent acts (comment mode registers Esc only while it is on, `ottospace-mac`'s
   `hotkey.rs`: a global Esc would take Esc from every app). Ships with Act (stage 3).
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
| A parked window's picture, for `app_look` while it is off screen | No window parked off screen, so none for a crash to strand |
| The pane as the grant's anchor and the robot as its sign | Any window on the desktop, once granted |

Would go, once hosting does: `ottospace-core`'s `hosted.rs`, `titlebar.rs`, the hosted-window
record of `restore.rs`, parts of `rules.rs` and `slot.rs`; `ottospace-mac`'s `recovery.rs` its
hosted half; the shell's `slot_panes.rs` and `give_back.rs` its hosted half; `cargo e2e-apps` and
its canary. Stays: AX reads and presses, capture, displays, overlays, slot selectors (as saved
arrangements); `new_window.rs` (its recipes serve `app_open`); `ottospace rescue` (a window
stranded by anything); and the guardian's other job, turning off an app's accessibility mode after
a crash (`give_back.rs`, `ax_mode::reset_left`). Not hosting, and unchanged: `fill.rs`
(ottospace's own window over a display), `live_layer.rs` (the code city), `freeze.rs` (the
watchdog).

## Grants without a pane

- **Content per app** (bundle id), in settings: Off, See, Act. A window not yet granted is Off.
  Today every app pane starts at `agent_mode`'s default `act`, whoever opened it
  (agent-mode.md, "Every window, every task"); the whole desktop at that default would widen
  access silently.
- **Any task reads any granted window** (decided 2026-12-14), as panes today. Without hosting no
  window is in a workspace, so this is every window.
- **Arrange is one switch, on** (decided 2026-12-14): every agent may open apps and place or tile
  any window, whatever its content grant. Off in settings closes it for all. This is the owner's
  call over "Out of the way" (`CLAUDE.md`: nothing moves unless you asked): an agent's task may
  move a window the user did not name. The frontmost-window rule below still holds.
- **Granted by the user's click**, from the status bar's Apps list (the robot's new place): every
  running app with its level, Off included. A client's grant is refused, as today. As today the
  levels are kept in a file the user's agents can write (agent-mode.md accepted it for
  `layout.json` and `settings.json`), so this is a rule of the app, not a wall against them.
- **Every use shows**: a ring on the window while an agent reads or presses it (comment's
  overlay), and the event log.
- **Titles only at See.** A window list at Off gives id, app, display and frame.

## The tools (MCP and socket)

| Tool | Does | Needs |
|---|---|---|
| `windows` | each window: id, app, display, frame; title at See | none |
| `displays` | each display: its frame, visible area (below the menu bar, beside the Dock) and free regions; ottospace's own window | none |
| `app_open {name, region?}` | opens an app where it opens itself, not to the front unless asked this turn; placed only with `region` | Arrange |
| `window_place {window, display, region}` | `left`, `right`, `full` or a rect | Arrange |
| `window_tile {windows, display}` | tiles them | Arrange |
| `layout_undo` | puts back the last place or tile; the user's Undo needs nothing | Arrange |
| `window_read`, `window_look` | its tree; its picture | See |
| `window_wait {window, condition, timeout}` | replies when its tree matches (a meeting ended) | See |
| `window_press`, `window_set` | as agent-mode §5's `app_press`, `app_set` | Act |
| `window_point {window, ref, note}` | outlines it, for the user's question | See |

Rules, in the core with tests: an agent never moves the user's frontmost window unless the user
asked this turn (else it offers); "this turn" is a turn the user's own message started, never a
routine's; desktop moves are one at a time across agents; a ref comes from the asker's last read of
that window.

"Tile Zoom on my screen" and "open Slack" are the dispatcher's (a remote device's say, dictation's
commands, [agents.md](agents.md)): the user asked, so it acts.

## The front door: Ask

Decided 2026-12-14, as an experiment: quick asks get a key of their own, apart from ⌘N, and go
through the same dispatcher a voice device's `POST say` uses. One entry point, two ways in.

```
Ask key (typed, or Right ⌥ in its panel) ─┐
                                           ├─> grants ─> local match ─> dispatcher ─> decision ─> core checks it by origin
POST say (a voice device) ────────────────┘
```

- **The key**: `ask_key`, as `capture_key` is set (modifiers and a key, `"off"`). Behind a flag
  (`ask`) until the owner was happy with it (retired 2026-12-21: always on). Default `alt-space` (⌥Space, the owner's pick; not
  ⌘Space, Spotlight's). Global, from any app, as Capture's is: held, it no longer types a
  non-breaking space, and the ChatGPT app or Raycast may want it too (then set another).
- **Right ⌥ dictates into the open panel**, as into the new-task box: dictation's key is read only
  in ottospace's own windows (dictation.md §1), so it does not open Ask from another app.
- **A pop-up, wherever you are**: ⌥Space opens a small panel on the screen with the pointer,
  over the app in front, whether ottospace is in front, behind, hidden or minimized. One look
  everywhere; ottospace's window never comes forward for it. It takes the keyboard (you asked)
  without activating ottospace, as Spotlight does; Esc, or a click outside, closes it and gives the
  app you were in its keyboard back. An action closes it with one line (`Opened Slack · Undo`); an
  ephemeral task's answer streams into it, and closing it leaves the line under the dispatcher's
  row. Built on `float_panel.rs`, which never takes the keyboard today. The spike: a panel that
  becomes key without activating the app (GPUI's `WindowKind` may not offer it), on the Space in
  use, over a full-screen app (the float helper stays on the Space it opened on,
  `ottospace-mac/src/window.rs`).
- **⌘N is unchanged.** Ask can file real work too (below), but only on your ↵ to what it shows.
- **Grants first, then a local match**, no model: open, tile, focus, undo, against installed apps
  and open windows. "Open Slack" is instant from the key or a headset. A device's request is
  refused before either (say's caps); `?propose=1` applies nothing, a local match too.
- **The dispatcher** is the say router (`ottospace_agents::say`, the dispatcher persona,
  `dispatcher.md`), its decisions data the core checks (`model::remote_say`). It gains `arrange`,
  `open_app`, `point` and `ephemeral` beside `message`, `new_task`, `reply`, `none`; `new_task`
  gains a worktree field.
- **Four outcomes**:

| Outcome | Example | What you get |
|---|---|---|
| Action | "open Slack", "tile Zoom left" | Done at once; a toast, `Opened Slack · Undo` |
| Ephemeral task | "what did Sam ask me in Slack?", "where do I set the layer mask?" | No repository or worktree, a private folder removed after (as the dispatcher's jobs run); listed under the dispatcher's row, not in Tasks; done when its turn ends, leaving a line (`Sam asked for the Q1 numbers · Open`). In ⌘J only when it needs you. **Keep as task** makes it a full one, its conversation kept |
| Full task | "fix the flaky e2e test in ottospace" | The dispatcher picks the repository (`>repo` in the words wins) and whether it needs a worktree; the pop-up shows the task as the new-task box would (title, repository, worktree or this checkout, agent), and ↵ files and starts it, Tab opens it in ⌘N to change. Never filed unseen: a worktree is a change on disk |
| Proposal | words the dispatcher wrote, a message to another task | Shown, carried out on your ↵ (say's rule: only your own words run at once) |

### From a voice device

The same dispatcher, `Origin::Remote(grants)` instead of `Origin::User`.

| | Ask at the Mac | `POST say` |
|---|---|---|
| Action | At once | Needs a new grant, `arrange` (not `control`: typing into terminals is far stronger); `did` lets the device say "Tiled Zoom" |
| Point | On the window asked about | On the Mac's screen: useful only where it is seen (mirrored in a headset); the reply says where |
| Ephemeral | Runs, leaves a line | `say` waits at most 40 s for the router (`ROUTE_TIMEOUT`), so it returns the task's id once accepted; the change feed names the topic, and the device reads that task again for the answer (`ephemeral: true` on it). Needs `start` |
| Full task | Shown, filed on ↵ | Today a `new_task` in the user's own words is filed at once (`remote_say`); one with a worktree becomes a proposal the device shows: a change to `remote_say` |
| "this", "here" | The frontmost window | What the device looked at (`context.task`) |
| Window titles | Shown | Never to a device without `read` |

A device has no keys: the dispatcher decides ephemeral or full there, or `?quick=1` forces Ask's
path (a headset's quick button). One dispatcher at a time stays say's rule for devices; Ask at the
Mac has a slot of its own, never refused because a headset is mid-call: today's one flag
(`static ROUTING` in the shell's `remote/say.rs`) becomes one per origin.

## Stages

The owner's priorities (2026-12-14): managing layout and outlining a control on a real window
come first.

1. **Grants per app and the arrange tools**, beside hosting, behind a flag (`desktop_tools`, retired 2026-12-21: always on):
   `windows`, `displays`, `app_open`, `window_place`, `window_tile`, `layout_undo`. Core first:
   `Action`s and `Effect`s, their tests and `MAKERS`; then the shell (AX frames, Launch Services).
   Ask (the front door) goes beside it, behind its own flag: its local match needs only these.
   Wired (no panel or key yet): the rest goes to the say router with no tools
   (`Effect::AskDispatch`, `remote/say.rs`'s `ask_dispatch`: its input written there, repositories
   read again and passes hidden), never `ROUTING`'s, so an ask never makes a device's say busy. One
   ask waits at a time: another meanwhile says `Still asking the dispatcher…`. Its answer (`AskBarRouted`) is checked by `remote_say_decide` as the
   user's: a message or snooze in the user's own words is carried out at once, a new task filed
   through the tags reader (`Effect::AskFile`, the panel saying `Filing …`), the router's own words
   kept as a proposal for ↵ (`AskBarConfirm`), dropped by Esc or ×. Words spoken with ⌘⌘ are its
   next door in: `Action::SayToggle` opens Ask listening (dictation's `Target::Ask`, hands-free),
   ↵ or a pause stops, and the words heard go through `AskBarSubmit`'s path. ⌘⌘ no longer
   returns (F18 or a click does); it is heard in ottospace's window too (`right_option`'s local
   monitor hands its changes to `modifiers`), and never brings the window forward. Its panel
   (`ask_panel.rs`): a float panel on the display with the pointer, its card listening (the words
   and the meter), waiting, the proposal (what, to which task, the exact words) or the line. Esc
   and ↵ reach it only while it has something to answer (`Model::ask_keys`, `Action::AskBarKey`):
   in ottospace's window; from another app only while it listens, when the panel takes the
   keyboard (`AskKeys::hold`): a non-activating panel made key, as Spotlight's, ottospace's window
   left where it is (`ottospace_mac::window::take_keys`). ↵ asks, Esc cancels. The moment it stops
   listening (asked, cancelled, failed, the Curtain drawn, other dictation taking the keys) the
   keyboard goes back to the app in front before ⌘⌘, if it still is (`give_keys`; under the
   Curtain none is brought forward). Through a wait or a proposal no plain key is taken (that app
   may be typing it): ⌘↵ sends a proposal and ⌥Esc closes the card, hot keys held just then (⌘↵ while it
   listens too), and ⌘⌘ always listens at once: over an ask waiting or a proposal, for more of it, both
   asked as one on ↵, Esc going back to it. A proposal's ↵ and ⌘↵ wait 500 ms after it shows (`ask_bar::ARM_MS`), and
   a message, new task, idea or to-do unanswered 30 s (`PROPOSAL_MS`) moves to Needs you (`Model::ask_bar_keep`), a notice saying
   so; any other (a window, a setting, a command) is stale by then: dropped, a notice saying what was not done. Unanswered while another app
   was in front (`Action::AskFront`), it is asked again as the user comes back, within 10 minutes (`BACK_MS`; later the
   notice alone, nothing if done since), ↵ and Esc its only where they do nothing else; a kept one's notice is said again. Ask takes no key while other
   dictation or its command card has them. A receipt (sent, filed, snoozed) closes by
   itself in 4 s (`RECEIPT_MS`, timed by the first tick that sees it); an answer, a question or a
   failure stays until closed. The card says which (`Model::ask_life`: its words, and a bar), and the
   user's pointer over it stops the time (`Action::AskBarHover`). In a test run the window draws the
   card instead: no panel opens on the user's screen.

   **Steps, and a warm router.** The card shows one step at a time (`Model::ask_step`): listening;
   asking (`Asking the dispatcher…`, swept by `ui::shimmer`, still under Reduce Motion, and its
   seconds, the core due each whole second); the proposal; the outcome, under the words, a local
   match's saying `Done here, no dispatcher`. One width and one top edge throughout. An ask goes to say's kept router, one process
   shared with remote devices: Ask opening or ⌘⌘ listening starts it (`Effect::AskWarm`), so the
   words find it warm. An ask never waits behind a device's say (a start under way at most 500 ms):
   busy, or failed but for time, it goes to a router started for it; a device's say waits for an
   ask's turn only until its own deadline. Its key is not a device's, so neither hears the other's
   context; a turn from the other side starts it again, and a device's ends with its listener. The
   kept router and Ask's own one-shot read no settings files (`--setting-sources ""`: no tool that
   could need a rule; the user's hooks and plugins cost seconds a start); one that fails so but for time (a
   login or provider set in the user's settings) is asked again under them, and routers start so
   from then on (`BARE_FAILED`). Measured on the owner's Mac, haiku, a
   message decision: one-shot under the user's settings 5.4 to 7.6 s, with none 2.2 to 2.4 s; the
   kept router started 3 s before the words 0.7 to 1.0 s. Its first token comes 0.07 s before the
   whole answer, so the card shows no partial "leaning" step: there is nothing to show in between.
   Each ask's time, router and counts of look-ups and of what was found go to the event log (`ask_routed`), and what each ⌘⌘ did
   (`say_pressed`), never its words.

   **ottospace itself** (`model/ask_here.rs`). The router is told the settings Ask may change, each with its
   value now, the commands it may run and the apps with a window; it answers `setting`, `command` or
   `windows`. A setting is `setting_ask`'s list and a few more (`MORE`), never one that grants, names a
   program or folder, or is private: always a proposal, written on ↵. Windows go the way of the same words
   typed (`desktop_act`), at once: Undo takes them back; an app the words do not name waits, unless
   it runs and is only brought forward (`Model::app_runs`: a name misheard harms nothing; placed too, or a "no" in the words, it waits). A command of
   `QUICK` runs at once, one of `ASKED` (it closes, stops or covers) on ↵, any other never. A toggle that
   stands as asked is said, not toggled. A device's `say` gets none of these. In the background too, what
   waits for ↵ waits in its task. A yes changes the file as it is then, and the card says it saved once the
   file is read back; one that closes acts only on the pane that had the focus as it was asked, and never
   ends an agent in a terminal.

   **Its two look-ups.** Ask's kept router, and it alone (never a device's, nor a router started for one
   ask), may look up `tasks` (every task, open first, the snoozed too) and `brief` (what one was asked, its last summary,
   its handoff) when what it was given is not enough; its prompt says so (`lookups::TOLD`). They are a tool
   server of the app's own (`ottospace-agents/src/lookups.rs`), not a filtered copy of an agent's: MCP over
   the pipes the app already holds to the CLI (an `sdk` server in `--mcp-config`, `mcp_message` control
   lines; checked with Claude Code 2.1.358), so no process, socket or file. What it reads may try to steer
   it, so they are held to twice: the CLI starts with no built-in tool, no settings, no other server and
   these two allowed (`--tools ""`, `--strict-mcp-config`, `--allowedTools`), and the server answers any
   other tool, argument, method or server with a refusal. The answer is the core's (`Model::look_up`), which
   changes nothing: quoted behind a made-up fence and labelled as data, passes and credentials hidden, 8,000
   bytes of it at most, saying what it left out. Never given: a pane, a capture, a call's members, what a call's
   agents came to while they work apart, or what a quick note's agent wrote (it may name a meeting). Eight
   an ask at most, inside the ask's own 30 s. A router that failed after looking something up is
   replaced by a one-shot that saw none of it: its block shows none (what the search found, below, both are given).

   A look-up counts as a say towards the router's end (its context grows with both).

   **What is searched first** (`model/ask_search.rs`). A router seldom looks before it files a question as new
   work, so the core looks: pure, over what the model holds, before the ask is sent. The ask's words but the
   empty ones ("the", "what", "task"), by their stems, against each task a look-up may tell of: its title and
   2,000 bytes of each text its brief tells, nothing the brief keeps back. A task that shares two words and half
   of them is close: up to 5 titles go with the ask. A brief goes only when the user asks something or speaks of
   a task (`question.rs`) and the match is strong: two of the words side by side in it too, three of them and two
   thirds of all, or both of two in its title; "fix", "add" and the like count for none of these. Two briefs, 8,000
   bytes in all, fenced as `brief`'s; more than four tasks that match alike: titles alone. It must
   match in what the brief will show, its credentials hidden and its cut made. "What time does the
   database backup run" and "the one about the token cache" bring one; "split the pane right", "open slack" and
   "fix the login" none. All that is given is in the ask itself, so the one-shot asked in a failed router's place
   has it too. A brief given so is a brief read (`Looks::read_brief`), titles are not. A line each: `Found
   <title>`, `Searched the tasks`. In release 600 tasks of 7 KB each take 1 to 3 ms, on the main thread. A device's
   say is not searched for: its router is told no more than before.

   **A question starts nothing** (`question.rs`, `say_decided`). `new_task` for the user's question is `No answer`
   (`Did::NoAnswer`) with Make it a task. ↵ makes it
   too, as on any answer, but only where a plain ↵ does nothing else (`Model::ask_makes`: an empty pane, a
   conversation with nothing to send or answer), armed 500 ms after it is painted in front (`AskBarDrawn`), and no
   more once the user types or clicks elsewhere (`AskBarElsewhere`). A request in a question's form ("can you", "what about", "why don't we") starts as before; what may be either ("is there a way to", a
   question and an order, words said to a question that asks back) is a proposal. By the words' form, in English: other
   languages read as requests but for a `?`, which waits for ↵. On a device a question's new task, and one that may be
   a question's, comes back as a proposal, no longer carried out at once.

   **After a brief, it asks.** A brief is others' words (an agent's handoff, a pasted report). Once an ask read
   one, whatever it answers waits for ↵ on the card (`ask_decide`), the user's own words too: `Split the pane
   right?`, its line saying `Read the brief of Bump the auth crate · so it asks first`. So does what replies to such an answer
   (`Context::read`): its words go with it. A yes given later is for the pane it was asked of. A reply or a question
   does nothing, so it is just shown. Claude's router is not kept after one, nor after such a reply: a plain ask's
   has never been told it.

   Each is a line, in its order, with its time: `Listed the tasks`, `Read the brief of <title>`, or `Asked for
   something it was not given`; on the card as it comes, while the dispatcher still answers (`AskBarLooked`), then
   in the block. A line opens to plain words, a brief's parts by name or a list's tasks a row each (how it stands, its title, its repository), what was
   left out said under them; `Exact text the dispatcher was given`, one click further, is that text, fence and
   all. The words of a part are set in under its first line, there and for the dispatcher: none planted in it
   passes for the next part; a look-up kept by a version that did not is shown as its exact text. A tool the CLI itself refuses (it has no Bash to call) never reaches the server and
   leaves no line; more than eight are told once it has answered.

   Measured (Claude Code 2.1.358, a stand-in for the model's API, so the CLI's time alone; median, min to
   max; 20 routers each way): an ask that looks nothing up, its router warmed 3 s before: 11 ms (10 to 19)
   without the two, 11 ms (10 to 30) with; a later one 4 ms (3 to 14), then 5 ms (3 to 51); the first of a cold
   router 72 ms (70 to 123), then 78 ms (73 to 96). The model is sent 938 bytes more (2,899 to 3,837).
   With the real model (`claude-haiku-5-5`, 2026-12-27, made-up tasks) an ask that looked something up took
   3.12 s (1.92 to 4.72, 6 asks), a plain one 1.18 s (0.90 to 1.27, 6). What the 938 bytes and `why` add is
   too small to see in three runs each.

   **While it asks.** Its foot is an answer's, so no button moves as the answer lands: Reply (⌘⌘: more of the
   same ask), Make it a task, Cancel. Esc, ⌥Esc or × cancels: a late answer lands nowhere. Make it a task
   (`Offer::Task` on the ask still waiting) ends the wait the same way and starts the user's words as a task, as on
   an answer: its repository, its worktree, what it replied to, a busy Mac's question, the receipt. It is a click
   only: an early ↵ starts no agent. The ask waits (`AskBar::asked`) until the click or the answer takes it, so one
   of the two happens; the page's click counts only on the step it was painted at, and the buttons that take
   its place then (Send, Drop, a choice) do nothing for 500 ms.

   **Left alone, a proposal is kept in a task.** A message or a new task not answered in 30 s (`PROPOSAL_MS`)
   goes to a task of the dispatcher's (`Model::ask_bar_keep`, `dispatched`, titled with the words), which needs you
   (⌘J, the status bar's `needs you`); `ask_bar::Dispatch` holds it while the app runs, never in the state. That
   task's conversation shows a Dispatcher preamble in place of an agent (`Model::ask_preamble`): the words, how long
   the dispatcher took, its proposal or what it did, and the task it went on in. Only the user's Send there carries
   it out, checked again (`Action::AskTaskAnswer`); Drop sends nothing. A conversation on it goes over to the task it
   messaged or filed, a new one named there once filed (`Action::AskTaskFiled`). After a restart it is an open task.

   **Its block in the conversation.** In the web build each run that sent a task its words is a block
   right above the message it sent (`Model::dispatch_rows`, a `board::Board` as a call's): a step bar,
   then a line for each thing that happened, with its time from when it was heard. A click opens a line
   to its exact text, a look-up to plain words with that beside them; nothing nests deeper. What the user said is a line of the block, never a You card:
   that is always what the agent received. The lines: the words heard (what the dispatcher was given
   under them), a local match done while it waited, its reason or its own words (its exact answer under
   them), then what was done. Its reason (`"why"`, asked for with every decision, `say.rs`) is a model's:
   one line, 200 characters at most, only ever shown. "its words, not yours" says whose words they are;
   the Arrange and Send tags are the phone's alone now (`ask_bar::Trust`).
   A held proposal is at the conversation's end, always open, with Send and Drop (the same
   `AskTaskAnswer` as the ask's own task; its click names the ask). A Send the model refuses meanwhile
   stays, `Not done`, with why; a proposal whose own task was dismissed shows none. A block is open until
   the user leaves the conversation, then a row; their click opens or folds it (`Action::RunFold`).
   A snooze leaves no block. One agent handing its task to the next (`HandoffContinue`, an agent picked
   in the model menu) leaves the same block: `claude → codex`, the checkpoint saved, the next one started.
   The ask's own task keeps the native preamble (it has no transcript for the page to hold).

   **What is kept of a run.** `Task::runs` (`dispatch::Run`), the last 20 a task, in two places. The
   task's own file, whose folder may be shared, has the facts alone (`Run::facts`): what was done, whose
   words, the times. The words are in a private file, `<home>/runs/<task>.json` (0600, whatever `tasks`
   says): what was heard, the reason, what was sent, and for the last 5 what the dispatcher was given
   (24,000 bytes at most), its exact answer (8,000) and what each look-up gave (9,000 each), a line saying what was cut or is gone. They quote
   other tasks' titles and the end of the conversation looked at: passes are hidden as they are sent
   (`pass::hide`), credential-shaped parts as they are written (`secrets`), and none is in the state,
   so no agent, device or client reads it there. The file goes when the task is dismissed, or 30 days
   after it was last written once its task's file is gone (at a start). Without it (gone, or another machine) the lines stay and say
   their text is not kept here. A proposal that waits in its task for Send (`Task::waits`) is in that file too, its
   words whole, as Send sends them: it waits again after a restart, one on the card as ottospace quits too. A
   window, a setting, a command or a snooze is not kept: stale by then. The dispatcher's standing instructions are not kept, and the line says so.

   **On Codex.** A `dispatcher.md` with `runner: codex` answers Ask (`agents::dispatcher`, `thread.rs`): one
   `codex app-server` kept warm, a new ephemeral thread an ask, opened ahead, so no ask hears an earlier one.
   Held three times: `isolatedDynamicTools` and no environment as the thread starts, refused unless its answer
   says so; every request but the two look-ups refused here; an item of any other kind ends the ask, not tried again. Checked
   2026-12-27 with codex-cli 0.179.0-alpha.3 against a stand-in API, in a home whose config was full access
   with an `AGENTS.md`, a skill, hooks, an MCP server and a `notify` program: none was read or run, and 15
   calls the stand-in made up (shell, patch, files, web, MCP, agents) were refused. The mode is experimental.
   The config's model provider still counts: it is how the user signs in, and where the words go.
   Real asks over made-up tasks, once each, median (range): `gpt-6-luna` at `low` 6 of 6 plain in 1.91 s
   (1.22 to 2.16), 5 of 8 that need a look-up; `claude-haiku-5-5` 6 of 8. The misses looked nothing up.
   Seven later asks a model, once each: `gpt-6.1-terra` and `gpt-6.2-sol` at `low` 5 right, Haiku 4, Luna 2.
   So a file that names no `model:` runs Terra: as many right as Sol, a little faster. A small sample: it
   does not tell those two apart. A file's own `model:` and `effort:` win.

   **What is shown is what is sent.** `remote_say_check` writes a message's text, and a new task's title and
   text, as they are drawn (`transcript::clean`: no escape or control character, hidden and reordering
   marks written out) before anything shows, keeps or sends them: the block, Ask's card, a device.

   **The slip on Ask's card.** In the web build Ask's card is the same slip, drawn by the
   conversation page in its slip mode (`chat_page/ask_slip.rs`, `body.ask`, `drawSlip`; styles in
   `page.css`), in the float panel and in a test run's window alike. It draws `Model::ask_slip`
   (`chat_page::AskSlip`): its head says the step, and who has the
   keyboard (`Keys::at`: `keys here`, `keys in your app`, `keys in your pane`; a bright border when
   the card has it); its foot names each act with its key. It is one element while Ask is open: a
   step eases its height (200 ms) and never its width or top. `ask-slip` is its box with 20 pt round it
   (`ROOM`), so neither its glow nor its confetti is cut. A task started flies its mark off along
   the top edge with the seal's confetti, an idea kept throws stars: once, over a card that is
   already done, never under Reduce Motion. Between head and foot are the block's steps and lines,
   quoting the words heard. One line opens at a time; opened, the card waits to be read
   (`Action::AskBarRead`: a proposal its 30 s again, a receipt two minutes). The page is kept warm while Ask is on; each time the card
   opens the native card draws until the page painted it (laid out unseen under it meanwhile), then
   the page's picture takes its place at its box's size (`ask-slip`). The keys stay Ask's
   (`AskBarKey`, #1250): the page never has them. Send, Drop, Reply, Make it a task, its choices and × are the user's clicks only,
   checked again by the core (`Action::AskBarAnswer`: the proposal on show, by id, Send once armed;
   `AskBarOffer`, `AskBarClose`). The lite build, and a run with no browser, keep the native card.
   **In view (owner, 2026-12-29).** An agent reads, and later acts on, a window only while the user can see
   it: on screen and uncovered, its app at the level. Not the frontmost app alone: that is the one the user
   types in. "Uncovered" to read is half or more of the window (`desktop::in_view`), checked as the read
   starts and as it ends; to act it will be the control itself. No tool brings a window forward, activates
   an app or takes the focus: one out of view is refused, and the agent asks the user. Under the
   screen saver or a locked screen no window is in view; another app's floating window covers one too.

   **Behind the Curtain and the filled display (2026-12-30; reads, then acts).** While the Curtain is up, or
   ottospace's window fills its display (the same Space: no native full screen), it and the Curtain cover
   nothing for a read or an act (the side rail's windows still do) (`Model::looks_behind`): the desktop as the user left it is what counts. macOS calls a window
   under an opaque one hidden, and a browser view in it stops. Tried with a probe's windows built as GPUI's are, the size
   of a display: under an opaque one at alpha 1, hidden; at 0.999, visible; under two, only when both are at 0.999.
   A GPUI window made transparent (the main one once a live code city was drawn, a blurred Curtain) hides none. So ottospace's main window and the
   Curtain's go to 0.999 (`window::LETS_BEHIND_DRAW`) while a task's agent works and an app at See has a window
   (`Model::keeps_behind`), else stay at 1: nothing else is kept awake.

   **Tried on UiPath Studio (Avalonia, 2026-12-29), read only.** The app's own reader gave 652 nodes, 152 of
   them controls, in 1.6 s, the window covered and in the background. Its panels, tabs, tool buttons and
   trees are there by name. The designer of a case plan is not (an empty tab), so no canvas is read. Its
   first answer after a long time in the background took over a second: a first read may find no window.
   Asked for its fuller tree (`AXManualAccessibility`, `AXEnhancedUserInterface`) it refuses both, and the
   tree stays as it was: `window_look` is the way to see its designer.
   **Audit (owner, 2026-12-30).** Every read, look and act is kept with its picture for the user to go over
   (`ottospace-core::audit`, the shell's `audit.rs`): 7 days, gone sooner with the task; one picture while the
   window does not change. An act has two, right before and 0.4 s after it; its step is on disk before it is done, and
   its reply waits for the second, so the agent's next act is not in it. Acts go behind the Curtain and
   the filled display too, only with the first picture kept (owner, 2026-12-30). **What it did** in the task's
   menu steps through them (`web::Page::Steps`, `assets/steps/page.html`): a page of ours in a pane, as a report is, since it is
   text, two pictures and a layout that folds; the words and what counts as an act are the core's (`audit::shown`).
   A conversation's rows open their step there, by the use's time, its step's; a turn that acted or was refused ends in a
   line that opens its first (`chat_page::acted`). **Delete record…** asks, then deletes the task's (`Action::AuditDelete`).

2. **Point**: `window_read` (built) and `window_point` at See, drawn with comment-anywhere's overlay
   (click-through, Esc clears, gone when the window moves or closes).
3. **Act**: `window_press`, `window_set` (built, 2026-12-29). The control whole and uncovered (the Dock, a
   menu and a notification cover it too), the user not in that window or in one of its app's over it (a sheet is a
   window of its own), one task a window (its turn outlasts another's read), checked again right before the press; the task's ghost cursor over the window
   ([ghost-cursor.md](ghost-cursor.md#over-a-desktop-window)). Clicking into the window takes it back. A flag of its
   own, `desktop_act`: an app set to See and act while that only saw does not start being acted on
   because reading was turned on. **Still to come**: a Stop on the window, risky presses to ⌘J.
   **Shown on the second display**: the window itself placed there, in the code city's place.
   **Later, the keyboard on loan** (owner, 2026-12-29): presses and fields take no shortcuts or typing. A task
   asks for the keyboard for under 30 s, with why and its steps; it types into that window alone, and any key
   or pointer move of the user's ends it. With the user away (idle, the screen not locked) only for an app
   allowed ahead. Never a password field, a terminal or System Settings. First: do keys posted to a visible
   app land without it coming forward? They did not for a parked one (#101).
   **Tried (2026-12-29), ottospace in front throughout**, keys and clicks posted to the app's process:

   | | Studio | TextEdit |
   |---|---|---|
   | Letters, where the cursor already is | land | land |
   | Its selection set by accessibility, then letters | not tried (the field is not in its tree) | land there |
   | A click | no effect seen | no effect (its window was covered) |
   | ⌘Z | no effect | no effect |

   So typing may not need the loan; clicks and shortcuts still do.
4. **Look without parking**: `window_look` (built), ScreenCaptureKit's one-off picture of an unhosted
   window, that window alone: a part another window covers is in it. In view only, as `window_read`; it
   shows all the window does, a password shown in clear too.
5. **A pane points at a window** instead of holding it (a slot as a reference); then live
   placement and parking go. Only once stage 4 said yes.
   The app pane goes after #1300 and agents reading and acting on desktop windows (stages 2 to 4,
   or `app_*` taking a window id) (owner, 2026-12-21): [remove-app-pane.md](remove-app-pane.md).

## Open questions for the owner

- After stage 5, does a workspace still restore its windows' places, or only list them?
