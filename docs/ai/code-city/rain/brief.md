# Brief: a Matrix-style background made of file edits

The owner: "I was wondering if we could have a matrix style background, but somehow incorporate
file edits in the background. Would love an exploration of this."

ottospace is a macOS agent multiplexer: terminals and chats tiled in one workspace, coding agents
at work in git worktrees. Behind the panes (terminals about 80% opaque) is the code city: folders
as districts, files as glass buildings, on a dark indigo ground, optionally a cyan and pink
synthwave grid. This exploration is an alternative or companion to it: digital rain that *means* something.

Three people answer this brief alone, without seeing the others. Have a point of view.

## Deliver

One self-contained HTML file: no network, libraries, fonts or images from elsewhere. Canvas 2D or
WebGL. It opens straight on the full-window background at work, driven by a simulated stream of
made-up events (`read`, `edit` with + and - lines of real-looking code, `search`, `shell`, `commit`,
an agent that needs the person) by 3 to 4 agents, each with a colour, over a made-up repository
of about 200 files. In it:

- Two or three made-up translucent terminal panes over it (a toggle hides them): text on them must stay readable.
- A small, quiet control strip: quiet / normal / busy event rates, Reduce Motion, panes on or off.
- A frame meter: ms of script a frame, and frames asked for in the last second (0 at rest).
- A "Proposal" panel, closed at first, at most 250 words: what each kind of event does, how a glance
  is read, how it lives with the code city (instead of, under, or a layer of it), what it costs, what you rejected and why.

## Rules it must keep

- Meaning over decoration: no random glyphs standing for nothing. Say what each glyph, column,
  colour and speed is.
- Spatial recall: the same file is always at the same place.
- Ambient: it never demands attention. Amber alone means "needs you".
- **No frames at rest**: with no events, the animation loop stops wholly and the picture still says
  what happened lately. Not a slow idle loop.
- Reduce Motion: the same information, still.
- Cheap: under 2 ms of script a frame at 2560x1440, busy. It will be ported to a wgpu
  instanced renderer: prefer glyph atlas quads to per-glyph layout or blur.
- Polished: this is a taste exercise as much as a systems one. Avoid the film's plain green cliche unless you earn it.

Made-up names only. Test it in a headless browser if you can, and look at a screenshot before you finish.
