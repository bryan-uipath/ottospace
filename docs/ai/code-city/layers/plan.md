# Code city layers from `config.ts`

2026-12-30. `pins`, `heat`, `actions` and `forRepo` are built (slices 1 to 3, and 4's first half); the rest is proposed. [Mockup](mockup.html), [the three examples](examples.ts).

Bryan: "it'd be useful for there to be a contribution model for the code city to add layers … ideally, these wouldn't need to be baked in,
but could be contributed via config.ts (which could later evolve into a more robust extension model)".

## The answer

`cityLayer(title, { pins | heat | road })`: a row of the city's layers menu, off until you pick it. The file gives data; Taloplex draws it. The
same idea as [`section`](../../config-ts/section.md), with its names, checks and errors.

```ts
type Repo = { name: string; folder: string };          // the city's checkout, as `workspace.current` gives one

cityLayer(title: string, how: (                        // exactly one of the three
  | { pins: (repo: Repo) => Promise<Pin[]> }
  | { heat: (repo: Repo) => Promise<Heat[]> }
  | { road: (repo: Repo) => Promise<Spot[]> }          // in order
) & {
  actions?: Record<string, (repo: Repo) => unknown>;   // buttons of its own, by title: 2 at most
});

type Spot = {
  path: string;            // from the checkout's top, or a full path inside it
  line?: number;           // from 1: where a click opens the file
  title?: string;          // a few words: "12 errors"
  hover?: string;          // lines, as a row's
};
type Pin = Spot & {
  tone?: "dim" | "error";  // as a row's; none: the accent
  value?: number;          // the larger, the bigger its dot, and named first
  url?: string;            // https alone: a click opens it, not the file
};
type Heat = Omit<Spot, "hover"> & { value: number };    // 0 or more; of one path: added up; its title is what the hover says
```

- **A `pin`, not `beam` or `dot`**: the city picks by the room there is, a dot for each and a name on a beam for the largest, as for a diff. A
  file cannot know the room.
- **One kind a layer, said as it registers**: the menu knows before it runs whether it is a ground (one at a time) or an overlay (any number).
- **`tone`, not a colour**: `Row` has it, amber stays "needs you", and themes work. `title` and `hover` are `Row`'s too; its `open` is a file, so
  a link is `url`.

## The three examples

All can be written with these alone. [examples.ts](examples.ts) ran in the bundled bun (1.4.5) with a stand-in `taloplex`:

| | Data | Tested on | Where it goes |
|---|---|---|---|
| **Sentry**, `pins` | `sentry api` by `shell.cmd`, with your own `sentry auth login`: the 20 most frequent open issues, then each one's latest event for its file and line (the list has neither) | JSON made up in the shape of Sentry's docs, not a real account | The docs: it names your organization |
| **Trace**, `heat` | A `.cpuprofile` or a Chrome trace, chosen by its own button and kept in `store` for that checkout. Each sample counts for the nearest function of this repository in its stack, so a library's time is its callback's | A real Node profile, in a folder with a space in its name; the same in Chrome's shape, beside a second profile with the same node numbers. A 400 ms library loop is its caller's | The docs, until a second person wants it |
| **Tour**, `road` | `review.tour(folder)`, a new read call: below | A stand-in | `config.builtins.ts`: one line, no account |

`review.tour(folder): Promise<Spot[]>` gives the stops of the tour of that checkout's change in the workspace on show, a stop's `file` as `path` and its
`text` as `hover`; none: empty. Several reviews of it may each have a tour: the one you last asked for or stepped through.

## Where a mark lands

- A path is matched exactly. No guess by its end: `src/index.ts` of a library would light yours. Stack and trace paths are cut to the
  checkout by the file, in each example. So is which repository it is of: every city offers every layer, and an example that does not ask
  `name` or `folder` would put one repository's errors on another's.
- A bundled app needs its source map: bun has `SourceMap` (`node:module`). It is not in the examples.
- What is not in the city is counted, never drawn elsewhere: "8 pins · 2 not in this city".
- A pin is on the roof over its file's place, a closed folder's roof if it is in one: clear of the diff's dots, at the foot. It stays as you zoom in,
  where a diff's fades as its building's own light takes over; on an open roof, at its line.
- Pins closer than a dot merge into one, their values added; its hover lists five, and a click on it opens a menu of them, each with its own link or file.
- A stop at a deleted file has no building: counted as not in the city, its number skipped on the road.
- Heat of a function colours its file; the hover names the hottest. Heat on the lines of an open roof can come later.
- At most 500 pins, 20,000 heats, 50 stops; 8 layers; texts cut as a section's. More is refused with why, as `rows` is, and so is a `value` that is negative or no number.

## When it is read

- On the pick, on Refresh, after one of its own actions, and when `config.ts` is reloaded while it is on.
- **By itself, when what it asked Taloplex for changes** (Bryan, 2026-12-30). A run's calls are noted: a layer that asked `review.tour` is read again
  when that tour changes. The rule is the call's, not the Tour's: each later call that can change says when it did, and every layer that
  asked it follows. At most once a second, and only while its city is on show.
- What Taloplex cannot see (Sentry, a file) waits for Refresh. An `every: minutes` can come with the first layer that needs it.
- A pick is for one checkout: Sentry on `web` runs nothing for `api`. It lasts until Taloplex quits, so no start of it asks the network by itself.
- 60 s at most, as a command: you asked, and nothing waits for it. The marks before stay until it answers, or if it fails.
- Each read of a layer and checkout has a number, as a section's: an answer to an older one, to a layer since turned off or a file since reloaded is dropped.

## Its line in the city

Short at rest: a name and a count, `Sentry 8`. Its hover says the rest: "8 pins · 2 not in this city · read at 10:42". Pointed at, its buttons
show: its own `actions`, two at most, then Refresh and ×, which are Taloplex's and on every layer. A failed read turns the count to
`failed`, why on hover.

An action runs as a command does (your press alone, 60 s, the same calls but `open.file`), then its layer is read again in the same run. So Trace's Choose trace… is on its own line, not in the
palette. A client is refused it, as it is a pick.

## A project's own layers

Bryan, 2026-12-31: "it might make sense for us to have project-specific layers. Like in taloplex we'd have a .talopex/config.ts".

A repository may have `.ottospace/config.ts`, beside its `.ottospace/routines` and `.ottospace/apps` (all three move if that folder is renamed). The same API; its
layers are in the menu of that repository's cities alone, under the repository's name. So no `PROJECTS` table: a team's Sentry layer is
committed with its code. Taloplex's own could be heat by `scripts/e2e-for.areas`, or a pin at each test that failed on main.

- **It runs in a box** ([permissions.md](../../permissions.md)): with no yes it reads its own repository and draws from that. What is beyond, as Sentry, is asked line by line and
  kept as the file changes (Bryan, 2027-01-01); a new line asks.
- What runs is the file of the repository's own folder, for its worktrees too: an agent's edit in a worktree runs nothing.
- Its `store` is its own. A title of yours or of Taloplex's is not replaced: each is listed under where it comes from.
- `cityLayer` alone at first; `command` and `section` there are refused, with why, until wanted.
- The kinds stay the same closed set: a project gives data, not drawing code. A look they cannot give is a new kind, for all.

### A part of your own file for one repository

Bryan, 2027-01-01: "i guess we could have a section in our config that is scoped to a particular project". The repository's own file is what its team shares; this is what is yours alone, e.g. for
one you are working on, and it is not committed there.

```ts
forRepo("~/code/web", () => {
  cityLayer("Slow tests", { pins: async ({ folder }) => { /* any command: it is your file */ } });
});
```

- What it registers is there in that repository and its worktrees alone: a layer is in the menu of its cities, and of no other's.
- By the repository's folder on this Mac, not its name, which two can share. A layer for one that is not listed in Repos is in no menu; `config check` names the folder each is for.
- `cityLayer` alone at first. A command or a section in it, later, would show only while that repository's workspace is in front.
- It needs no box and no new yes: it is your `config.ts`, so it comes before the repository's own file.

## Drawing and speed

| Kind | Drawn by |
|---|---|
| `pins` | the look of the change's dots and names. `lod::changes_at` finds, merges and names places for a change's `Status` alone: that part is taken out of it for both, not copied |
| `road` | the arcs' `bow`, `beam` and `arrows` (`city/arcs.rs`) in a loop of its own, roof to roof, and the tour's number. It grows once on `motion::Clock`; at once under Reduce Motion |
| `heat` | the buildings' own colours, where Hot spots puts its two (`Atlas::highlight`), but for files with no commits too. A new ramp, the one `meta-ui.md` has to do: slate, violet, coral, by the square root of the share of the hottest; all slate if that is 0 |

- Over a checkout's change, the files it leaves alone are solid and undimmed under heat: glass, as they are else, would hide it. The changed ones keep their light.
- Heat covers the ground of that checkout's city alone, and is not saved: `city_layer` stays, for the other cities and once heat is off. Picking another ground there
  turns the heat off.
- Layers on together place their names in one pass (`city_labels`), a road's stops first, so none covers another. The mockup does not.
- None asks for a frame at rest. With no layer on, a paint checks one empty list.
- Boxes are found once a plan, as the pull requests' are (`Pulls::boxes`), not each paint.
- Heat must recolour without reading the checkout again, which Hot spots still does ([meta-ui.md](../meta-ui.md), "Performance").
- `scripts/bench`'s spin of 9,500 files must hold with no layer, and gets a run with 500 pins and one with 9,500 heats.

## Trust

- Only the user picks, refreshes or clicks: a client is refused (`city_layers::USERS_ALONE`). `ottospace config check` names layers and runs none.
- The texts are other people's: an error's message is often an attacker's. One line, cut, drawn as data. The state and bug reports have
  counts, kind, built in or not, read or failed: never a title, path, text or link.
- A link is `https:` alone, opened by the click alone; the hover names its host.
- An id from Sentry goes into a shell line, so the example takes digits alone. The docs say so.
- Behind `config_ts`. Whether built-in layers show without it is `section.md`'s open question: one answer for both.

## Slices

Each works alone.

1. **`pins`**: `api.ts`, `taloplex.ts`, `host.ts`, the core (`model/own_layers.rs`; the texts' cutting, a user's in
   a built-in's place, and late answers are `own_sections.rs`'s, shared), the menu's rows, the city's line, the click. → core tests, `prop.rs`
   makers, one e2e test with a made-up layer: off at first, picked, drawn, a miss counted, a failure keeps the marks, a client refused. Sentry in the docs.
2. **`heat`**: a ground, so it takes Hot spots' place. → the bench's heat run. Trace in the docs.
3. **`actions`**, with Trace's Choose trace….
4. **`forRepo`** in your own `config.ts`, as above (built); then **a repository's `.ottospace/config.ts`**, as above: the box, and the menu's heading.
5. **`road`, `review.tour`**, read again as the tour changes, and Tour in `config.builtins.ts`. → `scripts/shot` beside `review-tour-city`.
6. **Streets**, later: the road along the ground, in the GPU picture so that buildings hide it, its route round nested folders. The data stays the same.

## Bryan's choices (2026-12-30)

1. Pins: dots, the largest named.
2. The road: over the roofs, with the arcs there are, for now; streets later (slice 6).
3. A line in the city, shorter than the first mockup's, and worth its place by what it lets you do.
4. The Tour follows its tour by itself, and so will others.

Open: Tour ships and Sentry and Trace are examples in the docs (recommended); `actions` as above.
