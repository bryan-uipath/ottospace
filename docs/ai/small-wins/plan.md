# Small wins: keeping the person in flow

The owner (2026-12-23): "generally i want to give users small 'dopamine hits' to keep them in a flow
state [...] almost like turning work into a video game". Done's ✓ and confetti are "one example".

The rules are AGENTS.md's "Joy follows the user". This note is how to apply them, and what to build.
Everything below but the owner's words is proposed.

## Adding one

1. **Name the outcome**, and the person's act that brought it: a decision made, a task done, a pull
   request merged. Something merely happening (tokens, time, agents busy) earns nothing.
2. **Play it where they look already**, at that act. An outcome that comes while they are elsewhere
   waits, and shows the next time they look: never a notice, a badge or a sound of its own.
3. **Under a second**, over a screen already live: the next key works from its first frame.
4. **Scale it.** The commoner the act, the smaller the hit: a glow for an answer, confetti for Done.
5. **Play it once**, on `motion::Clock`; at once or still under Reduce Motion; no frame at rest. A test
   says so.
6. **One look**: neon pink, cyan, violet and orange on the dark ground, as Done's (`seal.rs`).

## Not these

- Points, levels, badges, leaderboards: they reward being busy.
- Daily streaks: a broken one punishes a day off.
- Random rewards, or anything that asks the person to come back.

A run of answers in one sitting is fine: it ends with the queue, and nothing is lost.

## Moments

| Moment | Hit | State |
|---|---|---|
| A task is done | ✓ and confetti, 0.9 s (`seal.rs`) | Built; synthwave styles in #1459 |
| A decision is answered | Its ✓ | Built |
| "Needs you" is cleared by the last answer | A neon sweep across the status bar, then "all clear" | Proposed, first |
| Several answered in a row | Each ✓ a little brighter, a quiet "3 of 7" | Proposed |
| The person's pull request merges | Its buildings light up, the next time they look at the city | Proposed |
| `main` goes from red to green | The city's grid from red to cyan, the next time they look | Proposed |
| The day ends | A recap they open: the city replays the day, with what was done and decided | Proposed |
