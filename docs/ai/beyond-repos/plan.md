# Beyond repositories

Status: PR 1 is the first of it; the rest is a proposal. Distilled from five models' independent answers.
Code claims below were checked.

**A project is a place to start work, not a label to put on it.** A notes folder is the source; ottospace
keeps only the links beside it. The dispatcher files tasks under projects, not you. A conversation needs
neither a project nor a repository.

## What the five agreed on

- Content lives in a notes folder. Links live in `~/.ottospace/projects.json`.
- No new rail section: Projects grows into the view.
- Projects and areas get behaviour. Archive is only "not listed unless you search it".
- Status is derived from tasks and routines, never typed.
- Scratch ships first. The owner chose otherwise (2026-12-24): the sidebar view matters most, so it leads.
- The strongest objection: notes plus agents already do much of this (see "When to stop").

## The nouns

| | What it does |
|---|---|
| **Scratch** | A conversation or note with no project or repository, in a folder of its own |
| **Project** | Starts tasks with its repositories and note. Gathers its tasks, work and check-ins |
| **Area** | Gathers routines: the worst latest verdict, and when it was last checked. Never done |
| **Resource** | Listed, opened and unfolded in the section. Linked to a project, its path is given to the agent |
| **Archive** | Left out of lists. Searched when asked |

The week's focus already has a type named `Area` (`ottospace-core/src/focus.rs:24`): rename it first.

## Storage

Decided (owner, 2026-12-24): notes are in `~/.ottospace/notes` by default; `notes_dir` names another folder
or repository instead (`"notes_dir": "~/notes"`). Either **must** have these at its top level:

```
projects/   areas/   resources/      required
archives/   raw/                     optional: archive search, saved notes
```

- **Set up out of the box** (owner): whichever is missing is made, with no question. The default folder is
  made at the first start, so the section always shows (today it is hidden until a setting exists,
  `model.rs:13317`). An override gets its missing folders, empty; nothing in it is moved or changed.
- **An override that does not exist** (a typo, a disk not mounted) is not made: the section says so. Never
  a silent fall back to the default: that would split your notes in two.
- `notes_dir` replaces `projects_dir`, which is retired.
- Inside the three, nothing is asked for: no README or `status:`. Front matter is read when there is some
  ([below](#front-matter-and-links)).

Assumed, not decided: the default is a local git repository (`git init`, no remote), for history; ottospace
never commits to it. Switching to an override moves nothing.

```json
{ "version": 2,
  "placed": ["/Users/me/notes/projects/offline-sync"],
  "links": {
    "/Users/me/notes/projects/offline-sync": {
      "routines": ["sync-weekly-status"] },
    "/Users/me/notes/areas/ci-health": { "routines": ["ci-watch"] } } }
```

- A renamed folder keeps its links and shows Relink….
- Routine links live here, not in the routine's file: arming records the whole file's hash, so a new key
  there would disarm it.
- Past those folders, ottospace writes to the notes only new files holding words you typed, when you ask
  (decided earlier).
  An agent you ask to edit notes does so under its own permissions, as now. What agents make goes in `ai/`
  ([below](#yours-and-the-agents)).

## The view

```
PROJECTS                                    +
  Scratch               2 conversations · 1 note
  Offline sync          ● 1 needs you
    app · api           2 running · next: test the retry
  Search speed          1 open · 3d
  ▸ 12 quiet
AREAS
  CI health             ▲ critical · 2h
  Deploys               ✓ normal · 40m
  Hiring                no routine
─────────────────────────────────────────────
Resources 9 · Archive 14                  ⌘P
```

- Listed: placed, in the week's focus, changed in 30 days, or with an open task. The rest fold into "quiet".
- A click or ↵ unfolds the project (below); a file's row opens it. ⌘↵ or + opens
  the new-task box with that project. ⋯ edits links.
- `next:` is the first unchecked item under a "Next" heading, if there is one.
- Nothing here pings. A needs-you task or a routine's alert already reaches ⌘J.

### A project, unfolded

The owner: "a pivot to see my project, current open tasks and work as well, and be able to have routines or
check-ins associated with the project".

```
▾ Offline sync            ● 1 needs you
    README.md             next: test the retry
    TASKS                                  +
      ● Retry drops edits      needs you · 5m
      ◌ Sync on wake           running
      3 done this week
    WORK
      app #412  Retry queue    checks failing
      api  sync-wake           4 commits, no PR
    CHECK-INS                              +
      ✓ Weekly status          normal · 2d · next Mon
```

- **Tasks**: its open ones, the Tasks section's rows and order. A click goes to the task. + starts one here.
- **Work**: its tasks' worktrees and pull requests, as Repos reads them; nothing new is fetched.
- **Check-ins**: routines linked to it, with their last verdict and next run. A click unfolds the runs, as in
  Routines. + opens the new-routine line with the project filled in, or links one that exists. ○ arms it, as
  there: a new check-in never runs until you arm it.
- **A check-in's run** is given the note's path, the open tasks and their states, and its own memory, as data. It
  reports by verdict: `normal` is quiet, else it needs you. Its runs count as the project's, not as open tasks.
- An area unfolds the same way. The two differ in one thing: a project ends.

### The overview

The owner: "a view that shows my projects / areas so that any action can be taken". The sidebar is for a
glance; this is the same rows with room, in a workspace of one pane, as Decisions is. The section's header
opens it, and Projects Overview in the palette.

```
Projects                                         ↑↓ move · ↵ go · / filter
┌ PROJECTS ────────────────────┬ Offline sync ─────────────────────────────┐
│▸Offline sync    ● 1 needs you│ next: test the retry                      │
│ Search speed    1 open · 3d  │ TASKS    ● Retry drops edits  needs you 5m│
│ Canvas perf     ◌ 2 running  │          ◌ Sync on wake       running     │
│ ▸ 52 quiet                   │ WORK     app #412   checks failing        │
├ AREAS ───────────────────────┤ CHECK-INS  ✓ Weekly status  next Mon      │
│ CI health       ▲ critical 2h│                                           │
│ Hiring          no check-in  │ T task · C check-in · O note · L link     │
└──────────────────────────────┴───────────────────────────────────────────┘
```

| On | You can |
|---|---|
| A project or area | Start a task, add or link a check-in, open its note, link a repository or resource, place it, archive it |
| A task | Go to it, answer it, put it off, mark it done, move it to another project |
| Work | Open its pull request, its changes, its worktree |
| A check-in | Run it now, arm or disarm it, open its last report |
| The list | New project, New area, File Tasks into Projects |

- Each is an action ottospace has already, sent as you. New ones: New project (or area), and Archive.
- **New project** makes its folder and a `README.md` with the title you typed. **Archive** moves the folder to
  `archives/`, with Undo; its links follow. Both write to the notes, on your act alone (to confirm: an
  earlier decision allowed only your typed words there).

## An idea, then a project

Asked (owner): a new idea is jotted down at once, perhaps by a key, and later promoted to a project. "Make sure we
nail" it. The test: from anywhere in ottospace to the first word typed, one key and no question.

**Today** ⌘⇧N files a line as a task for later. An idea is no to-do: it lands among them, has no page to grow on,
and becomes nothing else.

1. **Start: ⌘I.** A blank page opens beside what you are in (⌘⇧I below, ⌘⌃I alone in a new workspace), the cursor
   in it. No title, place or project is asked.
   It is saved as you type; ⌘W closes it and gives the keyboard back. An empty one is never kept. **Built.**
2. **It is a file**: `raw/ideas/<date>-<time>.md` in the notes, so a terminal, a phone's sync or an agent can read it.
   A folder of its own: `raw/` holds others' files. No words in the name: it would change as you type. **Built.**
   Its first line is its title. Later: images pasted in are kept beside it.
3. **Find it again**: an **Ideas** heading in the Projects section, the newest first. **Built.** Later: those
   untouched for 30 days folded; ⌘P finds them. No reminder, ever: an idea may just sit.
4. **Think with an agent** (⌘↵ on the page): a conversation beside it, told the idea's path. It runs in a
   scratch folder. It changes the page only if asked, under its normal permissions.
5. **Make it a project** (the row's ⋯, **Promote to project…**; later the page's header and ⌘P): one act. **Built**, then
   the new-task box opens with it picked (asked by the owner), to say how to start; Esc keeps the project.
   - `raw/ideas/<it>.md` becomes `projects/<title>/README.md`; later its images with it.
   - Later: its conversations and tasks get the project. Their sessions stay where they are.
   - The project is at the top of Active, unfolded, its + ready for the first task. The page stays open, the
     cursor where it was: you go on writing.
   - Undo puts all of it back, until it has a task. A name taken gets a number; the title is the first line, still yours to change.
6. **Or not a project**: Make it an area; Add to a project… (it moves into that folder as one more note); Archive.

- ⌘⇧N stays for a to-do. In its box ⌘I takes the words typed so far to a page: the wrong key costs nothing.
- The other way in: "idea: …" said to Ask (⌘⌘, from another app) files one, with a toast that opens it.
- On the canvas, a note typed on an empty board is an idea as well; Make it a project keeps the board.
- ottospace writes only the user's typed words, and moves files on the user's act alone. That settles New project's
  question above: it is an empty idea, promoted.

## Capture onto a page

Asked (owner): images, video, links to other files, screenshots and web pages, in the vim editor: Insert mode at
first, Esc to Normal when vim's keys are on. **The last is built**: an idea or a new note opens in Insert, and
`editor.vim` (off by default) makes Esc go to Normal.

| You do | The page gets |
|---|---|
| ⌘V or drop an image | `![](assets/<name>.png)`, the file saved in `assets/` beside the page |
| ⌘V or drop a video or another file | A link. In the notes, or over 20 MB: to where it is. Else a copy in `assets/` |
| ⌘V an address | `[its title](address)`; the address alone until the title is known |
| The capture key (⌃⌥⌘Space) over a page | The picture, as marked up, and where it came from |
| The same over a web pane | The picture, the page's title and address, and its text as a file in `assets/` |

- Everything goes in at the cursor and is one ⌘Z. A picture shows drawn under its line; ↵ on a link opens it.
- The capture key asks nothing new: its box gains **To the page** beside the task, first when a page was in front.
- A page that moves (Make it a project, Archive) takes from `assets/` the files it names.
- Text saved from a web page is another's words: quoted and labelled so to an agent, as a capture's is.

## Archive and Delete

Asked (owner), for a project, an area, a resource, an idea or a file in one: a right click, or ⋯.

- **Archive** moves it to the same place in `archives` (`archives/projects/sync`), with Undo; no question. It leaves the lists; search still finds it.
- **Delete…** moves it to the Trash after one question, which names it. Never erased.
- Open tasks keep their project's name; the question says how many. One with unsaved words, or a task running in
  it, is not moved: it says why. The user's act alone: a client gets neither.
- In a git repository both are plain moves: ottospace commits nothing.

## Front matter and links

Asked (owner): an icon, a priority, a due date; and a project's links, as `~/notes/projects/ottospace` →
`~/code/ottospace`. All of it is in the project's own note, so it moves with the notes and any tool can read it:

```yaml
---
icon: 🛰
priority: 1            # 1 to 3
due: 2027-01-15
links:
  - ~/code/app         # a repository: tasks from this project start in the first
  - ~/notes/resources/sync-protocols.md
  - https://example.com/spec
---
```

- **The row**: the icon in the folder's place; `due Fri`, amber in its last week, red once past. By priority, then
  due, under those you placed by hand. No ping: a date is not an interruption.
- In first: reading and showing all four. Next: setting them from the row's menu, and tasks starting in the first link.
- **Links** are rows of the unfolded project, above its files: a repository opens a terminal there, a file its pane,
  an address a web pane. + and the row's menu add one; a link whose place is gone is dimmed, and says so.
- Set from the row's menu (Icon…, Priority, Due…, Link…): only that key's lines are written, the rest left byte for
  byte. A value that cannot be read is ignored, and its row says which. Keys of others are never touched.
- This replaces `links` in `projects.json` for repositories and resources; routines stay there.

## Yours and the agents'

Asked (owner): what is AI generated kept apart from what a person wrote; an `ai/` folder, a robot icon, still
viewable and editable; a summary and an index kept by AI.

**The rule: the folder says who wrote it.** Outside `ai/` are your words; inside are an agent's. A path is seen by
Finder, git, a phone and any agent; a mark within a file is lost at the first copy.

```
projects/offline-sync/README.md        yours
projects/offline-sync/ai/summary.md    an agent's, kept up to date
projects/offline-sync/ai/<name>.md     what a task wrote: research, a plan, a report
ai/index.md                            all of the notes: one line each
```

- **An agent is told** in its project line: write new files in `ai/`; edit the person's only when asked. Told, not
  enforced: an agent has a shell. A lone-file project's go in the top-level `ai/`.
- **The robot** marks the folder and all in it; a file's pane says `AI` in its header, with the task that wrote it
  when known. You type in one as in any other.
- **Keep as mine** moves a file out of `ai/`: you have read it and stand by it. An edit alone does not move it.
- **Summaries and the index are a routine's work**, "Tidy my notes", offered once and off until you arm it. It
  re-reads only projects whose files changed since their summary, and writes only within `ai/`.
  - A summary: what it is, where it stands, what is open, each line linking to the file it is from; at its top,
    the date and the files it read. Older than the note, it is drawn as out of date.
  - The index: a line for each project, area and resource. It is what an agent reads to find the right note, and
    what a search shows, in place of opening many files.
  - A summary never feeds the next one: each is made from your files, so a mistake does not grow.
- It supersedes "agent-written text never in the notes" ([projects.md](../projects.md)).
- Files there already that an agent wrote are not moved: nothing can tell them for certain.

## The canvas

Asked (owner): zooming out (⌘⇧\\) shows the files around the project too, on a 2D canvas (images, videos,
Markdown previews), for visual brainstorming. The canvas, its camera and placing by hand are built
([zoom-out.md](../zoom-out.md), slices 1 and 2); this is what its slice 3, "things on the canvas", is filled with.

**First: the project's files, on the canvas that is there.**
- Zoomed out in a workspace whose task has a project, its files lie below the tabs, in a group per folder: those of
  the project's folder and its linked resources. Never a repository's: the code city draws those.
- **A card by kind**: an image, a video's first frame with ▶, a Markdown file's first lines drawn, a PDF's
  first page; anything else, its name. Far out, a card is its picture or its name alone, as a tab's tile is.
- ↵ or a click opens it in a pane, as from Files; a video plays there. Space looks at it large, in place, and
  again puts it back.
- A drag places a card, snapped as a tile is; Tidy puts all back. **Placement is the project's**, not the
  workspace's, in ottospace's folder by path: every workspace of the project shows the same board.
- From a project's row, ⌘⇧\\ opens its board with no tab open.

**Then: thinking on it.**
- Drop a file or paste an image: copied into the project's folder. Type on the empty canvas: a note, a `.md` there.
  Both are the user's own words and acts, as New project is.
- **Select a few, ⌘N**: a task with those files attached. The board is where work starts, not a picture of it.
- Arrows, ink and named groups after that, if the board is used.

**Holds:**
- The user's alone, as zoom-out is: an agent moves no card, and what it adds to the folder joins its group at the
  end, moving nothing placed.
- No file's name or text in the state. Files are read on a thread of their own while zoomed out, within the
  section's limits; past 200 a folder is one stacked card. No frames at rest, and no video plays by itself.

## Scratch

**⌘⇧N, type, ⌘↵** starts a conversation; **↵** files a note. Those keys work today, with two faults:

- the agent starts in `~` (`tasks.rs:663`, `conversation.rs:634`);
- once it has ended, it cannot be resumed: a session goes on only in a listed checkout, or in the routines
  or agents folder (`ottospace/src/talk.rs:264`).

Instead each gets `~/.ottospace/scratch/<id>-<word>/`. Scratch sessions are read, resumable, in History, and
searched by `session_search`. "No repository" in ⌘N does the same.

**Moving it.** Claude finds a session by the folder it started in, so the folder stays put.

| Move | What happens |
|---|---|
| Set project… | The label changes. Session and folder stay |
| Continue in repository… | A new session there, given a handoff. The old one is kept and linked |
| Save to notes… | Your typed words become a new file in the project, or `raw/` |

## What an agent is told

The start names, a call summarizes, a file is read. Each step is taken only when the one before was not enough.

1. **At the start, one line**, and only for a task with a project or area: its title, its note's path, and how
   many repositories and resources are linked. The note's text is never pasted. A task with none is told nothing.
2. **On a call**: `workspace`, which agents already start with, also gives the task's project: the note's
   headings, each linked repository and resource as a path and one line about it, the titles of its open tasks.
   Other projects and areas are names alone, when asked for. Titles and lines are data, never instructions.
3. **On a read**: the note and the resources are files; the agent opens those it needs. Archive only by search.

- No new tool: a tool per noun would cost every task a line for what few use. This stays within
  "no MCP server for projects": the task's own server gains a field.
- A resource's one line is its note's first line, or the notes' `index.md` if that has one. None: its name.
- A check-in's run starts the same way, with the open tasks' states as well.
- The weekly audit watches it: what sessions start with, and whether a task with a project read its note.

## Several repositories

- A project links any number. A task keeps one `repo`, where it works and gets its worktree, plus
  `also: [paths]`: pills in the box, from the project, each removable.
- Claude gets `--add-dir` for each. Codex's `turn/start` takes a `sandboxPolicy` with `writableRoots` (in its
  schema; not yet tried). The difference is a `RunnerSpec` field.
- The extra ones are your live checkouts, not worktrees; the box says so. A change that needs a pull
  request in two repositories is two tasks under one project.
- A project with no repository runs in its notes folder (decided, owner). A lone `.md`: in the notes' top folder.
  Resume accepts the notes folder, as it does the routines folder.

## Why few tasks have a project

The picker shows only once some task already has a project, and offers only those names
(`pickers.rs:62`, `model.rs:12993`). It never lists your folders. Picking one gives the agent nothing.

So the picker lists your real projects from day one, picking one fills in its repositories and note, and
filing is done for you.

## The dispatcher files tasks

Decided (owner): the dispatcher associates tasks with projects when needed. The first of these that applies:

1. You picked or typed one, or started from the project's row.
2. The task was started from another task that has one, or its repository is linked to exactly one project.
3. Else the dispatcher is asked: the task's title and first message, its repository, and each listed
   project's name and first lines. It answers with one project, or none.

- **What you ask of it** (Ask, a remote device) already may carry a project, but only one a task already
  names (`model/remote_say.rs:311`). It is given the notes' projects instead.
- **A task from ⌘N** is asked about in the background, after it starts, so starting is never slower. Nobody is
  there to approve a tool call, so this call has no tools, as task naming (`Effect::NameTask`) has none. It
  uses the dispatcher's model.
- **It shows its guess**: a dimmed project on the task's row, no notice. Set project… changes or clears it; your
  choice is never written over. Unsure means none.
- **It only sets the task's project.** It creates no project and writes nothing to the notes. The core refuses a
  name that is not listed.
- **File Tasks into Projects** (the palette, once): the same for open tasks and those of the last 30 days, so
  the view is not empty on its first day. It lists its picks; ↵ takes them all, × drops one.
- Routine runs are never asked about: they belong to their routine's project or area.

## Pull requests

The owner's priority: 1, 2, 4 and 5.

1. **The section**: the default notes folder, `notes_dir`, Projects and Areas headings, active and quiet.
   Read-only.
2. **Tasks in it**: real projects in the picker, start from a row, Set project…, a project unfolded: its note,
   tasks. Then its agent told of it (`docs/ai/projects.md`), and work (pull requests, branches) under it.
3. *Deferred (owner)*. **The overview**: the same rows in a pane, with their actions. New project and Archive on their own after it.
   Then, each its own, in this order: a project's files, icons and Resources; Archive and Delete; front matter and
   links; capture onto a page; `ai/`, its robot, then the routine.
4. **Ideas**: ⌘I, the page, the Ideas heading, Make it a project. New project comes with it.
5. **The dispatcher files them**, and File Tasks into Projects.
6. **The canvas**: the project's files on it. Thinking on it is a pull request of its own after.
7. **Check-ins**: routines linked to a project or area, their verdicts, + for a new one.
8. **Scratch folders**: own folder, read, resumable, in History. Independent: may go at any point.
9. **Linked repositories**: links, `also` for Claude; Codex after a probe.
10. **Moves and resources**: Continue in repository…, Save to notes…, linked resources, archive search.

Not built: a notes editor, status fields, progress percentages, projects the dispatcher makes up, syncing or
merging two notes folders, worktrees across repositories, an MCP server for projects.

## When to stop

A notes repository and its agents already answer "what are my active projects?". A weekly routine could write that
page with no code. Two weeks after 5: if you correct more than one guess in five, drop the background filing and
keep the picker; if you do not open the section, stop there and keep Scratch.

## Where the five differed

| Question | Chosen | Others |
|---|---|---|
| Resources | Listed and linkable (owner, later) | Dropped (Fable, Sonnet); listed with Attach (Astra, Sol) |
| Scratch folder | One each | One shared, for memory (Fable). Searching all of them gives the same |
| Scratch key | ⌘⇧N, ⌘↵ | ⌃⌘N (Astra); New Scratch in the palette (Sol) |
| Link key | Path | Own IDs, which survive renames (Astra, Sol) |
| Several repositories in one task | Yes, after the links | Later; one task per checkout first (Astra, Sol) |
| Name | Projects | Work (Sol) |
