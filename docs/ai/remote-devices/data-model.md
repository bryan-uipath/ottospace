# Remote devices: the data model (2026-12-11)

What a device reads and writes over the dev transport ([plan.md](plan.md), "Dev transport"), one
entity at a time. plan.md has the decisions and the JSON examples; this is the reference. A route
that adds an entity adds its section here, in the same pull request.

## How entities fit

```
Machine ── grants
Task ─┬─ Card            (0 or 1: the question it waits on; id is the task's)
      ├─ Conversation    (1: entries, draft, queued messages)
      ├─ Brief           (1: its summarized name, needs line and brief; fields null until summarized)
      ├─ City ── Box     (0 or 1: its checkout's folders and files, as boxes)
      ├─ Workspace ── Pane ── Tab ── Screen   (a terminal tab's)
      └─ Task changes ── File diff   (0 or 1: its checkout's files changed from its base)
Repository               (a name only: what a new task's `repo` takes)
Status                   (counts only: the status bar's agents, the cards, the Mac's load)
Repository ── PullRequest ── worktree, Task   (where the app links them)
Agent ── Task?           (a live session: a task's, or none's)
```

- Every path starts `/v1/<token>/`. Every JSON reply adds `seq` and `epoch` (see Changes).
- Ids are numbers the Mac made; a device treats them as opaque. Times are milliseconds since 1970.
- A value a device does not know (a state, a tab kind, a tool) it shows as text: lists grow.
- **Words** (a conversation's text, a card's questions, a terminal's screen) are given only by a
  read of one task or one pane, never in a list or on the change feed.
- No reply or pushed message holds a live task pass or the token: each reads `[hidden]`.

## Machine

`GET machine`. Which protocol the Mac speaks and what this device may do.

| Field | Type | Meaning |
|---|---|---|
| `protocol` | string | `dev-1` |
| `grants.read` | bool | Every `GET`. Always true |
| `grants.answer` | bool | Answer a card; message a task's agent, send its queue now, stop its turn, snooze it |
| `grants.start` | bool | Start a task |
| `grants.control` | bool | Type into a task's terminal. Off unless `remote.control` is set |

## Task

`GET tasks` → `tasks` (the inbox's rows, in its order) and `repos`. Topic: `tasks`.

| Field | Type | Meaning |
|---|---|---|
| `id` | number | |
| `title` | string | |
| `group` | string | The inbox's group it is listed under: `needs_you`, `running`, `sleeping`, `captured`, `on_hold`, `done` |
| `state` | string | Its own state: `captured`, `triaged`, `running`, `needs_you`, `review`, `stale`, `parked`, `done` |
| `priority` | number | |
| `project` | string or null | |
| `repo` | string or null | A repository's name |
| `agent` | string or null | Its `@agent` tag, as typed |
| `runner` | string or null | `claude`, `codex`: who runs or would run it |
| `doing` | string or null | What its agent does now: the call it waits on, `Working`, or null while no turn runs |
| `card` | number or null | The ticket of the card its own agent waits on (a member's: `cards`, by `host`) |
| `needs` | bool | A needs line shows: its words are in its Brief |

Writes:

- `POST tasks` `{"text", "repo"?}` (`start`) → `{"task"}`. As the new-task box's ↵.
- `POST tasks/<id>/message` `{"text"}` (`answer`) → `{"sent": true}`. As its composer's ↵: sent
  now if the agent is idle, else queued. To an agent that asks nothing (`bypassPermissions`, or
  an armed routine's run that asks for it), `control` too: else `403`. A message queued without
  `control` is never sent by itself to an agent that has come to ask nothing: the queue waits
  for the user's ↵ (`held`).
- `POST tasks/<id>/queue/send` (`answer`; no body) → `{"sent": true}`. Its queued messages now, as
  its Send now: into the running turn where its runner takes one, else the turn stopped and the
  queue first. `409`: nothing queued, a card waits, or its agent does not run. To an agent that
  asks nothing, `control` too (`403`); what a device without `control` sends stays held from one.
- `POST tasks/<id>/stop` (`answer`; no body) → `{"stopped": true}`. Its running turn stopped, as
  Esc in its conversation; its queue held. `409`: no turn runs, its agent is stopping, or its
  conversation runs in a terminal.
- `POST tasks/<id>/snooze` `{"minutes"}` (`answer`; 1 to 10,080, a week) → `{"snoozed": true,
  "until"}` (ms since 1970, the Mac's clock). Off the inbox, so off `GET tasks`, until then, or
  until it next needs the user (its turn ends, a card), as a snooze on the Mac; its agent goes
  on. The Mac's Undo does not take it back. `409`: the task is done. `400`: minutes out of range.
- `POST voice[?task=<id>]`, a WAV clip (`answer` or `start`) → `{"text", "task", "created"}`. Heard
  on the Mac, then one of the two above. A `task` that is not one id (`?task`, `?task=x`, two of
  them) is `400`, never a new task. One clip is heard at a time: another meanwhile is `503` at once.
- `POST say[?propose=1]`, words or a clip with context → `{"text", "did", "task", "created",
  "decision"}`. A router on the Mac decides which of the first two, or nothing (see Say).

## Repository

`GET tasks` → `repos`: the names of the listed repositories, nothing else. Moves the `tasks` topic.

## Pull request

`GET prs` → `repos`, the listed repositories in the Repos section's order, each `name` (as
`GET tasks` gives it in `repos`), `read` and `prs[]`. Topic: `prs`. Only what the app last read
for itself (`gh`): the device's read runs nothing, and asks for no new read. `read` false: the app
holds no read of it (not read yet, the last read failed, or `repos_prs` is off), and `prs` is
empty, not "none". Nothing about the default branch's checks is held, so none is given.

| Field | Type | Meaning |
|---|---|---|
| `number` | number | |
| `title` | string or null | Cleaned to one line, 200 characters at most. Null for a merged or closed one |
| `state` | string | `open`, `merged`, `closed` |
| `draft` | bool | |
| `branch` | string or null | Its head branch |
| `base` | string or null | The branch it merges into. Null for a merged or closed one |
| `checks` | string or null | `passing`, `failing`, `pending`, `none` (it has none). Null: not read (a merged or closed one, one past the newest 24 that no checkout is on) |
| `worktree` | string or null | The checkout its branch is, by the name `repos` gives |
| `task` | number or null | The live task working in that checkout |
| `url` | string or null | Only a plain `https://github.com/<owner>/<repo>/pull/<n>` |

Open ones come first, in gh's order; then a worktree's merged and closed ones, newest first.

## Card

`GET cards` → `cards`, in ⌘J's order. Topic: `cards`. A card is one ask of one task's agent; it is
named by its task, and its `ticket` says which ask.

| Field | Type | Meaning |
|---|---|---|
| `task` | number | Its task, and the card's id in paths |
| `host` | number | The task it shows under: `task`, or the one `task` is a member of (`docs/ai/agents-call.md`) |
| `ticket` | number | Which ask of its agent's run this is |
| `run` | number | Which run of its agent asked it: a restarted agent counts its tickets again. An answer names both |
| `title` | string | Its task's title |
| `since` | number | When it started waiting |
| `questions[]` | | `header`, `question`, `multi` (several options may be picked), `options[]`: `label`, `description` |

Write: `POST cards/<task>/answer` `{"ticket", "run", "answers": [[0], [1, 2]]}` (`answer`) →
`{"answered": true}`: each question's picked options, by index. `400` without `run`; `409` if the
ticket and run are no longer the task's ask; `422` if the answers do not fit. An answer to the card
on show in Decisions leaves it on show until the person's next step.

## Agent

`GET agents` → `agents`: each live agent session the Mac knows, what it does now (the code city's
icon, in words). Topic: `agents`. First the tasks' (by task), then those no task has. A task's
conversation is listed while its process runs, or ended while its task is open; a session read
from its file while it runs. One row a session: an ended conversation gives way to its session
running in a terminal. A hidden session is not listed.

What it does not say (the city's limits, kept):
- A session read from its file is one the app's lists read: in a listed repository. Another
  folder's is not listed.
- A session no task has says `mood` and `context` only while a code city on the Mac follows it.
- `file` is the running call's label as the city reads it: with calls side by side, the last one
  touched; a call with no path (a search), its tool's name.
- A session's file read just before its process ended says `working` until the file ages.

| Field | Type | Meaning |
|---|---|---|
| `task` | number or null | Its task; null: a session no task has (a `claude` the user runs in a terminal) |
| `session` | string or null | Its runner's id for the session, once known |
| `runner` | string or null | `claude`, `codex` |
| `model` | string or null | As its runner names it |
| `state` | string | `working`, `sleeping` (until its own wake, 5 minutes on or more), `waiting` (a failed turn too: the next is the user's), `ended` |
| `waits_for` | string | Only while `waiting`: `permission`, `question`, `input`, `turn` (its turn ended: the next prompt is the user's) |
| `station` | string or null | Where its running call goes: `you`, `model`, `memory`, `files`, `shell`, `network`, `mcp`, `apps`, `agents`, `skills`, `hooks`, `other` |
| `file` | string or null | The file its running call is at: its path's last two parts (`src/main.rs`) |
| `mood` | string or null | Between calls, while its turn runs: `thinking`, `talking` (its reply streams), `sent` (a message just sent to it) |
| `subagents.count` | number | The sub-agents it runs now |
| `subagents.stations[]` | string or null | Each one known's station, as `station` |
| `context` | number or null | The share of its context window used, two places |
| `context_level` | string or null | `calm`, `amber` (from 70%), `red` (from 90%) |

## Conversation

`GET tasks/<id>/conversation`. Topic: `conversation/<task>`.

| Field | Type | Meaning |
|---|---|---|
| `task` | number | |
| `native` | bool | It runs, or would run, in ottospace's own view (the task's view setting). False: in a terminal, no entries here |
| `live` | bool | Its process runs |
| `doing` | string or null | As a task's |
| `entries[]` | | Rows, as the drawer folds them (below) |
| `draft` | string | The composer's text on the Mac |
| `queued[]` | | Messages waiting for the agent, in order: `id` (null: held for its start), `text` |
| `held` | bool | The queue waits for the user's ↵ on the Mac |

An entry, by `kind`:

| `kind` | Fields |
|---|---|
| `user` | `text` |
| `assistant` | `text`, `streaming` |
| `tool` | `tool`, `label`, `state` (`running`, `done`, `failed`) |
| `tools` | `group`, `title`, `calls`, `running`, `failed`: a run of calls as one row; its calls by `group` (below) |
| `note` | `text` |
| `notice` | `notice` |

`GET tasks/<id>/conversation/tools/<group>` (`read`): one `tools` row's calls, as the drawer's
open group lists them. No topic of its own: `conversation/<task>` moves with its calls. `404`: no
such task, or no group starts there now (the conversation was read anew): read it again.

| Field | Type | Meaning |
|---|---|---|
| `task`, `group`, `title` | | As the row's |
| `calls[].tool`, `calls[].label`, `calls[].state` | | As a `tool` entry's |
| `calls[].sub` | bool | A sub-agent's call |
| `calls[].output` | string or null | The first 400 characters of what it gave back, as the drawer shows it (escapes out, credential-shaped lines, passes and the token hidden before the cut); null: none kept (only a command's is) |
| `calls[].output_cut` | bool | It gave back more |

## Brief

`GET tasks/<id>/brief`. Topic: `brief/<task>` (not its `age_ms`), for a task in the inbox: any other
task's brief (a snoozed one's) is read, with no topic. What the summarizer said, as the
app holds it: the read never asks it. Unknown task: `404`.

| Field | Type | Meaning |
|---|---|---|
| `task`, `title` | | The task and its title as typed |
| `name` | string or null | A few words for a long title (`summarize.task_names`). Null: not named |
| `needs` | string or null | What its agent's last reply needs from the user, one line, while it needs you |
| `summary` | object or null | Its brief's row (`summarize.task_summaries`), while it needs you for a reply |
| `summary.state` | string | `pending` (asked, or about to be), `ready`, `failed` (none will come) |
| `summary.brief` | object or null | `status`, `next`, `needs_you` (string or null), `artifacts[]`, `reply` (string or null), `choices[]`, `recommended` (number or null). While `pending`, the previous reply's, if any |
| `summary.brief.artifacts[]` | | `kind` (`pr`, `issue`, `ticket`, `url`), `label` (`#712`), `url` (null: a host not allowed, or a stale brief: shown as text) |
| `summary.stale` | bool | `brief` is the previous reply's; the next is on its way |
| `summary.age_ms` | number or null | How long ago `brief` was read, at this reply |

## Workspace, pane, tab

`GET tasks/<id>/workspace`. Topic: `workspace/<task>`.

| Field | Type | Meaning |
|---|---|---|
| `task`, `name` | | The task and its workspace's name |
| `focused` | number or null | The tab with the keyboard |
| `panes[]` | | In reading order: `shown` (the tab on show) and `tabs[]` |
| `tabs[].id` | number | The pane id, as `terminals/<pane>` takes |
| `tabs[].kind` | string | `conversation`, `terminal`, `web`, or another kind's name (shown as a title alone) |
| `tabs[].title` | string | A web tab's is its `url`'s host (no sign-in, port or path) |
| `tabs[].task` | number | A conversation's task |
| `tabs[].url` | string | A web tab's address, query and fragment cut |
| `tabs[].screen` | Screen | A terminal tab's |

## Screen

`GET terminals/<pane>`, and a terminal tab's `screen`. Topic: `terminal/<pane>`. Only a terminal in
a task's workspace; any other pane is `404`.

| Field | Type | Meaning |
|---|---|---|
| `pane` | number | Absent in a tab's `screen` |
| `cols`, `rows` | number | |
| `cursor` | | `row`, `col`, `visible` |
| `alt_screen` | bool | |
| `lines[]` | | `rows` rows, each a list of runs: `text`, and optional `fg` (`dim`, `red`, `green`, `yellow`, `blue`, `magenta`, `cyan`), `bold`, `inverse`. A blank row is `[]` |

Write: `POST terminals/<pane>/input` `{"text"}` (`control`) → `{"typed": true}`. It leaves the
Mac's scroll position and the command a workspace offered there as they are.

## Status

`GET status`. Topic: `status`. A roll-up for a wrist or a HUD: counts only, no title or name.

| Field | Type | Meaning |
|---|---|---|
| `working` | number | Agents at work, as the status bar counts them: tasks that run, and sessions at work in a terminal. Not those in `background` |
| `in_terminal` | number | Of `working`, those in a terminal, no task's |
| `background` | number | Tasks whose agent's turn is over while a command of its runs (a build, a CI watch) |
| `queued` | number | Tasks waiting for a place (`max_running_tasks`) |
| `needs_you` | number | Tasks and terminal sessions waiting on the user, snoozed ones left out |
| `cards` | number | The cards `GET cards` lists |
| `usage` | object or null | The Mac's load as the status bar holds it; null while none is read |
| `usage.cpu`, `usage.gpu`, `usage.memory` | number or null | Percent used, whole; null: not read |
| `usage.disk` | object or null | The startup disk: `free` (bytes free for important use) and `total` (bytes) |

The topic moves with the counts alone, never the load: read `usage` when it moves, or on a timer.
## Task changes

`GET tasks/<id>/changes` (`read`). Topic: `changes/<task>`, for a task whose list a device read in
the last 10 minutes (a file's read alone watches nothing), read again every 5 s while one waits; it
moves with the list or its commit. At most 4 reads run at once: one more is `503`, to ask again. The files the task's checkout
(its worktree, else the listed checkout of its folder) changed from its base, as the review list
reads them: the commits since the merge base with the pull request's base, else the default
branch. Uncommitted work is not in it. A task with no listed checkout: `404`.

| Field | Type | Meaning |
|---|---|---|
| `task` | number | |
| `base` | string or null | The ref it is read from (`origin/main`, `main`). Null: none git has, and no files |
| `files[]` | | In the review list's reading order: by folder, a test after its code, generated files last |
| `files[].path` | string | From the checkout's top |
| `files[].from` | string | A rename's old path; absent otherwise |
| `files[].kind` | string | `added`, `modified`, `renamed`, `removed` |
| `files[].added`, `files[].removed` | number | Lines; 0 for a binary file |
| `files[].binary` | bool | Git says it differs as bytes: no lines |
| `totals` | | `files`, `added`, `removed` |
| `truncated` | bool | Over 5,000 files: the rest left out |

`GET tasks/<id>/changes/file?path=<percent-encoded path>` (`read`): one file's diff. The path must
be one of the list's, exactly: absolute, `..`, or a file not changed is `404`; a broken escape `400`.
A `+` is a space, as a form encoder writes one: a `+` in a name is `%2B`.

| Field | Type | Meaning |
|---|---|---|
| `task`, `path`, `from`, `kind`, `binary` | | As the list's |
| `hunks[]` | | `skipped` (unchanged lines folded before it), `old_start`, `new_start`, `lines[]` |
| `hunks[].lines[]` | | `kind` (`context`, `add`, `remove`), `old` and `new` (line numbers, null on the side it is not on), `text` |
| `max_lines` | number | 2,000: the most lines given |
| `truncated` | bool | Lines past `max_lines`, or past 10,000 rows, or a diff over 5 MB (then no hunks), left out |

## City, box

`GET tasks/<id>/city`. Topic: `city/<task>`. The code city of the task's checkout, as boxes a device
draws in 3D itself: the Mac's own layout, not a picture. `404` for a task in no listed checkout.
Reading it has the Mac read that checkout while the device follows it (ten minutes from its last
read). Paths are words: given only here.

Followed: at most 8 tasks' cities at once (the oldest read let go), and none with `remote` off. A
followed checkout's files are read again when an agent's file there is lit anew or its call ends,
as a city on show; its change as the Mac's own city reads it (when its bases change). Limits: a
checkout with no file to show stays `ready: false`; a change of over 5,000 files marks only the
first 5,000; the reply is whole, never paged (a checkout of 100,000 files is many megabytes).

| Field | Type | Meaning |
|---|---|---|
| `task` | number | |
| `ready` | bool | Its files are read. False: no boxes yet; `city/<task>` moves when they come |
| `size` | `[w, d]` | The ground, in plan units (`[1.6, 1]`): x across, z into it, y up |
| `boxes[]` | Box | Folders before what is in them |

A box:

| Field | Type | Meaning |
|---|---|---|
| `id` | number | Its place in `boxes`: this reply's own |
| `parent` | number or null | The folder box it stands on; null on the ground. A folder of one child has no box: its child stands in its place |
| `path` | string | From the checkout's top (`src/main.rs`): a box's id for good |
| `folder` | bool | A folder's plinth; else a file's building |
| `rect` | `[x0, z0, x1, z1]` | Its footprint |
| `base`, `height` | number | Where it stands (its folder's top) and how tall it is |
| `kind` | string | A file's: `code`, `test`, `docs`, `config`, `data`. Absent: a folder, or none matched |
| `lit` | bool | An agent is at this file now |
| `change` | string or null | Its change from the checkout's base: `added`, `modified`, `renamed`. A removed file has no box |

## Say

`POST say`, or `POST say?propose=1`. What the user said, with what they looked at; a router on the
Mac (a small model with no tools) decides one thing. It is told the open tasks and, for a device
with `read`, their titles and the newest messages of the looked-at task's conversation (12, the
last 600 characters of each, a pass in them hidden; a reply still streaming left out), all as
untrusted data. Its decision is checked on the Mac before
anything is done; a refused one is `none`. Moves `tasks` and `conversation/<task>` as the write it
does.

A router started for a say takes about 4 s. A say with no tools (a
device without control, or a preview) goes to one process kept between says, the dispatcher's
model with no tools (about 0.5 s a say after the first); a say with tools starts its own, its job
its own session. The kept one remembers the says before it, their
words, titles and conversation rows, which may help it ("the other one", "as I said") and may
steer it, as any of its input may; what it decides is checked the same. It is started again
after 20 says, 10 idle minutes, a failure, or another dispatcher, set of grants or token, and ended
with the listener.

The request, one of:

- JSON: `{"text", "context"?}`.
- A clip: `Content-Type: audio/wav` (as `voice`), the context in the query, URL-encoded:
  `say?task=1&repo=my%20app&note=the+red+one`.

| Field | Type | Meaning |
|---|---|---|
| `text` | string | The words, 4,000 characters at most. A clip's are heard on the Mac |
| `context.task` | number or null | The task the user is looking at |
| `context.pane` | number or null | The pane the user is looking at |
| `context.repo` | string or null | A repository the user is in; one not listed is left out |
| `context.note` | string or null | A free note for the router, cut to 500 characters |

The decision, by `do`:

| `do` | Fields | Meaning |
|---|---|---|
| `message` | `task` (number), `text` (string) | To that task's agent, as `POST tasks/<id>/message`. Needs `answer`. `text` is the user's words, or what they asked the router to pass on |
| `new_task` | `title` (string), `text` (string), `repo` (string or null), `agent` (string or null), `priority` (number 1 to 9, or null), `project` (string or null: one a task already names; only with `read`) | A new task, as `POST tasks` with its line `<title> @<agent> #<project> p<priority>` then `<text>`. Needs `start`. A title with a tag in it (`>web`, `@bob`, `#x`, `p1`) is refused |
| `reply` | `task` (number or null), `text` (string, 400 characters at most) | Words for the user (a summary, what a task waits for): shown or said, nothing done. Needs `read` |
| `snooze` | `task` (number), `minutes` (number, 1 to 10,080) | That task put off, as `POST tasks/<id>/snooze`. Needs `answer` |
| `ask` | `text` (string, 400 characters at most), `tasks` (2 to 5 open tasks' ids) | Which task the words go on with: `show.choices` lists them; a pick says the words again with that task as `context.task`. Nothing done. Needs `read` |
| `none` | `why` (string) | Nothing asked, unsure, or a decision refused (no such task, a repository not listed, an agent not saved, empty or too long, not JSON) |

**Carried out at once** only when the text is the user's own words (case, spacing and a
sentence's punctuation aside; then sent exactly as said): a message to `context.task`, or a new
task whose title (and project, if any) is of their words too; a snooze of `context.task` their words ask for (`snooze`, `later`, `remind`, `postpone`, `put … off`; no `don't`, `not`), for the one length they say (`an hour`, `30 minutes`). Words
the router wrote, and a message to any other task, are a proposal: `did: "none"`, for the device
to show, hold, and send by `show.route`. The router reads titles and the looked-at conversation,
which can steer it: what it wrote is never sent unseen.

The reply:

| Field | Type | Meaning |
|---|---|---|
| `text` | string | The words, so the device keeps them: a pass or the token in them hidden (`[hidden]`), as in every reply; a message is sent as said |
| `did` | string | `message`, `new_task`, `snooze`, `reply`, `ask` or `none`. Absent with `propose` |
| `task` | number or null | The task messaged or made. Absent with `propose` |
| `created` | bool | A new task. Absent with `propose` |
| `decision` | Decision | As above. With `propose`, nothing was done |
| `show` | | What the device shows before it carries a proposal out (below) |

`show`, all a dialog needs:

| Field | Type | Meaning |
|---|---|---|
| `action` | string | `message`, `new_task`, `snooze`, `reply`, `ask`, `none` |
| `task` | number or null | The task acted on, or a reply is about |
| `title` | string or null | That task's title (only with `read`); a new task's |
| `text` | string | The words that go, the reply, or why nothing is done |
| `choices` | array, `ask` alone | Each task it may mean: `task`, `title` (only with `read`) |
| `route`, `body` | string, object, or null | `POST` `body` to `route` to carry it out, as the device's own request; null: nothing to carry out, or the words hold a pass (hidden here: say them looking at the task) |

`403` before anything is heard or routed: the device has neither `answer` nor `start` (with
`propose` too). `503` at once: another `say` is being routed (one at a time; send it again).

`403` the decision needs a grant the device lacks; a route's own refusal as it is carried out
(`404`, `409`, `422`) is that route's status. Both have `decision` and `text` beside `error`. `503`:
the router failed, `text` beside `error`; or it took over 40 s, `error` alone. Nothing done. An error
has no `show` but with a `decision`: the device shows its `error`.

## Changes

A device reads snapshots, then learns which to read again: `GET changes?since=<seq>&wait=<ms>&epoch=<epoch>`
(long poll) or `GET events?since=<seq>&epoch=<epoch>` (WebSocket: after `hello`, a `changes` of the
topics changed after `since` at once, so nothing between the snapshot and the socket is missed).

| Field | Meaning |
|---|---|
| `seq` | Counts every change. Each reply says the `seq` it is true at |
| `epoch` | Made each time the listener starts. Another epoch: read everything again |
| `changed[]` | Topics: `tasks`, `cards`, `status`, `prs`, `agents`, `conversation/<task>`, `workspace/<task>`, `brief/<task>`, `terminal/<pane>`, `changes/<task>`, `city/<task>` |
| `resync` | True: read everything again. On the socket too, in each `changes` |

A topic says that something changed, never what: the device reads that route again.

## Errors

`{"error": "…"}`. `400` bad body (a socket without its key or version 13), `403` a grant the
device lacks (`control`, also for an agent that asks nothing), `404` no such thing or a wrong
token, `405` wrong method, `409` stale, `413`/`431` too large, `415` not `audio/wav`, `422` does
not fit, `426` the socket without `Upgrade: websocket` and `Connection: Upgrade`, `503` the app did
not answer (or another clip is being heard). A socket frame against RFC 6455 (a length not in its
fewest bytes, a close of one byte) closes it with `1002`.
