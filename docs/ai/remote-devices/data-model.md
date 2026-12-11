# Remote devices: the data model (2026-12-11)

What a device reads and writes over the dev transport ([plan.md](plan.md), "Dev transport"), one
entity at a time. plan.md has the decisions and the JSON examples; this is the reference. A route
that adds an entity adds its section here, in the same pull request.

## How entities fit

```
Machine ── grants
Task ─┬─ Card            (0 or 1: the question it waits on; id is the task's)
      ├─ Conversation    (1: entries, draft, queued messages)
      └─ Workspace ── Pane ── Tab ── Screen   (a terminal tab's)
Repository               (a name only: what a new task's `repo` takes)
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
| `grants.answer` | bool | Answer a card; message a task's agent |
| `grants.start` | bool | Start a task |
| `grants.control` | bool | Type into a task's terminal. Off unless `remote.control` is set |

## Task

`GET tasks` → `tasks` (the inbox's rows, in its order) and `repos`. Topic: `tasks`.

| Field | Type | Meaning |
|---|---|---|
| `id` | number | |
| `title` | string | |
| `group` | string | The inbox's group it is listed under: `needs_you`, `running`, `captured`, `on_hold`, `done` |
| `state` | string | Its own state: `captured`, `triaged`, `running`, `needs_you`, `review`, `stale`, `parked`, `done` |
| `priority` | number | |
| `project` | string or null | |
| `repo` | string or null | A repository's name |
| `agent` | string or null | Its `@agent` tag, as typed |
| `runner` | string or null | `claude`, `codex`: who runs or would run it |
| `doing` | string or null | What its agent does now: the call it waits on, `Working`, or null while no turn runs |
| `card` | number or null | The ticket of the card it waits on |

Writes:

- `POST tasks` `{"text", "repo"?}` (`start`) → `{"task"}`. As the new-task box's ↵.
- `POST tasks/<id>/message` `{"text"}` (`answer`) → `{"sent": true}`. As its composer's ↵: sent
  now if the agent is idle, else queued. To an agent that asks nothing (`bypassPermissions`, or
  an armed routine's run that asks for it), `control` too: else `403`. A message queued without
  `control` is never sent by itself to an agent that has come to ask nothing: the queue waits
  for the user's ↵ (`held`).
- `POST voice[?task=<id>]`, a WAV clip (`answer` or `start`) → `{"text", "task", "created"}`. Heard
  on the Mac, then one of the two above. A `task` that is not one id (`?task`, `?task=x`, two of
  them) is `400`, never a new task. One clip is heard at a time: another meanwhile is `503` at once.
- `POST say[?propose=1]`, words or a clip with context → `{"text", "did", "task", "created",
  "decision"}`. A router on the Mac decides which of the first two, or nothing (see Say).

## Repository

`GET tasks` → `repos`: the names of the listed repositories, nothing else. Moves the `tasks` topic.

## Card

`GET cards` → `cards`, in ⌘J's order. Topic: `cards`. A card is one ask of one task's agent; it is
named by its task, and its `ticket` says which ask.

| Field | Type | Meaning |
|---|---|---|
| `task` | number | Its task, and the card's id in paths |
| `ticket` | number | Which ask of its agent's run this is |
| `run` | number | Which run of its agent asked it: a restarted agent counts its tickets again. An answer names both |
| `title` | string | Its task's title |
| `since` | number | When it started waiting |
| `questions[]` | | `header`, `question`, `multi` (several options may be picked), `options[]`: `label`, `description` |

Write: `POST cards/<task>/answer` `{"ticket", "run", "answers": [[0], [1, 2]]}` (`answer`) →
`{"answered": true}`: each question's picked options, by index. `400` without `run`; `409` if the
ticket and run are no longer the task's ask; `422` if the answers do not fit. An answer to the card
on show in Decisions leaves it on show until the person's next step.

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
| `tools` | `title`, `calls`, `running`, `failed`: a run of calls as one row |
| `note` | `text` |
| `notice` | `notice` |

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

## Say

`POST say`, or `POST say?propose=1`. What the user said, with what they looked at; a router on the
Mac (a small model with no tools) decides one thing. Its decision is checked on the Mac before
anything is done; a refused one is `none`. Moves `tasks` and `conversation/<task>` as the write it
does.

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
| `message` | `task` (number), `text` (string) | To that task's agent, as `POST tasks/<id>/message`. Needs `answer`. `text` is the user's words, never the router's. Applied only when `task` is `context.task`; any other is a proposal (`did: "none"`) for the device to confirm |
| `new_task` | `title` (string), `text` (string), `repo` (string or null), `agent` (string or null), `priority` (number 1 to 9, or null) | A new task, as `POST tasks` with its line `<title> @<agent> p<priority>` then `<text>`. Needs `start` |
| `none` | `why` (string) | Nothing asked, unsure, or a decision refused (no such task, a repository not listed, an agent not saved, empty or too long, not JSON) |

The reply:

| Field | Type | Meaning |
|---|---|---|
| `text` | string | The words, so the device keeps them |
| `did` | string | `message`, `new_task` or `none`. Absent with `propose` |
| `task` | number or null | The task messaged or made. Absent with `propose` |
| `created` | bool | A new task. Absent with `propose` |
| `decision` | Decision | As above. With `propose`, nothing was done: the device may send it with those routes |

`403` before anything is heard or routed: the device has neither `answer` nor `start` (with
`propose` too). `503` at once: another `say` is being routed (one at a time; send it again).

`403` the decision needs a grant the device lacks; a route's own refusal as it is carried out
(`404`, `409`, `422`) is that route's status. Both have `decision` and `text` beside `error`. `503`:
the router failed or took over 40 s, `text` beside `error`; nothing done.

## Changes

A device reads snapshots, then learns which to read again: `GET changes?since=<seq>&wait=<ms>&epoch=<epoch>`
(long poll) or `GET events?since=<seq>&epoch=<epoch>` (WebSocket: after `hello`, a `changes` of the
topics changed after `since` at once, so nothing between the snapshot and the socket is missed).

| Field | Meaning |
|---|---|
| `seq` | Counts every change. Each reply says the `seq` it is true at |
| `epoch` | Made each time the listener starts. Another epoch: read everything again |
| `changed[]` | Topics: `tasks`, `cards`, `conversation/<task>`, `workspace/<task>`, `terminal/<pane>` |
| `resync` | True: read everything again. On the socket too, in each `changes` |

A topic says that something changed, never what: the device reads that route again.

## Errors

`{"error": "…"}`. `400` bad body (a socket without its key or version 13), `403` a grant the
device lacks (`control`, also for an agent that asks nothing), `404` no such thing or a wrong
token, `405` wrong method, `409` stale, `413`/`431` too large, `415` not `audio/wav`, `422` does
not fit, `426` the socket without `Upgrade: websocket` and `Connection: Upgrade`, `503` the app did
not answer (or another clip is being heard). A socket frame against RFC 6455 (a length not in its
fewest bytes, a close of one byte) closes it with `1002`.
