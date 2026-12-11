# Later, always with a When

One Later for every task off the person's plate: it always says when it comes back, and what
happens then. Replaces Snooze, Captured and On hold, and adds tasks that start themselves later
(at a time, or when usage is spare) and turns that go on after a usage limit. A plan: nothing here is built. Prototype:
`/tmp/ottospace-queued-prototype/index.html` (made locally, not in the repository).

Source (Bryan, 2026-12-11):

> one thing i'd like to experiment with - is a way to have a 'queued task'? This is just a task,
> but it's deferred until some condition (ie, fresh usage window). It's for collecting ideas and
> work that we want to do, but it's not a priority and can wait until we have more usage available.

> i like the When: Now | Spare Usage | At a time. The condition makes sense for spare usage, i like
> it. we might want a way to audit or see why it was/wasn't run (ie, a trigger check schedule)

> i'm wondering if can just be a drop-down with a clock icon next to cleanup/ottospace in that view

> i'm thinking maybe 'later' but we'd want to coalesce them with the concept of snoozed tasks

> in addition, for "routines" - if we generalize it to "scheduled tasks", it might make sense to
> show the deferred tasks there too

> i like the model of "One Later, always with a When"

> and then being clear when snoozing a task what that "when" means

> I like the idea for Routines - we could show the time view (when runs happened and when they are
> scheduled), and a category for the existing set of routine skills (per workspace and global) as
> a separate heading. So two sections

> maybe we could have an option for, when rate-limit is hit, to auto-execute afterwards? (like the
> CLI has an option to auto run)

Why this answers Later's removal: `done.md` dropped Later on 2026-11-29 because "it did not say how
long, or whether it comes back". A Later with a When says both.

## The model

A Later task is off your plate until its **When**. What happens then depends on its agent:

| Agent | When | At the When | Was |
|---|---|---|---|
| Not started | a time, or spare usage | its agent starts (unattended) | new |
| Running | when it needs you | back on the rail, in Needs you | Snooze |
| Running | a time | back then, even if it finished earlier | new ("not until") |
| Not started | someday | never by itself; you pick it | Captured, On hold |
| Stopped by a usage limit | when the limit resets | its turn goes on (Resume) | new |

In the core: `Task::later: Option<Later { when: When, then: Then }>`.

- `When`: `NeedsYou`, `At(time)`, `SpareUsage`, `LimitResets(time)`, `Someday`.
- `Then`: `Start` (no agent yet), `Return` (an agent ran) or `Resume` (its turn failed on a usage
  limit: the session is sent `continue`). Derived from the task, never chosen.
- Kept with the task in `~/.ottospace/tasks` (Snooze today is not kept across a restart; a timed
  When must be).

## The clock

One picker, the same words everywhere: a clock beside the project and repository pickers in the
new-task box, `Later ▾` in a task's header (where Snooze is), and the clock on a row's hover.

- **It always says its When**: `🕒 now ▾` by default (muted), `🕒 starts 10:00 PM ▾` once a time is
  picked (lit). Never a bare clock: what ↵ will do is on show before the menu opens.
- **Its options follow the task**:
  - Not started: Now, in 1h, 5:00 PM, tonight 10:00 PM, tomorrow 9:00 AM, Other time…, Spare usage,
    Someday.
  - Running: When it needs you (a plain click on `Later`, today's Snooze), in 1h, tonight,
    tomorrow 9:00 AM, Other time….
- **The menu says what its choices mean**: what they share once, as its first line; a second line
  only under an option whose meaning is not in its name. On a running task:

  ```
  It keeps working. Anything it asks waits until then.
  When it needs you
    back when it finishes or asks
  In 1 hour                              4:12 PM
  Tonight 10:00 PM
  Tomorrow 9:00 AM
  Other time…
  ```

  Not started:

  ```
  Starts by itself, in a new worktree of app
  Now
  In 1 hour                              3:40 PM
  Tonight 10:00 PM
  Tomorrow 9:00 AM
  Other time…
  ─────
  Spare usage
    starts when unused usage would expire
  Someday
    stays in Later until you start it
  ```

  ("When it needs you" is the exception to the first line on a running task: questions do not
  wait. Its second line says so.)
- **After picking, it is said again where the task is**: the notice (`Later · back at 4:12 PM ·
  it keeps working; anything it asks waits · Undo`), the header in place of `Later ▾`
  (`🕒 back 4:12 PM`), the row's fact, and its hover card. Never a bare time: always `starts` or
  `back` before it.
- A question that waits shows on the row (`asked 2:40 AM · waits until 9:00 AM`), so the choice is
  visible while it holds, and Now on the clock brings it back at once.
- In the new-task box a When turns Start into `Later ↵` and the hint into `↵ starts tonight 10 PM`.
  ⌘⇧↵ (today "file for later") is Later with Someday.
- Picking Now on a Later task starts it, or brings it back, as the person's own act.

## Where it shows

**Tasks**: four groups, Needs you, Running, Later, Done. Captured and On hold go. Later is sorted
by When (soonest first, then when it needs you, spare usage, someday), each row's fact its When:
`10:00 PM`, `when it needs you`, `spare usage`, `someday`. A row whose agent runs keeps its
running dot. A row with a time whose agent asked something meanwhile says so (`asked 2:40 AM`) and
still waits: that is what a time means.

**Routines**: the section keeps its name and gets two headings (the owner, 2026-12-11).

- **Schedule**: a time view of what starts, returns or resumes by itself, routines and Later tasks
  alike. What happened above a line for now, what is to come below it. Ownership does not move: a
  Later task is in Tasks, a routine is its file; this is a second view, as Tasks' project view is.
- **All routines**: the routine files, under **Global** (`~/.ottospace/routines`) and one heading
  per workspace's repository that has its own (`<repository>/.ottospace/routines`, new). Each row:
  its trigger, and armed, not armed or changed since armed.

```
ROUTINES
 Schedule
   9:00 AM  ✓ ↻ morning PR digest          ran · 4m
  11:00 AM  ! Bump gpui to latest          missed · closed
   1:12 PM  ⏸ Fix the login loop           hit the limit
 ── now 2:40 PM ────────────────────────────────────
   3:00 PM    Tidy the e2e helpers          starts
   3:10 PM    Fix the login loop            resumes
   6:00 PM    ↻ dependency sweep            daily
  10:00 PM    Draft the routines blog post  starts
  spare       Audit dead settings keys      starts
 All routines
  Global
    ↻ morning PR digest      weekdays 9:00 · armed
    ↻ dependency sweep       daily 18:00 · changed since armed
  ottospace
    ↻ e2e flake triage       nightly 2:00 · not armed
```

- Past rows: today's, and up to a day back (`earlier ›` for more); each its outcome (`ran`,
  `missed`, `skipped`, `failed`, `hit the limit`). Upcoming rows: one per next fire; ↻ a routine;
  `starts`, `returns` or `resumes` says what happens.
- A row opens its check log (a past run: also its task).
- Routines keep their rules (`routines.md`): a routine fires only once armed. A workspace's routine
  is a file from a repository, perhaps someone else's commit: it is never armed by being there,
  and its `bypassPermissions` is honoured only while its armed hash matches, as a global one's.
- When it needs you is not a schedule: those are in Tasks only.
- The status bar: `3 later · next 3:00 PM`, no badge, no sound.

## After a usage limit

Today a turn that hits the limit fails: `The agent reported: rate_limit. The turn failed.` The
person comes back at the reset and types `continue`. Instead, the task can go on by itself.

What is known: the failure (`rate_limit` in the agents crate and the session files) and, from the
last `UsageReading`, when the window resets (`resetsAt`). A failure with no known reset (no reading)
asks, as today, and offers `Resume in 1 hour`.

Options considered:

| | What happens on the limit | Good | Bad |
|---|---|---|---|
| A · Ask each time | The failure card offers `Resume at 1:30 PM` (recommended) and `Not now` | The person decides; nothing spends without them | A card at the worst time: the person is often away |
| B · Always | A setting (`later.resume_after_limit`): every limited turn gets `When::LimitResets` at once, and says so | No card; work goes on overnight | Spends the new window on whatever was running, before the person's own work |
| C · Per task | The clock's menu on a running task gets `If it hits the limit: resume after` | Precise | One more thing to set on every task |

Proposed: **A, with "Always" on its card**, which turns on B. The first limit asks, with a
recommendation; a person who wants it every time says so once. Not C.

```
┌ Fix the login loop ─────────────────────────────────────────┐
│ ⏸ Hit your 5-hour limit · resets 1:30 PM                    │
│   Resume then: it goes on where it stopped, with `continue`. │
│   [ Resume at 1:30 PM ]  [ Not now ]      ☐ Always do this   │
└─────────────────────────────────────────────────────────────┘
```

Once chosen (or with Always on):

- The task leaves Needs you: it does not need the person. It is under Later, its fact
  `resumes 1:30 PM`; the notice says `Resumes at 1:30 PM · Undo`; Schedule lists it.
- At the reset (plus a minute's margin), the core sends `continue` to its session, `Origin::System`,
  the click or the setting its consent. The check log says `resumed`.
- **Several at once**: tasks limited together resume in priority order, at most `at_once` at a
  time, before any Later task starts; the rest wait (`at_once_full`).
- **Limited again** at once: wait for the next reset; a second time, it goes to Needs you with why
  (`limited twice; resets 6:30 PM`). Never a loop.
- **The weekly limit** (`seven_day`): its reset may be days away. Resume then only after asking
  (the card says the day), never by Always.
- The person typing in the task meanwhile cancels it: their message goes, the When goes.

## Waking

The core decides on `Tick` (and on `UsageRead`), for routines and Later tasks alike: one checker,
one log (`Trigger`: cron, once at a time, spare usage, a limit's reset; routines' slice 3 uses it).

- **Start** (no agent yet): `Origin::System`, as an armed routine's fire. Giving a task a When is
  the person's consent to start it unattended; nothing a client or a file sends starts one.
  At most `at_once` (proposed 2) started by a When at work; the rest wait their turn, by priority.
  Each starts in a fresh worktree from its repository's main as it is then. No tab opens, nothing
  takes focus.
- **Return** (an agent ran): onto the rail, in Needs you, as a Snooze ends today.
- **Missed** (ottospace closed at the time): never started by itself. One row in Needs you for all
  of them (`3 later tasks missed their time · Start all`), with a recommendation.
- Several started tasks ending while the person is away: one digest row, not one ping each.

## Spare usage

Spend what would expire: shortly before the agent's short window resets, with room left in it and
in the long window, start Later tasks waiting on spare usage. Not "a fresh window starts": that
usage is the person's own.

Per runner, a field of its `RunnerSpec` (never a `match` on its name):

| Runner | Reading | Short window | Long window |
|---|---|---|---|
| Claude Code | `rate_limit_event.rate_limit_info.unifiedWindows` (`utilization`, `resetsAt`) | `five_hour` | `seven_day` |
| Codex | `account.rateLimits.updated` | its primary | its secondary |

Both are dropped as `QUIET` today (`ottospace-agents/src/lib.rs`); the agents crate reads them into
a `UsageReading { runner, at, short: Window, long: Window }`, dispatched as `Action::UsageRead`.

1. The spend zone opens `lead` before the short window's `resetsAt` (proposed 45 min).
2. In it, start the highest waiting task while short `< ceiling` (proposed 60%), long
   `< weekly_ceiling` (proposed 80%) and fewer than `at_once` are at work.
3. Past `resetsAt` with no new reading, the window counts as fresh but not spare: the zone is the
   next one.
4. A reading older than its window is unknown: nothing starts on it. Nothing starts an agent just
   to read the usage.

Settings `later.lead`, `later.ceiling`, `later.weekly_ceiling`, `later.at_once`.

## The check log

Every Later task and every routine keeps its checks: why it did or did not start or return.

```
2:41 PM  waiting   short 71% ≥ 60%      reset 3:10 · weekly 42% · reading 4m old
2:25 PM  waiting   not in zone          zone opens 2:25 → 3:10
3:02 PM  started   short 38% · weekly 42% · 1 of 2 at work
```

- Checked on every `Tick` and `UsageRead`, **recorded only on a change of verdict or reason**:
  `Check { at, verdict: Waiting | Started | Returned | Missed | Skipped, reason, reading }`, the last
  50 kept with the task (a routine's beside its arming).
- **Next check** is when the verdict could change: the time, the zone's opening, a task at work
  ending, the next reading. A row's hover card says the last check and the next; its drawer, or
  Routines' Schedule, shows the log.
- Reasons, a closed set: `not_yet`, `not_in_zone`, `short_over`, `long_over`, `at_once_full`,
  `reading_unknown`, `missed`, `started`, `returned`, `start_failed`, and the person's own
  (`filed`, `retimed`, `run_now`).
- The event log (`<home>/log`) gets `later_check` with the verdict, reason and numbers, never the
  title.

## In the web UI

The new-task box and the drawer are moving to pages (`web-new-task.md`, design C;
`web-conversation.md`): this is built there.

- The clock is the page's, its options and lit one from the core as the other pickers'. Design C
  has no picker chips (its rows are pills): the clock goes in its tools row, beside + ✎ and the
  mic.
- The check log is a `chat_page::View` part pushed from the core, never computed in the page.
- The drawer already has a "queue" (messages queued to a running agent): this feature never says
  queue.
- The lite build (no Chromium) gets the model and Tasks' Later, not the clock, until its native box
  is retired.

## Slices

Each behind a `later` flag, each shippable; core tests first (makers in `MAKERS`; in `check`: never
more than `at_once` started by a When at work, a started or returned task's last check says so),
then e2e with made-up readings and times (`usage_fixture` under `OTTOSPACE_E2E`, through
`control::test_refusal`), then shots.

| Slice | What | Proves |
|---|---|---|
| 1. The model | `Task::later`, kept on disk; Snooze is `When::NeedsYou`; Captured and On hold are `Someday`; Tasks' four groups | Nothing behaves differently; the words change |
| 2. The clock, times | The picker in the box, header and row; `At(time)` starts or returns; missed; the check log | The whole path, no usage reading |
| 3. Routines: two headings | Schedule (past and upcoming), All routines (global and per workspace) | One view of what starts by itself |
| 4. Usage readings | `UsageReading` per runner, shown in the status bar's popover | The readings are right before anything spends them |
| 5. After a usage limit | The card's Resume, Always, `LimitResets`, resumes in order | Work goes on past a limit, asked once |
| 6. Spare usage | The zone, thresholds, reasons | The condition |
| 7. Digest | One Needs-you row for Later tasks that ended while away | Batching |

## Open

1. A Later task with a time whose agent asks for permission meanwhile: wait for the time (proposed:
   a time means "not before", and the menu says `questions wait`), or come back early for a
   question only? Whichever is chosen, the option's second line says it.
2. An agent left running under a long When (days): stop it and resume at the When?
3. `at_once` per runner (proposed) or across runners?
4. Where a workspace's routines live: `<repository>/.ottospace/routines` (proposed), or a folder
   per workspace under `~/.ottospace`? A repository's are shared with its other users; a home
   folder's are the person's alone.
5. Should spare usage also wait for the person to be idle? Proposed: no at first; the ceiling
   protects their usage, and the log will show if it gets in the way.
