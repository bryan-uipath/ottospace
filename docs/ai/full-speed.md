# Full speed by priority

The owner (2026-12-28): "a general concept of 'queued' where we don't run too many tasks (or too many
expensive tasks) at once - and we queue up tasks based on priority and machine usage. when the 'curtain's
is up we could have a higher allowance"; "priority alone decides who gets full speed - but we should
have a way to see which ones are queued/throttled and manually push on one".

## What it does (step 1, the `full_speed` flag)

Heavy work is a task whose agent's commands use 10% of the Mac or more. Each is at full speed, or slowed
(call mode's background, `call-mode.md`). Nothing is stopped: no agent waits on a command not begun.

| | Full speed |
|---|---|
| Slowed by the user (`Run slower`) | never, until undone, pushed, done, moved to a machine or a restart |
| In a call | none (without the flag too) |
| The Mac busy | the 2 most urgent of P1 to P3; among equals, the first to be heavy |
| The Mac not busy, or the Curtain up | all |

- **Seen**: `slowed` or `full speed` on the task's row; the phone in the status bar lit, its menu a list
  (of heavy work: a P4's row says `slowed` while its work is light, which the phone leaves out).
- **Pushed**: a pick there, or in the task's menu. Over every rule, a call too; it takes none of the 2
  places; it ends with that work, or picked again. The user's alone: an agent's work is what is slowed.
- **P4 and lower** (the owner, 2026-12-30: "p4 or p5 get the economy cores", "only when the Mac is busy"): none of
  the 2 places, free or not, light work too. One at full speed as the Mac becomes busy is slowed about 6 s on.
- **Run slower**: in a begun task's menu (this Mac's), the user's alone. Not kept over a restart, as
  call mode's On: one forgotten would be slow for good.
- The task on show has no place of its own (the owner's choice).

## Rules that keep it from flapping (`full_speed::Watch`, a look every 2 s)

- Heavy from 10% (from 2% once slowed: in a call, all builds share 4 cores), over only after 3 looks under 1%: slowed work uses less.
- Busy from 2 looks at 90% of the Mac's CPU, over after 5 looks at 50% or less.

These numbers and the 2 are first guesses.

## Limits

- Work whose slowed builds leave the Mac under 50% goes back to full speed, and may be slowed again 4 s on (a P4's alone, too).
- Several agents in one workspace's terminals count as one, that workspace's task.
- Light work is slowed only in a call, at P4 or lower on a busy Mac, or by `Run slower`; the phone lists it from 2%, until it rests.
- Work listed at 2% while slowed may take one of the 2 places after it, until it rests.
- A command has its agent's full speed until the next look, 2 s at most; what it starts then is slowed with it.
- What an agent left running when it closed is no task's: slowed in a call, else at full speed, never listed.

## Next

2. **Fewer at once**: built, by count (`max-running.md`). By memory: not built.
3. **A queue for heavy commands**, only if 1 and 2 fall short.
