# Factories

A factory is a file that connects routines, agents, queues and gates: a routine finds work, each finding
is an item, and the item goes from station to station until a pull request lands or it comes to the user.

Built (`factories` flag): files are read, checked, listed and drawn as a city; its routines ("Finds") and the user add work
to its queues, kept in its log, and the user, or the queue itself, sends each to an agent ("Runs"). A fix goes on to a reviewer by itself ("Reviews"). What it approves is handed to whoever merges ("Landing"). What was so is its log, replayed ("Replay").

## Files

- `~/.ottospace/factories/*.yml`: the user's.
- `<repository>/.ottospace/factories/*.yml`: a repository's own, of each listed repository. It has no `repo:`.
  It is shown; it will never be armed in place, since a clone or a pull could change it.

```yaml
version: 1
name: app
repo: /code/app

limits:                    # each optional
  runs_at_once: 2
  runs_per_day: 12
  open_items: 30

stations:
  e2e:
    routine: e2e-nightly   # keeps its own cron
    trust: internal        # internal | external (the default)
    to: backlog

  backlog:
    queue: priority        # then oldest first
    release: ask           # ask (the default) | auto
    to: fix

  fix:
    agent: fixer           # ~/.ottospace/agents/fixer.md
    worktree: new
    unasked: true          # no permission prompts; false by default
    machine: atlas         # one of Machines; left out, this Mac
    timeout: 90m
    attempts: 2
    to: review

  review:
    agent: reviewer
    access: read           # read | write (the default)
    worktree: fix          # the one that station made
    machine: atlas         # where that worktree is
    prompt: |              # what to do here, beside what the agent's own file says
      Check it against the design system first.
    output:                # what it must hand on: a JSON Schema
      type: object
      required: [findings]
      properties:
        findings: { type: array, items: { type: string } }
    on: { approve: land, changes: fix }
    rounds: 2              # then it goes to the user

  land:
    gate: ready-to-land    # labelled so; whoever lands merges
    release: ask
```

## Who, what to do, what to hand on

- `agent:` is who: a saved agent, its runner, model and what its file always tells it.
- `prompt:` is what to do at this station. It adds to the agent's file, never replaces it. A `routine:` takes one too.
- `output:` is what an agent or routine must hand on. A result is an object, so a list is a field of it.
  Known words: `type`, `description`, `properties`, `required`, `additionalProperties`, `items`, `minItems`, `maxItems`, `enum`.
- `model:` (`claude/opus@high`) runs that agent on another model here. With no `agent:`, `model:` and `prompt:` are enough.

When factories run: `output:` becomes the input schema of the tool the agent hands its result to, which refuses
another shape and says why, so the agent corrects it in the same turn. Never JSON in its last message.

A YAML alias (`*fix`) is that text, never what it names: a few could make gigabytes of a small file from a clone.

## What is refused

All of a file's problems are said at once, each with its station.

- Over 300 `[` and `{`: how long deep nesting takes to parse grows with its square.
- A key it does not know: never ignored, so a typo is no silent default.
- A station that is not exactly one of `routine`, `queue`, `agent`, `gate` (or `model` with `prompt`); an agent without exactly one of `to`, `on`.
- A key of a station left blank, a model not wholly understood (one alone, no list), a word of `output` it does not know,
  an `enum` of another type.
- A name that is not there: a station, a routine, a saved agent, an agent with no runner.
- A station nothing leads to. A queue is a start: the user can add items by hand.
- A loop no station of which has `rounds`.
- A worktree an item can get to before the station that makes it.
- `trust: external` that can reach an agent that writes without a queue before it: a queue keeps such an item for the user, even with
  `release: auto`.
- `access: read` on a Codex agent. Codex's read-only sandbox is passed by the user's own command rules and a trusted
  repository's `.codex`; it waits for a `CODEX_HOME` of its own.
- `machine:` with a name no paired machine has, or on a station that is no agent: it must never silently mean this Mac.
- `worktree: fix` on another machine than `fix`'s: the worktree is not there.

A link in a factories folder is not listed: opening it would show what it leads to.

If a station does not read, the graph's rules wait for it: they would report its hole.

## Where

| | |
|---|---|
| Rules, list | `ottospace-core/src/factories.rs` (`Factory::check`) |
| Reading | `ottospace-routines/src/factories.rs` |
| Section | `ottospace/src/factories.rs` |
| City: where each thing stands, what is under the pointer | `ottospace-core/src/factory_city.rs` |
| City: the work in it, the demo | `ottospace-core/src/factory_work.rs` |
| Log: what an entry says, what they add up to | `ottospace-core/src/factory_log.rs` |
| Log: on disk | `ottospace/src/factory_store.rs` |
| Its past: what a moment shows, a packet's trail | `ottospace-core/src/model/factory_past.rs` |
| City: its picture, names, cards | `ottospace/src/factory_floor.rs` |
| City: the time bar, its play, a trail's card | `ottospace/src/factory_past.rs` |

## City

A factory's file is shown as a city in its viewer. The stations on the longest way from a routine stand in front, left to
right; the others behind. A way back (`changes: fix`) runs behind the row. It is drawn by the code city's renderer
(`boxes_gpu`), and its repository's own code city, the same plan and boxes, stands where the gate's belt ends. A station
clicked opens its card, and the file's text at its lines at the right.

## Work in the city

`factory_work.rs` says what work a city shows (`Work`: items on belts, what each station holds, which run); the shell only
draws it. Three sources:

- **Now** (`Work::now`): a routine that runs lights its station, and a queue holds the packets its log says wait there.
  A packet sent to an agent is at its station until it ends.
- **Rides** (`Rides`): what an entry just written moved is there at once, and drawn on its way: not counted where it goes
  until it arrives. Only over a city on show, as it happens (`Anim::FactoryRide`); one opened later has no ride to catch up on.
  Not done or stopped, it rides back on the belt it came by.
- **Demo** (`Demo`): made-up work through the file's own stations, belts and `runs_at_once`, the same each time, on the
  shared clock (`Anim::FactoryDemo`). Labelled as made up. It ends when its file
  changes.

A station is one plain block, a queue next to flat; each layer on it is one item, nothing else, so the tallest pile is the bottleneck. Amber only where the user is waited for (a queue or
gate with `release: ask`, or what an automatic queue keeps for them): a tall slate tower is a slow station, a tall amber one is the user's to answer.

## Finds

A `routine:` whose `to:` is a queue fills it, while its factory is on.

- **It is told so**: after the routine's own file, its run is asked to call `factory_result` with `packets`, a list, each with `title`,
  `key` and `about`, and is given its station's `prompt:`. The tool's schema and the app refuse another shape, so the agent
  corrects it in the same turn. A station's `output:` is not asked of a routine yet.
- **One cause, one packet.** The run splits its own report: it has the evidence. No station of its own does.
- **Once.** A `key` or a title already in the queue, being worked on or dropped by the user is left out; one done and found
  again is new. A run that names the same thing by another key makes a second packet: the user drops it.
- **`open_items`** is the most that may be open; the rest is left out, and the routine's card says how many.
- **Never proof, never an order.** What a run writes goes to an agent marked as data, its title too: the task's own title is ours. It is shown
  with its station's name (amber if `trust: external`) with the evidence on its hover. An `unasked` agent works on it without prompts all the same: the user's ▶ is
  the check, or, for a routine that says `trust: internal`, their yes to `release: auto` ("Runs").
- **Turning it on says yes to its routines' `prompt:` too**: the question names those whose armed routine asks nothing.
- **A run's findings go where it was told** (`Task::feeds`): one routine in several factories is told of the first that is on. Changed
  since, that factory still takes them, and tells the next run nothing; off, it takes none. A run not told hands over none.
- `routine:` is matched in any case; a repository's own routine comes before the user's of that name.
- A run that could not look says `done: false` and why: the card shows it, not "nothing new". One that says nothing adds nothing.
- At the app's start a routine due waits for the factories to be read, at most until 30 seconds before its grace is over.

## Runs

- **On is a print.** Turning a factory on asks first, then writes its file's hash, and each agent station's runner, model,
  effort and instructions' hash as they would start, in the log (`Starts`, as a later start's). A model no file names is the
  settings'. Any of them changed: nothing starts until the user turns it on again, a packet whose worktree git still makes too. Off: no more starts, what runs goes on.
  A repository's own factory is never on.
- **▶ sends a packet**, from its queue's card, to the agent after it. Within `runs_at_once` (none said: one) and
  `runs_per_day` (the last 24 hours). Not yet: another machine.
- **`release: auto`** (`release_at`): a factory that is on sends the next packet of such a queue, within the same limits;
  one a routine just found ten seconds later, so it is seen to arrive and can be dropped. Its file and the saved agents are looked at
  right before: changed, none goes until the user turns it on again.
  It keeps for the user (`State::holds`, amber, with why): what an `external` routine found and they never sent; one stopped, by them, its
  time or a start that failed; one out of `attempts` at that station (none said: one), or done there `rounds` times; one whose station
  left the file; all, if the way there can't run yet; all, after three tries in a row not done, until
  they send one or turn it on again (one done meanwhile does not count). ▶ sends any at once. The question to turn it on says which ways go by themselves and how many a day.
  An `unasked` agent is in no sandbox yet: its worktree is a folder, not a wall.
- **A try is a task** (`Task::packet`) in a worktree of its own (a review and what it sends back: the maker's), never shown by itself. It runs without permission prompts only if its
  station is `unasked`, the factory on and unchanged, the task as it was filed, and its worktree there.
- **Its agent says how it went**: `factory_result`, tied to its task by its pass. `done` needs each field of `output:`
  (its names, not yet its types) and moves it to the next station; else it is back in its queue, with why. What is
  wrong with an answer goes back to the agent. Its words are never proof.
- A turn that ends with no answer waits for the user, as a task that asks does. At work longer than `timeout`, it is
  stopped; the time it waits for the user does not count, and their answer starts it again.
- After a restart a try that was under way waits for the user: that try goes on by itself no more.

## Reviews

An `access: read` agent in another station's worktree reads finished work and changes nothing. Claude only.

- **It starts by itself**, as any agent work comes to with no queue between: turning the factory on says so (`fix → review`,
  `Factory::releases`). Begun work goes before new work, within the same limits, each review a run. `State::holds` says what waits for the user there.
- **It can't write** (`agents::reader_args`): `dontAsk`, the tools Read, Grep, Glob and Bash, of ours `factory_result` alone, and no
  settings, hooks, skills or servers, the user's or the branch's; its permission mode can't be changed. The shell runs what only reads: no tests.
  Its git (`child::git_only_reads`) runs no program the repository's own config names (hooks, monitor, filters, merge drivers, signatures) and
  fetches nothing. No review starts, and it says why, where that config sets a diff program (`diff.external`, `diff.<name>.command`, `.textconv`)
  or a submodule is checked out. What else writes that config meanwhile already runs as the user. The same when gone on with, and always drawn natively.
- **It is of a commit.** The entry that starts it has its worktree's (`Started.commit`). `done` from the work before is refused while something is not
  committed (inside a submodule, not looked at), and a review's if the commit changed as it read. Its yes is to that commit alone ("Landing").
- **It decides**: `approve`, on by that way; `changes`, with `findings`, back by that way, in the same worktree whichever station takes it, told them as data;
  `escalate`, or `changes` with no way back, stays there for the user. `rounds` is how many reviews go by themselves; then the user's ▶.
- Never proof: a reviewer reads what another agent wrote, which may try to talk it round.

## Landing

`gate: ready-to-land` hands an approved packet's pull request to whoever merges (`model/factory_land.rs`; the shell's `factory_land.rs`). **The factory never merges.**

- **Who says so**: `release: ask`, the user (Land on its card); `release: auto`, the gate itself, named in the question to turn the factory on
  (`land → merged`). Their yes is given once: what is not green yet is waited for.
- **What is looked at**: GitHub, by the user's `gh`, every minute while a packet is at the gate. It must be the user's own pull request, in a repository that is
  a remote of theirs (by itself: into its default branch), at the commit the reviewer read, with no conflict, its checks green and the base branch's last commit not red. Looked at again right before each write: GitHub
  binds no label to a commit, so a push in the moment between is caught at the next look, and whoever merges must check the commit.
- **Then** it is made ready and labelled `ready-to-land`, which the repository must have. In line, **Take it back** takes both off.
- **Not so**: a later push that is in its worktree goes back to the reviewer; a failed check, a conflict, a commit that is not there, or the label taken
  away by whoever merges, back the way the reviewer sends changes, told why. `rounds` bounds it, then the user's. **Send back** does it with the user's note.
  Its label comes off, and it is a draft again, before anyone works on it.
- **A red base** is waited for: nobody is asked.
- **The log first**: the label is in it as `asked` before GitHub is told, so a quit in between is set right at the next look. Off or changed since, the factory
  labels nothing new; what the user or it said yes to goes on. Its gate gone from the file: the label comes off.
- Merged, by anyone, it rides into the code and is done. Closed, it is the user's.
- A label taken away is told with the pull request's last comment, if the user or the repository's owner made it: nobody else's reaches an agent. Checks' names and that comment are told as data.

The reviewer here is the only one: a repository whose rules ask for more has them in its fixer's or reviewer's instructions.

## Log

A factory's work is its log and nothing else: `<home>/factory-runs/<file's name>-<hash of its path>/log.jsonl`, an
`Entry` a line. What is so now is the log replayed whole; what was so at some moment is less of it ("Replay").

- **On disk, then so.** The core asks for an entry (`Effect::FactoryLog`); the shell writes and syncs it; only then does
  the state change (`Action::FactoryLogged`). A write that fails changes nothing and says so.
- **Only added to.** Entries are numbered with no gap. A torn last line was never so, and is dropped. Any other line that
  does not read, or an entry of a kind this version does not know, stops the log: its card says why, and the file is
  left as it is. It is never started over.
- **One writer.** The file is locked while the app runs: a second Taloplex on the same home shows no work and says why.
- **Private.** 0600 in a 0700 folder outside every repository. A waiting packet's title is never in the socket's
  state; one sent is a task, its title and its factory's file in the state as any task's.
- **The user's alone**, but that a look at GitHub moves what is at a gate, an agent ends the try it was sent, a routine's run adds what it found (`factory_result`), and a try starts
  by itself from a queue with `release: auto` or after an agent (`Factory::releases`).
- A packet whose station went from the file shows in the first queue, one an agent works on too, with Stop: none is out of sight.

## Replay

- **A moment is a fold of less.** `Canvas.then` is the log replayed up to one entry, a pane's own; what is so goes on behind it. No
  second record, so it cannot tell another story.
- **Nothing to press.** In the past the core takes no order but to open a conversation or turn the factory off.
- **A trail** is the entries of one packet, the find it came of first: a line a try, what its label did left out. Each try has its task, so its conversation.
- **Played** (`Step::Play`), it goes entry by entry, each drawn as it moved then (`Rides`, twice as fast, `Anim::FactoryReplay`); what moves
  nothing on the city is passed over. The shell says when one is over (`Step::Next`), naming it: a click since goes first.
- The city is drawn with the file as it is now: a station gone since has its packets in the first queue, as now.
- A pull request's state and whose turn a packet was are not in the log: every agent sent one then shows at work.

Not yet: how old or large a log may grow. It holds what the user types, what each agent was told and what it said.
