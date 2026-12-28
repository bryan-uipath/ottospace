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
| In a call | none (without the flag too) |
| The Mac busy | the 2 most urgent; among equals, the first to be heavy |
| The Mac not busy, or the Curtain up | all |

- **Seen**: `slowed` or `full speed` on the task's row; the phone in the status bar lit, its menu a list.
- **Pushed**: a pick there, or in the task's menu. Over every rule, a call too; it takes none of the 2
  places; it ends with that work, or picked again. The user's alone: an agent's work is what is slowed.
- The task on show has no place of its own (the owner's choice).

## Rules that keep it from flapping (`full_speed::Watch`, a look every 2 s)

- Heavy from 10% (from 2% once slowed: in a call, all builds share 4 cores), over only after 3 looks under 1%: slowed work uses less.
- Busy from 2 looks at 90% of the Mac's CPU, over after 5 looks at 50% or less.

These numbers and the 2 are first guesses.

## Limits

- Work whose slowed builds leave the Mac under 50% goes back to full speed, and may be slowed again 4 s on.
- Several agents in one workspace's terminals count as one, that workspace's task.
- Light work is never slowed outside a call, nor listed in one.
- Work listed at 2% in a call may take one of the 2 places after it, until it rests.
- What an agent left running when it closed is no task's: slowed in a call, else at full speed, never listed.

## Next

2. **Queued starts**, on memory: slower cores free none. Its word is not "queued": that is a message
   waiting for an agent (`later.md`).
3. **A queue for heavy commands**, only if 1 and 2 fall short.
