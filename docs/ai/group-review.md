# A group review in a running task

Step 7 of [agents-call.md](agents-call.md). Decided with the owner on 2026-12-31 (task 1008), from a prototype
(local branch `proto/call-in-running-task`, never merged). Steps 1 and 2 of the order at the end are built.

`@astra @fable @opus please each review this proposal`, sent in a running task, calls the three on it. Each reviews
alone. The task's agent sums up, **recommends**, and the user **chooses**. Nothing changes before that.

1. **Tag.** Two or more tags in a running task's message start a round, by the rules of any call: at most 4, each a
   member with a worktree of its own, sealed from the others.
2. **Apart.** The board draws under that message: who works, then each answer as it lands.
3. **Sum up.** The task's own agent, in its own session, gets the answers as one turn. It replies with one numbered
   table: the suggested edit, who raised it, and where they disagree. It edits nothing.
4. **Choose.** In the same turn it asks by `task_decision`.
5. **Adopt.** It makes the edits chosen, those alone, and says which it left.
6. **Again.** The same tags in a later message start the next round. Earlier rounds stay, each folded under its message.

## The choice

The decision card there is, no new UI: the question, why, the recommendation, up to 8 choices, a field to type in.

| Part | e.g. |
|---|---|
| Question | Which edits should I adopt? |
| Recommend | Adopt 1, 2 and 3: two reviewers raised 1, and 3 prevents duplicates. 4 is a product choice |
| Choices | Adopt 1, 2 and 3 · Adopt all 4 · Adopt none |
| Typed | `1 and 3`, or `2, but keep the old name` |

- The recommended choice is first. The table above the card has the numbers it uses.
- It waits in needs-you as any decision: one item for the round, none per reviewer.
- Declined, or the turn stopped: nothing is adopted. A message later may still say `adopt 1`.
- Nobody suggested an edit: no card, one line that says so.
- `and make the changes` in the user's message: no card. It adopts what it recommends and says what it left.
  Only the user's words count, never a reviewer's.

This differs from a call from the new-task box, whose mediator changes the code at once: there the user asked for a
fix. Here the document is the user's and they are in the conversation.

## What the reviewers get

- The user's message and a handoff the task's agent saves first (`task_handoff`), in a turn of its own. If it saves
  none, the message and the task, and they are told so.
- The checkout as it is now. `AddWorktree { from }` leaves **untracked files** behind, so a proposal just written would
  be missing: the untracked files its handoff names (`files`) go too, never ignored ones, and members are told which others stayed.
- The task's **permission mode** as it is now. A runner that has none (Codex) joins by its own rules, and the board says
  so. Refusing it, as first planned, would refuse `@astra` in every task on Claude Code.
- An alias (`@opus`) settled to its model when sent. The next round's `@opus` is the newest then.
- A new session each round, given that round's message, the handoff and what was adopted. Not its old answer: it reviews
  the document as it is. (To test: whether showing it its old points finds more.)

## While it runs

- The task's agent is mid-turn: the message waits for the turn's end, as any queued one.
- A message to the task's tab goes to every reviewer, as in any call; `@fable` to one.
- A reviewer out or timed out: the rest are summed up, and the table says who is missing. All out: no card, the task needs the user.
- Stop: reviewers stop, what was posted stays, no sum up.
- One round at a time: a second is refused until the first is over, and the draft is kept.

## The header and tabs

From the prototype, where a reviewer's tab swapped the task's header for its own (another number, its own Done and
Snooze, a red `Read-only here`) and showed the task's first request as its prompt:

- The task's header never changes with the tab. Done, Snooze and priority are the task's.
- A tab changes the conversation under it alone. Its first line is the message that called it.
- The tabs go once the round is over; the folded board opens each reviewer's conversation.

This also changes calls from the new-task box, whose tabs stay today.

## Order

Each ships alone, behind `calls`.

1. The header stays the task's on every tab; a member's first line is what called it.
2. A round in a running task: tags, handoff, untracked files, permission mode, the boards. The agent sums up; no card yet.
3. The card, and `and make the changes`.
4. Tabs go when the round is over; the folded board opens a conversation.

Tests: core tests for each rule above; one e2e with stand-ins for two rounds, the file unchanged until the answer.
Before 2 ships: one round with real models, to check that the sum up edits nothing and that they see an untracked file.
