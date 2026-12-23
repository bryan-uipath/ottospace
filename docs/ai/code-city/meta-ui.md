# Code city: layers, agents, controls (audit and plan)

From reading the code at `6d3b21d40` (2026-12-23). Timings are from a loaded machine:
trust the ratios and counts.

## Performance

| Found | Fix |
|---|---|
| A running shell or network call, a mood or a radar redraws the whole window every refresh, for as long as it lasts; only the pulse is throttled (66 ms) | Loops move to Core Animation layers over the Metal one: no app frames |
| Each agent, lit file and sub-agent was found by a scan of every file, each frame, on the UI thread | Done (#1467), an index in `Atlas`: 27 µs → 1.9 µs a lookup at 10,000 files, 409 µs → 0.5 µs at 100,000 |
| A file call reads the checkout twice (`git ls-files` and a stat of every file), as it starts and as it ends | Kept: the first is what shows an edit already over, or a sub-agent's, whose end is never told. It is off the UI thread |
| A new layer (`city_layer`) reads the checkout again | Computed at layout from the counts already read |

## Agents' motion

- A shell line's beam and a network call's arcs blink more than they say; a halo pulses under them too. One motion at
  a time: a call's effect replaces the halo.
- The radar jumps twice every 4 s. One ping, then a still ring.
- An icon vanishes in one frame when its turn ends. Fade, 400 ms.
- Switching tabs plays the other checkout's old reads again. Drop them with the place.
- Nothing marks a write, a test run, an error, a turn done or a commit. A write first: its building rises once.
- `Effect.blocks` keeps box indices, wrong after a new layout. Keep ids.

## Follow

- Stops working, still labelled Following, while a chat, a viewer or the city has focus.
- Follows the shell's folder only, never the agent.
- `cd` to an ignored folder, or out of the checkout, leaves the last view and says nothing. Use the nearest folder
  the plan has; else show it paused.
- A middle press that does not move stops it.

## Local tour

A standing "Allow local tour" button asks for a permission nobody wants yet. Consent stays, the button goes: an
agent that calls `city_focus` puts one offer on that city ("An agent wants to show you something", Show, ×).
Show grants it and plays that request. × keeps later requests quiet on that pane for 10 minutes.

## In a file, and zoom

- An agent's edit drops the roof you are reading: its plan is a new one. Find it again by path.
- Zooming out of a roof keeps its pitch and lift.
- Large files lose parts past 30,000 nodes: stop at function bodies.
- A file with no parts shows a blank roof, with no reason.
- Over about 2,000 files, zoom alone never opens an average file.
- One zoom-out notch on a panned city snaps it to the middle. Ease it.
- Zoom flies through tall buildings.
- TypeScript arrow functions, C++ names and Rust `impl Trait for` are missing or misnamed.

#1436 (Read in a pane) changes the same files.

## Layers

One icon in the city's corner opens the list. A layer is one of two sorts:

- **Ground**, one at a time: what colours the buildings. Kinds, recent commits, hot spots, fixes.
- **Overlays**, any number: what stands on them. Agents, changes, pull requests, a call trail, errors.

A ground layer is a number per file; an overlay is a list of paths, a state and a words line. Whatever gives one of
those is a layer. Heat is slate to violet to coral: amber stays for what needs you.

## The repository's own checkout

- Agents of every worktree, each path mapped from its own worktree to main's plan. Another worktree's call reads
  nothing again here.
- Pull requests, as the first code-city drew them: an avatar on beams over its files, scaffolding for a draft. Needs
  each one's file list from `gh`, read only while the layer is on.

## Rain

Three mockups of one brief ([brief](rain/brief.md)); none draws a frame at rest.

| | Idea | For | Against |
|---|---|---|---|
| [Opus](rain/opus.html) | The city from the front: code falls onto its file and stays until committed | Reads as the city; the rain is the diff | Neighbours' code can overlap |
| [Fable](rain/fable.html) | A column a file; edits settle as glyphs, a commit sinks them | Quietest, cheapest | Two files can share a column |
| [Astra](rain/astra.html) | Classic rain, fixed places for 192 files | Closest to the film | Says least about the code |

Recommended: Opus's, with Fable's rule that what has settled is what is uncommitted.

Reading lines changed (`git log --numstat`) for the commit ranges, CPU time in this repository:

| Commits | CPU |
|---|---|
| 1,524 (12 months), names only, as today | 0.2 s |
| 1,524, with lines | 6.8 s |
| 400, with lines | 2.8 s |
| 160, with lines | 1.5 s |

So: the ranges stand on the names already read (how many commits), and lines come after, off the UI thread, newest
160 first. A commit never changes: its counts are kept by hash, and only new ones are read.
Frame times were not measured: the machine was too loaded (load 319 on 14 cores).
Each step below runs `scripts/bench --compare` on a quiet one, or in CI (`pr-bench`).

## How agents look

Two sets of three mockups of one brief ([brief](agents/brief.md)): [Opus](agents/opus.html), [Astra](agents/astra.html).

| Idea | From | For | Against |
|---|---|---|---|
| The building lights in the agent's colour, its letters on the roof (Tenants, Inlays) | Both | Nothing floats; holds up with twelve and at 480 points | A small file's roof says little |
| A flag on the roof (Pennants) | Astra | Easiest to read | Still a chip, on a pole |
| A route of its last stops (Lines, Transit) | Both | Says where it has been | Tangles past six agents |
| A crane at work (Cranes) | Opus | Posture says the state | Busy with twelve |

Recommended: Tenants, with the route of the one agent you point at.

Second round, over the synthwave city ([mockup](agents/tenants.html)): Tenants; Beacons, the first code city's pull
request markers (an author's disc on a cone of light over the files of a change), for agents too; and both,
agents in their files and pull requests as beacons.

Picked by the owner (2026-12-23): Beacons, sub-agents as small agents of their own, each over its own call's file
(#1492). The rows of code on a roof being worked on, from the same mockup (#1504).

Tool icons ([mockup](agents/icons.html)): drawn as things of the city. Picked: C, an open book reads, a pencil edits,
a lens with a building searches (#1511). One set for the city, the dial and the conversation.

## A diff in the city

The city lights a change (added, edited, removed) and opens a file's diff on a click. It does not say what the list and
the viewer know. Proposed ([mockup](agents/tenants.html), Diff):

- **Commits behind it** (the owner's idea): those that touched the change's files stay bright, the same folders half,
  the rest dim. Point at a file for its commits, at a bar for its files.
- **Read or not**: a file whose diff you opened keeps its outline and a tick (`Review`'s ticks, not in the city today).
- **Comments**: how many are open, on the file.
- **Also changed elsewhere**: a red cage when another pull request changes the file too, from the first code city.
  Needs each pull request's file list.

## Commit history behind the city

A bar a commit, newest on the right ([mockup](commits/bars.html)). Drawn in the city's own picture, so still at rest.
Three readings of green, red and grey:

- **Lines**: added up, removed down. One more git read, after the city shows.
- **Kind**: feature, fix, other. Free: the city reads it already.
- **Checks**: passed, failed, not run. Needs GitHub.

Picked by the owner (2026-12-23), over the synthwave city (now the default, #1486): bars that stand as two hazy
mountain ranges behind the city ([mockup](commits/mountains.html)), over the same days, newest on the right:

- **Front**: lines changed. Green added more than it removed, red removed more, grey changed little.
- **Back**, dim, in the city's pink to cyan: how many commits.

The repository's or org's icon alone over them, faded, no sun. In the city's picture, so buildings hide it and nothing
moves at rest.

Open:

- Real commits are spikier than the mockup's. Heights on a log scale, over a smoothed range.
- The icon: a file in the repository, else GitHub's avatar, read once and kept.
- An agent at no file hovers where the icon is. It moves aside, or the new agent look ends the hovering.

## Order

1. An index (#1467, done).
2. Controls as icons; the tour as an offer; follow's faults (#1472, done).
3. Agents' motion on Core Animation (#1480, done).
4. Beacons (#1492, done), rows of code on roofs (#1504, done), tool icons (#1511).
5. Zooming in, a roof's rows become the file's own functions and types, one view; with In a file's faults.
6. A thread from each agent to the files it touched, so it stays over its work.
7. Layers, the commit mountains among them.
8. The diff: its commits lit behind it, then read ticks and comments.
9. Every worktree's agents on the repository's checkout, then pull requests.
10. Rain, as the sky over the commit ranges. Later (the owner, 2026-12-23).
