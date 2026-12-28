# Projects

Status: slices 1 and 2 in (behind `projects`). The owner's ask: a Projects entry on the left rail listing
all projects; a setting for where they live; repositories linked to projects and back; a project's
progress and help with its next actions. Design: the canvas's board C ("Projects and the weekly
note") and its "Decided" note.

## Decided (owner)

- **Since (2026-12-24)**: `notes_dir` replaces `projects_dir`: a notes folder with `projects`, `areas` and
  `resources`, by default `~/.ottospace/notes`, made at the first start. The section always shows, under the
  headings Active, Quiet and Areas. The plan from here: [beyond-repos/plan.md](beyond-repos/plan.md).
- A Projects section on the left rail, like Repos. Its notes are read once at the start, then while it, the
  new-task box, the focus editor or Tasks needs the names (since 2026-12-24).
- Order: projects the user dragged come first, in that order, with a pin (Unpin in the row's menu);
  the rest by title, so a click moves no row (since 2026-12-26; by most recently used before).
- ottospace may read the notes. The user's own typed words may later be written into them;
  agent-written text only in a folder `ai` (since 2026-12-25:
  [Yours and the agents'](beyond-repos/plan.md#yours-and-the-agents)).
- **Since (2026-12-25)**: ottospace makes a project's or area's folder and its `README.md`, when the user names one
  (New project, New area). Only the title they typed is in it.
- **Since (2026-12-25)**: a folder unfolds to its files and folders, by name (not a "Note" row); a lone file with no
  open task opens on click. Resources are listed, folded. What a folder holds is read only while it is unfolded.
- **Since (2026-12-25)**: Archive moves a row's file or folder into the notes' `archives`, at the same place, with Undo;
  Delete… moves it to the Trash after a question. The user alone; never one with unsaved text or a running task.
- **Since (2026-12-25)**: a note's front matter gives its project an `icon`, `priority`, `due` and `links`
  (`ottospace-core::note_front`). Priority, then due date, orders those not placed; one with either is active.
- **Since (2026-12-26)**: a project's + picks its first linked repository or worktree in Repos as the place.
- **Since (2026-12-27)**: a row's menu sets its icon, priority, due date and links: that key's lines alone.
- **Since (2026-12-27)**: a to-do list over them, the checkboxes of one note (`ottospace-core::todo`, `todo_note`): shown, ticked, added.
  Agents: `projects` (names, dates, note paths), and `todos` with `agents_todos`: open items read, one suggested, the user adds it.
  Carrying a dated note's open ones over to the next is not built.
- No MCP server: agents reach projects through the control socket, read-only.

## Assumptions (made here, not by the owner)

- **A project on disk.** The notes' `projects` is one folder. Each entry in it is a project if it is
  a folder, or a lone `.md` file. Hidden names (`.x`) and links are skipped.
- **Its note.** In a folder: `README.md`, else `index.md` (any case), else its only `.md`, else the
  most recently changed `.md`. A lone `.md` is its own note. A folder with none has no note.
- **Its title.** The note's first ATX heading (`#` to `######`), past a front matter block and
  outside fenced code; else the name, without `.md`. Control characters dropped, 120 characters at
  most.
- **Recently used.** The latest of: the folder's own time (an entry added, removed or renamed;
  most editors save by renaming), any note's in it, and the last time ottospace opened it.
- **Opening** (slice 2; since 2026-12-25 a file's own row): the note in
  a file viewer pane, read-only, beside the focused pane (⇧: below), as ⌘-click on a path opens
  one. Its viewer pane has the
  note's path in the state, as any viewer's does, so only the user opens one
  (`projects::USERS_ALONE`); a drag's state never names its path.
- **Placing** (slice 2): a drag lands among the placed rows or just after them; a
  placed row dragged below stays placed, last (its menu's Unpin takes it out). Kept with the open
  times in `~/.ottospace/projects.json` (`{version, placed, used}`, at most 1000 times), never
  in the notes; a test run with no folder of its own keeps none.
- **Limits.** At most 500 projects, of the first 2000 entries; 200 entries looked at in a folder;
  the first 256 KB of a note. Read with `O_NOFOLLOW | O_NONBLOCK` (no link, no pipe).
- **When read.** Once at the start, so a task that starts is told of its project; then while its names
  show: on opening, then every 10 s, on a thread of its own. The setting is read live: another `notes_dir` is listed at once.
- **What the socket sees.** Every reply carries the state, so titles and paths are not in it, as
  meeting titles are not: `projects_bar` has each row's kind (`file`, `note`), `placed`, `modified`
  and its drawn rect. A later read-only request may give titles, as `calendar` does (below).

## The model

`ottospace-core::projects`: `Project { path, title, note, modified }` and `Projects { on, listed,
placed }`. `ordered()` is the rule: each placed path that is listed, in `placed` order; then the
rest by priority, due date, title, path. `title_of`, `note_of` and `due` are pure and
tested; the shell's `projects.rs` only lists the folder and reads notes.

`Action::SetProjects { on, listed, areas, ideas }` (the shell's): whether there is a notes folder, and a read. With `on`
false the section closes, as the Calendar's does without a feed. `Section::Projects` sits under
Repos; its `ListRow::ProjectEntry(path)`. Neither `layout.json` nor the state keeps it open across
a build without it.

## What a task's agent is told

- **At the start**, one line after the task's own words (`Model::project_line`): where the project's or area's note is, never
  its words, the title's among them: a note may quote others. A task of no project of the notes is told nothing; nor is a
  worker's (the file is on this Mac), a routine's run, or a draft of a routine or agent.
- **On a call**, its own `workspace` gives `project`: `title`, `area`, `path`, `note`, and its other open `tasks`.
  Another client's does not.
- **With no repository or folder** it works in the project's folder (a lone `.md`: the notes' top), kept in the
  task's file alone (`notes`), so its session goes on there. The box says `its notes folder`; its state gives no path.

## Slices

1. **The list** (this): flag, setting, model and order rule, the rail cell and the list (title,
   last change), the folder read in the shell. e2e on a made-up folder; a shots scenario.
2. **Drag and open.** Drag a row to place it (the reorder the Workspaces and Repos rows use; Esc
   puts it back); placed paths kept in `~/.ottospace/projects.json`, never in the notes. Opening a project (click, ↵): its note in a file viewer pane,
   read-only, as ⌘-click on a path opens one; a project with no note opens nothing and says so on
   its row. Opening counts as use for the row's age, not the order.
3. **Repositories.** Link a listed repository to a project, from either side (a project's ⋯ ›
   Link repository…; a Repos row's menu › Link to project…). Kept in `projects.json` with the
   order, keyed by the project's path; shown on both rows (the repo's name under the project, the
   project's title on the repository's heading). A renamed folder loses its links; ottospace may
   offer to re-link.

## Proposal: progress and next actions (not built)

From the canvas (C3), what can be shown with no bookkeeping:

- **On the row:** activity, 8 weekly bars of days with any change (folder files, commits in linked
  worktrees, its tasks' events); motion, never called progress. And its tasks by `#project` tag:
  "5 done · 2 open", the bar the Tasks section's Project view draws today.
- **In its hover card:** the note's checkbox count (`- [x]` of all) when it has any, and the linked
  worktrees' pull requests, as Repos reads them.
- **Next action, read:** the first unchecked item under a heading named "Next", else the first
  unchecked item in the note. Shown on the row; ticking it is the user's own act (their words, so
  it may be written).
- **Next action, proposed:** only inside a weekly review view (⌘P › Review Projects): one row per
  project, quiet ones first, each asking keep / choose next action / someday / done. An agent may
  propose next actions there, with the note and recent tasks as context; what the user picks is
  kept in ottospace's folder, linked to the note, never written into it.

## Open questions

- **A read-only `projects` request** giving titles and note paths to agents (as `calendar` gives
  meeting titles), labelled untrusted data. Recommendation: yes in slice 3, once links exist.
- **Front matter** (`status`, `repos`): read it when present, as C2.2 suggests? Recommendation: not
  until a slice needs a key; titles ignore it today.
- **Archive and delete** (moving a folder): both write to the notes folder. Recommendation: out of
  scope while the folder is read-only.
- **A project with no note:** open a terminal in its folder instead? Recommendation: no (slice 2
  opens notes only); revisit with workspaces that span a project and a repository.
