# Later, always with a When

One Later for every task off the person's plate: it always says when it comes back, and what
happens then. Replaces Snooze, Captured and On hold, and adds tasks that start themselves later
(at a time, or when usage is spare) and turns that go on after a usage limit. A plan, built behind
the `later` flag (retired 2026-12-20: stable):

- 1a (#978): snoozed tasks wait under one Later heading, each saying when it is back.
- 1b: a task filed for a time starts then (`crate::later`, `model/later_start.rs`): `Task::later`
  holds `When::At` and `Then::Start` (and the box's worktree choice); the arm is a copy of what will
  run (`later::Runs`), in `<home>/later.json`: a reply in line has one too (`Arm::sends`); a task file alone, or one changed since, starts
  nothing. Beside it, who starts (`later::Who`), the task's agent and its call's: runner, model, the
  effort asked for and a SHA-256 of a saved agent's instructions, never their words. Changed since,
  it does not start, and a notice says what (`tidy did not start: bob's instructions changed since
  you set its time`), as when its branch has a checkout by then; every one said stays on one toast
  card until dismissed. Looked at again as an agent starts later than its time (its worktree made, its
  call's members through), the user's own picks since taken in: changed by then, nothing more of it
  starts, a call at work stops. A handoff on a task never started is a change too. An arm from
  before `Who` holds without it. Not in it: the agent's own memory, which it writes itself. A time
  passed while ottospace was closed, or unarmed, is `missed` and waits for the person. Nothing files
  a time yet: the clock in the new-task box is slice 2.
- 1c: a row's timed snooze is a Later too: `When::At` and `Then::Back` (back in view; nothing
  starts, no arm). A file's old `snoozed_until` loads as one (`Tasks::restore`). A snooze of a
  task filed to start replaces its start; Undo puts it back, its arm untouched. The header's
  snooze keeps `Finishing::snoozed` until `When::NeedsYou`. The person's message or answer ends
  either (`end_snooze`): a task they took up again is Running, not Later.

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

> Keep timed snooze returning early on questions, yes to resume-after-limit as a second exception,
> and pause spare-usage runs at the window reset.

> 1a. For 2 - let's just have one concurrent job for each runner. We can make that configurable.
> For 3 - I'd like to support _both_ A and B - there might be cases I want a routine that I don't
> check in. So I guess that is C. 4b is reasonable - i'd anticipate most would actually end up in C
> (running overnight). I've been keeping my mac awake to keep jobs running

> Yes, on by default - i've been using a super-caffeinate helper instead but it'd be useful for
> ottospace to do this (and, perhaps have settings - different if pluged into power vs not, for
> example)

Why this answers Later's removal: `done.md` dropped Later on 2026-11-29 because "it did not say how
long, or whether it comes back". A Later with a When says both.

## The model

A Later task is off your plate until its **When**. What happens then depends on its agent:

| Agent | When | At the When | Was |
|---|---|---|---|
| Not started | a time, or spare usage | its agent starts (unattended) | new |
| An agent ran | when it needs you | back in its group (Needs you only if it needs you) | header Snooze (`Finishing::snoozed`) |
| An agent ran | a time | back in its group then, or sooner if it needs you (as today) | row Snooze `s`, Decisions' Later (`Task::snoozed_until`) |
| Not started | someday | never by itself; you pick it | Captured |
| An agent ran, parked | someday | never by itself; Now reopens its conversation | On hold (`Tasks::hold` parks a started task too) |
| Stopped by a usage limit | when the limit resets | its turn goes on (Resume) | new |

Today has two snoozes: the header's (`Finishing::snoozed`, in memory only, back at the agent's next
news) and the row's (`Task::snoozed_until`, kept on disk, listed under the heading `Snoozed`, back
at its time or at its agent's next news, whichever is first). Both become a When.

In the core: `Task::later: Option<Later { when: When, then: Then }>`.

- `When`: `NeedsYou`, `At(time)`, `SpareUsage`, `LimitResets(time)`, `Someday`.
- `Then`: `Start`, `Back` or `Resume` (the session is sent `continue`). Fixed when the When is
  set, from the task's state then, and kept: a task with an old `snoozed_until` and no agent yet
  becomes `Back` (it comes back into view), never `Start`.
- Kept with the task in `~/.ottospace/tasks`. A `NeedsYou` When loaded with no live agent (ottospace
  quit while it was snoozed) comes back at once: nothing else would ever end it.
- **Consent to start or resume unattended is not in the task file.** A task file is data anyone
  with the folder can write; an agent could write one that starts itself. As routines' arms
  (`routines.md`), the person's act (`Origin::User`) records an arm beside the tasks: the task id,
  what will run and who (1b above). A When whose arm is missing or does
  not match only comes back into view; it starts nothing.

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
  It keeps working. Back sooner if it needs you.
  When it needs you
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

  A time is "at the latest", as today's timed snooze (`snoozed_until`, the owner, 2026-12-11): it
  comes back at its time, or sooner when it needs you (a question, or its turn over).
- **After picking, it is said again where the task is**: the notice (`Later · back at 4:12 PM, or
  sooner if it needs you · Undo`), the header in place of `Later ▾` (`🕒 back 4:12 PM`), the row's
  fact, and its hover card. Never a bare time: always `starts`, `back` or `resumes` before it.
- In the new-task box a When turns Start into `Later ↵` and the hint into `↵ starts tonight 10 PM`.
  ⌘⇧↵ (today "file for later") is Later with Someday.
- Picking Now on a Later task starts it, or brings it back, as the person's own act.

## Where it shows

**Tasks**: Needs you, Running, Later, Done (with Done today, and Elsewhere for sessions started
outside, as today). The headings Snoozed, Captured and On hold go: today's Later heading already
shows Captured and On hold (`tasks.rs`). Later is sorted
by When (soonest first, then when it needs you, spare usage, someday), each row's fact its When:
`10:00 PM`, `when it needs you`, `spare usage`, `someday`. A row whose agent runs keeps its
running dot.

**Routines**: the section keeps its name and gets two headings (the owner, 2026-12-11).

- **Schedule**: a time view of what starts, returns or resumes by itself, routines and Later tasks
  alike. What happened above a line for now, what is to come below it. Ownership does not move: a
  Later task is in Tasks, a routine is its file; this is a second view, as Tasks' project view is.
- **All routines**: the routine files, under **Global** and one heading per listed repository
  with routines of its own. A repository's come from two places (the owner, 2026-12-11), both
  listed under its heading, each row marked:
  - `repo`: checked in, `<repository>/.ottospace/routines` (new). Shared, reviewed in pull
    requests. Read from the listed repository's own folder only; copies in its worktrees are not
    read, so a branch's edit counts once it is in that folder.
  - `mine`: kept out of the repository, a file in `~/.ottospace/routines` whose frontmatter names
    it (`repository: ottospace`, new; a listed repository's name or path). It is listed under that
    repository instead of Global. A name no listed repository has, or one more than one has:
    listed under Global, broken, saying why (a path always resolves). The routines crate reads the
    field; the core matches it.

  `repo` and `mine` runs each get a new worktree (the owner, 2026-12-12), made from the
  repository's main as it is then: a fire and a manual run alike; a
  resume goes on in its run's worktree. A Global routine runs in the routines folder, as today.
  - The run is at work from the worktree's asking (`routine_at_work` counts it), so a second fire
    while git makes it starts nothing. Git failing to make it fails the run, saying why; it never
    falls back to the repository's own folder.
  - The run's own worktree passes the unattended start's place check (`run_dir` today), the rest of
    that check unchanged.
  - It ends well only on its own verdict: `normal`, no error, nothing waiting on the person. A run
    put away because another cleared its incident key, or one Done by the person, is not that.
  - Ending well removes it as Done removes a task's own (`done.md`: `Effect::RemoveWorktree`, never
    `--force`; its branch stays, so a pull request it opened is kept), unless a live task or any
    terminal is in it (none is closing: a routine's run closes no pane). Git refusing it for its
    changes keeps it, and the run's row says why. A run that failed, was limited or needs the
    person keeps it until its task is done.

  Each row: its trigger, `repo` or `mine`, and armed, not armed or changed since armed. A routine's
  identity (its arm, fire history and runs) is its source and name, never its name alone. The
  source is `global`, `repo(<repository path>)` or `mine(<repository path>)`, the path the
  resolved one: names are unique per source, so a `repo` and a `mine` of one name are two
  routines, a byte-identical copy in another repository does not inherit an arm, and a `mine`
  whose `repository:` resolves elsewhere is not armed. Today arms and `Task::routine` carry the
  name alone (`routines.rs`): those kept on disk are read as Global's.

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
    ↻ e2e flake triage       repo · nightly 2:00 · not armed
    ↻ local branch sweep     mine · daily 19:00 · armed
```

- Past rows: today's, and up to a day back (`earlier ›` for more); each its outcome (`ran`,
  `missed`, `skipped`, `failed`, `hit the limit`). Upcoming rows: one per next fire; ↻ a routine;
  `starts`, `returns` or `resumes` says what happens.
- A row opens its check log (a past run: also its task).
- Routines keep their rules (`routines.md`): a routine fires only once armed. A `repo` routine
  is a file from a repository, perhaps someone else's commit: it is never armed by being there,
  and its `bypassPermissions` is honoured only while its armed hash matches, as a global one's.
  A pull that changes it shows `changed since armed` and fires nothing until armed again.
- When it needs you is not a schedule: those are in Tasks only.
- The status bar: `3 later · next 3:00 PM`, no badge, no sound.

## After a usage limit

Built, slice 1 (ask each time, no Always): a reading's reset (`Event::Limit`: Claude's
`rate_limit_event`, Codex's `account/rateLimits/updated`) offers `Resume at 16:41` under the
failure; chosen, `continue` goes a minute after it (`Model::resume_tick`), only while nothing was
said since. The task stays in Needs you meanwhile; Later, Always and `at_once` are next.

Today a turn that hits the limit fails: `The agent reported: rate_limit. The turn failed.` The
person comes back at the reset and types `continue`. Instead, the task can go on by itself.

What is known: the failure, by the runner's own list (`RunnerSpec.structured.limited`: Claude
`rate_limit`, Codex `usageLimitExceeded`), and from a `UsageReading` which window blocked it
(`rateLimitType`, the window whose `status` is not `allowed`) and when it resets. A failure whose
window is not known from a reading taken at or after it asks, as today, and offers
`Resume in 1 hour`; Always never acts on it.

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
- At the reset (plus a minute's margin), the core sends `continue` to its session. This is an
  exception to "message text comes only from `Origin::User`" (`agent-runners.md`), the second
  after an armed routine's fire (the owner, 2026-12-11): the person's click, or Always, is recorded
  as the arm; the send itself is `Origin::System` and sends only `continue`. `agent-runners.md`'s
  rule names both exceptions when this is built.
- Before sending, the core checks that ottospace is still the session's one writer (not reopened
  in a terminal, `agent-runners.md`), that its agent is live (a restart since: resume the session
  first), and that the account is the one that was limited. Otherwise it sends nothing and the log
  says why. Messages queued in the composer when the limit hit stay queued until the resumed turn
  ends; they are not sent first.
- The log says `resumed` only once the runner accepted the turn; a send that fails is
  `resume_failed`, and the task goes to Needs you.
- **Try another account** (`account_switch`, `restart_offered`) stays on the card. Taking it now
  cancels the When.
- **Several at once**: tasks limited together resume in priority order, one at a time per runner
  (`later.at_once`), before any Later task starts; the rest wait (`at_once_full`).
- **Limited again** at once: wait for the next reset; a second time, it goes to Needs you with why
  (`limited twice; resets 6:30 PM`). Never a loop.
- **The weekly limit** (`seven_day`): its reset may be days away. Resume then only after asking
  (the card says the day), never by Always.
- The person typing in the task meanwhile cancels it: their message goes, the When goes.

## Waking

The core decides on `Tick` (and on `UsageRead`), for routines and Later tasks alike: one checker,
one log (`Trigger`: cron, once at a time, spare usage, a limit's reset). Routines' fires are built
(`Routines::due`, slices 3a to 3c): Later's checker extends it, a refactor with its tests kept,
not a second one.

- **Start** (no agent yet): `Origin::System`, as an armed routine's fire, only with a matching arm
  (above); nothing a client or a file sends starts one. **One at a time per runner** (the owner,
  2026-12-11): at most `later.at_once` (default 1) at work on each runner, whatever its account: tasks a
  When started, a limit's resumes and spare usage's resumes share it (a routine's fire does not).
  The core takes the slot as it sends the start or resume; the rest wait their turn, by priority. It starts where the person
  chose when filing it: the repository and worktree choice the box showed (a new worktree made
  as a new task's is, from the repository's checkout as it is then; the owner, 2026-12-13), or its
  folder with no repository. No tab
  opens, nothing takes focus.
- **Back** (an agent ran): the task leaves Later for its state's group: Running if its agent is
  still at work, Needs you only if it needs the person. Never Needs you for a timer alone.
- **A long When over a working agent** (the owner, 2026-12-11): it is left to run. Its turn's end
  brings it back ("at the latest"); the usage limit bounds a turn that runs on.
- **Asleep** (the Mac slept through the time): a When that came due during sleep acts at wake.
  Routines' 2-minute grace (`GRACE_MS`) is theirs; a Later task's time is "at or after".
- **Missed** (ottospace closed at the time): never started by itself. One row in Needs you for all
  of them (`3 later tasks missed their time · Start all`), with a recommendation. A task that came
  due while ottospace was open and waited for `at_once` is not missed: the log keeps that it became
  due, and it waits on.
- Several started tasks ending while the person is away: one digest row, not one ping each.

## Spare usage

Spend what would expire: shortly before the agent's short window resets, with room left in it and
in the long window, start Later tasks waiting on spare usage. Not "a fresh window starts" (the
first quote): that usage is the person's own.

**Paused at the reset** (the owner, 2026-12-11): a task started on spare usage that is still at
work when the window resets is stopped there (its turn interrupted, as Esc Esc stops one; its
session kept). It goes back to Later with `When::SpareUsage` and `Then::Resume`: at the next spare
zone it is sent `continue`, ahead of tasks not started yet. The log says `paused_at_reset`. It
never spends the new window.

Per runner, a field of its `RunnerSpec` (never a `match` on its name):

| Runner | Reading | Short window | Long window |
|---|---|---|---|
| Claude Code | `rate_limit_event.rate_limit_info.unifiedWindows` (`utilization`, `resetsAt`) | `five_hour` | `seven_day` |
| Codex | `account.rateLimits.updated` | by `windowDurationMins`, never by place: a plan may send its week alone, as `primary` | `10080` |

Both are dropped as `QUIET` today (`ottospace-agents/src/lib.rs`); the agents crate reads them into
a `UsageReading { runner, account, at, short: Window, long: Window }`, dispatched as
`Action::UsageRead`. A reading counts only for the account a start would use (`account_switch`).
Readings come only from ottospace's own structured agents: a runner whose tasks run in a terminal
(Codex today) gives none, and Spare usage is not offered for it until it has a source.

1. The spend zone opens `lead` before the short window's `resetsAt` (proposed 45 min).
2. In it, start the highest waiting task while short `< ceiling` (proposed 60%), long
   `< weekly_ceiling` (proposed 80%), its runner has a free `at_once` slot, and **the person is
   idle**: no key or pointer anywhere on the Mac for `later.idle` (proposed 10 min; the owner,
   2026-12-11). The shell reads the system's idle time (`ottospace-mac`) and passes it in `Tick`.
   Busy: `not_idle`, and it waits; most spare runs are then expected overnight. The same checks
   hold for a run paused at a reset, resuming in the next zone. A test run reads no idle time:
   `OTTOSPACE_IDLE_MS` (read only under `OTTOSPACE_E2E`) stands for it; none named is not idle.
3. Past `resetsAt` with no new reading, the window counts as fresh but not spare: the zone is the
   next one.
4. A reading not taken inside the zone (or within `later.fresh`, proposed 10 min) is unknown:
   nothing starts on it. The person's own `claude` in a terminal spends usage no reading sees.
   Nothing starts an agent just to read the usage.

Settings `later.lead`, `later.ceiling`, `later.weekly_ceiling`, `later.fresh`, `later.idle`,
`later.at_once` (per runner, default 1).

**Awake** (the owner, 2026-12-11: on by default; the status bar's control, screen lock and timed
On: `awake.md`): overnight runs need the Mac awake and ottospace
open. While something that may start by itself is due within `later.awake.within` (proposed 12 h),
or one started by a When is at work, ottospace holds a power assertion that stops
idle sleep (as `caffeinate -i`; the display may sleep), released as soon as none is. It replaces a
helper the person runs by hand. What counts as due: an armed, unchanged routine's next cron fire
(none while Pause all is on); a Later task with a matching arm at its time or a limit's known
reset; a Spare usage task at its zone, only while a fresh reading gives the reset (unknown: no
hold). The core judges it again on every `Tick`.

- **By power source**, a setting each: `later.awake.power` (on the adapter, default on) and
  `later.awake.battery` (default off). On battery it is also released below `later.awake.min_battery`
  (proposed 30%). Plugging in or out takes effect at once.
- **Decided in the core**: the shell passes the power source and charge in (`Action::SetPower`, at
  launch and on each change) and carries out `Effect::KeepAwake(bool)` (`ottospace-mac`, an `IOPMAssertion`). The
  core says why it holds one, for the status bar and the log.
- **Said, not hidden**: the status bar's `later` item says `keeping awake` while it holds one; its
  hover says until when and why (`2 due tonight · on power`). The event log records each hold and
  release (`later_awake`, with the reason, never a title).
- **What it cannot do**: it never wakes a sleeping Mac, and closing the lid still sleeps it (unless
  on power with an external display, as macOS allows). It never runs `pmset` or asks for an
  administrator's password.
- A test run (`OTTOSPACE_E2E`) holds no assertion: the state's `counts.awake_holds` counts the ones
  asked for, and `OTTOSPACE_POWER` (read only under `OTTOSPACE_E2E`, `{"source":"battery","charge":25}`) stands for
  the power source; none named is on the adapter.

## The check log

Every Later task and every routine keeps its checks: why it did or did not start or return.

```
3:02 PM  started   short 38% · weekly 42% · idle 14m · 0 of 1 at work
2:41 PM  waiting   short 71% ≥ 60%      reset 3:10 · weekly 42% · reading 4m old
2:10 PM  waiting   not in zone          zone opens 2:25
```

- Checked on every `Tick` and `UsageRead`, **recorded only on a change of verdict or reason**:
  `Check { at, verdict: Waiting | Started | Returned | Resumed | Missed | Skipped, reason, reading }`,
  the last 50 kept with the task (a routine's beside its arming).
- **Outcomes are kept per occurrence**, apart from the waiting checks: each scheduled time (a
  routine's fire, a Later task's start, return or resume) keeps its own outcome, so three skipped
  daily fires are three rows in Schedule, not one.
- **Next check**: a time where one is known (the time, the zone's opening); otherwise the event it
  waits for (`when a task at work ends`, `on the next reading`). A row's hover card says the last
  check and the next; its drawer, or Routines' Schedule, shows the log.
- Reasons, a closed set: `not_yet`, `not_in_zone`, `short_over`, `long_over`, `at_once_full`,
  `reading_unknown`, `not_idle`, `not_armed`, `changed` (its arm no longer matches), `paused` (routines' Pause
  all), `run_at_work` (a routine's run still at work: skipped), `other_writer`, `missed`,
  `started`, `returned`, `resumed`, `start_failed`, `resume_failed`, and the person's own (`filed`,
  `retimed`, `run_now`), and `paused_at_reset`.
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
- The clock in the header and on a row is where Snooze is today, in both builds: the lite build
  (no Chromium, or Chromium failing to start) keeps Later ▾ and the row's clock, so it can see,
  change and cancel every When. Only the new-task box's clock waits for the page there.
- In the native new-task box the clock sits beside the project and repository pickers; design C
  has no picker chips, so there it goes in the tools row.

## Slices

Each behind a `later` flag, each shippable; core tests first (makers in `MAKERS`; in `check`: never
more than `later.at_once` per runner at work started or resumed by a When, a started, returned or resumed task's
last check says so, nothing starts without a matching arm),
then e2e with made-up readings and times (`usage_fixture` under `OTTOSPACE_E2E`, through
`control::test_refusal`), then shots.

| Slice | What | Proves |
|---|---|---|
| 1. The model | `Task::later`, kept on disk, and the arms; header Snooze is `NeedsYou`, `snoozed_until` is `At` with `Back` (back at its time or sooner when it needs you, as today), Captured and On hold are `Someday` (a parked session kept); Tasks' headings | Nothing behaves differently; the words change |
| 2. The clock, times | The picker in the box, header and row; `At(time)` starts or returns; missed; the check log | The whole path, no usage reading |
| 3. Routines: two headings | Schedule (past and upcoming), All routines (Global; per repository `repo` and `mine`) | One view of what starts by itself |
| 4. Usage readings | `UsageReading` per runner, shown in the status bar's popover | The readings are right before anything spends them |
| 5. After a usage limit | The card's Resume, Always, `LimitResets`, resumes in order | Work goes on past a limit, asked once |
| 6. Spare usage | The zone, thresholds, the idle check, reasons, paused at the reset and resumed at the next zone; keeping the Mac awake by power source | The condition |
| 7. Digest | One Needs-you row for Later tasks that ended while away | Batching |

## Open

None: every question above is decided (the owner, 2026-12-11).
