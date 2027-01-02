# Code city: layers, agents, controls (audit and plan)

From reading the code at `6d3b21d40` (2026-12-23). Timings are from a loaded machine:
trust the ratios and counts.

Checked against main at `b68ba3802` (2026-12-25): most has shipped. Each part below says what is in and what is
left; what the city does now is in [reference.md](../../reference.md#code-city).

## Performance

| Found | Fix |
|---|---|
| A running shell or network call, a mood or a radar redraws the whole window every refresh, for as long as it lasts; only the pulse is throttled (66 ms) | Done (#1480): Core Animation layers over the Metal one, no app frames |
| Each agent, lit file and sub-agent was found by a scan of every file, each frame, on the UI thread | Done (#1467), an index in `Atlas`: 27 µs → 1.9 µs a lookup at 10,000 files, 409 µs → 0.5 µs at 100,000 |
| A file call reads the checkout twice (`git ls-files` and a stat of every file), as it starts and as it ends | Kept: the first is what shows an edit already over, or a sub-agent's, whose end is never told. It is off the UI thread |
| A new layer (`city_layer`) reads the checkout again (its files; their lines and commits are kept) | To do: computed at layout from the counts already read |

## Agents' motion

Done:

- A shell line's beam and a network call's arcs blinked more than they said; a halo pulsed under them too. One motion
  at a time: a call's effect replaces the halo (#1480).
- The radar jumped twice every 4 s. One ping every 4.5 s, then a still ring (#1480).
- A write has green and red rows on its roof (#1504). The 4 newest tasks whose turn is over stay, dimmed, each over
  its last file unless another works there (#1566).

To do:

- A terminal session's icon still vanishes in one frame when its turn ends. Fade, 400 ms.
- Switching tabs plays the other checkout's old reads again. Drop them with the place.
- Nothing marks a test run, an error or a commit. For a write, its building rising once is not built.
- `Effect.blocks` keeps box indices, wrong after a new layout. Keep ids.

## Follow

Done (#1472): it keeps its terminal while a chat, a viewer or the city has focus; a folder the plan has not frames the
nearest above it; a middle press that does not move no longer stops it.

To do:

- Follows the shell's folder only, never the agent.
- `cd` out of the checkout leaves the last view and says nothing. Show it paused.

## Local tour

Done (#1472). A standing "Allow local tour" button asked for a permission nobody wanted yet. Consent stays, the button
is gone: an agent that calls `city_focus` puts one offer on that city ("fix the login wants to show you store.rs",
Show, ×). Show grants it and plays that request. × keeps later requests quiet on that pane for 10 minutes.

## In a file, and zoom

Done (#1522, a near roof is a small page of its file's code):

- An agent's edit dropped the roof you were reading. It stays, read again in place.
- A file with no parts showed a blank roof. Its lines show.
- Over about 2,000 files, zoom alone never opened an average file. It does, and goes to the roof under the pointer,
  not through a tall building to the ground behind it.
- TypeScript arrow functions have their names.

**Read** opens the file in a pane (#1436).

To do:

- Zooming out of a roof keeps its pitch and lift.
- A large file's names stop at 256 parts or 100 ms of parsing: stop at function bodies.
- One zoom-out notch on a panned city snaps it to the middle. Ease it.
- C++ functions are named by their return type, and Rust's `impl Trait for X` as `impl X` (`scopes` in `roof.rs`;
  `outline.rs` has both right).

## Layers

Built (#1540, #1604): the icon in the city's corner and its menu, with commit colours, hot spots or fixes, the commit
skyline and pull requests. Not as layers: kinds (roof caps, always on), agents, changes, a call trail, errors.

A layer is one of two sorts:

- **Ground**, one at a time: what colours the buildings. Kinds, recent commits, hot spots, fixes.
- **Overlays**, any number: what stands on them. Agents, changes, pull requests, a call trail, errors.

A ground layer is a number per file; an overlay is a list of paths, a state and a words line. Whatever gives one of
those is a layer.

Built, for a layer of `config.ts`: heat from slate to violet to coral, as amber is for what needs you. Today a hot spot is amber, a file of many
fixes red, the rest slate.

## The repository's own checkout

Done:

- Agents of every worktree, each path mapped from its own worktree to main's plan. Another worktree's call reads
  nothing again here (#1592).
- Pull requests, as the first code-city drew them: its author's initials on a disc over its files, a draft grey and
  fainter (no avatar, no scaffolding). Each one's file list is from `gh`, read only while such a city is on show
  (#1604).

## Rain

Not built. Three mockups of one brief ([brief](rain/brief.md)); none draws a frame at rest.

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

Built (#1540) so: the past year's newest 400 commits, no merges, are read off the UI thread once the city's files are,
their lines 50 commits at a time (none in a partial clone). A commit never changes: its counts are kept by hash, in
memory, and only new ones are read.

## How agents look

Two sets of three mockups of one brief ([brief](agents/brief.md)): [Opus](agents/opus.html), [Astra](agents/astra.html).

| Idea | From | For | Against |
|---|---|---|---|
| The building lights in the agent's colour, its letters on the roof (Tenants, Inlays) | Both | Nothing floats; holds up with twelve and at 480 points | A small file's roof says little |
| A flag on the roof (Pennants) | Astra | Easiest to read | Still a chip, on a pole |
| A route of its last stops (Lines, Transit) | Both | Says where it has been | Tangles past six agents |
| A crane at work (Cranes) | Opus | Posture says the state | Busy with twelve |

Recommended then: Tenants, with the route of the one agent you point at. The owner picked Beacons (below).

Second round, over the synthwave city ([mockup](agents/tenants.html)): Tenants; Beacons, the first code city's pull
request markers (an author's disc on a cone of light over the files of a change), for agents too; and both,
agents in their files and pull requests as beacons.

Picked by the owner (2026-12-23): Beacons, sub-agents as small agents of their own, each over its own call's file
(#1492, #1546). The rows of code on a roof being worked on, from the same mockup (#1504). Both are in.

Tool icons ([mockup](agents/icons.html)): drawn as things of the city. Picked: C, an open book reads, a pencil edits,
a lens with a building searches (#1511, in). One set for the city, the dial and the conversation.

## A diff in the city

The city lights a change (added, edited, removed) and opens a file's diff on a click. Proposed, so it says what the
list and the viewer know ([mockup](agents/tenants.html), Diff):

- **Commits behind it** (the owner's idea): those that touched the change's files stay bright, the rest dim. In
  (#1568): where none did, those that touched its folders are lit; a commit of over 100 paths counts for none; a bar
  pointed at says how many of its commits touch the change. To do: point at a file for its commits, at a bar for its
  files.
- **Read or not**: a file ticked in the review list has a tick and a faint name. In (#1570), with `change_dots` on.
- **Comments**: how many are open, on the file. In (#1570), with `change_dots` on.
- **Also changed elsewhere**: a red cage when another pull request changes the file too, from the first code city.
  To do. Each pull request's file list is read since #1604, but only for a repository's own city.

## Commit history behind the city

Built (#1540): the mountains below, coloured by lines. First, a bar a commit, newest on the right
([mockup](commits/bars.html)). Drawn in the city's own picture, so still at rest. Three readings of green, red and
grey:

- **Lines**: added up, removed down. One more git read, after the city shows. The one built.
- **Kind**: feature, fix, other. Free: the city reads it already.
- **Checks**: passed, failed, not run. Needs GitHub.

Picked by the owner (2026-12-23), over the synthwave city (now the default, #1486): bars that stand as two hazy
mountain ranges behind the city ([mockup](commits/mountains.html)), over the same days, newest on the right:

- **Front**: lines changed. Green added more than it removed, red removed more, grey changed little.
- **Back**, dim, in the city's pink to cyan: how many commits.

The repository's or org's icon alone over them, faded, no sun. In the city's picture, so buildings hide it and nothing
moves at rest.

Settled: real commits are spikier than the mockup's, so heights are on a log scale over a smoothed range (#1540). An
agent at no file hovers over the highest roof (#1584); the icon hides meanwhile (#1540).

Open: the icon. Every repository has the same drawn box. It could be a file in the repository, else GitHub's avatar,
read once and kept.

## Order

1. An index (#1467, done).
2. Controls as icons; the tour as an offer; follow's faults (#1472, done).
3. Agents' motion on Core Animation (#1480, done).
4. Beacons (#1492, #1546, done), rows of code on roofs (#1504, done), tool icons (#1511, done).
5. Zooming in, a roof's rows become the file's own code, one view (#1522, done). In a file's other faults: to do.
6. A thread from each agent to the files it touched, so it stays over its work (#1566, done).
7. Layers, the commit mountains among them (#1540, done; see Layers for those not in the menu).
8. The diff: its commits lit behind it (#1568, done), then read ticks and comments (#1570, done). Also changed
   elsewhere: to do.
9. Every worktree's agents on the repository's checkout (#1592, done), then pull requests (#1604, done).
10. Rain, as the sky over the commit ranges. Later (the owner, 2026-12-23).
