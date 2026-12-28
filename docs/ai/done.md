# Done, Snooze

The owner's design (the canvas "Later vs Done", 2026-11-17): a clear way to end a task's
conversation. Since 2026-11-29 two choices: "I'm completely done", and "keep working but come
back to me with the next thing that needs my input". Later (stop the agent, park the task) is
gone: it did not say how long, or whether it comes back.

Proposed (`later.md`): Later comes back with a When, which says both; Snooze becomes its "when it
needs you".

- **Snooze** (the header, while the agent runs; `TaskAwait`): off the rail and out of
  front, its agent left running (`Finishing::snoozed`, with whether it has worked since). Back on
  the rail at the next thing that needs the user: a card, the agent's end, or, once it has worked
  since, its state leaving `running` (its turn over). Snoozed idle (an agent waiting on a
  background review), it waits for the next turn. Not kept in `layout.json`: after a restart it is
  on the rail. Snoozed, it is last under Needs you, and ⌘J picks another first. Its row in Tasks
  opens it (on the rail, in front) still snoozed: a preview; its agent's news ends the snooze.
- **✓ Done** (header, ⌘↵ in the conversation while the agent idles (mid-turn ⌘↵ sends now: a second press must not stop the turn)): the task is
  `done`, its agent stopped (mid-turn too: the composer's Stop stops only the turn), the drawer
  folds into its rail, the task leaves the rail. Its workspace stays on the top row, unless it was
  made for it (below). The notice
  bar says `Done · <task>` with Undo for 6 s (`finish::DONE_MS`, as every other Undo): Undo gives
  its state back and puts it in front.
- **No offer under the reply**: Snooze and Done are the header's alone; a second copy under the
  last reply was one too many (task 203, 2026-12-09).
- ⌘W in the drawer closes the focused pane, as anywhere. A task parked by an older build's Later
  stays under Later in Tasks; its row brings it back.

## Its worktree, and the workspace after

The owner (2026-11-18): Done "deletes the task's own worktree if the task made one, without
asking"; the workspace stays, "we might want to start a new task in that workspace".
The owner (2026-11-30): Done on an ephemeral task should clean up its worktree, task and workspace.

- The workspace made for the task (it has `Task::made`, or git still makes it), with no other
  task there not done, closes on Done (`close_done_space`): off the top row, its tabs and panes
  closed, its workbook off Workspaces (the shell deletes its file). A terminal of it running
  something asks first (`TaskDoneAsked`, `Confirm::done`: "Done, and close <task>'s workspace?";
  Cancel leaves the task as it was). Closed while on show, what needs the user next is on show,
  as ⌘J would (`next_needs_you`), else its neighbour; Done's seal plays over it. Undo puts
  the workspace and its workbook back, on show if it was, with an empty tab (its panes are gone).
  New task here is offered only while the done task's workspace is on show: a task in another
  workspace (the repository's, ⌥⌘N).
- Any other workspace made for a task (`Space::from_task`; the owner, 2026-12-27: "done tasks, or
  empty" should go away) closes by itself once every task in it is done and at rest, it is off
  show and Done's Undo is over (`spent_spaces`, at a tick): one Done left on show, a routine's
  run, those kept from before. One stays that holds a terminal, a file or a window, words not sent
  (comments, replies), a new-task box pinned to it, an agent to resume. A workbook bound to it goes too. An empty
  workspace of no task closes the same way (`spaces.md`, "Empty").
  The task's row in Tasks opens it again.
- `Task::made`: the worktree the new-task box made for it (`WorktreeAdded` of its `making`).
  Done asks `Effect::RemoveWorktree` while it is listed, unless another live task works there
  (`KEPT_TASK`) or a terminal is in it (`KEPT_TERMINAL`: decided in the core from the terminals'
  directories the shell tells first, so the worktree is kept, never pulled from under a shell).
- The shell runs `git worktree remove -- <path>` (no `--force`): git refuses a dirty one, and
  the shell counts `git status --porcelain` for why. `WorktreeRemoved` (the shell's alone; one
  the core asked for, else nothing): kept → the Done line says why; removed → `made.removed`,
  `ReadRepos`, and a workspace whose default it was falls back to its repository
  (`Workbooks::default_gone`).
- Kept for its changes (`WorktreeRemoved::changes`), while that Done's Undo shows: "Remove the
  <branch> worktree?" (`Confirm::discard`, the owner 2026-11-30). ⌘↵, the user's alone, removes it
  with `--force` (`RemoveWorktree::force`; never a locked one, never outside the worktrees folder):
  the changes go for good, the branch stays. Esc keeps it, as before. A terminal gone into it since
  keeps it still. Its yes acts only once it has shown `copy_ask::GUARD_MS` (a Done's ⌘↵ pressed
  twice answers nothing), and the shell forces only while the worktree is on the task's branch
  still (`RemoveWorktree::force` names it). Asked only when git refused for its changes
  ("contains modified or untracked files"), never for a lock or submodules.
- Only its own: listed at its path *on its branch* (one made there since, or switched, stays).
  A terminal counts by its shell's folder, its front program's and the folder it started in.
- Undo: `AddWorktree { fresh: false }` on its branch at the folder first asked for, in the
  worktrees folder it was made in (`Made::root`); the answer (`readded`) opens nothing and gives
  the workspaces that fell back their default again. Undo while git still removes it: added back
  once the removal is answered. A done task opened again (Done today) gets it back the same way,
  and its session goes on once it is (`Finishing::resume`).
- Done while git still makes it: removed once made (`late_worktree`).
- Done's tip (`done_tip`, the header's ✓ Done) says it first, from the same
  check (`done_worktree`): removes it unless it has changes (git's answer is not known before),
  keeps it and why, "once made" while git still makes it, or names a worktree it works in and
  Done never touches: one it made and changed since (branch switched), or one it did not make.
  Made as it shows, after the shell tells where each terminal is now, as Done does.
- A new task in that workspace: with no task in front, it shares the newest put-away task's
  place, and a removed worktree's repository in its place (`shared_place`); so while one is
  being removed.
- New task here shows only while the done task's workspace is on show (`done_here`).
- Tasks: `Heading::DoneToday`, done since the local day began (`LocalDay`, the shell's, on its
  tick), above Done.

## The model (`model/finish.rs`)

- `Finishing::away`: the tasks the user put away. Never in front (`Model::front` skips them: with
  only those, a workspace has none, so the drawer has no conversation), never on the rail. Kept
  in `layout.json` (`drawer.away`) until the user opens the task again (a click, ↵ or ⌘J on
  it: `talk_to` revives it), Undo, a state reported since, or the task goes.
- What its stopping agent reports last moves a task put away nowhere (`chat_state`).
- `Model::finish(subject)`: the header's buttons. `done_key` (⌘↵).
- `Effect::Seal { task, closed }`: the user's Done of the conversation on show (the core says it
  plays), once. The same whether its workspace stays or closed (`closed`: over all the panes, else
  where the conversation was). What is next is live under it from the first frame. Where each part is
  at `t` ms is `seal::frame(t, calm, style)` (pure, tested): the ground lifts off 0-180, the ring
  (`sunset`: a sun) and ✓ draw 0-240 and are gone by 600, by 680 over a grid (`sunset`, `hybrid`), 16 pieces of confetti fall 120-900, then `None`. Calm: the ✓
  still, no confetti. The shell (`seal.rs`) starts its clock at the first frame drawn, ends it on
  Undo or when another workspace shows, and asks for frames only while it plays. An answered
  decision has the ✓ alone.
- A click on a done task's row makes it a task again and goes on with its session, if it has one.
- Who: the user alone. `TaskDone`, `TaskAwait` and `DoneUndo` from any other origin are refused
  (`finish::USERS_ALONE`).
- Property rules: a task the user marked done has no running agent, or its stop was asked; one put
  away is not on the rail nor in front; a snoozed one has its agent running, and once it
  has worked, only while it works; the seal plays only for the user's Done.
