# Factories

A factory is a file that connects routines, agents, queues and gates: a routine finds work, each finding
is an item, and the item goes from station to station until a pull request lands or it comes to the user.

Built (`factories` flag): files are read, checked, listed and drawn as a city. **Nothing runs.** Next: a kept backlog,
then arming and runs, each a pull request of its own.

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
    on: { approve: land, changes: fix }
    rounds: 2              # then it goes to the user

  land:
    gate: ready-to-land    # the lander merges
    release: ask
```

## What is refused

All of a file's problems are said at once, each with its station.

- A `*`, in a comment too: a YAML alias could make gigabytes of a small file from a clone.
- Over 100 `[` and `{`: how long deep nesting takes to parse grows with its square.
- A key it does not know: never ignored, so a typo is no silent default.
- A station that is not exactly one of `routine`, `queue`, `agent`, `gate`; an agent without exactly one of `to`, `on`.
- A name that is not there: a station, a routine, a saved agent, an agent with no runner.
- A station nothing leads to. A queue is a start: the user can add items by hand.
- A loop no station of which has `rounds`.
- A worktree an item can get to before the station that makes it.
- `trust: external` that can reach an agent that writes without a queue with `release: ask` before it.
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
| City: its picture, names, cards | `ottospace/src/factory_floor.rs` |

## City

A factory's file is shown as a city in its viewer. The stations on the longest way from a routine stand in front, left to
right; the others behind. A way back (`changes: fix`) runs behind the row. It is drawn by the code city's renderer
(`boxes_gpu`), and its repository's own code city, the same plan and boxes, stands where the gate's belt ends. A station
clicked opens its card, and the file's text at its lines at the right.

## Work in the city

`factory_work.rs` says what work a city shows (`Work`: items on belts, what each station holds, which run); the shell only
draws it. Two sources:

- **Now** (`Work::now`): a routine that runs lights its station. Nothing else runs yet, so nothing else is drawn.
- **Demo** (`Demo`): made-up work through the file's own stations, belts and `runs_at_once`, the same each time, on the
  shared clock (`Anim::FactoryDemo`). Labelled as made up. Runs will replace it as the source, not the drawing.

A pile is a floor for each item, so the tallest station is the bottleneck. Amber only where the user is waited for (a queue or
gate with `release: ask`): a tall slate tower is a slow station, a tall amber one is the user's to answer.
