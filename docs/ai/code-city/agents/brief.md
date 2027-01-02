# Brief: how agents look in the code city

The owner: "I also am not a huge fan of how workers are rendered currently. Wonder if we can experiment
with some different ways of visualizing agents in the city."

ottospace is a macOS app where one person runs several coding agents (Claude Code, Codex) at once. The code
city is its map: folders are plinths, files are buildings (wider: more lines; taller: more commits), on a dark
grid, seen from above a corner. The person glances at it to know where their agents are and which needs them.

Today (the mockups' Today tab): an agent is a small square badge with its task's two letters, outlined in its task's
colour, a small round glyph at its corner for what it runs (shell, network, files), and its command under it.
Over a file it hovers above that building on a thin beam. At no file it sits at the picture's top edge. The
owner finds it dull: a floating UI chip, not something that lives in the city.

Two designers answer this alone, without seeing the other. Have a point of view.

## Deliver

One self-contained HTML file, no network and nothing from elsewhere, with **three distinct ideas** (tabs or keys
1 to 3), not three skins of one. Each plays on the same made-up city (a simple isometric city of about 60 files
in 6 folders, drawn by you, close in look to today's) with the same script of made-up events, looped:

- 4 agents, each with a task's name, two letters and a colour, and what each does: reads, edits (+ and − lines),
  searches a folder, runs a shell command (no file), fetches from the network, thinks, talks, waits on the
  person (needs you), finishes a turn.
- Two agents at one file. An agent with 3 sub-agents. An agent moving from one folder to another.
- A size switch: the whole window, and a pane 480 points wide, where it must still read.
- Controls: pause, Reduce Motion, and today's look as a fourth tab, to compare.
- For each idea, a note of at most 80 words: how a glance is read, what it costs, where it fails.

## Rules it must keep

- In one second the person can say: who is where, who works, who needs them. Amber alone means "needs you".
- The task's identity (its letters and colour) is kept: the same as in the sidebar.
- Never hide the code: names and buildings under an agent stay readable. Twelve agents must not be a mess.
- One motion at a time for an agent; nothing blinks; nothing moves when nothing happens.
- Reduce Motion: the same information, still.
- Cheap: the city's picture is rendered on the GPU only when it changes. Agents may be instanced boxes, quads,
  text and lines in it, or Core Animation layers over it (moved, scaled, faded, a stroke drawn), with no frame
  from the app while a motion loops. No particles, no blur, no per-frame physics.
- Polish over cuteness: a tool used all day, by one person who likes joy. No mascots with faces.

Made-up names only. Open it in a headless browser, look at a screenshot of each idea, and fix what looks wrong
before you finish.
