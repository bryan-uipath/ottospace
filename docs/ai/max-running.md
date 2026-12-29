# At most so many tasks at once

The owner (2026-12-28): "a max_running_tasks - maybe 5 when machine is occupied, and 10 when machine is not
occupied. Anything else gets queued/later"; occupied: "5 while working, 10 when Curtain is up".

A start over the limit is a Later (`later.md`) with a new When, `When::Room`: same arm, same clock, same checks.
Rules: `crates/ottospace-core/src/model/room.rs`.

| | |
|---|---|
| The limit | `working` (5); `curtain` (10) while the Curtain is up, a call apart. `0`: none |
| Counts | a task whose agent starts or works on this Mac, a routine's too; a call of several is one |
| Does not count | one that waits for you or on a background command (a build, a CI watch; a sub-agent there counts), sleeps or is done; a worker's (it counts on that machine); a session of your own in a terminal |
| Waits | your ⌘↵ (new task, quick note), Ask's start, a timed start whose time came |
| Never waits | a message or Resume, Start in a conversation, a routine, a phone's start |
| Order | priority, then oldest; a new start does not pass those in line |

- **Seen**: under Later, first, `next in line`. The word is not "queued": that is a message waiting for an agent.
- **Pushed**: Start now in the task's menu, the user's alone.
- **Sent away**: Start on `<machine>` in the same menu (`start_there.rs`), the user's alone: it leaves the line.
- **Offered before it waits**: the new-task box says the place it would have, and offers a machine (`box_waits.rs`), ⌃↵.
  It only offers: ↵ always waits here, and no line goes elsewhere by itself.
- **Which machine**: the one with the most room (`machine_room.rs`): the lowest load (CPU or memory, whichever is
  higher), and of those within 10 points the fewest tasks at work. None at 70% or more, or at `workers.max_running_tasks` (by name).
- **A machine's own line**: your `%atlas`, or Start on atlas, over its limit waits as a start here does, in a line of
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
