# At most so many tasks at once

The owner (2026-12-28): "a max_running_tasks - maybe 5 when machine is occupied, and 10 when machine is not
occupied. Anything else gets queued/later"; occupied: "5 while working, 10 when Curtain is up".

A start over the limit is a Later (`later.md`) with a new When, `When::Room`: same arm, same clock, same checks.
Rules: `crates/ottospace-core/src/model/room.rs`.

| | |
|---|---|
| The limit | `working` (5); `curtain` (10) while the Curtain is up, a call apart. `0`: none |
| A repository's own | `max_running_tasks` on its `repos` entry, this Mac's tasks alone; a group's entry: of each repository in it. Both limits hold |
| Counts | a task whose agent starts or works on this Mac, a routine's too; a call of several is one |
| Does not count | one that waits for you (one gone on with after a restart, nothing sent, too) or on a background command (a build, a CI watch; a sub-agent there counts), sleeps or is done; a worker's (it counts on that machine); a session of your own in a terminal |
| Waits | your ↵ (new task), Ask's start, a timed start whose time came, your ↵ to a task whose agent idles or ended (a review's comments sent to it too) |
| Never waits | ⌘↵ in the new-task box or a quick note, ⌘↵ or Resume in a conversation, an answer to a card, a message to an agent at work, in a call or to a done task, Start in a conversation, a routine, a phone's start or message |
| Order | priority, one more urgent for each hour waited, up to P2 (so none waits for ever behind newer ones), then the longest in line, replies and starts in one line; a new one does not pass those before it, and takes the free place a less urgent one waits for |

- **Seen**: under Later, first, `2nd in line · 5 of 5 running`: that it waits, its place, and why. Its hover card, and the
  tip of a conversation's queue, name who runs and who waits. Filed from the box it is said for a few seconds as information
  (`Queued · 5 of 5 running`, no place: it goes stale; `Effect::Told`), gone at once when it starts (`Untold`); a reply's queue says it, no toast.
- **Held by its repository** (`next in line · 3 of 3 running in app`): a line of its own; other repositories' tasks pass it, and it takes no place
  of the Mac's. Its repository is its new worktree's, else that of the checkout it works in.
- **Every limit**: the status bar's `2 queued`, or a right click on its agents (`MenuOf::Limits`, `Action::HereLimit`, the user's
  alone): this Mac's while you are at it, each repository's, and what the settings alone set.
- **Set**: the menu of the repository's name in Repos (`Action::RepoLimit`), the user's alone; not in a group or under
  `OTTOSPACE_REPOS`, which have no entry to keep it in.
- **Picked up**: for 5 minutes its row says `from the queue`.
- **Pushed**: Start now in the task's menu, or in the new-task box (⌘↵) before it is filed, the user's alone.
- **A reply in line** (`Chat::lined`) is the task's queued message: Edit and × take it back, more join it. Its task counts as
  snoozed until it goes: under Later, not ⌘J's. A turn its agent starts by itself, or a question, shows it as usual meanwhile.
  Your stop (the turn, the agent) takes it out: its message waits for your next ↵, and goes before what that ↵ sends.
  Kept over a restart by an arm of its own in `later.json` (`Arm::sends`), its words, its task, its session and its agent as they were: changed on disk, it
  waits for your ↵ (a task file is no consent). Not a machine's task's, nor a device's message: those wait for your ↵.
- **Sent away**: Start on `<machine>` in the same menu (`start_there.rs`), the user's alone: it leaves the line.
- **Offered before it waits**: the new-task box says the place it would have, and offers a machine (`box_waits.rs`), ⌃↵.
  It only offers: ↵ always waits here, and no line goes elsewhere by itself.
- **Which machine**: the one with the most room (`machine_room.rs`): the lowest load (CPU or memory, whichever is
  higher), and of those within 10 points the fewest tasks at work. None at 70% or more, or at `workers.max_running_tasks` (by name).
- **A machine's own line**: your `%atlas` (↵, not ⌘↵), or Start on atlas, over its limit waits as a start here does, in a line of
  its own: neither line takes the other's place. Its load holds nothing back: a machine you name is your choice.
  After a restart the line waits until the machines are read; with the `workers` flag off it waits too, never here.
  Its machine removed, a task in line is missed, and says so.
- One per runner at a time (`AT_ONCE`) is for timed starts: those for room neither wait for it nor take its place.
- A timed start whose time finds no room becomes one for room, its arm with it: a restart does not miss it.
- After a restart the agents to go on with count before their sessions are read.
- An instance that does not keep the arms (`routines.lock`) holds nothing: it starts at once.
- One put on hold in a turn counts until the turn ends.
- A limit that falls (the Curtain opened) stops nothing.
- One held starts in a workspace of its own, in the folder it was asked for, not as a tab of the one on show.

## Not built

Room by memory in use, and a queue for heavy commands (`full-speed.md`).
