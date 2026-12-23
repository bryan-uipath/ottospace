# Small wins: dopamine hits and moments of delight

The owner (2026-12-23): "generally i want to give users small 'dopamine hits' to keep them in a flow
state [...] almost like turning work into a video game". Done's ✓ and confetti are "one example". And: "clarify both dopamine hits and moments of delight".

The rules are AGENTS.md's "Joy follows the user". This note is how to apply them, and what to build.
Everything below is proposed, but the owner's words and what is marked built. How a motion is made: [motion.md](../motion.md).

## Two kinds

| | Dopamine hit | Moment of delight |
|---|---|---|
| Says | "That counted. Next." | "Someone cared about this." |
| For | Momentum: it closes one loop and leads into the next | Affection: the app is a pleasure to be in |
| When | Each time an outcome lands, the same way for the same outcome: the person learns to expect it | Now and then, met in passing; no harm if missed |
| Comes from | Something the person finished | How something they use or asked to see looks and moves |
| Fails when | It is late, slow, or for nothing done | It is repeated until it is in the way, or asks to be noticed |
| Here | Done's ✓ and confetti | The Curtain's face winking as it lifts; a new task's city rising and gliding into its pane |

- Unsure which? Take it away: if the person would wonder whether their act counted, it was a hit; if
  they would only miss it, a delight.
- A hit is never random: a surprise belongs to delight, which rewards nothing.
- Both keep to "Joy follows the user". The Curtain's face peeks by itself only inside a mode the person
  entered: no licence for a timer elsewhere.

## Adding a hit

1. **Name the outcome**, and the person's act that brought it: a decision made, a task done, a pull
   request of theirs merged, by an agent too. Something merely happening (tokens, time, agents busy) earns nothing.
2. **Play it where they look already**, at that act. An outcome that comes while they are elsewhere
   waits, and shows the next time they look: never a notice, a badge or a sound of its own.
3. **Under a second**, over a screen already live: the next key works from its first frame.
4. **Scale it.** The commoner the act, the smaller the hit: a glow for an answer, confetti for Done.
5. **Play it once**: in the shell on `motion::Clock`; on the conversation page, whose CSS that clock
   cannot time, as a one-shot animation, none under `body.still`. A test says so.
6. **One look**: neon pink, cyan, violet and orange on the dark ground, as #1459 proposes for Done.
   Until it lands, `seal.rs`'s own colours.

## Not these

- What AGENTS.md rules out (points, badges, daily streaks: a broken one punishes a day off), and levels
  and leaderboards for the same reason.
- Random rewards (a hit that comes only sometimes), or anything that asks the person to come back.

A run of answers in one sitting is fine: it ends with the queue, and nothing is lost.

## Moments

| Moment | What plays | State |
|---|---|---|
| A task is done | ✓ and confetti ([done.md](../done.md)) | Built; synthwave styles proposed in #1459 |
| A decision is answered | A ✓ on its card | Proposed |
| "Needs you" is cleared by the last answer | A neon sweep across the status bar, then "all clear" | Proposed, first |
| Several answered in a row | Each ✓ a little brighter, a quiet "3 of 7" | Proposed |
| The person's pull request merges | Its buildings light up, the next time they look at the city | Proposed |
| The person's fix turns `main` from red to green | The city's grid from red to cyan, the next time they look | Proposed |
| The day ends (a delight) | A recap they open: the city replays the day, with what was done and decided | Proposed |

Older candidates: "Small delights" in [the first plan](../1-initial-brainstorm/plan.md).
