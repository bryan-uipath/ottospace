# A call: several agents on one task

Step 12 of [agents.md](agents.md). Decided with the owner on 2026-12-22 (task 467), from two independent
designs. Built: the member, kept apart, the apart round's rules (`call`, `model/rounds.rs`), and its view
(`board`, `model/lanes.rs`: tabs, board, whose card docks), and the box that starts it (`model/call_box.rs`, flag
`calls`). The rest is planned, in the order at the end.

`@bob @alice why is login slow? fix it` calls two agents; the agent in the picker is the mediator.

1. Each tagged agent is a hidden child task (a **member**), with a session and a git worktree of its own.
2. The core drives fixed rounds: apart, cross-talk 1, then cross-talk 2 unless all agree. No agent can
   start, extend or skip a round.
3. Members talk only through `board_post` and `board_read`. One that ends its turn without a post has its
   last reply posted for it.
4. The mediator runs once, at the end: it reads the board, takes what it wants from the members' branches,
   makes the change in the task's own checkout at once (no plan first) and answers.
5. To the user it stays one task: one row, one needs-you item, one conversation.

## The view

- The call is one block in the mediator's conversation: a step bar (Apart, Cross-talk, `<mediator>` answers), then
  the posts. Over, it folds to one row above the answer.
- A tab per agent under the header (the mediator, then each member) with what it does now; the tabs stay
  after the call. No Board tab. A pane at full width has the board at its right.
- The header is the task's on every tab: its number, state, place, Done and Snooze. Stop, Chat | Terminal
  and, under the tabs, the sub-agents' faces are the tab's.
- Each agent's name is in its own colour: tags, the box, posts. The header drops its prompt line while a call shows.
- Posts are numbered (`#3`); an agreement names the post it agrees with.
- A member's post shows to the user at once, though it is sealed from the other members until all are through:
  until then `session_search` finds them nothing of each other's sessions, and `session_send` between them is refused.
- The composer writes to the picked tab's agent (its chip says `to bob`). On the mediator's tab, during the
  call, to every member (`to everyone`); there `@bob` writes to bob alone.
- A member's card or question docks in the conversation on any tab, naming its agent, and stays until it closes or
  another tab is picked. A draft on the shown tab keeps the composer: the asking tab says `needs you`.
  An answer names the agent, its run and the ticket; Esc and Stop act on the shown tab's agent alone.
- The new-task box says before ↵ who is called, the most turns, a worktree each, and `no builds` under 20 GB free.
  With `+shared`, also that the agents see each other's terminals and pages, and `shared` in the cost.
  With a permission mode picked, who starts in it, that it acts unasked if it does, and who keeps its own rules.
  Its `@` picker is the mediator's: a pick changes no tag. A call needs a listed repository and this Mac; only the
  user's own line makes one. Else ↵ says why, and the line stays.
- Four members' tabs in a narrow drawer drop their second line.


## Apart: whose panes a member reaches

The members share their task's workspace. While they work apart (until the mediator starts) each reaches the panes
it opened and those the user has open, by the rules any task's agent has there. Another member's are refused, and
the reply says why (`Model::apart`, `model/apart.rs`):

- read or filmed: `capture`, `wait`, `pane_snapshot`, `pane_record_start`, `app_read`, `app_look`, every `web_*`;
- typed into, closed, moved, split beside, focused; offered to the user by `pane_focus`;
- listed: `workspace` leaves them out, the state gives their id and `withheld`;
- told: `session_search` finds nothing of a session run in one, the state leaves out heavy and busy programs, the toast
  and the last copy, and its `notice` says only what the request it answers did;
- a file or page another member has open opens again in a pane of the asker's own; an app's window is in one pane
  alone, so `open_app` of one another member has is refused.

Nor does a member act on what is on show (`key`, `sneak`, the picker, `new_tab`, `cycle_tab`, `equalize`, a request that
names no pane) or on the last act of someone else (`layout_undo`; `task_undo` of another's task): they land wherever
the user or another member is. It names, holds, snoozes, opens or dismisses no other agent of its call, the mediator
included. Every request is in one of the groups of `control::apart`, which has no catch-all: a new one does not
compile until it is put in one. The mediator's access is any task's, and once it starts the members' panes are open to
all, as their posts are.

**`+shared`** lifts it: `@bob @alice +shared why is login slow?`. It counts only in the user's own line in the
new-task box, only on a line that calls agents, and only among the tags before the first word: in a sentence, in
quotes or in the lines below it is text. No agent, client or setting can say it. Kept with the call, also one
filed for later.

**The permission mode** picked in the box is every agent's of the call, the mediator's too, where its runner has modes
(by capability, `mode_flag`); Codex keeps its own rules. It is settled for each at ↵ (`Member.mode`), kept with a call
filed for later and part of what arming one consents to: a saved agent moved to another runner since gains none, and
one moved to a runner without modes does not start (a member is out, and says why). A mediator picked again on a filed
call, or the agent a call that is over is handed to, is in the call's mode (a notice says so if it acts unasked), or a
notice says it has none. An armed start is of the call as filed: its mode, its members' and that it has not begun.
With none picked each starts as its runner does; a saved agent's file names no mode. Only the user's own pick counts.
Changed later on a tab, it is that tab's agent's alone.

What this does not stop, as members run as the same user:

- a shell command that reads another's worktree, its commits, its session file or its dev server;
- an agent that drops its pass: it is then any client of the socket (a guard against slips, no boundary);
- `open_file` of a path in another's worktree;
- `session_search` of a session another ran by hand in its terminal: skipped only once ottospace has read which pane
  runs it, and while it runs there;
- the desktop: windows `app_open` opened, moving them, `windows`' titles;
- which workspace or sidebar section is on show;
- a viewer of the user's that two members send to different lines.

## A member is a task

`Task.member_of` names the task whose call it is in. A pass, queue, session link, persona, memory, worktree,
cards and resume are all keyed by `TaskId`, so a member has them as any task does. What it must not have is a
place of its own, so it is kept apart: `Tasks::members`, beside `Tasks::list`, in one id space.

- What the user is shown takes `list`, and cannot show a member: inbox, rail, palette, counts, dots, routines.
- By id (`get`, `get_mut`, `there`) a member is found as any task. `live`, a task a tab or badge may stand for, never is one.
- `all()` takes both, where leaving a member out would lose its work: sessions, checkouts in use, made
  worktrees, queued messages, images, drafts, a worker's jobs, the files on disk.
- Its space is its task's (`Model::task_space`); it owns none and joins none.
- What starts from an agent or a conversation, not the list, asks for the task it shows as (`Tasks::host`):
  the quit question, a draft's sender, the phone's agents, the city.
- It shows what its call says (`Task::call`, derived after every step in `model/calls.rs`) over its own agent's
  `state`, which no member moves: it needs the user while an agent of it asks, else runs while a member works; a
  member whose turn is over asks nothing. Done, a hold, a dismissal and a snooze for a time stay. Done and a dismissal stop the members' agents; a dismissal asks while only one runs.
- A routine's run with a call is at work until the call is over: its verdict is read then, and its stop is every
  agent's.
- A member's question is queued once, under the member (whose agent the answer is to), ranked and snoozed as its
  task. A phone's card has both ids: `task` to answer, `host` to show it under. On the Mac the task's
  conversation draws it (step 3).
- One file each, as any task. Restored with a `member_of` that names no task, itself or another member, it is a
  task as any: never lost.

`check_members` in `model/tests/prop.rs` holds this after every random step; one run starts from a call at work.

## Rounds

- A member is through when its turn is over, no card waits and no subtask runs, or it is out. A round ends when
  all are; the rounds end when all agree, after cross-talk 2, or at the user's Finish now.
- Apart, no member sees another's words. Each later round starts with one turn: read the board, check the claims
  that matter against the code, post once, and agree only with an answer it would ship.
- Caps: 3 posts a turn; 20 minutes apart and 10 a cross-talk turn (to tune), paused while a card waits; 4 members.
  At a cap the member is interrupted and what it posted counts. No token cap: it would cut an edit in two.
- In a running conversation the task's agent saves a handoff first, and members start from it.

How it is built: the task's `board` (`call::Call`) says who is in the call and where it is: filed, apart, closing
(members stop, their clean worktrees go), answer, over, or paused by a quit. `settle_rounds` moves it on after every
step, from the members' transcripts alone; there is no action for it, so no client can. Until the members are
through, `agent_start` starts no mediator. A member is always drawn from its agent's events, whatever
`conversation_view` says: a terminal's turn end is not seen. In a task of no listed repository no member gets a
worktree, so the mediator does it alone and says so.

A turn that failed or was stopped is no post. No worktree is asked to go under an agent not gone yet, nor one
switched from its own branch; ignored files go with a clean one, and members are told so. A member's memory is as
the call began, so another's note does not reach it.

## The board

- Kept in the task's file; it outlives the call, read-only. Never in the state: a post is an agent's words.
- `board_post { text (≤ 4000), to?, agree? }` → its number, its round and when it shows. `board_read { since? }` →
  who the caller is, the round, the members (state, branch) and the posts, each fenced as untrusted.
- `to` is an address, not privacy. The user's notes never come through `board_read`, so nothing on it can claim
  to be the user's.
- Refused: a task with no call, a call that is over, an agent that is no member, a fourth post in a turn.

## Worktrees

- One a member, made before it starts (a session's folder is fixed at its start), from the task's checkout with
  its uncommitted tracked work as one commit over its HEAD (`AddWorktree { from }`; the checkout is only
  read; one with conflicts is refused). Untracked files stay behind: members are told which.
- Under 20 GB free the call runs, and members are told not to build.
- Clean ones go before the mediator starts. Branches are kept at Done.

## Failures

| What | Then |
|---|---|
| A worktree refused | That member is out, with why. None left: the mediator starts alone and says so |
| It started at a set time, and an agent of it changed since (runner, model, effort, instructions) | Before that agent starts: the call stops as by Stop, a notice says what changed |
| A member crashes or hits its limit | Out for the round; its posts stay; its tab offers Resume |
| The mediator's process ends before it said anything | The task needs the user. Start agent, or a message, starts it in a new session, told the task, the posts and the user's words again, then sent what the user wrote to it; no member runs again |
| No post | Its last reply, marked `from its reply`; none: out |
| A permission card | The task needs the user; the clock pauses; the others work on |
| All out | Any post: on to the mediator. None: the call ends and the task needs the user |
| The app restarts | Paused: nothing starts by itself. Resume continues those with no post this round |
| Stop | Members stop, the call is over, posts stay |
| Done | Members stop; clean worktrees go, a dirty one stays and is named |
| Five tags | Not sent, the draft kept: at most 4 agents in a call |
| Terminal view | Refused: the core sees no turn end there |

## Order

1. A task may be a member of another, kept apart from the list; then its cards and state on its task.
2. A new worktree may start from a checkout.
3. Two tags call several agents (flag `calls`): the box, members, apart, the mediator, tabs, caps, Stop, Done.
4. The board and cross-talk. Before it ships: replay five finished tasks, apart alone against apart plus
   cross-talk, judged blind. No difference: stop at 3.
5. The board drawn as itself.
6. Notes, Finish now, resume after a restart.
7. A call in a running conversation ([group-review.md](group-review.md)): built: the task's agent sums up, recommends and changes nothing until the user says what to take.
8. The board beside a wide pane.

Not verified: that both runners report tokens through a turn, and that agents call `board_read` when told to.
