# `status`: status bar items from `config.ts`

2026-12-30, changed 2026-12-31. `every`, `on` and the consent are built (#1989), `live` with `mac.load`, parts with `dots`, and the built-in "Mac load", beside the Rust one; `drop` and `run` are not. Against the Rust one it lacks: the network, the heaviest and the busiest's programs in the hover, and going figure by figure in a narrow window (it goes whole, first). Slice 13 of [plan.md](plan.md). Picture: [status.html](status.html), a mockup.

Bryan: "status bar would be another one"; "this could also be used for language server integration, or to replace the CPU/GPU/Mem/Network
monitors potentially".

## The answer

```ts
status("CI", {
  every: "5m",
  item: async () => {
    const line = "gh run list -R me/app -b main -w ci.yml -s completed -L 1 --json conclusion,url";
    const [run] = JSON.parse((await shell.cmd(line)).out);
    if (!run) return null;
    const ok = run.conclusion === "success";
    return { text: ok ? "main ok" : "main red", icon: ok ? "check" : "x", tone: ok ? undefined : "error", open: run.url };
  },
});
```

- **Two kinds of item.** `every`: read on a timer, one short run of bun each (CI, on call, spend). `live`, with `on`: called each time
  something Taloplex watches changes (the Mac's load, each 2 s at most; later the language server), in one process that stays up.
- **The load can be such an item**, as often as today's. Its figures stay sampled in Rust; what is shown of them is the file's.
- **No example ships turned on**: an item nobody asked for would run `gh` for everyone and fill the bar. The CI item goes in
  `docs/reference.md`, and the agents' guide names `status`, so "show me main's CI" is one ask.

## The API

```ts
status(title: string, options: {
  every?: string;            // "30s", "5m", "2h": 10 seconds at least, a day at most
  id?: string;               // what it is known by; its title if left out
  on?: ("workspace" | "mac.load")[];   // when one changes too; `item` is given each: `{ workspace, load }`
  live?: true;               // in the process that stays: needs `on`, and `mac.load` needs it
  item: (now) => Item | null | Promise<Item | null>;   // null: nothing to show
  chars?: number;            // its place's width, in digits as drawn: 12 if left out, 4 to 24; a live one to 90
  run?: (item) => unknown;   // a click, as a command runs, given the item that was on show
});

type Item = {
  text: string | { text: string; tone?: Tone; dots?: number[]; drop?: number }[];
                             // one line, cut to `chars`. Parts: a tone each, a dot between; `dots`, shares of 100, drawn by how high;
                             // `drop`: in a narrow window the highest goes first, those of one number together; none: with the item
  icon?: "check" | "x" | "warning" | "clock" | "robot" | "web";
  tone?: "dim" | "warning" | "error";   // none: the bar's own grey
  hover?: string;            // lines
  open?: string;             // a click opens it: an `https:` page, or a file by its full path
};
```

- **`run` is beside `item`, not in what it gives** (a change from the task's sketch): the process that made the item has ended by the click,
  so a function in it is gone. `run` starts bun again and may take 60 s, as a command. With both, `open` wins.
- `open` is a row's `open`, which gains `https:` pages too, so the word means one thing.
- `text`, `hover`, `tone` and errors are as `section`'s. `tone` gains `warning`, for rows too.
- An `every` item may ask what `rows` may: `shell.cmd`, `store`, `windows.list`, not `open.file`.

## The timer, for `every`

**A run per tick, not a process that stays up.** Measured here (bundled bun 1.4.5, 30 runs, a Mac at a load of 57):

| | A run per tick | A process that stays |
|---|---|---|
| Cost | 29 ms of CPU, 36 ms to answer (209 at most) | 20 MB resident, no CPU at rest |
| Every 5 minutes | 0.01 % of a core | |
| Every 10 seconds | 0.3 % of a core | |
| Every 2 seconds | 1.5 % of a core: too much for a figure | 0.07 % (below) |
| A hang, a leak, a reload | ends with the run | ours to find and restart |
| The file's top level | only registers, as today | keeps state: a second set of rules |

What `item` itself starts (`gh`, `curl`) costs the same either way.

**In the core** (`Model::item_next`). As built, "due" is one line, `every` after the last read's end, so no type of its own; `section`
keeps its own (`own_due`).

| Rule | |
|---|---|
| Next run | `every` after the last one ended, so none overlaps; `on: ["workspace"]`: as you switch, the old text dimmed until then |
| At once | one at a time, the longest due first; a section you open does not wait for them |
| Time limit | 15 s: these ask the network. A section's stays 5 s |
| Bar not on show (window covered whole, minimised or on another Space; Zen), or screen locked | none; those due run when it shows again |
| Sleep | none; on waking, 10 s later, for the network to be back |
| On battery | each at most every 5 minutes, but at once as you switch workspace (with `on`) or save the file: you did that |
| Not drawn, for want of room | not run |
| `config.ts` off, or its text changed | none; a late answer is dropped |

`window::visible` and the power source are read already; the lock and waking are new to the shell.

## Live items, for `live`

The load changes each 2 s: a run per tick is too slow and too dear for it. So live items share **one bun that stays up**, and only a file
that has one starts it.

- Taloplex sends a line as the value changes, the item answers with a line. Measured (bun 1.4.5, 20 updates, one per 2 s): 0.2 ms to
  answer, 2.8 at most; 1.5 ms of CPU each, 0.07 % of a core; 25 MB resident, for a bare item; in the trial 80 to 95 ([live.md](live.md)).
- Nothing is sent while no value changes: the values given, not today's rounded texts, which would leave an item stale. The last one is sent again as the process starts.
- Its argument has a name for each source (`{ load }`), so a second one breaks no file.
- It ends with the bar not on show, the screen locked and quitting, and starts again as the bar shows.
- It is shared by all that is live, built in or yours, and a function that freezes is stopped and says where: [live.md](live.md).
- The file's top level still only registers. `item` should keep nothing between two calls: a restart loses it.
- On battery it goes on, as the load does today.

## Where they stand

At the left of the right-hand group, before the load. Only the empty middle is on their left, so a change in one moves nothing.

- **A place's width is `chars`, from the first frame**: before the first answer, with short text, and with `null`. So its own change never shifts
  anything. (The load and the meeting, on its right, are as wide as their text: they move items, until the load is an item too.) The price is some empty space, which a smaller `chars` takes back.
- **Four at most**, live or not. A fifth is left out, and `ottospace config check` says so.
- **In a narrow window** the order is: ☕'s time left, the load's dots, network, the load, **then items, whole, the last in the file first**,
  then the limits' bars and the rest as today. You asked for an item; the load is there by default.
- Keys: a sneak label, as every control has.

## It shows; it does not interrupt

No notice, sound, badge, count or motion. A new text replaces the old at once. `warning` is the theme's amber, the same as `needs you`, as on the load
today; the words and the dot tell them apart, and an item is never counted among what needs you. An item's text is never read to an agent.

## When one fails

- **Any item's hover ends with its age**: `Read at 12:05`. One three times `every` old is dimmed (on battery, more).
- It keeps its last text, dimmed and with no tone, as an old red may be wrong by now. With no text yet it says its title.
- The hover's first line says why and since when: `Not read since 12:05: \`gh run list…\` ended with 1`.
- Tried again at its next tick, or change. Never a card. A file that does not load keeps the card it has today.
- A `run` that fails has a command's card: you pressed it.

## Trust

Turning `config.ts` on today mostly means "runs when I press". A section already reads while open; an item runs with nothing pressed. So
the question gains a line, for every file, as it is asked before the file has run:

> Status bar items also run by themselves, on a timer or all the time, while the bar is on show.

- **A yes names the items it lets run** (as built: their ids, `config-on/items.json`). One given before items, or an item a later save adds,
  runs none of them: its title waits dimmed in its place, and your click there asks "Let these run by themselves?". Commands go on. The hash
  is not enough: a file written ahead of an update (`taloplex.status?.(…)`) is on already, and would start by itself.
- Only the timer, a change of what it watches, or the user's click runs one; a client's click is refused. A click opens an `https:` page or, in the viewer, a file by its full path: no other scheme.
- The state has, for each: `every`, read, failed, drawn, its rect. Never its title, text, hover or address, nor in a bug report.
  On disk: the ids let run, nothing an item said.

## The load, as an item

```ts
status("Mac load", { on: ["mac.load"], live: true, chars: 48, item: ({ load: { cpu, cores, gpu, memory, busiest } }) => ({
  text: [
    { text: `CPU ${cpu}%`, drop: 1, tone: cpu >= 95 ? "error" : cpu >= 85 ? "warning" : undefined, dots: cores },
    { text: `GPU ${gpu}%`, drop: 1 },
    { text: `Mem ${memory}%`, drop: 1 },
  ],
  hover: busiest.map((task) => `${task.name} ${task.cpu}%`).join("\n"),
}) });
```

- `mac.load` gives what the sampler has: CPU, each core, GPU, memory, disk, network, and the tasks using the most. Each 2 s.
- **The sampler stays in Rust**: call mode, full speed and the power source use its thread, and `shell.cmd("top")` took 1.3 s of CPU a reading here.
- An item of this title takes the built-in's place, as a command or section of a built-in's title does. Its room in a narrow window is the load's.
- **Then the built-in itself, rebuilt on it in `config.builtins.ts`**, as Skills is for `section`: the test that the API is enough. Shown side by
  side; the Rust drawing goes only once it is as good: in a narrow window the dots, then the network, then the rest; the hover, of up to 14 lines (a row's is cut at 12). That is about
  80 to 95 MB of memory for everyone, once, for all that is live after it ([plan.md](plan.md), the goal).

## Language servers

Two things, read both ways:

1. **What a server is at** (`TypeScript: starting…`, its count of errors). It changes as you type, so it is live: `on: ["language.status"]`, once
   the load has proved the way, with calls for what a click does today (start it, the next problem). Until then it stays as it is. An extension's status bar item (24 of the 56 in
   [language-support](../language-support/plan.md) name `createStatusBarItem`) could feed the same item later.
2. **Adding a server for another language.** This fits `config.ts` well, but is not a status item: the file gives data, and Taloplex starts the
   server and keeps it up, as `ottospace-lsp` does TypeScript's. Its place in the bar comes with it. A note of its own; roughly:

```ts
language("Python", { files: ["*.py"], start: ["basedpyright-langserver", "--stdio"] });
```

## Steps

In [foundation.md](foundation.md): `status` with `every` is its step 2, the load as a live item its step 3, `run` its step 5. Each has core tests, `prop.rs`
makers, an e2e test with a made-up item, and pictures of wide, narrow and failed; the first also battery, hidden, Zen, waking, no overlap, and an old yes
that runs no item.

## Open

**Language servers by `config.ts`: a note of its own next?** Recommended: yes, but not soon: it is no step towards the goal.
