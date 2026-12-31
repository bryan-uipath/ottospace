# Code city layers from `config.ts`

2026-12-30. Proposed: nothing here is built. [Mockup](mockup.html) (its buttons are the questions below), [the three examples](examples.ts).

Bryan: "it'd be useful for there to be a contribution model for the code city to add layers … ideally, these wouldn't need to be baked in,
but could be contributed via config.ts (which could later evolve into a more robust extension model)".

## The answer

`cityLayer(title, { pins | heat | road })`: a row of the city's layers menu, off until you pick it. The file gives data; Taloplex draws it. The
same idea as [`section`](../../config-ts/section.md), with its names, checks and errors.

```ts
type Repo = { name: string; folder: string };          // the city's checkout, as `workspace.current` gives one

cityLayer(title: string, how:                          // exactly one of the three
  | { pins: (repo: Repo) => Promise<Pin[]> }
  | { heat: (repo: Repo) => Promise<Heat[]> }
  | { road: (repo: Repo) => Promise<Stop[]> });

type Spot = {
  path: string;            // from the checkout's top, or a full path inside it
  line?: number;           // from 1: where a click opens the file
  title?: string;          // a few words: "12 errors"
  hover?: string;          // lines, as a row's
};
type Pin = Spot & {
  tone?: "dim" | "error";  // as a row's; none: the accent
  weight?: number;         // the larger, the bigger its dot, and named first
  url?: string;            // https alone: a click opens it, not the file
};
type Heat = Spot & { value: number };   // of one path: added up
type Stop = Spot;                       // in order
```

| Changed from the task's sketch | Why |
|---|---|
| No `beam` or `dot`: a `pin` | The city already picks by the room there is: a dot, and a name on a beam for the largest (`change_pins`). A file cannot know the room |
| One kind a layer, named as it registers, not a `kind` on each mark | The menu knows before it runs whether it is a ground (one at a time) or an overlay (any number) |
| `tone`, not `color` | `Row` has it; amber stays "needs you", and themes work |
| `title`, `hover`, `url`, not `label`, `open` | `Row`'s names. `open` there is a file; a link is another thing |

## The three examples

All can be written with these alone. [examples.ts](examples.ts) ran in the bundled bun (1.4.5) with a stand-in `taloplex`:

| | Data | Tested on | Where it goes |
|---|---|---|---|
| **Sentry**, `pins` | `sentry api` by `shell.cmd`, with your own `sentry auth login`: the 20 most frequent issues, then each one's latest event for its file and line (the list has neither) | JSON made up in the shape of Sentry's docs, not a real account | The docs: it names your organization |
| **Trace**, `heat` | A `.cpuprofile` or a Chrome trace, chosen by a command and kept in `store`. Each sample counts for the nearest function of this repository in its stack, so a library's time is its callback's | A real Node profile, and the same one in Chrome's shape: a 400 ms library loop is its caller's | The docs, until a second person wants it |
| **Tour**, `road` | `review.tour()`: a new read call, the stops of the tour of this checkout's change | A stand-in | `config.builtins.ts`: one line, needs no account |

## Where a mark lands

- A path is matched exactly. No guess by its end: `src/index.ts` of a library would light yours. Stack and trace paths are cut to the
  checkout by the file, a line in each example.
- A bundled app needs its source map: bun has `SourceMap` (`node:module`). It is not in the examples.
- What is not in the city is counted, never drawn elsewhere: "8 pins · 2 not in this city".
- In a closed folder a mark stands on the folder's box, as an agent does; several on one box are one dot, their weights added.
- Heat of a function colours its file; the hover names the hottest. Heat on the lines of an open roof can come later.
- At most 500 pins, 20,000 heats, 50 stops; 8 layers; texts cut as a section's. More is refused with why, as `rows` is.

## When it is read

- On the pick, and on Refresh. Also when `config.ts` is reloaded while it is on: what it says may differ. No timer.
- The Tour alone needs more: a layer that asked `review.tour` is read again when that tour changes. In its slice.
- A pick is for one checkout: Sentry on `web` runs nothing for `api`. It lasts until Taloplex quits, so no start of it asks the network by itself.
- 30 s at most (`rows` has 5): you asked, and nothing waits for it. The marks before stay until it answers, or if it fails.
- An answer for a layer since turned off, or a file since reloaded, is dropped.

## Drawing and speed

| Kind | Drawn by |
|---|---|
| `pins` | the change's dots and names (`Tree::change_dots`, `change_pins`, `paint_beam`), beside the diff's own |
| `road` | the arcs' bow, glow and arrows (`city/arcs.rs`), roof to roof, and the tour's number. It grows once on `motion::Clock`; at once under Reduce Motion |
| `heat` | the buildings' own colours, as Hot spots (`Atlas::highlight`): slate, violet, coral, by the square root of the share of the hottest |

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

1. **`pins`**: `api.ts`, `taloplex.ts`, `host.ts`, the core (`model/own_layers.rs`), the menu's rows, the city's line, the click. → core tests, `prop.rs`
   makers, one e2e test with a made-up layer: off at first, picked, drawn, a miss counted, a failure keeps the marks, a client refused. Sentry in the docs.
2. **`heat`**: a ground, so it takes Hot spots' place. → the bench's heat run. Trace in the docs.
3. **`road`, `review.tour`**, and Tour in `config.builtins.ts`. → `scripts/shot` beside `review-tour-city`.

## Questions for Bryan

1. **Pins: dots with the largest named, or a tall beam each?** Recommended: dots, as the diff has. Tall beams already mean an agent, and many hide the city.
2. **The road: over the roofs, or along the streets?** Recommended: over the roofs. The streets look more like a road, but buildings must hide it, so
   it has to be drawn in the GPU picture, with a route found round nested folders: a much larger change.
3. **A line in the city (name, count, time, Refresh, ×), or the menu alone?** Recommended: the line. Without it nothing says a pin was left out or a read failed.
4. **Tour ships; Sentry and Trace are examples in the docs?** Recommended: yes.
