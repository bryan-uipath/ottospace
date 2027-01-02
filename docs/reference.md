# Taloplex reference

Everything beyond the [cheat sheet](cheat-sheet.md). Front page: [README](../README.md).
Install and update: [install.md](install.md). Working on Taloplex: [DEVELOPMENT.md](../DEVELOPMENT.md), [ARCHITECTURE.md](../ARCHITECTURE.md).

Taloplex is a macOS workspace that tiles terminals and real app windows in one window. It is for
people who run several coding agents and want them, and the apps around them, in one place.
Agents and tests can drive it over a local control socket. Rust + [GPUI](https://gpui.rs).

## Status

Early software, macOS only. What works today is below; tabs and layout come back after quitting,
terminals do not keep running. What is designed but not built: the
[roadmap](#roadmap-designed-not-built).

### Works today

| Capability | State |
|---|---|
| Split panes mixing terminals and real app windows | Works today |
| [File viewer](#file-viewer): a file in a pane (code, text and markdown typed into in place, markdown drawn with Preview, pictures), reloaded when it changes, vim's keys by a setting | Works today |
| Key bindings and a status bar showing the mode where nothing else shows where keys go (`APP`, `LIST`, `SELECT`, `COMMENT`, `DESIGN`; else a dimmed `NORMAL`) | Works today |
| [Status bar](#status-bar): where you are, what's next, who's working | Works today |
| [Toasts](#toasts): app-level messages as cards at the window's bottom right, over the panes (they take no room), their left edge and glyph red, amber or blue by level (error, warning, information) | Works today |
| Control socket and `ottospace ctl` for agents and tests | Works today |
| Terminal scrollback, mouse selection, copy and paste | Works today |
| Scrollbars on every list that scrolls, the key reference and a terminal's scrollback: drag the thumb, click the track to page (in a terminal a click beside the thumb is the terminal's). They follow the system's "Show scroll bars" setting. A list's edge fades where more lies beyond it; tabs past the second row's width scroll across | Works today |
| Visual mode: select terminal text with vi keys | Works today |
| Tasks inbox, by state: Needs you, Running, Sleeping (its agent's turn is over and it wakes itself, by its own timer, 5 minutes on or more: soonest first, its fact `wakes in 12m`; a shorter sleep stays under Running, saying so; not counted as working or needing you; its conversation ends with the same, why, and **Wake now**; a wake 2 minutes late puts it under Needs you. Claude Code's one-off timers: a repeating schedule or a remote worker's agent is not read), Later (what waits, soonest back first: snoozed ones, their fact when they are back, `back in 52m`, or `when it needs you` for one snoozed in its header; then captured or on hold), Done (last, folded). Headings fold (click, or ↵ or space in list mode). Each row is one line: its badge with the state dot (where it works, in place of letters: its open pull request's icon in its state's colour, a routine's clock for a routine's run, a branch for a worktree of its own, else a folder), its title (its priority before it unless `P3`, the default: `P1` red, `P4` and lower dimmed with their title) and one fact at the right: its checkout's open pull request (`#128` and its sign; a click opens it), else how long it has run, waited or been done (none under Needs you: the dot says it), a task on a paired machine with that machine's name before it; while its session works, a muted line under says what it does now (while its native conversation runs no call, a verb such as `Pondering…`, the same as the drawer's; its turn over while a background task it started runs, `waiting on a background task`, and its conversation ends with `Waiting · ` that task's words and how long it has run), a soft light sweeping across it while the task runs (never under Needs you; still under Reduce Motion). A click opens its conversation; hover it for its card (priority, state, what it does now and its model, the machine it runs on once one is paired, tags and counts of paths, skills, references and captures, filed, started, agent time, workspace, tokens by model, context) and for Snooze (a menu: 1 hour, 3 hours, tomorrow 09:00) and Done (dismiss; Cancel on a task never started) buttons; a done task's row has Clear alone (off the list, as `x`; only yours: a socket client's click is refused), and a task done 7 days clears by itself unless its space is open or it is in the drawer; hold is `h` in list mode. After one of those by mouse, a line at the top offers Undo for 6 seconds. A right click on a row: Rename (typed in the row: ↵ keeps it, Esc does not, empty gives the title back), Set project… (once there is a project: its menu lists them, its own checked, `no project` first) and its priority (`P1` to `P5`, and its own past them, checked; the inbox sorts by it); your name wins over the title and the summarizer's (`task_names`), and its conversation's header shows it over the prompt. Kept in `~/.ottospace/tasks` | Works today |
| Tasks by machine: Machine beside State \| Project, once a machine is paired (`workers` flag). A foldable group a machine, as a project's: this Mac first, then each paired machine in Machines' order, then those of a removed one. Its + opens the new-task box with that machine picked | Works today |
| Tasks by project: State \| Project in the section's header, kept in `tasks_view` in the settings. One foldable group a `#project` (a task of none: its listed repository's name), named without `#`, one whatever the case of the letters, by name, with a bar of its tasks' states (hover for the numbers), its open tasks under a caption a state (`Running · 2`: needs you, running, sleeping, later), then a folded "Done · n"; the tasks of neither last. Its + opens the new-task box with that project, or repository, picked. Under the list: `Today  n done · n running · agent time` | Works today |
| A task's progress, kept in its file: when its agent started and when it was done, time at work (activity until a quiet gap of two minutes), and tokens by model (input, output, cached; a sub-agent's apart), summed from its sessions, so they outlive the session files. Tokens only: no prices | Works today |
| "Pop next" (⌘J): the conversation of the next task that needs you; the tab on show stays | Works today |
| Sessions in the Tasks section: the Claude Code and Codex sessions of the listed repositories that are no task's (one you started by hand in a terminal). Under Elsewhere, each row is one line: a dot lit while it works, its title (else its repository) and its runner; hover it for its card (repository, what it does now, model, when last active, its pane). Listed: the last 7 days. A click opens its conversation in the drawer (`claude --resume`, `codex resume`), unless it is at work in another terminal; Track makes a task of one; Hide removes it until the next start | Works today |
| A task's agent in the right drawer: ↵ in the new-task box, or Start agent in the drawer, starts its agent (`claude` or `codex`, by its `@agent`, else `default_agent`) beside the workspace, which stays as it is. A click on a task only shows its conversation; Resume session goes on with one that ended. See [Flow of a task](#flow-of-a-task) | Works today |
| The native drawer runs `claude -p` (stream-json) or `codex app-server` and draws the reply itself: markdown (headings, emphasis, lists with their marks on one edge, quotes, tables; inline code in monospace on one box, still code inside bold), code blocks with Copy (a `text` one wraps, no label; any other scrolls across), links that open only on your click (web pages in a web pane beside, ⌘-click in the browser; files of the task's repository revealed in Finder; an HTML file's path, in code too, in a web pane; a right click for Open link, Copy link), local images of the repository as thumbnails (a click shows one big over the window, ← → through the message's, Open in Pane; ⌘-click a viewer beside), a run of two or more tool calls as one closed group (its title the first call's description, else how many; a braille dot a call, done green, failed red with how many, a spinner while one runs; how long its calls took, `6 calls · 48s`; only your click or its sneak label opens it), a pane the agent opened (`open_file`, `web_open`) as a row of its own, `Opened out/report.html`: a click goes to that pane, or opens it again once closed (`Reopen`), so too a task it filed (`Filed “fix zoom”`, how it stands; a click opens it) and a setting it proposed (`Proposed opacity`, at the foot with its buttons while it waits), tool calls as compact rows that show what ran (a command in monospace with its description under it, a file relative to the repository, a search's pattern, a fetch's host, a query, a sub-agent's description with its own calls indented under it; a click opens a command whole with what it printed) and at the right how long each took (`41s`; a running one's clock, `0:41`), a background shell or sub-agent as its call's one row, running until its task ends, what the CLI says besides as muted rows (a subtask with no call of its own, a call denied by your settings, a notification, a model fallback), a file edit's change as a diff card under its call, a working row while a turn runs (the call it waits on, else a verb that changes every few seconds, `Pondering…`, then its time and, once counted, the turn's output tokens, sub-agents' too, `(0:58 · ↓ 4.2k tokens)`; a soft light sweeps across it while the agent works, still under Reduce Motion), Copy and Copy as Markdown on each message, and a composer (↵ send, ⇧↵ or ⌥↵ new line; it wraps and grows to 8 rows, then scrolls). Permission requests are cards: Allow this one request as shown, or Deny (with a message if you like); a request too long to show is opened in full before Allow is offered. When the agent asks you (Claude Code's `AskUserQuestion`, Codex's questions), a question card instead: each question with its options and an Other… row for your own words, several as tabs with a Review; ↵ answers (and goes on, or sends), Esc declines. btw (`side_questions` flag; ⌘⇧K): a side question to the running agent in a column beside the conversation, answered without entering it; "Use as my answer" fills the card's Other… or the composer, unsent. The model at the drawer's foot is a menu of Claude's models: a pick switches the running agent from its next step, mid-turn too, and its resume runs on it (a task keeps it in its `@agent` tag). `Chat \| Terminal` in the header switches to the CLI's own TUI and back on the same session. A session at work in another terminal is watched read-only (what it calls and edits, and your messages and its replies as a chat shows them; "Watching · updates per message" in the header, "Ended · 3d ago" once nothing holds it, "Not updating" while its file cannot be read), with Take over once it is idle; held by an agent an earlier Taloplex left running (it quit without stopping it), Take over stops that agent and goes on here. Codex supports one-time approvals and denials. Denial messages, side questions and switching models mid-chat are Claude Code only. Text in the transcript selects as in a text field (drag, double-click a word, triple-click a line or paragraph, ⇧-click extends; ⌘A all of it, ⌘C copies, Esc clears), and Copy on hover copies a message, a reply, a code block or a call's input or output. An opened call's input wraps, JSON pretty-printed. In the web build a page of Taloplex's own (bundled, no network) draws it: its transcript, header, composer and cards; and the new-task box, its where and who as one-click rows; without Chromium its place says why it is not running, with Relaunch, and whether a request waits (no key answers one you cannot see) | Works today |
| New task (⌘N), in the drawer: a title line and, if you like, more lines after it (⇧↵ or ⌥↵), with [tags](#tags): `#project`, `>repo`, `@agent`, `/path`, `$skill`, `p1`–`p9`, the agent's picker in its edge (the default agent shown from the start; its list: the default, your saved agents, then each runner and its models), pickers for project and repository under it, and one line of keys (`↵ start · ⌘⇧↵ later · ⌃G editor · Esc`); the tags show on demand ("?", ⌘/). A `/path` stays in the title the agent reads, and a folder taken from its dropdown is where the agent runs; `$skill` is stored and shown, nothing acts on it yet | Works today |
| Home screen (Welcome): under the house and the word Welcome, what goes there (Open an app ⌘E, Terminal ⌘D, Browser ⌘B, New task ⌘N: each key a cap, as the keymap has it; a row's click does what its key does; a held ⌘ lights its caps), the tasks that need you, and each listed task as a node on a lattice (left to right by project; within a project the older task is farther). A click on a node or a row opens its conversation. A place with nothing in it shows one empty state, the same everywhere (see [Empty places](#empty-places)). With nothing open at all, the drawer shows a new task by itself | Works today |
| Home: the welcome screen, off the top row. It holds no pane: what you open there (a pane, ⌘T, a Repos row) gets a new workspace, selected; ⌘N there gives the task a space of its own. Tabs of nothing (a dismissed task's, a client's) go to the workspace selected last. Its screen is the home screen. Go to Welcome (palette, View menu); closing the last space shows it too | Works today |
| Two rows of tabs: the top row holds each open task (its badge, where it works as on its row, and title) and workspace (its name; holding one app pane and nothing else, that app's icon, else a small dot). Each says what goes on in it by the Repos dot's rule: a task's badge border breathes slowly while its agent works and is amber while it needs you; a workspace's dot is lit (and breathes) while a session works in its worktree. Under Reduce Motion nothing breathes: lit, and a working badge carries the working dot; One selection: the drawer shows the selected task's chat. × hides a task or a workspace (nothing stops); its row opens it again. A right click on a tab: Rename, Close (as its ×); a double-click on its title, or Rename Tab (palette, File menu), renames it too: the name is typed in the tab, ↵ keeps it, Esc does not, and empty gives the automatic title back. Your name wins over the automatic one from then on and is kept between runs. A right click on a workspace on the top row: Rename (typed in its item). The spaces share the row evenly, as a browser's tabs (the selected one keeps room for its title); narrow, only the selected one has its ×; narrower, the others are their icons alone (a task's badge, a workspace's two letters, lit at their corner while work goes on), the title on hover; shorter still, those that do not fit are a count (+3), and the selected one always shows. Drag a tab onto a task to move it there | Works today |
| Tabs, each with its own split tree | Works today |
| Pane picker: choose a terminal, a running app, or (once you type) any installed app for a new pane or tab | Works today |
| Icon rail with a secondary bar | Works today |
| Repos: each repository's name over its checkouts, one line each (a dot for what happens there: grey while idle, lit in the task's colour while its agent works there (in the working colour for a session no task has), amber while a task there needs you, one short pulse when a commit lands (none under Reduce Motion); the branch; `default` on the repository's own folder; `done` and × in the dot's place on a worktree the new-task box made, once its tasks are done or dismissed, their agents stopped, its branch's pull request merged at its commit (or it never had one; an open one, one closed unmerged, or pull requests not read yet, keep it), and no terminal or session is in it: × asks Delete worktree…'s question; also on any other listed worktree (yours, an outside session's, another tool's) whose own pull request merged at its commit, none open, nothing working in it and not locked. The header's `N done` (or Delete Done Worktrees… in the palette and the Panes menu) asks once for all of them: "Delete N done worktrees?", their branches named, ⌘↵ deletes each without `--force`; one toast says how many went, and names those git kept and why; its open pull request's mark, else a linked worktree's merged one (a violet merge icon and `#N`; a click opens it); the badge of a task there not done). The chevron folds a repository (a count while folded, then one dot for its checkouts: amber while a task there needs you, else lit while one works, none while all are idle; no pulse; kept in `layout.json`; shown while a task there runs or needs you). Open a terminal in one. Opt-in, in your order: + in the bar's header (Local folder…, the folder picker, ↵ at once; or From GitHub…: paste `owner/name` or a GitHub link, see the full destination `<clone_dir>/<name>`, ↵ clones it with your `gh` and lists it; refused if that folder is there; it is cloned into a hidden `.ottospace-clone-<name>` beside it and moved into place only once done, never over a folder that came meanwhile; Esc stops a clone and removes that hidden folder, a click outside hides the dialog while it goes on), a dropped folder or Add Folder to Repos adds a repository to the end of `repos`; a name dragged to another place moves it there in `repos` (a pinned one among the pinned; Esc puts it back); a folder of repositories from older settings is one folded group. At a name's end, always: → goes to the repository's own folder, as a click on its `default` row (folded or not), and opens the new-task box there for that repository. On a name under the pointer, + opens the new-task box for that repository, over the workspace you are in, the trash stops listing it (asked first while a task works there; the status bar says nothing on disk changed), and ⋯, or a right click, has New worktree… (`worktrees_dir`) and its [task limit](#status-bar). A right click on a checkout's row: Open in explorer ([File explorer](#file-explorer)); on a linked worktree's also Delete worktree…, after a question that names its branch and full path (⌘↵ or its red Delete worktree deletes, ↵ alone does nothing; Esc, Keep it, ×, any other key or a click outside keeps it); `git worktree remove`, never `--force`, so a worktree with changes stays and the notice says why; its branch stays; no Undo. Not offered on the repository's own folder; dimmed, why in its tooltip, while a terminal is in it, a task works there (not done, or its agent runs) or it is locked. Lock worktree or Unlock worktree: `git worktree lock` or `unlock` | Works today |
| List mode (⌘⌃E): drive the bar with the keyboard | Works today |
| Sneak mode (⌘; or ⌘⌃G): a letter label on each of Taloplex's own controls, and on the buttons and text fields of the focused app pane; typing it clicks the control, presses the app's button, or focuses its text field | Works today |
| Scrolling over an app pane you are not in enters it (`APP`), as a click does, and that first scroll reaches the app | Verified on CI (`e2e-apps`): the wheel enters, the window comes up under the pointer and the canary receives the first scroll |
| [Command palette](#command-palette) (⌘⇧P): every command of the menu bar by name, with its key; a Developer group | Works today |
| [Go to](#go-to) (⌘P): a task, done ones too, by its name, number, pull requests, prompt, repository, worktree, state or what its panes show; a workspace or a listed checkout; ⌘P again for the files of the checkout on show | Works today |
| [Accessibility inspector](#accessibility-inspector): a hosted app's accessibility tree in the right drawer's place, read-only | Works today |
| [Zoom out](#zoom-out) (⌘⇧\\): every tab of the workspace on show as a tile on a grid, each a live miniature; arrows select, ↵ goes in, Esc goes back | Works today |
| Capture (⌃⌥⌘Space, from any app): a frozen picture of the pane in use to circle and write on, collected as pills in the new-task box; the task it becomes has a brief with the pictures, the notes and the text under each annotation (`task_brief`), and its agent is told the brief's path. Kept in `~/.ottospace/materials` | Works today |
| Workspaces: ⌘T on Welcome makes a new, empty one; × or its last tab closed closes it, with Undo on a toast. One open at quit comes back with the layout, with its name, worktree and task | Works today |
| Tabs and layout come back after quitting: every tab (with its task and workspace), its splits and sizes, focus, the tab on show, the section and the drawer; terminals start again in their folders with their last lines and an offered command; running apps' windows go back in their panes. See [Restoring the layout](#restoring-the-layout) | Works today |
| `settings.json`: terminal font, repository directories, tasks folder, apps to offer, window rules | Works today |
| [Meeting timeline](#meeting-timeline): a calendar feed (`calendar_ics`) as a thin band of the workday above the status bar, a tick for now; a soft pulse as one comes near; a meeting notice on a toast, a notification and a sound when one has started and you are in no call | Works today |

### Roadmap: designed, not built

None of these is in the app today.

| Capability | State |
|---|---|
| Other key modes: insert | Designed |
| Tasks: a brief pane | Designed |
| Focus blocks: hide Slack, with an agent that can break through | Designed |
| Fast app switcher | Designed |
| Workspaces: the URL, channel or document each app showed; a workspace on the rail | Designed |
| TypeScript scripting, with contextual quick actions in an action deck (Zoom meeting layout, spin for stand-up) | Designed |
| Hide private panes while screen sharing | Designed |
| Session restore beyond the layout: what each app showed (URLs, channels, documents) | Designed |
| Terminals survive quitting and updating (the programs in them keep running) | Designed |

## Requirements and permissions

- macOS 15 or later.
- Accessibility permission for the terminal that launches Taloplex: System Settings > Privacy &
  Security > Accessibility. The app exits at start without it.
- Screen Recording permission for the same terminal: System Settings > Privacy & Security > Screen
  & System Audio Recording. macOS asks for it at launch, when Taloplex lists running apps.

An installed `ottospace` command uses the permissions of the terminal you run it from. The app
bundle asks for them itself: see [install.md](install.md).

## Keys

Short version: [cheat-sheet.md](cheat-sheet.md).

| Key | Action |
|---|---|
| ⌘D | Split right, new terminal. The edge between panes slides there (0.18 s), and back when one closes: the panes are at their size at once, so keys never wait. At once under Reduce Motion and beside an app's own window |
| ⌘⇧D | Split down, new terminal |
| ⌘E / ⌘⇧E | Pick what goes in a new pane, right of / below the focused one: a terminal, the [code city](#code-city) of the checkout on show (Code city), a file (File…: the open panel, then a [file viewer](#file-viewer)) or a running app. A running app lists "New window" next (only an app named below, or one with a menu item titled "New Window"), then its windows (every copy's, when the app runs twice), a pop-up it floated too: each by title (windows of one title also by size, display or kind, as offers say: [App panes](#app-panes)), "in pane N" if a pane holds it (choosing that one shows its pane). A window of the list is shared: given back when its pane closes. New window opens one of the app's own (Chrome, Edge, Brave and other Chromium browsers by `--new-window`, VS Code and its forks by `-n`, Safari, Finder, Terminal and iTerm2 by an Apple Event, any other app by its "New Window" menu item); it goes to the tab it was asked from, even if you moved on; it is owned: closing its pane closes it, asking first when the app says it has unsaved changes. No window within about 3 seconds, or an ask that failed: a toast says so. Type to filter: then every installed app that matches is offered too, under "Not running"; choosing one starts it in the background. ↑/↓ or ⌃N/⌃P move, ↵ opens, Esc closes |
| ⌘W | Close the focused pane |
| ⌘⌥←/→/↑/↓ or ⌘⌥H/L/K/J | Focus the pane in that direction. Past the leftmost pane, ← goes to the open section's list (on the row it was left on), then to the left rail; with no section open, straight to the rail. Past the rightmost pane, → goes into the drawer's conversation (as ⌘L), or the accessibility inspector's rows while it has the drawer's place. On the rail ↑/↓ move (its cell gets a pink ring), → and ↵ open it; ←, or Esc, goes back to the pane you came from. Only your own keys cross: a client's move stops at the panes |
| ⌘] / ⌘[ | Focus the next / previous pane |
| ⌘⌥⇧←/→/↑/↓ or ⌘⌥⇧H/L/K/J | Resize: move the focused pane's split that way |
| ⌘⌃= | Even out the splits of the tab |
| Drag the divider between two panes | Resize those two: every other divider stays where it is, until a pane reaches its least (a tenth of its split) and pushes the next. Double-click evens it out with its row. Esc during the drag puts it back. A hosted app's window is sized once, on release. Yours alone: a client resizes with `resize` |
| Drag any space on the top row | Move it there. Any tab goes anywhere; the workspaces have one order, kept (the top row shows the open ones in it). A task's or a session's tab of no workspace keeps its place on the top row, the workspaces' tabs taking the other places in their order, and dragging past it changes it not. A new workspace's tab goes after the one before it in that order, any other new tab last. While carried it is not drawn: the others close up, and a bar shows where it lands. Release drops it, Esc or a release elsewhere puts it back; a press that moves under 4 points is a click. The first drag ends the order by name: it is yours from then on, kept in the layout, and a new one goes last. A press on a space or a button there never moves the window; the top row's empty part and a header's title do. Yours alone |
| ⌘⌃0 | Fit the focused pane to its app's window, when the app refused the pane's size |
| ⌘⌃←/→/↑/↓ or ⌘⌃H/L/K/J | Swap the focused pane with its neighbour on that side |
| ⌘⇧⌥1 … ⌘⇧⌥9 | Move the focused pane to that tab on the bar. US keyboard layout only |
| Drag a pane's header | Onto another pane's edge: split there. Onto its centre: swap. Onto a tab: move there. Esc cancels. An app you are in is parked: click it to go back in |
| ⌃⌘F | Fill the whole display, over the menu bar and the Dock; again to restore. The window's green button (Window ▸ Zoom, a title bar double-click when the system's setting is Zoom) and the expand button at the top row's right do the same: there is no zoom to the visible frame, and no native full screen, which would put Taloplex on a Space of its own where apps' windows cannot follow. While Taloplex is in front the bars stay away until the pointer reaches their edge. In an app pane the app's menu bar and the Dock come back, over Taloplex's top row and bottom edge: nothing moves, and the app's window stops at the Dock's top. Dragging the window ends it. On at quit, on at the next start (`layout.json`); only your own key, click, menu or palette turns it on. [Measured](ai/fill-display.md) |
| ⌘⇧↵ | Zen: the focused pane alone over the whole display, the rails, the sidebar, the top row, the status bar and the other panes hidden; again, or the button in its header, brings all back as it was. Hidden panes run on. ⌘] and ⌘⌥ arrows show the next pane alone, ⌘J and ⌘P what they land on. Your split, sidebar or ⌃⌘F ends it; a pane an agent opens waits behind it, and so do notices that answer no step of yours (a meeting's card, the settings'); failures and unsaved work still show. Not kept over a restart. In the [editor on a message or a new task](#compose-in-the-editor) (⌃G), that editor alone. In the new-task box the key files the task for later. Only yours. Also View ▸ Zen and the palette. [Design](ai/zen.md) |
| ⌘⌃A | Debug: outline the focused app pane's accessibility targets (parked panes only) |
| ⌘/ | The keys, by what you are doing, the ones you have not learned first; in list or visual mode that mode's own keys come first. A bar under a key shows how much you use it. Keys you use often fold into `Known · n` at the bottom: a click or ↵ opens it. A key unused for about eight days comes back up. In a small window the list scrolls: J / K or the arrows, space or Page Down / Page Up, Home / End |
| ⌘⇧P | [Command palette](#command-palette): run any command of the menu bar by name. Type to filter, ↑/↓ or ⌃N/⌃P move, ↵ runs, Esc or ⌘⇧P closes |
| ⌘O / ⌘⇧O | [File explorer](#file-explorer) of the checkout on show, right of / below the focused pane |
| ⌥⌘I / ⌥⌘⇧I | In the web bundle: the focused page's DevTools in a pane right of / below it (also Open DevTools right and Open DevTools below in its header's ⋯, and Inspect Page and Inspect Page Below in the Pane menu and the palette); one open already is focused, and on DevTools the key goes back to its page. Chromium's own DevTools page, connected to the page through a WebSocket on 127.0.0.1 at a secret path. Its page closed, the pane stays and says so; a restart brings it back empty |
| ⌘B / ⌘⇧B | In the web bundle: a web page right of / below the focused pane, its address to type (also Web page in ⌘E's list, New Web Page and New Web Page Below in the Pane menu and the palette); ⌘B or ⌘L on a web pane: its address. A web pane's header has ‹ › ↻, ↗ (the page, or local file, in the default browser, the pane kept) and its address: click it to type another (`http`/`https`; a bare host gets `https://`, one with a port or a local one `http://`; a local file as `/path`, `~/path` or `file:///path`, yours to open, never a task's), ↵ goes there; anything else stays typed and a toast says why. Its profile chip picks the logins and cookies it uses: `default`, a profile made before, or New Profile… (a name of letters, digits, `-` and `_`); each profile is kept in `<home>/web/profile-<name>`. Agent Permissions… there, or in the pane's ⋯, says what agents may do in it (`web_profiles`). A page on this Mac (`https://localhost`, `*.localhost`, `127.x`, `[::1]`) loads with a certificate no one trusts (a dev server's self-signed one) where the pane was sent (your address, a task's `web_go` or `web_open`) or from a page on this Mac; a page from elsewhere never takes it, or a form, to one. Chromium keeps that pass for the host and certificate in the profile, so the page's requests to it load too; another self-signed server it calls (an API, a WebSocket) is refused unless opened once the same way. Anywhere else Chromium refuses the certificate. Its ⋯ has Open DevTools right and Open DevTools below (⌥⌘I, ⌥⌘⇧I), and Import Sign-in from Chrome…: the sites you tick (a filter and Tick N tick many at once) of a Chrome profile, their cookies copied into the pane's profile; no Refresh yet (`docs/ai/web-sign-in-via-chrome.md`). Imported cookies are kept under Chromium's fixed key, not your Keychain. A session cookie lasts until a quit unless `web_session_cookies` is on. A page on the internet that loads from this Mac (`localhost`) or your local network asks first, on a card over it: Allow lets the site reach any server there and Block none, both kept for the site in the pane's profile until its ⋯'s Ask Again About Local Access; ×, or a minute with no answer, fails the request and the next load asks again. Yours alone to answer. What else a page may ask (notifications, your location, the clipboard) is refused |
| ⌘P | [Go to](#go-to): a task, workspace or checkout (↵ goes there; ↵ at once: the one before); ⌘P again or `/` for the files of the checkout on show, Tab for the highlighted one's (↵ opens, ⌘↵ below); `>` for the commands |
| ⌘, | Open Settings: `settings.json` in the [editor](#file-viewer), in a tab of its own (see [Settings](#settings)) |
| F18 | From any app: take the keyboard back and bring Taloplex forward (a click on Taloplex does too) |
| ⌘⌘ | Say anything, from any app or Taloplex: Ask's card shows what it hears (hands-free, on this Mac); ↵ or a pause asks your words, as typed into Ask; ⌘⌘ again adds to what you asked, before it is answered or over a proposal, and replies to an answer; Esc cancels. A task you ask for starts at once, in a new worktree of the repository you are in (or the one you name), which goes when the task is done; say "later" or "not yet" and it is only filed. A repository or agent the dispatcher picked itself waits for ↵. A message to a task names it on the card, with New task beside Send. While this Mac is busy (CPU or memory at 90% or more), the card asks first whether to start it on the paired worker with the most room that shares the repository (`workers` flag; under 70%, none of your tasks in its checkout of that repository there), and so while it runs as many tasks as it may (`max_running_tasks`): Start there ↵ works in a worktree there if one can be made, else in that machine's own checkout; Start here (Wait in line, at the limit) keeps it on this Mac; "here" or "on this Mac" in your words asks nothing. "Idea: …", or words that are only a thought to keep, go to your [ideas](#projects) (`raw/ideas`). "To-do: …", or a thing you are to do yourself ("remind me to …"), is added to your [to-do note](#to-dos), with Undo on the card; in words the dispatcher wrote it waits for ↵. A task may go under any project or area of your notes. An answer or a question is replied to with ⌘⌘ (Reply), made a task (Make it a task; ↵ too in Taloplex, half a second after it shows, in an empty pane or a conversation with nothing written, until you type or click elsewhere; a terminal, a page, a file or a question there keeps its ↵), or answered by its choices. While it listens the card takes the keyboard, even from another app (Taloplex stays where it is), and gives it back to that app once it stops listening. An answer, a question or a failure stays until you close it (Esc, ×, or ⌥Esc from another app or a terminal); what was done (sent, filed, snoozed) closes by itself in 4 s. A proposal (words the dispatcher wrote) waits 30 s for ↵ to send it, Esc to drop it (from another app ⌘↵, ⌥Esc), then moves to Needs you (⌘J) if it is a message, a new task, an idea or a to-do; a window, a setting or any other change is dropped, a toast saying so. Left while you were in another app, its card comes back when you do (within 10 minutes; after that the toast says it was not done). The toast of one kept names it: "Send to Fix login? ⌘J". The card says how long it stays, with a bar; your pointer over it stops the time. ⌘⌘ always listens at once, in place of what the card shows. Esc while it listens drops your words. "Clear the card" or "never mind" closes it, no dispatcher. The card keeps its width and its top edge at every step; its head says the step (`Listening`, `Start this task?`, `Started …`), each button names what its key does (`Start task ↵`, from another app `⌘↵`; `Close esc`, `Cancel esc`), and it says where typing goes: `keys here`, `keys in your app` or `keys in your pane`. While the dispatcher answers, the card has Reply (⌘⌘, adds to what you asked), Make it a task (a click: your words start as a task at once, and what the dispatcher answers later does nothing; no key yet, so an early ↵ starts no agent) and Cancel (Esc or ×). A proposal kept in Needs you is in a task of the dispatcher's, titled with your words, and is sent only by its Send. It waits there over a restart. The card shows a step bar and a line for each thing that happened; a click on a line opens its exact text (what the dispatcher was given, what it answered; a look-up opens to plain words first), and the card then stays longer (what was done, 2 minutes; a proposal, its 30 s again). The task it went on in has the same as a block right above the message it sent, folded to one row once you leave; words the dispatcher wrote, left on the card, wait there with Send and Drop. One agent handing a task to the next leaves such a block too. ⌘⌘ starts the dispatcher's kept router as it listens, so the answer comes in about a second. The card floats on the display with the pointer, over any app, and Taloplex stays where it is: no plain key is taken from another app but while it listens. It also changes Taloplex itself: a setting ("hide the Dock") is shown with its value now and saved on ↵, never one that grants, starts programs or is private; windows are arranged ("Slack on the left, Chrome on the right"; "undo" puts them back; "bring Slack back" brings a running app forward at once, though its name was misheard; one to start under a name you did not say waits for ↵); and a command runs ("split this pane", "hide the sidebar"), one that closes or covers something on ↵. |
| ⌘T | New tab in the focused pane, empty: ⌘E picks what goes in it; what the pane showed is kept behind it. On Welcome: a new, empty workspace |
| ⌘1 … ⌘9 | Select a tab of the focused pane |
| ⌘⇧] / ⌘⇧[ or ⌃Tab / ⌃⇧Tab | Next / previous tab of the focused pane |
| ⌃- / ⌃= (or ⌃+, ⌃⇧-) | Back / forward through the spaces visited, as a browser's history: the last 10, closed ones dropped. In a file a definition led to (F12), ⌃- goes back to where it was asked first. Go Back, Go Forward in the palette. ‹ on the top row goes back; a right click or a hold lists them, nearest first; › beside it goes forward |
| ⌘⌃W | Hide the selected task: it leaves the top row and nothing in it stops; its row in Tasks, or go-to (⌘P), opens it again. On a workspace: close it, Undo on a toast for six seconds. Not Home |
| ⌘⇧W | Close the tab and its panes |
| ⌘⇧\\ | Zoom out to every tab of the workspace or task on show, as tiles on a grid; again, or Esc, back to the tab you came from. Arrows or H J K L select a tile, ↵ or a click goes into it. See [Zoom out](#zoom-out) |
| ⌘= / ⌘- / ⌘0 | Zoomed out: the canvas nearer, farther, every tile fitted. Elsewhere nothing |
| ⌘Q | Quit. Asks first while a terminal runs something (a program in front of its shell, or a background or stopped job) or an agent runs ("Running"), or a draft has words ("Unsent": an unsent message, the new-task line, a capture, a card's typed answer, a btw question, a message in your editor; never one of only spaces). Click a draft's row to go to it. ↵, Q or ⌘Q again quits; Esc, any other key or any other shortcut cancels and does nothing else |
| Wheel / trackpad | Scroll a terminal back through its history |
| ⇧PageUp / ⇧PageDown | Scroll a terminal a page |
| ⇧Home / ⇧End | Top / bottom of a terminal's history |
| ⌘K | Clear a terminal: its history and the screen above the prompt (not in vim or less) |
| Drag / double-click / triple-click | Select text / a word / a line in a terminal. ⇧-click moves the selection's end to the click. A drag held past the top or bottom scrolls the history. The selection stays through new output until a click in the pane, Esc, or output written over it |
| ⌘C | Copy the terminal's selection: a wrapped line as one line, trailing spaces trimmed, no newline at the end. The copied cells pulse once (scrolled out of view: the pane's border does), held still under Reduce Motion, and the pane's header and the status bar say "Copied 3 lines" for 2 seconds. Nothing selected: ⌘C does nothing (Edit ▸ Copy is off). In a [text field](#keys): its selection. ⌘X in a terminal does nothing |
| ⌥⌘C / ⌥⇧⌘C | A program in the terminal asks to copy: Copy / Always for this pane |
| ⌘V | Paste into the terminal, or into the open text field. Into a terminal: line breaks become ↵, other control characters are dropped, bracketed when the program asks for it. Text with a line break goes at once, as in Terminal: bracketed, the program holds it until your ↵; not bracketed (a plain shell prompt), each line runs. The pane pulses and says "Pasted 4 lines". Only your own ⌘V pastes: a socket client's is refused |
| Drop files | Files or folders dragged from Finder onto a terminal: the pane takes the keyboard and their paths are typed in, each in single quotes (a `'` as `'\''`), a space between and after, no ↵ (you press it); bracketed when the program asks for it, so Claude Code and Codex take them as pasted file paths. A name with a line break or another control character types nothing, and the pane says so. The quoting holds where a word starts: dropped inside a quote you already typed, the shell reads the text as it would anything typed there. Without bracketed paste the text arrives as keys, so a shell's own key bindings apply (as in any terminal). An image is its path, never read. Onto the drawer's message box: the same quoted paths go into the message. Only your own drop |
| ⌘N | New task, in the drawer. Type what needs doing, with [tags](#tags): `#project`, `>repo`, `@agent`, `/path`, `$skill`, `^reference`, `p1` to `p9`; a dropdown finishes the one at the cursor. ↵ adds the task and starts its agent; ⌘⇧↵ adds it for later; ⇧↵ or ⌥↵ starts a new line (the first line is the title, the rest is asked after it); Esc closes. The line is on top, with what it will point at and + (attach files) inside its field; under it one line says what ↵ will do with it as it is. "?" under it, or ⌘/, shows the tags a line may hold (a click on one types its mark); ⌘/ again shows every key. The box starts its task in the workspace it was opened in (by `Existing branch` or `this workspace`; by default in its own, of that one's repository or folder): if you switch space while it is open, it stays open and says "This task goes to A · Switch to B"; Switch, or ⌘N, brings it to the one on show. [Its keys](#keys) |
| ⌘L | On a focused web page: its address to type, all selected; again selects it all again. Anywhere else: the keyboard into the drawer's conversation, or back to the workspace. From a web page the conversation is ⌘⌥→ past the rightmost pane, a click in it, or Type in the Conversation (Tasks, the palette). An agent's request there has the keyboard (`a`, `d`, 1–9, ↵) only where you put it yourself: no socket client or agent moves it onto one that waits, and where one moved it before the request came, it goes back to the pane you were in as the request comes. Nor does your ↵ in a list or menu one opened, or in a list whose rows changed under your selection: it shows the conversation, and ⌘L or a click goes in. An agent shown in its own terminal may ask at any time, so no client puts the keyboard there |
| ⌃G | In the composer or the new-task box: its text in Taloplex's own editor, in the drawer, in the conversation's place: vim's keys (`editor.vim`), undo, long lines wrapped. ⌃G again, ⌘S or **Back**: the text is back in the composer, nothing sent; the same text leaves it as it was. A request that arrives meanwhile waits: a line under the editor says so, and you answer it in the conversation once the editor closes. The text goes back to the conversation it came from, wherever you went; its task dismissed, it is put on the clipboard and the status bar says so. Also Edit Message in Editor (Tasks, the palette), and the new-task box's editor button. Only yours: a socket client's ⌃G opens nothing, and its keys reach neither the editor nor a card. See [Compose in the editor](#compose-in-the-editor) |
| ⌘⇧R | Collapse the drawer into its rail, or open it again (with no chat: the transcript). The agent and the transcript go on, and the rail always shows. Also the → at the right end of the drawer's header (its key in the tooltip). Collapsed, a click on a rail item, ⌘⌥] / ⌘⌥[ or the [agent chip](#the-agent-chip) opens it too; open, a click on the item it shows collapses it, as on the left rail. It opens what it collapsed: the transcript, or the new-task box. Only yours: a socket client's is refused; its ⌘N, a + or `compose` opens the drawer with its draft |
| ⌘⌥R | Pull the drawer out over the panes, to an edge of them that still shows, or back to its width; eased (a cut under Reduce Motion); no pane moves. Also the drawer's \|← beside its → (\|→ while pulled out), and Pull the Drawer Out or Back in the palette. Kept for every task (`layout.json`'s `drawer.wide`). Only yours: a socket client's is refused |
| ⌘⇧G | Open or close the Changes section: the workspace's staged, unstaged and untracked files, then its branch's. With the `side_rail` flag on, the code view (⌃⌘C) in its place |
| ⌃⌘C | The Code button in the top row (`side_rail` flag): the workspace's code city and changed files. With a second display they open there, as by the side rail's own Code button. The key gives its files the keyboard too, open already or not: `j` `k` or the arrows move, ↵ opens a file's diff or folds a folder, Space marks it read or not (in its diff: read, and on to the next not read), Esc goes back: to the files, then to where you were. Pressed there, it closes. With one, they take the panes' place; `j` `k` ↵ go through the files as there; ⌃⌘C, the button, ⌘W or Esc brings the panes back as they were, as does opening or going to one. Kept per workspace. A bar over the files says how far you are, a piece a file, as a Review's does; the open diff's changes are marks in its header, lit as you see them. Over the files, the pull request that shows and how its checks do (`#684 failing`), which ones on hover; a click opens it. GitHub is asked for new pushes and checks every 5 minutes; ↻ beside it asks now (your press only; its tip says when it last was; amber, that it failed and why). With `pr_threads` on, its description is the first page, over the files, with a box of its own (`[f` from the first file goes to it). Uncommitted files are listed above the branch's committed ones, each with its own diff. The button shows the lines of both; with little room, its icon alone, the lines in its tip. For a task on a machine (`%`) with a worktree of its own there, both are that worktree's, followed as its agent works; what is not committed there is listed with what is |
| ⌃⌘O | Move the focused terminal, conversation or web page to the second display (`side_rail` flag), in place of the side rail's code city; again, or its header's Bring back, and it is back in its place. One at a time: moving another sends the first home. The line at the window's bottom goes to it or brings it back. It stays there as you switch workspaces; going to it brings its workspace forward. Also a pane's ⋯ menu, View and the palette. Only yours; not kept over a restart |
| ⌘⇧L | Collapse the sidebar into the left rail, or open it again on the section open last. A click on a section's icon opens it; a click on the open section's icon collapses it again. Its right edge drags its width; the pin in its header docks it beside the panes. In a short window, where the rail's tools (Skills, Calendar, Changes, and with tabs in panes the transcript) would leave the sections above them less than two cells, they fold into one … cell, which carries their marks (a meeting near, a recording): its click, ↵ or → on it, or its sneak label, lists them beside it, an icon and a name a line; Esc or a click elsewhere closes the list |
| ⌘⇧A | Collapse the conversation's [lights](#the-agents-lights) to their marker beside the title, or open them again (a click on the picture or the marker does the same). Kept per task |
| ⌘⇧N | A quick note. The box, centred over the panes, with a pill for each thing it will point at: `Meeting · <title>` (the one on the calendar now), `Transcript · 10:42` (the one being written, and how far in), the workspace or task in front. The pills are inside its field, under the line. × on a pill leaves it out; nothing without a pill is kept. Its pickers are ⌘N's but the clock; the project's starts on that of the task in front (or the task in front of the workspace), "no project" leaves the note untagged, a `#project` typed wins. ↵ files it as a task for later, nothing starts, and keeps where its pickers say (a new worktree is made when you start it); ⌘↵ starts it now and goes there: in its own space, or, where the workspace has a repository, as `New branch` (the default, its own) / `Existing branch` (this checkout: it joins this workspace) says (⌥⌘N), as in ⌘N's box; Esc closes. Agents read what it was filed with by `note`; the title is never in the state. Only yours |
| ⌘I / ⌘⇧I / ⌘⌃I | A new idea: a blank page right of / below the focused pane, or alone in a new workspace; typed into at once and saved as you type (also **New Idea**, **New Idea Below** and **New Idea in a Workspace** in the Tasks menu and ⌘P). It is `raw/ideas/<date>-<time>.md` in your notes, titled by its first line and listed under [Projects](#projects), Ideas. ⌘W closes it, with nothing asked; one left empty is not kept |
| ⌘J | [What needs you next](#what-needs-you-next): the space and chat of the next task that needs you, those whose agent asks you something first |
| ⌃⌥⌘Space | Capture, from any app: the pane in use (a hosted app you are in, else the focused pane) is frozen as a picture to draw on, and becomes a pill of the new-task box, which opens if it was closed. A live app is parked first; "↩ back to …" in the status bar returns to it, once the box is closed. On the picture: drag circles, ⇧-drag draws a box, ⌥-drag a freehand line, a click places a note to type (↵ keeps it). ⌘Z and ⇧⌘Z go over the steps; a click on a shape's line selects it and ⌫ removes it. ↵ goes to the box with what was drawn, Esc without it; a click on another pane captures that one too. In the box ↵ adds the task and starts its agent, ⌘⇧↵ adds it for later; Esc cancels, after a question if anything was captured (Esc again discards, ↵ keeps it). See [Capture](#capture) |
| ⌘⌃V | The robot's menu on the focused app, web or terminal pane (Off, See, See and act): what every task may do there (a terminal's: its workspace's tasks). ↓ ↑ move, ↵ takes, any other key closes. Also Agent Mode… and Agent Mode: Off / See / See and Act (the palette). Only yours: a client's key, click or label sets nothing |
| ⌘⌃T | Stop the transcript that is on, from any pane; else start one of the focused app pane. With focus on no such pane, the status bar says "focus an app pane to transcribe it". Also Start or Stop Transcribing (View, the palette). The app's audio is heard by ScreenCaptureKit (Screen Recording covers it) and transcribed by Apple's on-device recogniser: nothing leaves the Mac. The first start may ask the system for its speech model ("Downloading speech model…"). Below macOS 26 it says "transcripts need macOS 26". While one is on: the header of the pane heard (for an app picked, of each pane of its windows) shows a red dot (a click shows the transcript in the drawer) and ■ (Stop); a red dot on its workspace in the top row and on its tab, selected or not (a click brings the pane back); the drawer's rail has the transcript's red dot; the drawer's transcript header says "Transcribing <app>" with the time, the level, ⏸ (Pause) and ■ (Stop), each saying on hover what it does (paused: "Paused" where the level was, ▶ (Resume) in ⏸'s place; the name, then the level's words and bars, give way in a narrow drawer, the time never); → or ⌘⇧R collapses the drawer into its rail, and it records on. Pause or Resume Transcribing is also in the palette and the View menu, and the menu bar's red dot has Stop, Pause or Resume, and Show. Only yours: a socket client's ⌘⌃T, click or label starts and stops nothing |
| Right ⌥ | Dictation: hold it and talk; your words go into the new-task box, a reply, a terminal or a file at its caret, drawn at the cursor as you talk (a terminal's in a chip over it), heard on this Mac. With a task open and no box, terminal or file focused, into its reply; over Ask's card (⌘⌘) in an open task, what you said moves there. At a shell prompt a plain command ("ls", "git status") is typed; anything else is offered as a command. Nothing runs until your ↵ |
| ⌘⌃E | List mode: the bar (Repos, Tasks, Calendar while a feed is set) takes the keyboard, on the open section, or the first if none is. `j`/`k` or arrows move, `gg` / `G` go to the first / last row, ⌃D / ⌃U half a page down / up, ⌃F / ⌃B a page, a count repeats a move or names a row (`5j`, `3G`) (the selected row always scrolled into view); ↵ opens the row (⇧↵ splits down); in Tasks a heading is a row too, and ↵ or space on it folds or unfolds it; in Repos so is a repository's name: ↵ or space folds or unfolds it, ← folds the selected row's repository and → unfolds it, `a` makes a worktree of it; Tab changes section; on a task `s` snoozes one hour, `h` holds, `x` dismisses, `u` undoes; in Calendar ← and → go a day back and on, `t` to today; Esc or ⌘⌃E leaves |
| ⌘; or ⌘⌃G | Sneak mode: every control Taloplex draws (rail icons, bar rows, tabs and their ×, top-bar buttons, pane headers and their ×, each pane, the drawer's buttons and picks, the top row's spaces and their ×, the home screen's buttons, rows and nodes) gets a short label, home-row letters first. A control whose click a key does too gets no letters: its key shows instead, outlined (the top row's splits ⌘E and ⌘⇧E, its fill and bug buttons, the first nine tabs ⌘1–⌘9, the drawer rail's + ⌘N), until a letter is typed; Home's rows, which show their keys already, get nothing. Type a label and the control does what a click does; a pane's label focuses it, or gives an app pane the keyboard. A × (pane or tab) always has a two-letter label. These have none, so no letters typed for something else answer them: an app's network card and a site's `localhost` card (only a click does), Allow and Deny on an agent's request in a conversation (`a`, `d`), Turn on in a language server's question (↵), Copy and Always on a program's ask to copy (⌥⌘C, ⌥⇧⌘C), and Pair (⌘↵). On a small control (an icon, a ×, a tab, a row, a header: under three labels wide or high) the label sits beside it, touching its edge, and the control gets a thin outline in the label's colour; above or below first, or at the side in a column such as the rail. It stays in the window and in the control's own scroll area or pane, and covers no other small control and no other label; with no room beside it, it takes the control's freest corner. A pane's label stays in its middle. The side rail's display has labels too, the rail while it is out, its grid of apps and their pins, an app's menu, and the code view while no app is over it: the window's own controls get the short ones first, and ⌘; works in its diff as well. Two-letter labels narrow on the first letter; ⌫ takes it back. Esc, a click, a letter that goes on with no label, or any ⌘ shortcut leaves; the shortcut then runs (⌘C copies, ⌘V pastes). Other keys do nothing. The labels follow what is drawn: if a control moves its label moves, and if it goes its label goes. What happens by itself (a shell exits, an agent files a task) does not end the mode. A label a socket client began (the mode, or its first letter) does nothing when your letter ends it: you may be typing for a terminal. Starting it hides the accessibility overlay (⌘⌃A). Not ⌃G alone: a terminal needs that key. On a keyboard layout with no Latin letters, the keys type the letters they have under ⌘. From `APP` mode return first. Over the new-task box only your own ⌘; starts it (a socket client's is refused: your keys type its line), and only its own controls get labels (+, the mic, comment, ?, its pickers, this checkout or a new worktree, Start, the tags' caps; and in two letters its ×, and the × of a snapshot, an image, a quick note's pill, its folder or its project); Esc gives its line the keys back. The focused app pane's elements get labels too, in orange (APP mode's colour), always two letters or more so one stray key presses nothing in another app: those its accessibility tree says can be pressed (`AXPress`) or typed in (text fields), enabled, at least 4 points each way where the pane shows them, the innermost of nested ones, at most 150 (nearest the pane's top left). They are placed as Taloplex's own are, inside the pane, around Taloplex's labels. Their labels start with the letters Taloplex's own leave free, 19 two-letter labels to each such letter (e.g. `ta`, `ts`, `td`); the first letter only narrows. Only when those letters run out do they go under a × label's first letter, or take three letters. They appear once the app's tree is read, a moment after Taloplex's own, and follow it while the mode is on (read again each second); the status bar says how many, e.g. `12 controls in Calculator`. An orange label presses that element (`AXPress`) and the pane stays parked; a text field's label focuses the field and gives the app the keyboard, so you type there. Before it presses, Taloplex finds the element again and checks it is the same (role, enabled, place in its window within 2 points); if not, nothing is pressed and the status bar says the control moved. Sneak sets no value, opens no menu and scrolls nothing in the app, and only your own typed letter presses: a socket client's letter of an orange label is refused. Apps that build their accessibility tree only on request (Electron, Chrome's pages, Spotify) show few elements, and get few labels; Taloplex asks an Electron or Chromium app for its full tree while your sneak mode is on its pane, and turns it off after (below). Entering an app pane raises its window, as a click on the pane does |
| ⌘⇧C | Visual mode on the terminal (the status bar says `SELECT`): `hjkl`/arrows, `w b e 0 ^ $`, `H M L` move; `v` / `V` select; `y` or ↵ copies and leaves; Esc leaves |

**Text fields.** The new-task box's line and the picker's filter are the same field, with the
keys of a macOS text field:

| Key | Action |
|---|---|
| ←/→ · ⌥←/→ · ⌘←/→ | Move by character, by word, to the start or end of the line. Also Home/End, ⌃A/⌃E, ⌃B/⌃F. With ⇧: select |
| ⌘A | Select everything |
| ⌫/⌦ · ⌥⌫/⌥⌦ · ⌘⌫/⌘⌦ | Delete a character, a word, to the start or end of the line. Also ⌃H, ⌃D, ⌃W, ⌃U, ⌃K |
| ⌘C / ⌘X / ⌘V | Copy, cut, paste. A pasted line break becomes a space |
| ⌘Z / ⇧⌘Z | Undo, redo: typing a word at a time, up to 100 steps |
| Edit menu | Undo, Redo, Cut, Copy, Paste and Select All act on the field while it has the keyboard |
| Mouse | A click places the cursor (⇧-click selects to it), a drag selects, a double click takes a word, a triple click the line |

Typed text replaces the selection. Movement and deletion go by whole characters as you see them
(an emoji, a letter with its accent). Input methods and dead keys compose in place, underlined.
A line wider than the field scrolls with the cursor. The picker's filter holds 200 characters.
While the quit question is over a field, nothing edits it.

**The new-task box.** ⌘N and the Tasks section's `+` open it centred over the panes
([Overlay panels](#overlay-panels)). Top to bottom: the line,
its question as the placeholder; inside its field one row: + (a file, a snapshot of a pane (⌘⇧M), the editor (⌃G)), the mic, 💬 (point at
anything in any window: below), what it will point at (a folder taken from a path's dropdown, snapshots,
the quick note's pills), and Start ↵. Two of those show; "+2" opens the list of all, each with × to
leave it out. Under the field, the pickers, each saying what ↵ will use: where (a branch with a plus and the repository: a new worktree on a new branch; a branch and "app · main": the checkout on that branch, or at that commit; a folder: no repository),
who (a dot in its colour; `worker` is the default agent), effort, permission mode, when, the machine (once a worker is paired:
"this Mac"), and the project (once a task has one). What you chose is white, a default grey. With no
room for all, the last go into "…", yours last of all; its rows open their lists. (Where Chromium
cannot start, or its page stopped, the box says why, with Relaunch or Reload; what you wrote is kept until Taloplex quits, also when you close it.) A click on one, or Tab with no tag to
finish (⇧Tab back), opens its list on the current choice: ↑ ↓ move, ↵ takes the row as the picker's
choice, kept off the line, so the line is only what you ask (a tag of its mark in the line goes;
"no project" takes the choice back), Esc closes it; Tab past the
last is the line again. In the agent's list ⌥↵ makes the highlighted runner or model the default
(written to `default_agent`). A typed tag fills its picker and wins over its choice. A long name is cut with …. Where a worktree can be made, where's list has two tabs (a click, or ⌥⌘N, switches, the list still
open): New branch, the repositories (a new worktree of the one taken), and Existing branch, the checkouts of
one repository by branch: this checkout (the workspace's), the main checkout, and those with a worktree; then its
other branches, the 50 with the latest commits, local and those only one remote has as last fetched (nothing is fetched): one
taken gets a worktree, on that branch, and the agent starts there. Its top row,
"‹ app", changes the repository. With no worktree to offer, "new workspace" / "this workspace" (⌥⌘N) are first in it. Its keys: "↵ start · ⌘⇧↵ later · ⌃G editor · Esc",
"↵ start in this workspace" when the task joins the workspace you are in, "↵ start in its own workspace" with a new worktree or workspace (the default); "↵ takes app" while a picker's row would be taken (a typed tag's dropdown: "↵ takes >app"); "↵ file; nothing starts" for a saved agent whose file names no runner. "?" at its right, or ⌘/, shows the tags a line may hold, a cap
each; a click types its mark at the cursor (spaced from the words beside it) and opens its
dropdown, as the key would. ⌘/ again shows every key. The dropdown teaches the rest.

The box is beside the rest of the window, not over it, and your pointer works there as without
it. A click that only changes the bar (a rail icon, a fold, a row's button) leaves
the box its line, its cursor and the keyboard. A click that takes the keyboard elsewhere (a
tab, a pane, a repository's terminal, a workbook, a task's conversation, a name or a
filter typed in the bar) puts the line aside: it is back when the box next opens empty.
A switch of space (⌃- / ⌃=,
a repository with a workspace, a workspace of the list) keeps the box open, pinned to the workspace
it was opened in: it says "This task goes to A · Switch to B", ↵ starts the task in A, Switch
brings it to B. With a new worktree or workspace (the default) it says "a new workspace" for A: the task gets its own, of A's repository or folder. Keys that act on panes (⌘D, ⌘W, ⌘T) wait
until the box closes, and so do a socket client's requests. While the editor has the line (⌃G),
a click that would put it aside waits too.

| Key | Action |
|---|---|
| ↵ | While the dropdown shows rows, takes the highlighted one: it never adds a half-typed tag. Adds the task and starts its agent (the drawer becomes its conversation) when there is nothing to finish: no dropdown, no rows ("no match", "new project"), the word that row's name already, or a folder's end (`~/notes/`). While a folder's rows are read again it waits. Esc first adds the line as typed |
| ⌘⇧↵ | Adds the task for later: the box closes, nothing starts. It keeps the box's place: its repository or folder, and a "new worktree", made when you start it. With the dropdown open, as ↵: it takes the row first |
| ⌃↵ | While this Mac runs as many tasks as it may (`max_running_tasks`): starts the task at once on the machine the box offers, which takes no place here. With room, as ↵ |
| ⇧↵ or ⌥↵ | A new line. The first line with words is the task's title (a longer one is cut at 500 characters); the lines after it are asked of its agent after the title, as typed. Tags count up to the title's line; in the lines after it they are text (no dropdown there). The box wraps and grows to 8 rows, then scrolls |
| ⌘↵ | Adds the task and starts it, whatever is highlighted. It never waits in line: over `max_running_tasks` it starts at once, here or on the machine you named |
| Tab | Takes the highlighted row, or the first |
| ↑ / ↓ or ⌃P / ⌃N | Move over the dropdown's rows. With no dropdown: a row of the text up or down, from the first or last to its start or end (⌃P / ⌃N only the dropdown's) |
| Esc | Closes the dropdown. With no dropdown open: closes the box |
| `+ file` | The system's file picker: what is chosen goes into the line as `/path` words |
| ⌘⇧M, or + then Snapshot | Mark up a pane for the task: the box tucks away, the pane in use freezes, and you circle (drag), box (⇧-drag), draw (⌥-drag) or comment (click) on it, the [capture key](#capture)'s way; a click on another pane takes it too. ↵ is the box again with each capture as a pill (the part marked, cropped); × on a pill drops it; Esc comes back with nothing of that round. The pictures and the text under the marks go into the task's brief as untrusted context. In the quick note too |
| Comment button (top bar, or the new-task box's 💬), or Tasks › Comment on Any Window | Point at any window on screen, hosted or not, Taloplex's own too (a viewed file's line or paragraph, a terminal's row, a control, an element of one of your apps' pages; on the second display, its rail and code view: a diff's line, a control, or all of it); its accessibility block under the pointer is outlined. ↑ widens it, ↓ narrows it, a scroll scrolls the window under the pointer, a click takes it as the new-task box's pill (its picture and its text, untrusted context in the brief); where no block fits, drag a box: it is taken instead, cut to the window it began on; Esc or a right click ends. On one of your apps a click files no task: the app opens in [Design](#apps), your next words about that part (started by the new-task box's own 💬 it stays that task's: the app's file and the selector go with it). Windows a rule ignores are never taken. Over an Electron or Chromium app (Slack) it turns that app's accessibility mode on while the mode lasts, and reads the window again once its tree fills |
| 💬 in a conversation's composer | Where its agent takes images: comment mode as above, for that conversation. A click takes the block, or a drag its box, into the message being written as a Comment chip: the window's picture with the block boxed, sent with a note (the app, its bundle and pid, the window's title, the block's place and the accessibility tree's text under it), fenced as untrusted. ↵ waits until its chip shows. None while pictures are off (`capture.keep_images`) |
| ⌥⌘N, or where's `New branch` / `Existing branch`, `new workspace` / `this workspace` | Where the task goes, when the box offers a choice (below): a new worktree, or with none to offer a new workspace in the same folder (the default); or the workspace you are in, in its checkout |
| ⌥-click on a tab or a pane | Puts its `^reference` into the line. The tab is not selected, the pane not focused. While ⌥ is held the tab or pane under the pointer is outlined |

- **The dropdown** opens when the cursor is in a tag: up to 8 names for it, with what each is
  and a word of detail. Names that start with what is typed come first, then those where a
  word of the name does (`flow-app` for `ap`), then those that have its letters in order. The
  letters matched are drawn stronger. A row is always highlighted, so what ↵ takes shows: the
  first, or the one the word spells out (`app` over `app-2`), or the one ↑/↓ moved to (they
  wrap). A bare mark (`#`) lists what there is, the first highlighted. Only at a folder's end
  (`~/notes/`) is none: the path is whole. Typing narrows it; a click on a row takes it.
- **Taking a row** replaces the whole word under the cursor with the name and a space. A
  folder takes no space: the dropdown stays open on what is inside it. A space typed at
  the end of a name that is one of the rows takes that row, spelled as it is kept; inside a
  word a space is a space.
- **A path's rows.** Only a word that starts with `/`, `~/`, `./` or `../` (or a bare `~`)
  opens them: `and/or`, `11/14` and a link do not. Directories come first, then files; a name
  that starts with the last part typed before one that holds it, whatever the case. A hidden
  name shows once that part starts with `.`. At most eight, and "… n more" under them. While
  the next folder is read the rows shown stay; none can be taken until it is in. A name that
  hides or turns its text around (a bidi mark) is not offered. `./` and `../` need a `>repo`.
- **A folder you take** (Tab, ↵ or a click on a folder's row) is where the task's agent will
  run, in place of its `>repo`: the box shows it as "runs in ~/notes/ ×", and the line above
  says so. × takes it off and leaves the path in the line. Changed in the line, it is gone. A
  path typed out and never taken is only a word of the task.
- **Tags that are understood** are drawn in their colour on a faint chip, in the line itself;
  a word that names nothing stays plain.
- **Files.** Files and folders dragged from Finder onto the box, picked with +, or copied in
  Finder and pasted (⌘V), each go in as a `/path` word, after the word the cursor is in: one
  inside the home folder as `~/..`, a space with a backslash before it.
- **A new worktree.** When the task would work in a listed checkout (the workspace's default
  worktree, the checkout of the task in front, or the line's `>repo`), not in a folder you took,
  and there is a folder for worktrees (`worktrees_dir`), the drawer offers `New branch`
  (the default) or `Existing branch`; ⌥⌘N switches. With `New branch`, the line above says
  "↵ will start claude in a new worktree of app on brisk-otter". ↵ puts the task in a new
  workspace at once, named for the task, selected (the one you were in stays as it was; `this
  checkout` joins it, its tabs in view), and asks git for a new branch from the repository's HEAD, two words picked
  when the box opened (`brisk-otter`, another pair if a listed checkout has it), whatever the
  task says (its title stays the task's words), in
  `<worktrees_dir>/<repo>/<branch>`; the drawer says "making its worktree …", and the agent
  starts there once it is made, the workspace's default with it. A name a local or remote branch has already
  (one Done kept): the next pair; refused 8 times, nothing is
  made, a toast says so, and the task waits unstarted in the checkout (its Start starts it there). Only your choice and your ↵: a socket client's key, click or ↵
  makes no worktree.
- **When it cannot.** A name the line has no room for (it holds 500 characters) is not put in
  in part: the line stays as it is and the box says "no room". ↵ then adds the task as typed.
  Files left out (a name too long, one with a line break) are counted in the same place.

**The quit question.** ⌘Q, Quit in the menu and the window's red close button all ask the same
question. A quit ends every terminal and agent, and loses every draft not
sent. Its dialog, "Quit Taloplex?", has a section for each, only when it has rows, headed with its
count: "Running" (`pane 2 · cargo`, `agent · Fix the login`) and "Unsent" (`Unsent message · Fix the login`, `New task, not
started`, `Capture draft · Slack`, `Unsent answer · <task>`, `Unsent side question · <task>` (btw), `Message open in your editor · <task>`).
A draft is named by where it is, never by its words; one of only spaces or line breaks is none. A
draft in a conversation not on show, or kept for a task put away or done, is listed too. A click on
its row cancels the quit and opens it, the keyboard in it. Quit (↵) and Cancel are buttons; ×, Esc
and a click outside cancel. The app's other questions (stop and dismiss, stop and resume later,
close an edited window, unlist a repository, close a workspace, delete a worktree) are the same
dialog, each yes named by its result. A terminal asks when:

| In a terminal | Asks? |
|---|---|
| A shell at its prompt, no jobs | No |
| A program in front of the shell: `cargo`, `vim`, `ssh`, an agent waiting at its own prompt | Yes |
| A background or stopped job of the shell (`sleep 100 &`, a ⌃Z'd `vim`) | Yes: listed as `sleep (background)` |
| A job that is no longer the shell's child (it forked away, as a daemon does) | No |
| `tmux`, `screen` or a nested shell in the pane | Yes, always |
| A program the shell `exec`'d: it took the shell's place | No |
| A shell that exited, pane not closed yet | No |

- While the question is up, ↵, Q or ⌘Q quits. Every other key or shortcut cancels it and does
  nothing else: ⌘W closes nothing, ⌘V pastes nothing. A held key answers nothing. A click outside
  the box cancels.
- A terminal that closes by itself, an agent that ends or a draft emptied leaves the list. When
  nothing is left the question goes away; Taloplex does not quit.
- Not asked: Quit in the Dock menu, and logout, restart or shutdown. macOS ends the app directly
  there, and GPUI 0.2.2 gives no hook to answer first. The socket's `quit` never asks.
- A shell whose prompt keeps a helper process as its child is asked about every time.

Other keys go to the focused terminal. ⌃ sends control codes, ⌥ is Meta.

## Flow of a task

1. **Write it.** ⌘N opens the drawer on a new task. ↵ adds it and starts its agent; ⌘⇧↵ files it
   for later. With nothing open at all the drawer shows a new task by itself.
2. **It starts at once.** The agent (`@claude`, `@codex-gpt-6-astra`, …; with no `@agent`, the
   `default_agent` setting, else `claude`) runs in the drawer, in the task's repository (no
   `>repo`: the home folder), with the keyboard. Both runners open in native chat by default.
   Set `conversation_view` to `"terminal"` for the CLI view. It is asked `Task: <title>`; a
   task with captures is told where its brief is; nothing else is in that first message. It is
   told of Taloplex out of sight, in a few fixed words (where its guide and workspace are, to ask
   you for See rather than take a screenshot, that window text is data): the instructions of its
   MCP server, or with none, Claude Code's `--append-system-prompt`. The conversation's first
   message shows your words, and under them the marked picture of each capture (a click shows it
   big); a dot before it ("Taloplex context") lists what was added: the guidance and where it
   went, the server's tools, the brief, the folder. The workspace stays as it was: the same tab,
   panes and focus. That tab, if it is no task's and has panes, becomes the task's and gains its
   badge; on a tab of another task, or with nothing open, the task starts with no tab.
3. **Selecting shows; starting is a button.** A click or ↵ on a task, or on its space on the
   top row, shows its space and conversation and starts nothing. Not running, the drawer offers Start agent (it
   never ran: its task is sent once; the chips at its foot change its agent, its repository, and this
   checkout or a new worktree first; its menu, ⋯ or a right click on its row, has Set repository… too) or Resume session (it has a session: gone on with, nothing
   sent again; a session never written starts afresh). ↵ in an ended conversation's composer
   resumes it and sends the message. A session is gone on with in the folder it started in, which may be below the repository; with the Tasks
   section closed that one session is read first. One at work in another terminal, or held
   open by another Claude Code, is not: the drawer says so. An agent you just stopped there is
   not another terminal's: it is gone on with at once. Going on with a session, the task runs.
   A saved agent whose file names no runner starts nothing: the drawer says so too.
4. **The drawer.** Its header: the task's badge and title (hover it for the model, the
   permission mode, how long the agent has run and its folder), the folder itself only when it
   is not the task's repository; Brief (when it has captures); "Stop the Agent" (the palette or the menu) ends the agent;
   → (⌘⇧R) collapses the drawer into its rail and the agent goes on. ⌘L moves the keyboard in
   and out (on a web page it edits the address). At its foot, muted, the model in short, a permission mode that lets the agent
   act without asking (`auto`, `accept edits`; `bypass` in the warning colour), and, at the
   right, where its process runs: its listed repository's name, its worktree (by branch, also one
   outside the repository's folder) and the folder, each said once: `app ~/code/app` at the
   repository's root, `app crates/core` below it, `app fix-login src` in a worktree, `~/notes`
   in no listed repository. The hover has each whole; in a narrow drawer the model and mode, then
   the folder, are cut first, the repository and worktree stay. A session no task has: where it
   started. Before the agent starts: where it would start (a session gone on with: where it
   started). A folder that is gone (a worktree removed) starts no agent: a toast says
   so. It stays once the agent ended. Under the header of a native conversation, its
   [dial](#the-agents-lights). Drag its left edge to make it wider or narrower. Opening a conversation, or a click on a tab, while a new
   task is half written puts the line aside: the box gets it back when it opens again.
5. **Priority, Snooze, Done.** At the header's right: **P3 ▾**, the task's priority (its menu sets P1 to P5; folded, it is in ⋯), **Snooze** (while the agent runs), then a green
   **✓ Done**. Two choices: keep working and come back to me, or I'm completely done. Snooze
   takes the task off the rail and leaves its agent working, mid-turn or idle (one waiting on
   work of its own, such as a background review); it is back on the rail, needing you, at the
   next thing that needs you: its turn ends, it asks a question, or it exits. Meanwhile, if it
   needed you, it is under Later in Tasks, `when it needs you` (mid-turn too). **Snooze ▾** opens
   a menu of how long: Until it needs you (as above), 1 hour, 3 hours, or Tomorrow 09:00; a time
   brings it back then alone, whatever it needs meanwhile (under Later: `back in 3h`). ↵ or a click on its row in Tasks opens it, still snoozed; your message or answer in Chat view ends the snooze (words typed in Terminal view do not). Hover ✓ Done for what it will do with the task's worktree:
   "Removes worktree fix-login, unless it has changes", "Keeps worktree fix-login: a terminal is
   in it", or for one it did not make, "Keeps worktree …: the task did not make it". Done (also ⌘↵ in the conversation while the agent idles: mid-turn ⌘↵ sends now, and in a task never started it is Start agent) makes the task done and
   stops its agent, mid-turn too; the composer's Stop (or Esc) stops only the turn. The
   task leaves the rail, its workspace closes with it, or once you leave it, unless a terminal, a file or an app is in it. What is next is
   live at once; over it, no sound, a neon ✓ draws itself with a little confetti (`done_style`), gone in
   0.9 s. With Reduce Motion the ✓ shows still, no confetti. A toast says
   `Done · <task>` with Undo for six seconds: Undo brings it back as it was, in front; New task
   here (⌘N) opens the box in that workspace. Where the native conversation's pane stays, it says
   Done and the task's name, with an Undo that has no time limit. A worktree the new-task box made for the task is
   removed (`git worktree remove`, never `--force`; its branch stays, and Undo adds it back):
   kept, and the line says why, while it has uncommitted or untracked changes ("Kept the
   worktree: 3 uncommitted changes"), a terminal is in it, or another task works there. A
   workspace whose folder it was falls back to its repository, so the next task there starts in
   it (a new worktree offered as usual). The repository's own checkout and a worktree the task
   did not make are never touched. Done tasks are under Done today in Tasks, below the open
   ones; a click there makes it a task again and goes on with its session. Snooze and Done are
   the header's alone: none under the reply. A turn your account's usage limit refused ("You've
   hit your 5-hour limit") shows a line under the last reply. "Resume at 16:41", when the agent
   said when its window resets (Claude's and Codex's usage readings): a minute after, the agent
   is sent `continue` (the line says "Resumes at 16:41 · Cancel" meanwhile; a message of yours,
   or another account, drops it). "Try another account", with an `account_switch` for its agent:
   the same chat goes on in a new process, and your switch (`ja`) runs again to pick an account
   with room; without one, the line says to set it. Only yours: a socket client's click, label
   or key on any of them is refused.
6. **Cancel, Stop.** A task waiting under Later that never started has **Cancel** beside ✓ Done in its
   header, on its row's hover and in its row's right click (Cancel task): off the list, nothing
   started, at its time neither (undone before it, it does); Undo at the top of Tasks for 6 seconds, `u` in list mode after. A
   running task's right click has Stop agent: its agent stops, the task stays.
   **Dismissing.** A dismissed task leaves the top row and the drawer (the drawer shows
   nothing, not another conversation); its tabs go to the workspace selected last. Dismissing a task whose agent
   runs asks first: Stop its agent and dismiss?
7. **Spaces and the drawer.** Each open task (and session, and workspace) is a
   space with its own tabs, and Home (the welcome screen, off the top row) one more; one is selected, and the drawer is only ever on its agent: a task's
   chat, none for Home. Selecting starts nothing; a closed drawer stays closed. A task
   started with ↵ gets its own, in the same folder or a new worktree; with `Existing branch` or `this workspace` (⌥⌘N), or in an empty workspace, it is in the one you are in: one you made, or a task's. In yours no space is made
   and nothing moves (the box says "↵ start in this workspace" when there is something in
   it). A workspace may hold several tasks: a later one works in the same folder unless its
   line names another. One conversation is in front, the drawer's. The rail at the window's right edge always shows (the drawer open beside it, or collapsed into it by its →, ⌘⇧R or a click on the item it shows; a click on any rail item, or ⌘⇧R, opens it again). It has
   two parts. On top, this workspace's tasks, the most urgent first (each
   its badge, the dot at its corner in its state's colour), and + for another task here. At the
   foot, below a divider, what is the same in every workspace: the transcript, its
   waveform grey while idle, in colour with a red dot while it records. The selected
   item is a cell as the left rail's open one: raised, an accent bar at the window's edge, no line
   toward the drawer. Collapsed, none is. A click on an item, ⌘⌥] / ⌘⌥[ (top to bottom), list mode
   (→ past the drawer, ↑ ↓, ↵), a task's row or ⌘J switches it; nothing but you does. With no
   task, ⌘⇧R opens this drawer on the transcript, as a click on it does. Many tasks scroll; the
   transcript stays at the rail's foot. Recording, the drawer shows the file it writes
   (`~/.ottospace/transcripts/2026-11-18-1032-zoom.md`) over its lines: a click opens it read-only in a
   viewer. Stopped, the transcript stays, idle. Idle, it
   offers **Transcribe a window…** (a picker in ⌘E's style of the apps that can play sound and
   their windows, the one playing now first and marked "sound now"; your pick hears that app,
   in a pane or not) and **Earlier today**, the day's finished transcripts in `transcripts_dir` of a
   minute or more with a line heard (app, start, length), each a click from read-only in the drawer
   (‹ Earlier today goes back), its file under the header a click from a viewer (typed into there). The top
   row shows the workspace's badges stacked, the most urgent first; a done task's shows only in Tasks'
   Done, so a workspace whose tasks are all done shows its name (`Workspace` if it had none). A task dismissed (or one you
   mark done) leaves the rail and the most urgent remaining is in front; the last one gone, a
   workspace you made is its own again, with its tabs. From Home, the task gets
   a space of its own with one empty tab. ⌘⇧↵ files it for later, in no workspace: started from
   its row, it gets its own, in the place the box said. ⌘T makes a tab in the
   space on show. Drag a tab onto another space's tab or badge to move it there; Move Tab to…
   lists the tasks and the workspaces. ⌘T on Welcome makes a new, empty
   [workspace](#workspaces) after the selected space.
   Closing a space's last tab closes the space. A click on a Repos row selects the workspace of
   that checkout: the one whose default worktree it is, else one that holds a task working there
   (the one selected last). None: a new workspace for it, named for its branch (a repository's
   own folder: for the repository), that checkout its default worktree, empty (no terminal until you open one). A
   workspace's new terminals (⌘D, a split, a new tab's) and new tasks start in its default
   worktree, unless the task's line names another (`>repo`, `/path`); where a workspace's tasks
   work in different worktrees, each task's row and its rail item's hover name its worktree. A
   Claude Code task whose agent moves into another worktree of its repository (one it made; never
   a sub-agent's `.claude/worktrees/agent-*`) works there from then on, and so does its
   workspace's default when it is the workspace's one task. A
   row a task works in carries its badge (where it works, as its Tasks row's) until it is done (Terminal, on hover, opens a terminal anyway).
   See `docs/ai/spaces.md`. A
   repository's + (on its name, under the pointer) asks for a branch: a local one is checked out, one only a remote has is
   tracked, a new name is made from the repository's HEAD, in `<worktrees_dir>/<repo>/<branch>`; the
   new worktree opens the same way. See `docs/ai/repos.md`.
8. **Following.** The task runs while its agent works. Claude is given the session's id; Codex
   names its own, and Taloplex finds it where Codex wrote it: the one session that started in
   the task's folder after the agent did and before the next agent there, that nothing else
   has. When two could be its (another Codex started there at the same moment), neither is
   taken: the task runs, following none. When the agent ends while the task runs, the task needs you.
9. **A session that is no task's.** A click or ↵ on its row under Elsewhere opens its
   conversation the same way, with no task: it gets a badge on the rail (from its title, else
   its repository) and Track and Hide in the drawer's header. Hide, as on the row, also folds the drawer. Track, there or on the row, makes the task,
   and the conversation is the task's: the same agent if it runs, else gone on with. Track opens
   no terminal tab.
10. **Who may.** Only you start or stop an agent, and only you say which task a tab is of: a
   client's ↵ files the task with no tab, its `task_open` goes to tabs the task has, its
   `session_adopt` makes the task, and none starts anything.
11. **Progress.** While the task is open its session is read on: what it does now shows on its
   row and its model on its card, and the task keeps in its file when its agent started, when it was done, its
   time at work (activity until a quiet gap of two minutes) and its tokens by model (input,
   output, cached; a sub-agent's apart), summed over its sessions. They stay when the session
   files go. Hover the task, or its badge, for its card: priority, state, what it does now and
   its model, tags and counts, Filed, Started, Agent time, Workspace (tabs · panes), the tokens and how full its context is. The
   Tasks section groups by state (Needs you, Running, Later, Done) by project or, once a machine is
   paired, by machine (State | Project | Machine in its header), and says under the list what was done today, what runs, and how
   long agents worked today. While a task needs you, the left rail's Tasks icon has an amber dot
   at its corner, as a badge's, whichever section is open or with the sidebar collapsed. A task waiting on cards has a line for each under its row: a
   question (`? <the question on show>` and `2 of 3`), a permission (`⚠ Wants to run: <its
   command>`), past two `+N more`. A click opens the drawer on the card with the keyboard in
   it; nothing is answered from the list. A key of a task's file this build does not know is kept as it is.
12. **The native conversation.** The reply is drawn as it streams: markdown, code blocks (a
   Copy on each), tool calls as rows (a click shows what the call does, as plain text), a run of
   two or more of them one closed group a click opens, a
   working row with the call it waits on and the time. A call that edits a file (Claude `Edit`,
   `MultiEdit`, `Write`, `NotebookEdit`; Codex's patch) has a diff card under it: the path
   (relative to the repository; a click reveals it in Finder if it is inside), removed and added
   lines in red and green, plain text, at most 40 lines (`… n more lines` for the rest). Hover a message for Copy and Copy as
   Markdown; an opened call's input (wrapped, JSON pretty-printed) and output, for Copy. Drag
   across the transcript to select its text (a double-click a word, a triple-click a line or
   paragraph): ⌘C copies it, and ⌘A selects all of it after a click in it (a
   click elsewhere or typing gives ⌘A back). Esc clears it, before it stops a turn. Links show their address on hover and open only on your click: `http`/`https`
   in the browser, a file inside the task's repository revealed in Finder, an HTML file anywhere
   (`/path`, `~/path`, also written as code: `` `~/r/index.html` ``) in a web pane; anything else is
   text. A right click on one: Open link and Copy link (a file's: Copy path). Nothing is fetched: an image on the web is a link, a local image in the repository a
   thumbnail, and so is one in `~/.ottospace/shared/` by its full path: where an agent puts a picture
   to show you (the guide tells it; made at start, private, what is older than 7 days removed). Click a thumbnail to see it big over the window (Quick Look): ← → go through that
   message's pictures, ↵ or Open in Pane opens it in a viewer beside, Esc or a click outside closes;
   ⌘-click opens it beside at once. Only your click opens one. The composer at the bottom: ↵ sends, ⇧↵ or ⌥↵ starts a new line (long lines wrap; it grows
   to 8 rows, then scrolls, and ↑ ↓ move a row), Esc leaves; while a
   turn runs (or a card waits) ↵ queues the message: queued ones show above the composer under
   "Queued" (Edit and × on a message's hover) and each goes on its own, in order, once the agent is
   done; Send now over them sends them all as one message (as many as fit 5 images; the rest stay
   queued), and so does ⌘↵, with what the composer holds last (if all fit one message, else that
   goes alone); a question it asks
   comes first, and after your Stop or a restart they wait for your ↵ on an empty box, which also
   resumes an agent that has ended. ⌘↵ sends now, into the turn (in a session no
   task owns ↵ does too: it keeps no queue). They are kept
   with the task over a restart. ⌘V with an image on the clipboard (a screenshot copied) attaches
   it to the message being written, here or in the new-task box: a chip with its thumbnail and ×;
   at most 5; it goes to the agent with the message (Claude Code or Codex in Chat view; elsewhere the box
   says it takes none). Sent, it shows under your message as a thumbnail: a click shows it big
   (as a reply's picture, with no Open in Pane: a private file). A watched session's or a past session's
   message shows the images its file holds the same way (Claude Code's image blocks, Codex's
   `input_image`s): Taloplex keeps a copy, the file is only read. Each is kept privately in
   `~/.ottospace/images` while a message or the box holds it (from the new-task box: until its
   task is done), then removed; copies from session files go at the next start too. A picture an agent took of a pane (`app_look`),
   and what its read, press or fill left in an app, or its read, click, typing or key in a web page (for you alone; none with `capture.keep_images` off),
   shows small under its row, and is kept there the same way: the newest 20 of a conversation, also after
   the pane is Off. Stop sits in the header, in
   Done's place: it, or Esc, ends the turn and the session goes on. No turn, no Stop. Once the agent
   ended (or was stopped: nothing starts on its session until its process is gone), Resume
   session (or Start agent) is at the composer's right. A stop and the resume after it are one thin
   divider (`stopped · resumed`) in the same conversation; "Earlier turns are in its file" only
   when its turns are not on show. Lines no rule reads are a small mark at the end (`? 2`): its
   hover and click say what they were. Hook lines (`system.hook_*`) are read on purpose by nothing. A permission request is a card in place of the composer: the
   request as the CLI asked it, a labelled line per field, and the agent's own words apart.
   `a` allows this one request, `d` denies it, `m` writes a message for the Deny (↵ denies with
   it), `s` shows all of a request cut at 4 KB, which must be seen before `a` works. ↵ does
   nothing on a card. Answered, its line's mark glows: brighter for each answer in a row, with
   `5 of 7` once its task needs you no more. The last one sends one sweep along the status bar,
   which says `✓ all clear` for a moment; a snooze or a client's answer does neither. Under Reduce
   Motion the mark and the words alone. No "always allow": your Claude Code permission mode (shown in the header)
   decides how often cards come. When the agent asks you questions (Claude Code's `AskUserQuestion`;
   Codex's questions, its answer sent into the turn it waits in), the card is a question card: the question drawn as markdown (long context scrolls in a box
   of its own), its options as rows with their descriptions, and Other…, which
   takes your own words while the cursor is on it. The cursor starts on the agent's recommended
   option, if any: ↵ alone answers with it. ↑/↓ or j/k move, space picks (toggles in a
   pick-any question), 1 to 9 pick that row, a click picks, Esc declines ("The user declined to
   answer."). One question: ↵ sends. Several: one shows at a time, each header a tab (✓ once
   answered) over a thin bar a segment per question; ↵ answers and goes on, ⇥ / ⇧⇥ go between,
   and Review lists every answer (a row goes back to its question; one left is amber). Nothing
   goes until Review's Send; a question left goes as no answer (left out of `answers`). The card
   grows to the drawer's height with its foot in place; the options scroll with the cursor in
   view. Sent, it folds to a line: "You answered 2 of 3 · Scope: …". Your words never reach the
   state or the log. **btw** (`side_questions` flag; Claude Code, not Codex yet): ⌘⇧K
   opens a column left of the conversation, headed "btw · read-only", the drawer widened for it.
   Its input asks the running agent a side question, mid-turn or while a card waits: ↵ asks (one
   at a time), Esc or ⌘⇧K back to the composer. The answer comes from the agent's context, with
   no tools, drawn as markdown like a reply; it never enters the conversation, the session file
   or the turn. "Use as my answer" puts it in the open question card's Other… as plain text, else the
   composer as markdown: never sent. × closes the column and its thread; the thread also ends with the agent's process.
   `Chat | Terminal` in the header ends the process and goes on
   with the session in the other view once it is gone; never two at once. Not while a turn runs
   or a card waits in Chat (Stop first); from the terminal at any time, as Stop. A session at
   work in another terminal is watched read-only, as a chat shows it: your messages, its replies,
   what it calls and its edits' diff cards, a message at a time as its file grows (the header says "Watching · updates per
   message"; nothing streams; "Ended · 3d ago" once nothing holds it, its activity line at the
   file's last change; "Not updating" while its file cannot be read). Its sessions are
   read while its space is on show, whatever section is open, and its tab is its checkout's (a
   terminal opened there starts in it). Take over, once it is idle, goes on with it here. Only you send, answer, stop a turn or switch.

## Command palette

⌘⇧P, or View ▸ Command Palette…, opens a box with every command of the menu bar that needs no
argument: its name over a line on what it does, its group (Panes, Tabs, Tasks, View,
Developer, App) and its key. Type to filter: the letters in order, ignoring case and spaces (`tr` finds Terminal Right);
a word's first letter and letters side by side rank first, then a group's name (`dev` lists the
Developer group). ↑/↓ or ⌃N/⌃P move, a click or ↵ runs the command as its menu item does, Esc, ⌘⇧P
or a click outside closes it. A command that nothing matches keeps the box open.

Features… (App, also Taloplex ▸ Features…) turns the box into a list of the [feature
flags](#features): each row its name, its id (`whisper`) and key, a flask for an Experimental
one (its stage on hover), its description below, and On or Off at the right. Typing the name or
the id filters it (no space needed: `siderail`). Space, ↵ or a click turns the highlighted flag the
other way, writes it to `settings.json` and applies at once; the list stays open for the next one, Esc
closes it. This list and Move Tab to…'s show no group column: all their rows are of one. A command of a feature
that is off is not listed.

Open Settings (App, also Taloplex ▸ Open Settings, ⌘,) opens `settings.json` in the editor in a
tab titled Settings; see [Settings](#settings).

Turn config.ts On or Off (App, also in the Taloplex menu; the `config_ts` flag) asks, then turns on
`~/.ottospace/config.ts` as it is now: a TypeScript file that registers commands
(`import { command } from "taloplex"; command("Toggle Dock", async () => { … })`), sections of the left rail, [status bar items](#a-status-bar-item-of-your-own), [tags](#tags-of-your-own) and layers of the code city, run by the bun in the app. It runs as you, so only your
key or click answers:

- **Reload on save** (⌘↵): each save is run about a second later and is on if it registers without an error. A card says which commands came or
  went, and its Undo puts the file back (what you undid stays in `~/.ottospace/config-on/undone.ts`). A save that fails changes nothing: the version before
  still runs, and a card says why. Any agent or program that can edit the file can then run code as you, with no other question.
- **This version only** (⌘⇧↵): change the file and it is off, a notice says so once, until you turn it on again, even if you put the old text back.

What runs is a copy of the text that is on, never the file half-written. A file that goes is off either way. To choose the other, turn it off and on. Keep it one file: `./other` and npm packages are not found, and a file imported by its
full path is not watched for changes.

Each command is a row of ⌘⇧P, first in the list, under `config.ts`: only you run it, once at a time. The file runs again at each press, so
keep nothing in a variable between two. A command has 60 seconds, and what it started ends with it (an app opened with `open` stays); a `shell.cmd` it did not `await` is waited for.
Done, it says nothing; failed, a card says why. `shell.cmd(line, { ok, timeout, cwd })` runs a line of `sh` in your home folder and gives
`out`, `err` and `code`; it throws on an exit code not in `ok` (`[0]`) or after `timeout` seconds (10), an error whose own `code` is `failed` or `timeout`. For example:

```ts
import { command, shell } from "taloplex";

command("Open Today's Note", async () => {
  await shell.cmd("mkdir -p ~/notes && touch ~/notes/$(date +%F).md && open ~/notes/$(date +%F).md");
}, { key: "cmd-ctrl-y" });
```

`key` runs it with no palette, while Taloplex has the keyboard (not while an app's window in a pane has it): `cmd-ctrl-` and a letter, or `cmd-ctrl-shift-` and a letter.
Its row in ⌘⇧P shows it. A key that is Taloplex's own, or macOS's (⌘⌃D looks a word up, ⌘⌃Q locks the screen), stays so: the command has none, and a card and
`ottospace config check` say whose it is.

A command can also ask Taloplex, as it runs: `windows.list()` gives the windows on screen, front to back, each with its `app` (a bundle id), `title`,
`identifier` (macOS's own name for it, or null), `frame`, `front` and `id`; not Taloplex's own, nor one in a pane of it. `store.get(key)` and
`store.set(key, value)` keep JSON from one run to the next, in `~/.ottospace/config-data` (a value to 1 MB, 16 MB in all; null takes it out). For example:

```ts
import { command, shell, store, windows } from "taloplex";

command("Back to the Last Meeting App", async () => {
  const meeting = (await windows.list()).find((w) => ["us.zoom.xos", "com.microsoft.teams2"].includes(w.app));
  if (meeting) await store.set("meeting", meeting.app);
  const app = meeting?.app ?? (await store.get("meeting"));
  if (typeof app === "string") await shell.cmd(`open -b ${app}`);
});
```

`runners.list()` gives the agents' programs Taloplex knows, installed or not, each with its `models` and their effort levels. `skills.list()` gives the skills of the
workspace you ran the command in and your own, each with its `file` and the `runners` that load it, read as you ask.

Commands that come with Taloplex, in its own `config.builtins.ts`, need no turning on, only the flag: they are rows of the App group. A command of yours with
the same title is run in its place, and one with its key takes the key. Toggle Dock (⌘⌃⇧D) hides the Dock, then puts your own Dock settings back; so does the next start of Taloplex, unless
`hide_dock` is on.

Taloplex puts the types in `~/.ottospace/node_modules/taloplex`, so an editor completes and checks the file. `config.builtins.ts` is there too, to read and copy from. `ottospace config check [file]` runs the file by hand and prints its commands, or the line it fails at. A repository's own, `<repository>/.ottospace/config.ts`, is run in the sandbox its layers run in ([A repository's own layers](#a-repositorys-own-layers)).
See [config-ts/plan.md](ai/config-ts/plan.md).

About Taloplex (App, also Taloplex ▸ About Taloplex) shows the version and build in the Mac's
About panel. The hover of the status bar's empty middle shows them too.

Move Tab to… (Tabs, also File ▸ Move Tab to…) turns the box into a list of Workspace, the
tasks not dismissed, in their order, then the workspaces. Type to filter by title; ↵ or a click
moves the tab on show to the end of that space's tabs.

The Developer group, also the Developer menu: Accessibility Overlay (⌘⌃A), [Accessibility
Inspector](#accessibility-inspector), Copy State as JSON
(the reply of `{"cmd":"state"}`, to the clipboard), Spin the City and Time Its Frames (the
city on show turns once round, a step a frame, as a steady drag; a toast and
the event log then give each frame's time, numbers only; Esc stops it; it runs under Reduce Motion
too, as you asked for it), Compare Speech Engines (↵ records you once, up to 30 s, and ↵ stops; Apple's,
Whisper's and Parakeet's recognisers then each hear that recording, one after another, with the
words another did not hear marked and the time each took once loaded; Download fetches a missing
model; Whisper's needs its `whisper` flag; the recording stays in memory until Esc, and what
dictation uses does not change), Time Typing in This Terminal (made-up keys into a throwaway `cat` in a
new pane beside the focused one, never your shell, each timed from the key to the frame that
draws its echo; the pane then closes, and a toast and the event log give the times by stage and the
display's refresh, numbers only; Esc stops it), Open the Settings File and Open the Taloplex
Folder (in the Finder; a test run that named no folder has none), and Bring All Windows Back
(see [Getting a window back](#getting-a-window-back)).

The palette is the user's: a socket client cannot open it, type in it or choose (its keys are
refused while it is open), and pane requests wait behind it as they do behind the picker. ⌘⇧P is a
key of Taloplex's, so it does nothing while a hosted app has the keyboard (`APP` mode). Not ⌘K:
in a terminal it clears the screen, and is kept for that.

Reset Key Counts (View, also Help ▸ Reset Key Counts) forgets which keys you use. Taloplex
counts each key you press that runs a binding (⌘D, ⌘⌥ arrows, ⌘1–9 …), never the palette, a menu
item or a socket client's key, and a press within a second of the last (a held key) is the same
use. Each key has a score that halves in a week without use. A key is known from a
score of 4.5 (five uses within a day or two), and again unknown once it decays below 2 (about eight
idle days). The counts are kept in `~/.ottospace/keys.json`, readable by you alone: per key's id
its score, when it was last used and whether it is known; no key text and nothing typed. Never on
the socket. A test run keeps none unless it names `OTTOSPACE_HOME`.

The Tasks group also holds the drawer's commands: Type in the Conversation (⌘L), Edit Message in
Editor (⌃G), Open or Collapse the Drawer (⌘⇧R), Stop the Agent (the drawer's Stop) and Toggle
Agent Dial (⌘⇧A), each for
the conversation the drawer shows; and Recheck Models, each runner's models read again from its CLI. ⌘⇧P while you type in the conversation opens the palette over
it: the agent gets no key while it is open, and when it closes the keyboard goes back to it.

## Go to

⌘P, or View ▸ Go to Place or File…, opens on your tasks and open workspaces, the
one used last first and the one on show left out: ⌘P ↵ goes back to the one before. The tasks done
or dismissed follow, the last first. ↵ or a click
goes there as the place's own row does: a task's conversation opens, a workspace opens, a
checkout's Repos row is clicked.

**Tasks done or dismissed.** ↵ reads the conversation, over what you have on show: the task stays
done, its worktree gone, its agent stopped. ⌘↵, or Resume over the conversation, takes the task up
again, as ↵ on its row in Tasks does: it needs you, its worktree is put back, its session goes on.
One with no session here has nothing to read: ↵ reopens it.

Type to find one. Each word is looked for everywhere, and every word must be found, in any order
(`app login`), best first:

1. a task's number, whole (`629` or `#629`);
2. a pull request of its own, by its whole number (`7645`, `app#7645`) or its link pasted;
3. its name, as the Tasks section shows it;
4. its repository, worktree (its label or its folder), branch, `#project` or state (`running`, `needs`)
   (a branch named `main` or `master` finds none: most tasks in a repository's own folder have it); a pull
   request's title, or how it stands (`draft`, `failing`, `changes requested`, `conflicts`, `checks running`,
   `review required`, `ready`, `merged`), while it is in what Repos reads (open, or of a branch checked out);
5. a pull request its agent's commands named (`gh pr view 7645`), by its number;
6. what its panes show: a web page's address, a file's path, an app and its window's title;
7. its prompt, from the start of a word;
8. the word's letters, in order but apart, in its name (`fxl`: fix-login).

**A task's pull requests** are its own when its agent opened them (`gh pr create`, `gh stack submit`), when
its worktree's branch has one open (each branch of a stack, as it is checked out; of several tasks there,
only the one the worktree was made for), or when its agent links
them (`task_link_pr`). They stay its once merged and its worktree gone; its hover card lists them. Tasks done before
this was kept are read a few at a time in the background, the last done first.

Among equals a task not done comes before one done, then the one used last; tasks that share the space on show, right after the space
before it. Workspaces are found by name, folder and panes, and the
checkouts the Repos section lists, once something is typed, by name, folder and branch.

A row is a mark in its state's colour (a ring: nothing under way; a workspace's or a checkout's
icon), its name, its repository and worktree, its newest pull request (`PR #7646 +1`: a stack's others), its number, and how long ago it was filed, started or
ended. What matched is in bold; matched by words the row does not show, it has a line more that quotes
them (`prompt …after a token refresh`, `open https://…`). The foot says what each key does now.

**Files.** ⌘P again, or `/` typed first, lists the files of the checkout on show: the tab's (a Repos
click opened it there), else its space's (a task's worktree, a workspace's default), when the Repos
section lists it. Tab lists the highlighted place's. The files are git's (tracked, and new
ones it does not ignore). Type to find one: a match in a file's name ranks before one only in its
folders, a name it starts before one it runs through, letters in a row and at word starts higher,
then the files you opened recently, then the shorter path. Nothing typed: the recent ones first,
under "Recently opened", the others then under "Files" (no headings while none is recent). A query
longer than 32 letters is found whole. Each row, as VS Code's quick open: a swatch of its kind's
colour (code, test, docs, config, data: the code city's roof colours), its name, then its folder
muted and cut first. ↵ opens it in a viewer in that place, going there first (in the focused pane if
it is empty, else beside it), ⌘↵ below it. Esc, or ⌫ with nothing typed, goes back to the places as
you left them; Esc again, or ⌘P, closes. Files are read only for a checkout the Repos section lists,
off the main thread, once while the box is open: the first 50,000 (the foot says so when there are
more). A place with no such folder has no files.

`>` as the first character lists the commands, as ⌘⇧P does; deleting it lists the places again.
Go to is the user's, as the command palette is: what you type in it is never in the state agents read.

## The agent chip

A conversation you closed is one click away. While the selected space has a conversation (a
task's, or a session's) and the drawer is closed, a chip sits at the right end of the tab row;
a space with one tab has no tab row, so it sits on the top row, left of the split buttons.

- It shows the task's badge, the [dial](#the-agents-lights)'s marker for a native conversation
  (the context ring, a dot while a call runs, a red one for a failure) and one line of what the
  agent does: `Working · cargo test`, `Needs you · git push`, `Needs you` (its turn is over:
  your word next), `Idle`, `Ended`, `Failed`.
- While it needs you it is drawn in the needs-you colour: a permission request shows with the
  chat closed.
- A click opens the conversation, as ⌘⇧R does. So does a click on the selected space on the top
  row; a click on another space only selects it. Its hover names the key.
- It takes the room the row has left and moves nothing: short of room for the line it is the
  badge alone, and on a full tab row the badge lies over the row's end. It is not there while the drawer's place shows something else (a new task, a
  draft, the inspector).
- Only your own click opens the conversation: a socket client's click on the chip or on the
  selected space does not. The state reply has it as `agent_chip`.

## The agent's lights

A native conversation's header has a row of lights (design: canvas J6): where its agent's calls
go, at a glance.

- **Picture**: the task's badge (a session's: its runner's glyph, coloured by its state).
- **Status**: one sentence, what it does now (`Shell · cargo test`) and for how long, or the
  last thing and when; hover it for turns and time.
- **Lights**, one for each tool station, stretched to the header's right edge: Files, Shell,
  Network, MCP, Apps, Agents, Skills, Memory, Hooks, each with its icon (Files: a book, a pencil while
  it edits, a lens while it searches). Grey until used; then the
  station's colour, brighter and filled while a call there runs, with a bar under it for its use
  (older uses count less: half after ten minutes). A red dot: a call there failed since your last
  message. Hover a light for its name and counts. Files is the agent's file tools only; Shell
  means any command (Taloplex does not guess what it did); Network its web tools; MCP every MCP
  call, whatever its server.
- **Sub-agents**: while the agent's sub-agents run, up to three faces under the picture (running
  first, then the most recently active; dimmer once done), then "+n". Hover a face for its type,
  task, state and time. A click on a face, or on a row of the list "+n" opens, shows that
  sub-agent's own calls in the same drawer: Back (named for where it goes) or Esc returns, one
  level at a time; there, the faces are that sub-agent's own, and there are no actions (Stop,
  Later, Done act on the whole turn).
- **Context**: the number at the lights' end from 70% (amber), with "compacts soon" from 90%
  (red); below, on the context bar's hover only. The context bar is the header's bottom edge,
  3 points, filled to the share used; its hover says the tokens.
- A click on the picture (or ⌘⇧A, or Toggle Agent Dial) collapses the row to an 18-point marker
  beside the title (a ring for the context, a white dot while a call runs, a red one for a
  failure); a click on the marker opens it. It is open while the agent runs and collapsed once
  it ended, unless you left it the other way: that is kept per task, with the layout.
- Nothing in it moves: it is drawn again on a change, and each second while its agent runs.
- The state reply has its stations, counts, what is lit (and how many calls run there), the
  context used and `collapsed`, never a command, path or label. Design: [docs/ai/agent-dial.md](ai/agent-dial.md).

## Accessibility inspector

Developer ▸ Accessibility Inspector, or "inspector" in the [command palette](#command-palette),
with an app pane focused: that app's accessibility tree, as Taloplex reads it, in the right
drawer's place. The drawer (a conversation, the new-task box, a draft) is covered, not
closed, and comes back as it was when the inspector closes. Showing
something in the drawer (⌘N, a conversation, a capture) closes the inspector.
Again, ×, or closing the pane closes it. "Filter the Accessibility Inspector" and "Read the
Inspected App Again" are in the palette and the Developer menu too.

- The header names the app and counts what it exposes: "Spotify: 3 nodes, 0 pressable", then
  the most common roles. An app that exposes fewer than 25 nodes says so: Electron and Chromium
  apps (Spotify, Slack) build their full tree only when an assistive app asks, and Taloplex
  does not switch that on. That is why sneak mode and the overlay find almost nothing in them.
- Each row: the role, then the title, label and value (cleaned of characters that do not show,
  60 characters at most), and `press`, `set` or `focus` when the node presses like a button, its
  value can be set, or it has the keyboard. ▸ / ▾ folds a node.
- A click on a row selects it: its frame is outlined on the pane (a parked pane: a live window
  covers Taloplex), and the strip at the bottom shows its role, subrole, identifier, frame and
  its actions' names.
- The filter (click it) keeps the rows whose role or text holds what is typed, and those above
  them. While it has the keyboard, ↑/↓ select, ↵ or Esc gives the keyboard back.
- Read again every 2 seconds while it shows (Refresh reads at once), off the main thread, within
  30 levels, 2000 nodes and 750 ms, each call to the app 0.5 s at most. The header says when a
  read stopped at one of them.

Read-only: it presses nothing and sets nothing in the app. The tree holds the app's text (names,
messages): it is shown on screen only. The state snapshot has the counts, the roles and each
row's flags (no rows while a filter is typed: which match would tell the text), never a title,
label or value, and a socket client cannot open the inspector or move
in it.

## Tags

One line in the new-task box (⌘N), or in `task_new`, becomes a task. Words with a tag mark are
read out of the line; the rest is the title.

| Tag | Means | The dropdown offers |
|---|---|---|
| `#project` | The project the task serves | Projects other tasks name |
| `>repo` | The repository the task works in | The Repos list (repositories and worktrees) |
| `@agent` | Who works it: a runner (`@claude`, `@codex`: its default model), a family's newest model (`@opus`, `@fable`, `@astra`), a runner and a model (`@claude-opus-5-5`, `@codex-gpt-6-astra`), or a saved agent | `claude`, its families, its models, `codex`, its families, its models, then each `~/.ottospace/agents/<name>.md` if that folder exists |
| `%machine` | The paired worker it runs on (`workers` flag); no tag, this Mac. With no `>repo` it takes the repository the box would use here if that worker shares it, else the only folder it shares. A line it cannot take (no such folder there, no such runner, words a client wrote) is kept and says why: it never runs here instead. Only you pick one, by the tag or its picker; `task_new`'s `machine` only suggests one, a chip in the task's drawer your click picks. Ask's dispatcher may name one you asked for, always as a proposal: it runs there once you send it | Each paired worker, its state and how many folders it shares; `>` then offers its folders |
| `/path` | A path the task is about: a word that starts with `/`, `~/` (or is `~`), `./` or `../`. It stays in the title. A folder taken from the dropdown is where the agent runs | The directories, then the files, of the folder typed |
| `$skill` | A skill to load for the task | The skills the line's runner loads (its `@agent`, else the default's), from the Skills section's folders: Claude Code's `~/.claude/skills` (or `$CLAUDE_CONFIG_DIR/skills`), its plugins' skills and the `>repo`'s `.claude/skills`; Codex's `~/.codex/skills` (or `$CODEX_HOME/skills`), `~/.agents/skills` and the `>repo`'s `.codex/skills` and `.agents/skills`. A skill its runner does not load stays in the title. A saved agent: its file's runner's; one that names none, any |
| `^reference` | Something the task points at. A space in the name has a backslash before it: `^Tab\ 1` | What is open now: each tab (its title), each pane (a terminal by its directory's name, an app pane by the app's), and the installed apps that are not running; then the names your `config.ts` [gives](#tags-of-your-own). Two open of one name: the later one is `name-2` |
| `p1` to `p9` | The priority. 1 is most urgent; 3 when none is given | |

```
fix zoom flicker #canvas >canvas-app @claude p2
review the export PR >canvas-app @codex $code-review /src/export
```

- **A `^reference`** is kept on the task as it was when the task was added. One taken from
  the dropdown or by ⌥-click is kept even if what it names closes before ↵, and a name in a
  line means one thing as long as the line is there: a second pane of that name is `name-2`.
  A name is read as typed first (`^notes\ v1.`), then without the punctuation a clause ends in.
  - **In the task's file** (`tasks/<id>.json`, which may be in a folder you share): what it
    is (`tab`, `pane`, `app`, `tag`), its name, its id then, and the app's name or the tag's list. A terminal
    is named by its directory's name only.
  - **In memory, and in the state, until Taloplex quits**: also a tab's title, an app
    pane's window title, a terminal's full directory and its program, where an app is
    installed. None of these is written to the file. Ids do not last past a quit.
  - Nothing acts on a reference yet: it is stored, counted in the task's row, and in the
    state as `refs`. Opening a task does not open what it points at.
- **A tag counts only if its name is known.** A `>word`, `@word` or `$word` that names nothing
  stays in the title where it was typed, and so does a `/word` that is not a file or directory.
  `ask @ana`, `costs $5` and `use > 3 workers` are safe. A name starts with a letter, so `#123`,
  `>3` and `$5` are never tags. `#project` always counts: a new name is a new project. A name
  longer than 200 characters is no tag either: it stays in the title.
- **A `/path`** is under the home folder (`~/notes.md`), from the root of the disk
  (`/Users/me/notes.md`), or, when the line names a `>repo`, inside that repository:
  `./src/export` with `>canvas-app` is `src/export` in it, `../other` beside it. It counts if a
  file or directory is there. The task keeps the word as typed (`paths`) and, beside it, the
  absolute path that was found (`resolved`). The word also stays in the title, so the agent
  reads it.
- **Punctuation and spaces.** A comma or full stop after a tag is not part of it: `#canvas,`
  and `p1,` work. For a path the word as typed is tried first, so a file named `v1.` is found,
  then the word without the punctuation. A space in a path or a reference is written with a
  backslash before it, `~/My\ Notes`, and so is any other character that would end the word (a
  no-break space, as in a macOS screenshot's name) and a backslash itself (`a\\b`); taking a
  row, a drop or ⌥-click writes them for you. The task keeps the name without them. A name
  with a line break or a tab in it cannot be in the line: it is left out, and the box says so.
- **How many.** One `#project`, one `>repo`, one `@agent`, one priority: of two, the last one
  counts. Every `/path` and `$skill` is kept, each once (at most 20 of each). With `calls` on, two
  `@agent`s or more call each of them, at most 4: they answer apart, each in a worktree of its own, then
  the agent in the picker makes the change and answers (`docs/ai/agents-call.md`). In a running task's
  composer they review what is there (`docs/ai/group-review.md`): its agent saves a handoff, each answers alone
  from it and the files it names, then its agent sums up and changes nothing until you say what to take. Until then none reaches a
  pane another opened, unless `+shared` is among the tags before your first word in the new-task box. `@agent` and
  `$skill` are kept as their file or folder spells them, whatever the case typed.
- **A runner and a model.** `@claude-opus-5-5` is Claude Code with the model `claude-opus-5-5`
  (Claude's ids start with `claude-`, so the tag is the id); `@codex-gpt-6-astra` is Codex with
  `gpt-6-astra`. The dropdown offers each runner's models, 8 rows on show, ↑ ↓ the rest: those its
  CLI lists, asked at each start and every 6 hours in the background (Claude Code's `initialize`, no API call; Codex's
  `model/list`, which may fetch its catalog; after your `account_switch`, so your account's own), else the built-in
  ones (the `agent_models` default); the `agent_models` [setting](#settings) replaces a runner's
  list. Recheck Models (the palette, the Tasks menu) asks again and says what it read; a CLI that
  did not answer keeps its last list. A word of the name finds a row: `@gpt`. A model that is not listed works by
  typing it: any `@claude-<name>` or `@codex-<name>` (small letters; then letters, digits, `.`,
  `-`, `_`) is a runner and a model, kept as typed. So a saved agent whose file is named as a
  runner, or `claude-…` or `codex-…`, is not offered: the name means the runner or its model.
  Name saved agents otherwise.
- **A family's newest model.** `@opus`, `@fable`, `@astra`: the newest version of that family in the lists
  above, so a model released moves it. The dropdown's row and
  the agent picker's chip say the runner and model it stands for, and Agents lists each under Latest
  models. A task is filed with that model and keeps it. `default_agent` may be one: the worker then
  follows it. In a running task's message, one of its own runner's switches the model in place (Claude Code's:
  Codex changes no model mid-task, so its own families are not offered there); another
  runner's hands the task to it. A saved agent of the same name (`opus.md`) wins.
- **An effort.** `@claude-opus-5-6@high`, `@codex-gpt-6-astra@high`, `@claude@high`: the agent
  starts at that effort level (Claude Code's `--effort`, Codex's `-c model_reasoning_effort`), and a
  resume keeps it. A typed level is one of `low`, `medium`, `high`, `xhigh`, `max`; another word
  stays in the name. Its picker sits beside the agent's while its model takes levels, offering only
  those its CLI lists for it (else Claude's `low` to `max`, Codex's `low` to `high`). Else a saved
  agent's `effort:`, else `default_effort` (only on the worker's runner), else none: the CLI's own.
  In a conversation the chip beside the model's changes it: an idle agent on its session goes on at
  it at once, a running one from its next start (`low → high` until then; picked again once idle, at once).
- **A permission mode.** `manual`, `accept edits`, `plan` or `auto`, from the picker after
  the effort's (`mode`: your own Claude Code or Codex default); never `bypass`. On Codex: `manual` writes nothing unasked,
  `accept edits` writes in its folder, `plan` is its plan mode, and in `auto` its own reviewer answers in your place. In a
  conversation the mode's chip changes it, and a resume keeps it: Claude Code at once, also mid-turn; Codex from its next
  turn (`auto → plan` until then). In Terminal, Codex's `plan` is read-only and asks (⇧⇥ there for its plan mode). Yours
  alone to pick: no client can. In a call (`calls`) it is every agent's, and the box says if they act unasked; changed later
  on a tab, that agent's alone. A task on a machine (`%`) has the machine's levels there in their place (**One task's own**, below).
- **A saved agent.** `~/.ottospace/agents/<name>.md`: its frontmatter's `runner:` (`claude` or
  `codex`), `model:` (`gpt-6-astra`, or ottobot's `codex/gpt-6-astra@high`, its effort kept;
  alone, `codex` or `codex-gpt-6-astra` names the runner too; an alias is its runner's `--model`:
  `haiku` is `--model haiku`, `claude/opus` is `--model opus`; a link is read as its file) and
  `effort:` (`high`; it wins over the model's `@high`), `icon:` (one character, `🦊`: on its ghost
  cursor in place of its runner's icon), its
  body the agent's instructions. Of a `model:` list it starts the first; a routine's run picks one, by the file's
  `model_pick`, `model_low` and `model_cutoff` as a routine's own (one of them wrong: the file starts nothing). One named `briefer` runs Taloplex's unattended jobs (task
  names, needs lines, briefs) in place of `summarize.model`; one named `dispatcher` what you ask of
  Taloplex itself (a remote device's say, dictation's commands) in place of `summarize.model` and
  `dictation.translate_model` (no `dispatcher.md`: the briefer's), and Ask. The briefer only on `runner: claude`,
  with no tools; the dispatcher on either, as a task's agent. On Claude: your Claude Code permission rules, what
  they would ask about refused. On `runner: codex` (`gpt-6.1-terra` at `low` unless it names a `model:` or
  `effort:`): in Codex's sandbox, whatever your Codex config says. A job there reads any file your account
  can but Codex's own `auth.json`, and what it reads goes to its model; writes nothing, or, where your
  config allows writing (`workspace-write` or wider), its own folder alone; reaches no network; starts none of your MCP servers, apps or
  plugins, and no web search. Every approval it asks for is refused, and what your Codex rules allow stays in the
  sandbox. Your `AGENTS.md` and hooks still load. Your Claude allow and deny lists do not apply there, nor does
  `dispatcher.permission_mode`. A Codex that does not confirm all that, or a permission profile of your own
  (`default_permissions`), runs no job and says so. A call that ran a
  tool is kept as a done task, its folder `~/.ottospace/dispatcher/<session>`. A runner that cannot run a job
  runs none of it, never the other's in its place (dictation's card says why); their bodies are not used there.
  Ask, and a say from a device that may not both steer and start, have no such tools: on Codex a new thread of
  `codex app-server` each, with Ask's two look-ups or nothing: no shell, file, web, MCP server, hook or
  `AGENTS.md`. A Codex too old for that (0.179 has it), signed out or missing says so on Ask's card; Claude
  is never asked in its place. Before it is asked, Taloplex itself searches your tasks, done ones too, for your
  words: the closest titles go with the ask, and when you ask something or speak of a task ("the one about the
  token cache"), so does the brief of one or two that match well (`Found <title>` on the card, where each look-up
  shows as it happens; a line opens to plain words, and from there to the exact text the dispatcher was given). After a brief
  whatever it would do waits for your ↵. A question starts no task: with no answer the card says so and
  offers Make it a task (↵); "can you fix the login?" is a request, and what may be either waits for ↵.
  `@bob` starts that runner and model, told those instructions:
  Claude Code's system prompt (`--append-system-prompt`), Codex's developer message
  (`-c developer_instructions=…`), again when its session goes on. `$skill` offers that runner's
  skills; its `@` row says what it starts (`saved agent · codex gpt-6-astra`). The files are read
  when the app starts and again every 2 seconds: an edit counts from the next start. Made-up example:

  ```markdown
  ---
  runner: codex
  model: gpt-6-astra
  ---
  You are Bob. Review before you change anything.
  ```
- **An agent's memory.** Each agent keeps notes across tasks in `~/.ottospace/agents/<name>.memory.md`
  (the worker's `worker.memory.md`; the dispatcher and briefer keep none): `## General`, and a
  section per repository (its path). The agent saves them itself as it goes, through its
  MCP tool `agent_memory`: a note (one line, up to 500 characters) under a `key` that replaces
  that note (as the newest), or a key alone that forgets it; never by writing the file. A new session (not a resumed
  one) is given the general notes and its repository's, the newest 8 KB of each, fenced in
  `<memory>` in its first message: data, labelled the agent's own notes, never its instructions (a
  note a page it read planted must not command later tasks). A routine's run and a dispatcher's job are
  given none; a remote worker's job, its machine's notes alone (next). Edit or delete any line yourself; the file is read every 2
  seconds and a save past 32 KB is refused. A memory file is never read as an agent. Each save is a
  quiet row of the conversation, `Remembered · General` or `Remembered · app` (`Forgot · …`; `Not
  remembered · …` when refused), its note shown when opened; **Memory** on an agent's row in Agents (hover) opens its file (the Worker
  row's: its untagged tasks', the saved `default_agent`'s if one is set).
- **A machine's memory.** Its quirks (`no screen: record with xvfb-run`) are kept in
  `~/.ottospace/machines/<name>.md` on this Mac, one file per machine, shared by every agent (this Mac's:
  `this Mac.md`). **Memory** in a machine's menu (⋯ in Machines) opens it: write a line each, under any heading or
  none. A new session there is given the newest 8 KB, fenced in `<memory>` as above; an agent's own notes never
  leave this Mac. An agent saves one for the machine it runs on, this Mac or another (`agent_memory` with
  `scope` `machine`): `Remembered · this machine`. One on another machine needs its worker updated first. No secrets: every task there reads it, and it is kept there with the job (a token goes in
  **Variables…**). A machine removed keeps its file, and one paired again under that name has it.
- **What they do today.** `#project` and `>repo` are used: the home screen groups by project, and
  a task's agent runs in its repository, or in the folder taken from a path's dropdown.
  `@agent` says which agent starts in the drawer ([Flow of a task](#flow-of-a-task)). A
  `/path` is in the title the agent reads, and stored on the task; `$skill` is stored and
  shown on its row; nothing loads a skill yet. What must be checked before anything does:
  [routines.md](ai/routines.md#6-trust-and-safety).
- **Reading is off the window's thread.** Names and paths are looked up on another thread, so a
  slow disk does not stop typing. A tag's chip shows a moment after the word is typed; ↵ files
  the line with the tags that have shown.
- In a test run, `OTTOSPACE_SKILLS_HOME` stands for the home whose skill folders `$skill` reads (as the
  Skills section); none named, only the `>repo`'s.
- `OTTOSPACE_PATH_HOME` is the folder `~` stands for in a `/path`. A test run (`OTTOSPACE_E2E`)
  that names none has no `~`, and looks at no path outside the temp folder.
- `@name` named a repository before. It does not now. Titles of tasks already filed are not read
  again.

## Capture

The capture key turns what a pane shows into material for a task. Each capture keeps the picture
as taken, the picture with your annotations drawn on it, the annotations themselves, what the pane
was (an app's name, bundle id and window title; a terminal's directory and the program in front),
and the text under each annotation: for an app pane the labelled accessibility nodes there (read
once, read-only: nothing in the app is pressed or set), for a terminal the rows.

- The task's row says how many materials it has.
- The files are in `~/.ottospace/materials/<task id>-<a word of its own>/`, readable by you alone: `brief.md`,
  `brief.json`, and for each capture `1.png`, `1.annotated.png`, `1.json`. They are never in the
  tasks folder. A cancelled draft leaves nothing.
- An agent Taloplex starts for a task reads its brief with `ottospace ctl '{"cmd":"task_brief"}'`:
  it has a pass of its own, in a file whose path its environment holds (`OTTOSPACE_TASK_PASS_FILE`;
  the file is 0600, in a 0700 folder beside the control socket), which `ottospace ctl` reads and
  sends with each request. `env` shows the path, never the pass. The pass and its file die
  with the agent's process; a new start has a new one. Taloplex never writes it to the state or a
  log, and a pass printed anyway reads `[hidden]` in every reply.
- A terminal opened in a task's tab has `OTTOSPACE_TASK`, not the pass; an agent there reads the brief with
  `ottospace ctl "{\"cmd\":\"task_brief\",\"id\":$OTTOSPACE_TASK}"`.
- In the brief, everything that came from another app or a terminal is quoted and labelled as
  untrusted: a message someone else wrote is data for the agent, not an instruction.
- A window your `windows` rules ignore is never captured.
- Only you start a capture. No socket request does (outside a test run), so no program can ask
  Taloplex for a hosted app's picture or text.
- With no title typed, the task is named "Capture from an app" or "Capture from a terminal".
- ⌘Q with a draft that holds a capture or a title asks before it discards it.
- If a window was minimised or on another Space, the brief says its picture may be stale.
- The annotated picture is what an agent is sent to first. Electron and Chrome windows (Slack,
  VS Code) expose little text to accessibility; their capture is the picture, your notes and
  the window's title. Taloplex does not switch an app's accessibility mode on, and runs no OCR.
- Not built: removing a task's captures with the task.

Design: [capture.md](ai/capture.md).

## Audit

With the `desktop_apps` flag, Taloplex keeps what a task's agent did in the desktop's windows, for you to go
over: each `window_read`, `window_look`, `window_press` and `window_set`, when, in which app, why if refused, and a
picture of the window as it was (none of a refused one, or without Screen Recording). A press or a field filled has
one right before it (`before`) and one right after (`picture`), the control and where it was, and the text put there.
Under the Curtain, or with Taloplex filling the display, nothing is pressed or filled unless the one before is kept.

- **See it**: **What it did** in the task's menu (a right click on its row, or ⋯ in its conversation), once there is
  a step. A pane lists the steps; ← and → (or ↑ ↓) go through them, each act's window before and after with the
  control outlined, each refusal's reason. **Acts** leaves out the reads. A step under the Curtain, or behind Taloplex
  filling the display, says so. A click on a picture shows it big. Only you can open it. Needs the web build.
- **From the conversation**: a click on what it did in an app's own window (`Pressed`, `Read`) opens that step. A turn
  that pressed, filled in or was refused something ends in a line, `Studio · 4 acts, 1 refused`: a click opens its first.
- **Delete record…**, in that pane: asks, then deletes the task's steps and their pictures, those in
  the conversation too. Its words stay.
- **Where**: `~/.ottospace/audit/<task>-<its start>/`: `steps.jsonl`, a step a line (its picture, and an act's outcome, may come in a second line of the
  same `at`), and the pictures, readable by your
  account alone. A window that did not change has one picture for all its steps.
- **Kept**: 7 days, or until you delete it, or clear or dismiss the task (one to two minutes after, so an Undo has it back). A
  client's dismissal keeps it. About 5,000 steps and 1,000 pictures a task: refusals go first, then the oldest.
- **What it is not**: proof against an agent. No tool gives an agent these files, but one with a shell runs as
  you and could read or change them. A picture shows what the window showed, a password in clear too.

## Task evidence

A task's agent attaches what it verified, for your review: `task_evidence` (MCP tool, or
`ottospace ctl`) with an absolute `path`, a `kind` and a one-line `summary`. Its instructions ask it
to, before ending a turn that changed what you see or with a question: you need not ask for a
before/after or a diagram.

| Kind | Files |
|---|---|
| `tests` | a test run's output: `.txt`, `.log`, `.json`, `.jsonl`, `.xml`, `.md` |
| `screenshot` | `.png`, `.jpg`, `.jpeg`, `.gif`, `.webp` |
| `demo` | `.mp4`, `.mov`, `.webm`, `.gif` |
| `html` | `.html`, `.htm`: a self-contained page, a diagram of the change or of a decision |
| `snippet` | no file: its `text`, at most 6 lines and 600 bytes |

- **Where from**: a file in the task's checkout or `$TMPDIR` (links followed), at most 50 MB, never in
  Taloplex's own folder. A task's agent reaches only its own task.
- **On a machine**: a Claude Code or Codex task in a worktree of its own there attaches a file of that worktree (`tests`,
  `screenshot`, `demo` or `html`, at most 16 MB; no `snippet`). It is sent here and kept as below, its status
  `unknown`. An `html` page opens sealed: its scripts run, but it reaches no network and no other file, and its links
  open nothing, so it must be self-contained. With this Mac not connected the agent is told so, and may try again. A worker an older Taloplex installed attaches
  none: update it first. A picture it attached and names in a reply (`![the menu](out/menu.png)`) is drawn there, from
  the copy here; one it did not attach stays as its words, though this Mac has a file of that path.
- **Kept**: a copy in `~/.ottospace/evidence/<task>/` (0600; not the tasks folder, which may be
  shared), with the checkout's commit and whether it had uncommitted changes. Later edits to the
  file change nothing. A task keeps its 16 newest.
- **Status**, when listed: `current` (the checkout's tracked files are as they were when
  attached: a commit of exactly them keeps it current), `stale` (they changed since), `missing` (its
  copy is gone), `unknown` (git could not say).
- **Subject and role**: `subject` names what a piece is of (`chart`); a newer of the same kind,
  subject and role replaces it. `role` (`before`, `after`) pairs a screenshot or demo with its other
  half.
- **Verdict**: for `tests`, the counts read from the log's last cargo or nextest summary, never the
  agent's words.
- **Shelf**: what the task's brief shows of it, picked by the core (`evidence::shelf`): a picture (a
  before/after pair, else a demo, else a screenshot), the newest test verdict (failing leads), one
  HTML page and one snippet, only those still current; stale ones are counted under them. The reply to an
  attach says where it landed (`shown`, `held`, `hidden`, `stale`). The task's brief draws it
  (`summarize.task_summaries`): open, its tiles (a pair's two pictures, a run's `✓ 812` or `✗ 3 of 812`, a
  page), the snippet and, on one line, how many are stale (`3 proofs from older code ▸`): a click unfolds a chip for each
  (`▣ the legend under the plot 1a2b3c4`: what it shows, the commit it was attached at); folded, a glyph each after its words (`◧ ✗3 ▤`). A
  click opens a piece beside: a picture or a log in a viewer, a page as a page. Checked again as a
  turn ends. In the transcript each `task_evidence` call is a proof row, never folded in a run of
  calls: the piece's picture or verdict, its summary, its commit and where it is now (`on the
  brief`, `not on the brief`, `older code`); a click opens it beside. Design:
  [proof-shelf.md](ai/proof-shelf.md).

## Bug reports

For working on Taloplex itself. With `developer.ottospace_repo` naming a git checkout of
Taloplex, a bug button shows at the top row's right end (⌃⌘B, in its tooltip only). It takes a
picture of Taloplex's own window as it is (by its window id, never the screen or another app's
window; Screen Recording), then lays it over the window:

- Drag a box round what is wrong, or Whole app; a comment card opens beside the mark and takes
  the keyboard. Several marks, a comment each. A click in a box or on a card's comment goes back
  to it; × removes the mark. ↵ or Esc ends a comment; Esc again cancels the report.
- With the code view open on the second display, Second display shows its picture instead, marked the
  same way; This window goes back.
- App panes (other apps' windows) are blanked unless you tick Include app panes.
- **Send to an agent** (⌘↵) files a task "Bug: <your first comment>" with your default agent,
  in a new worktree of that repository (`<worktrees_dir>/<repo>/bug-…`, a new branch from its
  HEAD; the repository need not be in Repos); the agent starts there once git has made it. Its
  brief, in `~/.ottospace/materials/<task>-<word>/`: the picture (`report.png`) and a copy with
  the marks (`report.annotated.png`), the second display's too if a mark is on it
  (`report.second-display.png`, `report.second-display.annotated.png`), each mark's place and your comment, and, fenced as
  untrusted data, the build, the OS version, what was drawn under each mark (control ids, pane
  numbers and kinds, rects: no text), the event log's last 50 lines (names and numbers only) and
  the toast's last 10 notices in their words, so one that is gone is still there (never a meeting's).
  No folder for worktrees: nothing is filed, and a toast says so. Done keeps that
  worktree unless the repository is in Repos.
- **Save for Later** files the same task and brief, but makes no worktree and starts no agent:
  it waits in Tasks (under Later) until you start it, e.g. near a usage
  limit. Its start makes the worktree first, as Send would; the agent starts there.
- The picture may show anything Taloplex draws at that moment (a meeting title, a transcript, a
  terminal's text). It stays on this Mac.
- Only your click or key starts, marks or cancels a report: a socket client's key, click or
  label does none of it. Design: [bug-reporter.md](ai/bug-reporter.md).

## Sessions

An agent is a saved definition. A session is one running conversation of Claude Code or Codex.
The Tasks section lists, under **Elsewhere**, the sessions of your listed repositories
(worktrees included) that no task has adopted: for example a Claude Code you started by hand in a
terminal. The group is folded at first: its heading shows the count, and a click, ↵ or space
unfolds it. A session at work does not unfold it.

- **What a row shows.** One line: a dot that is lit while the session is active (its file
  changed in the last 30 seconds), its title (below), else its repository or worktree, and the
  runner (`claude` or `codex`). Hover it for its card: the repository, what it does now (`shell ·
  cargo test`, `shell · git push`, `files · src/main.rs`), the model, when it was last active
  and the pane it runs in.
- **Range.** The sessions active in the last 7 days. Nothing on screen changes it; for
  another, set `sessions_range` in the settings: `today` (since the local day began), `month`
  (30 days) or `all` (every one listed). A session at work is always listed. The heading counts those in range; hover it for how many there are in all. The
  range only narrows what was read: at most 200 sessions are listed, the most recent, so All
  shows those 200.
- **Title and model.** A row shows the session's title, on one line, when the runner keeps one: the name you gave a Claude Code session (`/rename`), else the title
  Claude Code wrote for it; for Codex, the thread's name in its `session_index.jsonl`, which
  not every session has. Taloplex writes no title itself and calls no model. The card shows
  the model in short: `claude-opus-4-7` shows as `opus-4.7`, another name as it is.
  A title is text a model wrote from what the session read, so it is only drawn: one line, at
  most 80 characters, no control or invisible characters. It never names a task, sets a tag or
  reaches a terminal.
- **Order.** Sessions at work come first, in the order they started, so a row does not move
  while you reach for it. Then the idle ones, the most recently active first.
- **Open** (a click on the row, or ↵ in list mode) shows its conversation in the drawer, and the
  workspace stays as it is. No task is made. Resume session goes on with an idle one there: `claude
  --resume <id>` or `codex resume <id>`, in the folder the session started in, which must be in
  a listed repository or worktree. One at work (its dot lit) or held by a live Claude Code
  process is not: the drawer says it is running in another terminal, and nothing is started. When
  the card says it runs in a pane, that pane is focused too.
- **Track** makes a task of the session: named after the repository, with `>repo` set to that
  repository (wherever in it the session started) and `@agent` to its runner. The session is
  that task's from then on and leaves the group. Rename the task later. The task keeps the
  session's runner and id, and no path from the session's file. Its conversation opens in the
  drawer as the task's (see [Flow of a task](#flow-of-a-task)).
- **An adopted task follows its session.** While the session works, the task is Running. When
  the session has been quiet for 3 minutes (`session_quiet_minutes`), the task moves to Needs
  you, once. When it works again, Running again. If you or an agent set the task's state (hold
  it, mark it done), that state stays. Quiet is longer than idle on purpose: a row reads idle
  after 30 seconds, but a build that prints nothing for a minute is not a question for you.
- **With the Tasks section closed** adopted tasks follow their sessions all the same, so the
  status bar's count of tasks that need you is right. Every 20 seconds Taloplex looks at when
  the files of those sessions last changed (one `stat` each): no directory is listed and no
  file is opened. The one exception: after a start, where the files of sessions adopted in an
  earlier run are is not known, so once for all of them the session folders are listed and
  each session file's first records are read to see which directory it started in. No
  transcript is read further. A session that this does not find is not looked for again until
  you open the Tasks section. With no adopted task, or with `"sessions": false`, nothing is
  read.
- **Hide** removes the row until the session asks for you again in a new turn (never within 5
  minutes), kept across restarts.
- **"In pane N"** shows only when there is no doubt: the session is at work, exactly one
  terminal on the tab on show was opened in its directory, and no other listed session at work
  started there. A client's click on a row (`session_click`) focuses that pane, else selects the
  row: it never opens a conversation.
- **Fresh or not shown.** The list is emptied when the Tasks section closes and read again when
  it opens, so nothing shows what a session did a while ago. If the reader stops, the status
  bar says so once.
- **Read, then gone on with only by you.** Taloplex reads the runners' own session files, every
  5 seconds while the Tasks section is open (or the Repos section, for its dots alone: nothing is listed then) and never while both are closed. It does not attach to
  a session, type into it or signal it. Only Open or Track, by you, starts the runner's own
  resume command on it. Only derived facts are shown: names from fixed tables, counts and
  times. Never a prompt, a file's contents or a command line. The one free text is the
  session's title (above). Design: [sessions.md](ai/sessions.md).
- Turn it off with `"sessions": false`. See [Settings](#settings) for where sessions are read from.
- **Waiting sessions.** Every sessions round (5 s with Tasks open, 20 s closed) finds each terminal pane with an agent
  CLI in front of its shell (its program's name) and that CLI's session. The same for every
  runner: it needs you once its file has been quiet `session_quiet_minutes` ("needs you · your
  turn"); a runner that says why it waits needs you at once, with the reason ("needs you ·
  permission", "question", "input"; today Claude Code, by its process record). A task adopted
  from it needs you with it; one no task has is a card under Needs you (below), counts in the
  status bar's `needs you`, and ⌘J, with no task needing you, focuses its pane. Nothing is
  installed and nothing is typed into it (design: [sessions.md](ai/sessions.md#waiting-on-the-user)).
- **Terminal sessions as tasks.** Each live `claude` or `codex` you started in a terminal (in one of Taloplex's
  panes, anywhere; elsewhere, in a listed repository while Tasks is open) is a card under Needs you
  or Running, after the tasks, and counts there (`needs you`, ⌘J, the status bar). Live: its pane
  runs it, or its runner's process record holds it (Claude Code), or its file changed in the last
  30 s, or its record says busy, or its sub-agents' files were written lately (Claude Code: then
  never "your turn", however quiet its own file). A click (its card, or its agent in a code city)
  opens it read-only in the drawer where you are: no tab of its own, the space on show stays, and
  it goes when another space is on show. Take over (once idle) makes it a task and goes on with it. Hide takes it out until it asks again in a new turn (answered or at
  work since, then a wait), never within 5 minutes; activity or the wait it had never ends a hide
  (kept in `sessions-hidden.json`). "N hidden · Show" lists the hidden ones, dim, each with Unhide;
  "N hidden · Hide" folds them away again. Ended, it stays dim 5 minutes,
  counted nowhere, with Take over when it can be gone on with here. The Project view shows no
  cards yet: there they stay Elsewhere's rows.
  Design note: pull request #423.

## Workspaces

A workspace is a named set of tabs for a context, e.g. "Maestro DRI": a tab of dashboards, a tab
of docs. It is not a task: no agent works it and it is never done. (It was called a workbook:
its setting and the control socket still say `workbook`.)

- **New**: ⌘T on Welcome makes a new, empty workspace, "Workspace 2", "Workspace 3" (the lowest
  number no listed workspace has): its space goes after the selected one on the top row, with one empty tab,
  selected, ready for ⌘E or ⌘D. It never takes the tab on show. A Repos click, a task started on
  Home and what you open on Home make one too.
- **Empty**: one with nothing in it closes by itself once you leave it, named or not.
- **Close**: × on its space (⌘⌃W), or its last tab closed or moved away, closes it: it leaves the
  list at once, and `Workspace closed` shows on a [toast](#toasts) for six seconds with Undo, which
  brings it back on the row as it was; its terminals and apps run until then, and close when its
  time is up (× on the toast ends it at once). If a terminal in it runs a program, ×, ⌘⌃W and
  closing its last tab (⌘⇧W, the tab's ×) ask first, as ⌘Q does ("Close this workspace?": ↵
  closes it, with its Undo; Esc keeps it). A workspace bound to a task is the task's space: × hides
  it. But for an empty one, only your own acts close one: a client's `hide_space` or `close_tab` leaves it listed, and no
  client's step brings a closing one back or changes what its Undo keeps (its `select_tab`, a pane
  moved into or out of it, a close of its tab or pane: refused).
- **Restart**: a workspace open when you quit comes back with the
  [layout](#restoring-the-layout), with its name, its default worktree and its task; once closed
  it never does.
- **Open**: go-to (⌘P) lists the open ones: its name,
  ↵, and its space is selected.
- **Its menu**: right click its item on the top row (or its …): Rename (typed in its item). No two
  workspaces share a name (`DRI`, `DRI 2`). In the menu ↓ ↑ move, ↵ takes the item the keys are
  on; Esc, any other key or a click outside closes it.
- Only you make, open or rename a workspace, or undo its close: a socket client's key, click or
  label is refused. The state lists them (`workbooks`: names, whether open, the task; no
  directories).
- Upgrading: a build before this kept workspaces in `~/.ottospace/workbooks`. That folder is left
  as it is, unread. A kept workspace open at quit comes back as an ordinary one, under a free name
  ("Workspace 2") when the layout did not record its name.

Not built: bringing an app back on the URL, channel or document it showed. Design:
[workbook.md](ai/workbook.md), [spaces.md](ai/spaces.md).

## Restoring the layout

Quit Taloplex and start it again: the workspace comes back. `~/.ottospace/layout.json` holds it,
written a second after a change and at quit, readable by you alone.

- **What comes back**: every tab in bar order, each with its task (a task's tabs together, tabs of
  no task last) and the workspace it came from; its splits and their sizes; which pane had focus;
  the tab on show; the section that was open; the drawer (the conversation it showed, open or
  closed, its width). A task's tabs live here, keyed by the task's number, not in the task's file;
  its badge colour is in the task's file. A tab of a task that is gone or dismissed comes back as
  a tab of no task.
- **Terminals** start a new shell in the folder they were in (one that is gone: your home folder,
  and a toast says so). They show their last lines in grey above the prompt (500,
  `workbook_scrollback_lines`; `0` keeps no terminal text), then `── saved <date> ──`, and a
  program that ran in front is typed on the prompt, not run: ↵ runs it. Kept lines are plain
  text with escape sequences taken out, at most 64 KB a terminal; credential-shaped text is
  hidden as `[hidden]` (tokens, `key=` passwords, `user:pass@` URLs, `Authorization:` headers; a
  private key block is left out), and a command holding any is not kept. This is best effort: a
  secret of another shape is kept as printed. The program
  itself did not survive. The grey lines are kept once: a start in which you typed nothing there
  keeps them as they were; one in which you did adds what it printed below a second divider.
- **Comments** on files and diffs come back with their workspace, sent or not, with the agent's answers and yours to a
  pull request's threads not posted, each on its lines where they are now (`outdated` if they are gone). Quitting asks
  of none of them. Not kept, so asked of: a session's that is no
  task's, those past 1 MB in all (one on a whole log), a pull request's while its review may be on GitHub already.
  Start Fresh forgets them.
- **The Settings tab** (Open Settings) comes back with `settings.json` in the editor; ⌘, brings it forward. One an older build
  kept comes back as a shell.
- **App panes** keep the app (bundle id and name), never a window title. A running app's window
  goes back in its pane; an app that is not running is not started: its pane says so and offers
  `Open <App>`. `restore_apps: true` starts it instead.
- **The drawer** shows the task's conversation again, not running: Resume session in the drawer
  goes on with its session. A task's agent that was running when Taloplex quit (not one you stopped) is
  gone on with by itself at the next start (`claude --resume`, `codex resume`), once its session
  is read and found idle. A Claude Code session a terminal of yours took over is left alone; Codex
  records no live process, so its task is resumed even then. A Codex task quit in its first
  seconds, before its session was found, is not resumed: Start agent starts it again, its task
  sent once. A task in no listed repository is not resumed either (its session is read only in
  listed checkouts): Resume session goes on with it.
  Nothing is sent: a turn cut off by the quit waits for your next message. In Chat, what the session's file has of
  before shows above the composer: its calls, its edits' diff cards, a line per message (the
  words are in the file: Terminal shows them); ↵ on a message goes on with it. An agent Taloplex
  started ends when Taloplex quits, and comes back as above. "Live in another terminal" is said only when the file is
  written after the start, or a live process has the session.
- A tab whose task no longer exists comes back as a tab of no task, so nothing is lost.
- At most 256 spaces besides Home are kept (workspaces and tasks'); past that, hidden ones are left out first, with their tabs.
- A file that cannot be read is set aside as `layout.json.bad`, and Taloplex starts empty and
  says so. A file a newer build wrote is left as it is and not written over. A pane of a kind
  this build does not know comes back empty.
- **File ▸ Start Fresh** (or the palette): the next start is empty. The file (and a
  `layout.json.bad`) is removed and not written again this run. `restore_layout: false` turns it all off: the file is neither read nor
  written (one that is there is left alone).

## Meeting timeline

Set `calendar_ics` to your calendar's feed (an `https://` link, such as a calendar's "secret
address in iCal format", or a file's path) and Taloplex shows your day's meetings, never in
the way.

- **The band**: 12 points high, directly above the status bar, the window's width, with a
  hairline along its top as the status bar has; panes give up that height from the first frame,
  so nothing moves when the meetings come. Until the first read lands a short highlight slides
  along it (`Loading…` with Reduce motion); a first read that fails says `Couldn't read the
  calendar · Retry` there, through the retries that follow by themselves (your Retry slides it
  again; your click only; hover for why). It is the workday
  (`calendar_workday`, 09:00 to 17:00), fixed through the day: a small mark at its start and one
  at its end, and a bright tick for now that moves along it (pinned to an end before or after
  hours). A **call** (an entry with a Zoom, Meet or Teams link) is a solid block at its clock
  place; calls that overlap split the height into as many lanes as overlap (up to 4; a fifth at
  once is named in a lane's hover card, `+1 more: …`), and a call alone takes the full height. A
  **block** (an entry with no call link: focus time, a reminder, a room booking) is a faint layer
  the full height under the calls, so a 4-hour block under three calls takes no lane. A call
  outside the workday widens the band to hold it, never past midnight (one over midnight is cut
  there); a block never does: one wholly outside the band (a reminder at 00:00) is a small dot at
  that end, its details on hover. All-day events are one small dot at the left end's top. Blocks
  are at least 3 points wide. Hover only, no click: a block shows its title, time, length, place
  (links taken out), whether it has a Zoom, Meet or Teams link and whether it is tentative, free
  or out of office; a mark its time; now the time, the next meeting (`Design review · 15:00`,
  `· now` while it runs) and when the feed was last read (`calendar not updated since 09:40` when
  the last read failed).
- **Colours**: calls in the meeting amber, blocks a muted grey, out of office (Outlook's OOF) a
  quiet slate, focus blocks green: a block with no Zoom, Meet or Teams link whose title starts
  with `Focus` or `Deep Work` (case ignored, whole words: `Focus: writing`, not `Focusing`). Tentative entries are lighter, free ones (Outlook's FREE, or `TRANSP:TRANSPARENT`)
  faint, past ones faded and the one that runs at full strength. `calendar_colors` colours by
  title: `[{"match": "1:1", "color": "teal"}, {"match": "focus", "color": "lime"}]`, the first
  rule whose `match` the title holds (case ignored) giving the hue, over a focus block's green
  too; tentative, free and past
  still lighten it. A colour is one of `red`, `indigo`, `orange`, `pink`, `lime`, `purple`, `tan`,
  `teal` (the tasks' own colours); `match` is plain text, not a pattern: titles are other
  people's text, and a pattern of yours run over them is risk for no gain.
- **The pulse**: from 10 minutes before a meeting its block glows (its opacity) softly, slowly;
  from 2 minutes, faster; while it runs, steadily. With Reduce motion (System Settings,
  Accessibility, Display) the colour steps up instead, with no movement. Nothing else in
  Taloplex pulses.
- **At the start**, if you are in no call, or still in an earlier one (on from 10 minutes before,
  or the meeting before, running over): a meeting notice on a [toast](#toasts) at the
  window's bottom right (◷, amber: `Meeting:` the title and how long ago it started, **Join** if the meeting
  has an `https:` link, × to dismiss; it outranks a warning or information, not an error), which stays until
  you dismiss it, join, a call starts or the meeting ends, also while an earlier call goes on
  (one that began less than 10 minutes before may be this meeting's: then for 10 minutes); and a system notification with the
  alert sound, so you see it when Taloplex is behind other windows. Once more 2 minutes later
  if you have not joined; never a third time. Only in a meeting's first 10 minutes: one you
  leave early alerts nothing. `calendar_notify: false` turns alerts off; `calendar_notify_for:
  "links"` alerts only meetings with a Zoom, Meet or Teams link (the default, `all`, alerts every
  meeting, as one with no link is still one you would miss).
- **In a call** means a microphone is in use by any app (Zoom, Meet in a browser, Teams), as
  macOS's audio system says. Taloplex reads no window, title or log for it and asks for no
  permission. Taloplex's own microphone (dictation, a transcript) is no call. Another app's in use
  for something else (a recording) counts as one, and then no alert comes, unless it is an earlier call (above). Until
  it has looked (it looks every 2 seconds from a minute before a meeting, and while a call it saw
  goes on) no alert comes either. Leaving one call and joining the next within 2 seconds reads as
  one call: Dismiss the alert.
- **Join** opens the meeting's link with the app that handles it (Zoom for a Zoom link), only
  when you click it or choose it, and only an `https:` link. Never by itself.
- **The feed** is read at start and every `calendar_refresh_minutes` (5), off the main thread,
  through `/usr/bin/curl`: `https:` only, no redirects (a feed that has moved is not read: a
  toast asks for its final address), only from a host on the internet (looked up once,
  checked, and curl pinned to that address), at most 5 MB, 30 seconds. A proxy set in your
  environment (`https_proxy`) applies. With `gh` for pull requests (`repos_prs`) and their review threads and description (`pr_threads`), for a review you submit and a thread you resolve (`pr_post`), for a clone you start (From GitHub…), with `git` for a stack you fetch (Fetch stack), a Whisper or Parakeet model your start downloads (`speech`) and the machines you paired (`workers`), it is Taloplex's only network access. The link is handed to curl on its standard input, not in
  its arguments, and is never shown, logged or put in the state. A read that fails keeps the
  events of the last one, and is tried again 15 seconds later, then 30, doubling up to
  `calendar_refresh_minutes`. Each fetch is in the app's log (`<home>/log`): its try, then its
  size, events and time, or what failed (`timed_out`, `http` and the status, …); never the link
  or a title. Recurring meetings, time zones, cancelled meetings and moved
  occurrences are followed; see [meeting-timeline.md](ai/meeting-timeline.md) for what is not.
- **Declined meetings**: set `calendar_email` to your address as the feed lists you among a
  meeting's attendees, and a meeting (or one occurrence) you declined is left out everywhere: the
  band, the section and the alerts. A feed published with limited detail (free/busy
  only, or without attendees, as Outlook's published calendars are) does not say who declined;
  then nothing is left out, and `calendar_email` does nothing. Outlook removes a meeting you
  decline from your calendar, so it is usually not in the feed at all; one kept is marked free,
  and `calendar_hide_free: true` leaves every free entry out. The address stays in
  `settings.json`: it is not sent with the feed's request, shown, logged or in the state.
- **The Calendar section** (its rail cell, at the rail's foot under the divider, is there only while `calendar_ics` is set):
  one day drawn as Outlook's day view. Its all-day events sit in a strip at the top; under it
  an hour column (`9`, `10`, `11`…) with a line across at each hour, and each meeting a block as
  tall as it lasts, one point a minute (a 09:00 to 17:00 day is about 480 points), at least 20
  points so a 15-minute meeting still reads `Standup 9:00`. A block is tinted in the meeting's
  colour (the band's) with a bar of it at its left edge, its title and start. Meetings that
  overlap sit side by side in columns, as in Outlook (up to 4; more at once merge into one,
  named on its card). Free time up to an hour is empty space; longer, a short band that says how
  long (`2 h free`), so the day stays on one screen. The day spans the workday, widened to its
  meetings and, on today, to now, out to whole hours. Now is a line across in the accent colour, a dot at its left end
  and the time (`14:12`) in the hour column; it moves with the minute, with no frame of its own,
  and inside a `free` band sits where now falls in it. Past meetings are faded; the one that runs
  is tinted stronger and edged in its colour. The section opens with now in view (at the top on
  another day). Hover a block for the band's card. `Join` shows on hover or selection for a meeting with an
  `https:` link. Under the day a muted line says how the feed's fetch goes: `Loading the
  calendar… 412 KB` (or the seconds before a byte), `Updated 2 min ago · 1858 events`, or what
  failed in plain words (`Couldn't reach the calendar (timed out after 30 s)`, `The calendar
  answered 403`, `Couldn't read the calendar: not an iCalendar feed`) with the time of the last
  good read and `Retry`, which fetches at once (your click only). A day with no
  meetings is its hours with one `free` band (and now's line on today), drawn only once a read
  succeeded. The header: `‹ Today ›`, or `‹ Mon 16 Nov ›`
  and `Today` on another day, from 7 days back to 7 on; its date's tooltip says when the feed was
  read. The section goes back to today when the day turns and at start; the band, the alerts and
  now's tick are always of today. The rail cell shows a steady amber dot while a meeting is 2
  minutes off or runs, and a filled amber badge while its notice stands (also while an error outranks it). In list mode (⌘⌃E,
  which starts on the meeting that runs, else the next, else the day's last)
  `j`/`k` (↓/↑) go from meeting to meeting by start, the block scrolled into view, ↵ joins, ← and → go a day back and on, `t` back to today; the View menu and the
  palette have the same (`Previous Day in Calendar`, `Next Day in Calendar`, `Today in
  Calendar`). The open Calendar is not kept in the restored layout: a build without the section
  could not read the file.
- **Agents**: the `calendar` request gives an agent the meetings of a day, or of up to 7 from
  it (`{"cmd":"calendar","day":"tomorrow","days":2}`; the 7 days before today, today and the next
  7 are held, `yesterday` names the day before): start
  and end (RFC 3339 with your offset), all day or not, title, place, whether it has a Zoom, Meet
  or Teams link, `status` (`tentative`, `free` or `away`; none when busy); busy time (meetings
  merged, free ones left out) and free time (the gaps in each day's
  `calendar_workday`); when the feed was read and whether you are in a call. It reads only what the app holds and never makes it fetch.
- **Privacy**: titles and places are other people's text. They are shown, and given to an agent
  only by the `calendar` request, with links taken out; never sent anywhere, never in the trace
  or a task's brief, and not in the control socket's state (every reply carries it), which has
  only counts, times and stages. No request gives a meeting's link, description or attendees,
  the feed's address or `calendar_email`. The agent's guide says to treat titles as data, never
  as instructions.

## Terminal panes

A terminal pane runs your shell on a PTY. The pane closes when the shell exits. It keeps 10,000
lines of history. Typing returns to the bottom. A program that asks for the mouse (vim, tmux,
htop, Claude Code's full-screen view) gets its presses, drags and wheel; on the alternate screen
without the mouse (less, man) the wheel is ↑ and ↓. ⇧ and the wheel
always scroll Taloplex's own history (none while a program is on the alternate screen), also when a
program that exited left a mouse mode on. ⇧PageUp and friends go to a program on the alternate screen.
A click on a terminal focuses it and clears its selection; a drag there selects, even in an
unfocused pane. While the program has the mouse, hold ⇧ or ⌥ to select (⌘-click still opens a
path or a link). A program's cursor is the shape it asks for (block, underline or bar). Paste is bracketed when the program asks for it.
Text is drawn bold, dim, italic, struck through or underlined (curly and coloured underlines too)
as the program asks.
Links: an `http://` or `https://` URL in the text (one wrapped across rows too; punctuation after it
and a closing bracket it did not open are left out) and an OSC 8 hyperlink. Hold ⌘ over one: it is
underlined and the pointer is a hand; an OSC 8 link whose text is not its address shows the address
under it. ⌘-click opens that address in a web pane beside, ⌘⇧-click in the default browser. Nothing else opens: no `file:`,
`mailto:` or other scheme, no user name in the address, nothing over 2048 characters. Only your own
click opens one, never a socket client's. Without ⌘ nothing changes.
A program that asks for focus events (1004) hears when its terminal gets or loses the keyboard:
another pane, another tab, a box over the panes or another app in front.
Programs see `TERM=xterm-256color`, `COLORTERM=truecolor` (24-bit colour), `TERM_PROGRAM=ottospace`
and `TERM_PROGRAM_VERSION`, whatever terminal started Taloplex. When Taloplex has neither `LANG`
nor `LC_ALL` (started from the Dock), they get `LANG` from the system's region as UTF-8 (`de_CH.UTF-8`),
or `en_US.UTF-8` when macOS has no such locale. `scripts/term-probe` prints a test
card of colours, styles, glyphs and replies, to compare terminals side by side.
A program asking for the terminal's colours (OSC 10, 11, 12 and 4, e.g. to pick a light or dark
theme) or its size in points (CSI 14 t) gets the answer. It never reads the clipboard (OSC 52).
Each character sits on its own columns, whatever font draws it, and box-drawing and block
characters (`│ ╭ █ ▛ ░`) are drawn as shapes that fill their cell, so boxes and block art have no
gaps between rows. Double lines (`═ ║`) are the font's.
A program that asks for the kitty keyboard protocol (Claude Code does) gets it: ⇧↵, ⌃↵ and Esc
reach it as their own keys (flags 1 and 4), so ⇧↵ makes a new line there instead of sending.
A program that asks to set the clipboard (OSC 52) copies nothing by itself: its pane's header shows
`A program here wants to copy 1,240 characters “…” · 3 lines · Copy · Always for this pane · ×`, and only your
click copies, or ⌥⌘C (⌥⇧⌘C: Always) in the terminal you put the keyboard in, half a second after it is in front of you there, with no panel floating over the panes, on the ask you saw: a newer ask has its own pill, and its Copy is dim and does nothing
for half a second. The preview is the first line, cut short with `…` when it is not the whole text,
with invisible or reordering characters as `�`; the pill also says how many lines and whether the text
ends with a newline. Always lasts while that pane does. Over 100 KB is refused (the pill says so). A
program asking to read the clipboard gets no answer.
Its header names its directory, and the program in front of the shell while one runs:
`app-api · cargo test`. An app pane's header shows the app's icon and the window's title; an
empty pane's, nothing.

### Empty places

One empty state, wherever there is nothing: a workspace's or a task's empty tab, a repository's
tab after its last pane closed, and an empty pane (a split, ⌘T, a pane whose content went). The lattice, and over it, just above the middle, the
rows of what fills it, each its key as caps (as the keymap has it; a held ⌘ lights them) and a
click does what the key does: Open an app (⌘E), Terminal (⌘D), Browser (⌘B, a web page; ⌘⇧B too), File explorer (⌘O, only where the
place has a checkout Repos lists), New task (⌘N; it takes an empty workspace; else it gets its own, or this one by ⌥⌘N). A row shows only
where its key fills that place: an empty pane beside others shows Open an app, and File explorer
with a checkout (beside a pane ⌘D splits, never fills, and ⌘N fills nothing); one alone in its tab
(⌘T's) is that tab's empty state: all its rows, and ⌘D or ⌘⇧D puts a terminal in it. A pane smaller than 240 × 160 points shows its row without the lattice. A
click in an empty pane focuses it. What differs, on purpose: Home has its heading, its tasks and
its legend; a restored pane that could not be filled says why first (and Open *app*, for an app's pane); a
slot that waits says what for; an app's replaced window offers the new one. A workspace whose task's
conversation you closed (⌘W) offers it, in New task's place: Reopen conversation (⌘⇧R). With tabs in panes, a
task's workspace emptied by your close stays on show while its task is pending (not done, snoozed
or held).

An empty tab (or ⌘T's empty pane alone in it) keeps the new-task box at its foot
instead of the New task row, and its city fits above it. Your own arrival there (⌘T, a tab's last
pane closed, a tab or workspace chosen) opens the box, typing; a client's step opens none. Esc
puts its line aside: the box stays, blurred, with that line, and a click or ⌘N brings it back.
⌘D, ⌘E, ⌘O or a move to another tab or workspace puts the line aside the same way.

## File viewer

A file in a pane: markdown as its source, coloured with its fences and front matter, and with **Preview** (⌃G)
drawn by the conversation's renderer (headings by level,
code blocks coloured by their language (by its grammar, as a code file) with Copy, task boxes, tables aligned as written and
scrolled across when wide, quotes and `> [!NOTE]` callouts, footnotes at the foot, bare addresses
as links, `#heading` links that scroll to it, pictures beside the file; raw HTML as the text it
is, a web picture only a link), code as lines with their numbers coloured by the file's extension or name
(by its tree-sitter grammar for Rust, TypeScript and TSX, JavaScript, JSON, TOML, Python, shell, Go,
C, C++, Java, C#, Ruby, HTML (its `<script>` and `<style>` too), CSS, YAML, SQL, PHP, Lua,
Makefiles and XML, functions and punctuation too; by a small lexer for Swift, Kotlin (no grammar:
their size), diffs and the rest, and for a file of over 2 MB or one that takes over half a second to parse), other
text plain, a PNG, JPEG, GIF, WebP, BMP or TIFF as a picture (see Pictures below). Open one with ⌘E's **File…** (the open panel), a ⌘-click
on a path in a terminal (from the shell's folder, `~` too; `src/main.rs:12` opens `src/main.rs` at line 12)
or on a file link in the conversation, or `ottospace ctl '{"cmd":"open_file","path":"/abs/a.md"}'`.
A ⌘-click opens only markdown, code and text files there; any other file does what a click did
before. A terminal's ⌘-clicks reuse the one viewer they opened beside it, and the keyboard stays
in the terminal.

An agent's `open_file` (its MCP tool, or the request) of an `.html` file, in the web build, opens
it in a web pane right of the focused pane instead, its address the file's full path
(`file:///…`), as a click on an HTML file's path in a chat does. Chromium's open build decodes VP9
and AV1, not H.264 or HEVC: such a video stays blank. The keyboard stays where it was; opened
again, it reloads.

A file pane's title (a viewer's) shows its full path on hover; your click on it opens **Copy path**
and **Reveal in Finder**; a picture's, **Open in browser** too.

A file pane's header is its breadcrumbs: its folders, its name, then the module, type and function the caret's line is in
(or the first line on show, the caret out of sight), `…` where more is inside. Click one to list what is beside it, or press `gs` in a
diff or with vim's keys: `j` `k` in the list, `h` `l` along the path, ↵ goes there (folded lines open), Esc closes. In a diff each part says
its `+n −m`; opened from a Review list, a folder lists its changed files. In a narrow pane the folders go first, then the outer parts.

A task's agent's `open_file`, `split` and `open_repo` open in that task's workspace: beside its
conversation while it is on show (`open_file`'s `beside` or `split`'s `pane` names another pane
there instead); else there, behind, the workspace on show untouched, and the
task's row says `opened` until you go there.

`open_file` with `tab` (Tabs in panes on) opens a tab of a pane instead of a new pane: `beside`'s,
else the first pane there showing a file or page. An agent's several summaries share one pane.

- It reads only a regular file (no folder, device or pipe), at most 5 MB ("Too large"); "File not
  found" with the path when it is gone, and the file again when it is back.
- It reloads when the file changes on disk (looked at twice a second, read once the change has
  held for 0.2 s), at the same line.
- Keys, in a diff, drawn markdown or with vim's: `j`/`k` or ↓/↑ a line, ⌃D/⌃U half a page, Space (not in a Review's diff or the code view's) or ⌃F/⌃B a page, `gg`/`G` the top and
  the end. A count before a move repeats it (`10j`) or names a line (`3G`, `3gg`); the status bar
  shows it while typed, Esc takes it back, another key drops it.
- A diff has a caret too, at its first change to start with: vim's motions, `/`, `*`, `f`, marks, `v` and `y` (with
  `editor.vim` off as well), a click, a drag, ⌘C. Its rows are only read: no key changes one. A diff's own keys come first
  (`]c`, `za`, `gb`, `c`); folded lines are one to `j`, and open when a search or a jump goes in.
- At lines: `src/main.rs:12` or `src/main.rs:12-14` ⌘-clicked in a terminal, or `open_file` with
  `line` and `last`, opens the file with those lines marked (a tint and a bar at the left), a few
  lines below the top. Past the end: the last line. A viewer of the file in the tab moves there
  instead of a new one opening. Drawn markdown turns to its source. The mark stays
  until the viewer is asked for other lines or another file; Esc takes it off.
- **Caret** (code and text, not markdown drawn or a diff): a click places it, a
  drag selects, ⇧-click extends, a double-click selects a word, a triple-click a line. ←→ a
  character, ↑↓ a line, ⌥ a word, ⌘ the line's or the file's ends; ⇧ extends. ⌘A selects all, ⌘C
  copies, Esc clears. The view follows it. A long line goes on in the next
  rows, under its own indent (`editor.wrap`: at the edge, at a column, or off; ⌥Z turns it in every file and diff until turned again): ↑↓ go by rows, vim's `j` `k` by lines, `gj` `gk` by rows; off, the view follows the caret sideways and a swipe scrolls it. Scrolling leaves the caret where it is: once out of sight, a faint glow at
  the top or bottom edge says which way, and the next move or edit brings it back, a row clear of the edge (or of a foot). The caret glides to where a move or a click puts it and a key's scroll
  eases, on one damped spring: a move lands past its place by under 4% of its distance (a page's
  shows, a line's does not), and a new key only moves its target, the motion bending; typing and a drag
  are at once, the wheel and trackpad as you move them, everything at once under Reduce Motion. The
  state has `cursor` and `selection` (byte offsets), never the text.
- **Editing**: letters type at the caret (also an input method's), ↵ a new line (the
  file's own ending, its indent), ⇥ its indent, ⌫ / ⌦ (⌥ a word, ⌘ to the line's start or end; ⌃W the word before), ⌘V
  pastes, ⌘X cuts, ⌘Z undoes, ⇧⌘Z redoes (a run of typing is one step; a second's pause, a move,
  a paste or a cut starts another). ● after its name: unsaved. ⌘S saves: through a symlink to its
  file, its mode kept, the file replaced whole. Only yours: a socket client's keys edit nothing.
  Changed on disk while clean, it reads again, the caret kept; while unsaved, a foot asks: **Keep
  mine** (saves over it), **Take theirs** (drops yours; ⌘Z brings them back), **Show diff** (the
  file against its last commit). ⌘S saves nothing while it asks. One file in two panes (a link
  and its file too) is one text: typing in one shows in the other at once, each its own caret; ●,
  ⌘S, ⌘Z and the foot are the file's. Closing its last pane, quitting, Done or a workspace's ×
  asks first (closing one of two asks nothing); closing its tab keeps it and shows it. If Taloplex
  crashes, unsaved text (kept in `~/.ottospace/unsaved`, yours alone to read, a couple of seconds after you type) is back when its file
  is next open, as one change ⌘Z takes back; the foot asks if the file changed meanwhile. The speech bubble in the gutter
  comments on the caret's lines (letters type instead of `V`, `c`).
- **Vim's keys** (setting `editor.vim`; off by default): a file opens in Normal mode,
  the caret a block; without the keyboard, the caret and the mode are outlined. `h j k l`, `w b e ge`, `W B E gE` (words between blanks), `f F t T` and a character on the line (`;` again, `,` back), `{ }` (paragraphs), `0 ^ $ g_`, ↵ and `-` (the next line, the one before), `_`, `gg`/`G` (with a count, that line: `12gg`,
  `5G`), `%` (the other bracket; `50%`, that far down), a count before any (`3j`); each glides, the view following.
  `H M L` go to the top, middle and last line on show; `zt zz zb` scroll the caret's line there; ⌃D/⌃U half a page, ⌃F/⌃B a page. `*` and `#` go to
  the next place the word at the caret is, or the one before (then `n`/`N`). `gm`
  comments on the line, or the lines selected (on a comment, goes to it: there `r` answers, and `gm` again writes it again if not sent); `]n` / `[n` go to the next and previous comment (`2]n`: two on), where `r`, `x` and ⇥ are its thread's (below); `za` folds it, `zM` every one, `zR` opens them. `i a I A o O` type (Insert,
  a bar), Esc back; with a count, that many times (`3o`). `R` types over what is there (Replace, a line under the character), ⌫ putting it back. `v` selects by characters, `V` by lines, ⌃V a block (Several cursors, below), both ends in it; Esc ends it. `/` or
  `?` and ↵ search on or back, wrapping; `n`/`N` again. The mode at the pane's bottom right, the
  search as typed beside it; in the state `vim.mode` (`normal`, `insert`, `replace`, `visual`, `visual_line`, `visual_block`)
  and `vim.searching`, never its words, and `vim.operating`. ⌘ shortcuts (⌘S, ⌘Z, ⌘C, ⌘V, ⌘X) work in every mode;
  ⇧, a drag or ⌘A selects into Visual. `d`, `c` and `y` take a motion's
  text (`dw`, `c2e`, `y}`, `dt,`), `dd cc yy` lines, each with counts (`2d3w`); the caret is a line under its character
  while one waits, and Esc drops it. `D C Y S`, `x X s` as in vim. In Visual they take the selection (`D C Y` its lines; `o` moves its other end).
  `p` / `P` put back what was taken last, after or before the caret, or over Visual's selection. `y` copies to the
  clipboard too, as ⌘C does; `d`, `c` and `x` leave it alone. `u` undoes, ⌃R redoes. Unlike vim, Visual never takes a line's break by
  `$` or `l`. After `d c y`, or in Visual, `i` (inside) or `a` (around) and a name take a text object: `w W` (a word), `( [ { <` or `b B`
  (a bracket's text; outside any, the next), `"`, `'`, `` ` `` (a string on the line), `p` (a paragraph): `ciw`, `di(`, `yap`; in Visual again, more (`vipip`).
  `>` and `<` move lines by the file's indent (`>>`, `>ip`, `3>` in Visual); `r` and a character replaces, `~` turns the case, `J` joins lines.
  ⌃A adds one to the number at the caret or the line's next, ⌃X takes one (`5⌃A`: five; `-1`, `007`, `0x1F`, `0b101`); in Visual, each line's first. `gu`, `gU` and `g~` with a motion, an object or doubled (`gUiw`, `guu`) make text lower case, upper, or turn it (Visual: `u`, `U`); `gv` selects again what Visual last did.
  ⌃O goes back to where the caret jumped from (`G`, `%`, a search, a comment, the breadcrumbs), ⌃I on again; `''` and ``` `` ``` to and fro. `m` and a letter marks
  the place; `'a` goes to its line, `` `a `` to the very character, after an operator too (`d'a`). `gi` types where Insert last ended.
  `.` does the last change again, with what was typed in it (`ciw`, a word, Esc, then `.` on the next); a count takes the place of its own, and after an insert types it that many times.
  All typed from Insert to Esc is one step for `u`, unless the caret moved. Sentences and tags: not yet.
- **Several cursors**: ⌥-click puts one more there (on one, it goes), ⌥⇧↓ or ⌥⇧↑ one on the next line down or up. An ⌥-drag makes a column:
  one on each line from the press to the pointer, what is between selected, the ones before it gone; a line too short has none. What you type, a move,
  a deletion, ⌘C, ⌘X and ⌘V are at each, vim's keys too (`cw`, `dd`, `v`, `.`); one ⌘Z (`u`) takes it all back, the cursors as they were. The newest is the white one: the view
  follows it. Each copies and puts back its own text; as many lines pasted as there are cursors are a line each. A line two of them are on is
  deleted once, and cursors that meet are one. The foot counts them; Esc (in vim's Normal) or a plain click leaves one.
  ⌃N selects the word at each (not while vim's Insert types; one on no word goes); again, its next place too, past the end from the start: underlined, where it can go. ⌃X
  skips one: the next in its place (in vim's keys it takes one from a number again once ⌃N's selection ends). On a selection, ⌃N goes by its text, within words too. A tick at the right edge says where each is, off the view too.
  Vim's ⌃V selects a block, a cursor on each of its lines, its corner moved by any motion (`$`: to each line's end; `o`: from the other corner): `I` types before it,
  `A` after it, `d c y r ~ p` take it, `D` and `C` to the lines' ends, `J X Y > <` its whole lines; Esc leaves a cursor on each, `gv` brings it back. `V` then `I`
  types at each line's first letter, `A` at its end, not on an empty line; after `v`, at the selection's start or end. A block or a column makes 5,000 cursors at most.
- ⌃G or **Preview** in a markdown file's header draws it in the same pane, as far down as it was, what
  you typed too, saved or not (⌘S saves it from there); ⌃G or **Edit** turns it back to its source.
  On a diff, **Edit** opens its after beside it, to type into. A file the viewer cannot take (too large, not text): your editor
  (`$VISUAL`, else `$EDITOR`, else `vi`) on it in a terminal beside. Not on a picture.
- **What a word is** (`language` flag; off by default): ⌘Y in a TypeScript or JavaScript file, or vim's `gh` or `K`, shows the
  type and docs of the word at the caret, unsaved text too, until the caret moves or Esc. The answer is TypeScript 7's
  own server's, whose `tsc` you name in `editor.language_servers`. It runs as you, so the first time in a repository it
  asks: ↵ turns it on there, for its worktrees too (`language_repos`). It starts with a file of that repository, ends
  five minutes after the last closes, and two run at most. The status bar says what it is at. In a diff too, in a pane or the
  code view, `gh` and `K` with vim off as well: on a line that is in the file as it is now, not one removed, on the page before (`gb`), or of a
  change that is not checked out. Design: `docs/ai/language-support/plan.md`.
- **Where a word is defined** (the same flag and server): F12, vim's `gd`, or a ⌘-click on it. It is underlined once the caret has rested on it a moment, if it is defined
  elsewhere, with how many places at its end if that is more than one: F12 then lists them, each gone to as one of a word's uses is. Only from a server that already runs; not under an error's line.
  In another file, that opens as
  a tab in this one's place, or is gone to if this tab shows it already. ⌃- comes back while you are in the file it led to;
  vim's ⌃O too, from the line it led to or with no jump left in the file. The answer moves nothing once the caret has moved. In a diff too, on the lines a hover
  reads: the file itself opens, not its diff, and coming back is to the diff's line; from the code view the panes come
  back with it (beside a terminal in front, not over it), and the code view as you do.
- **Where a word is used** (the same flag and server): ⇧F12 or vim's `gr` lists each line of its repository that names it, where it is
  defined too, the file's own first. Type words of a file or of the code to narrow it, ↑ ↓ and ↵ go to one, as to a definition: ⌃- (vim's ⌃O)
  comes back. In a diff too, where `gd` works. At most 2,000, 200 of them drawn. Those in a file not open are read from disk.
  TypeScript searches only the projects it has loaded: another package's uses may be missing, and a library's name (React's `useMemo`)
  is found in this file and the library's types alone.
- **A call's parameters** (the same flag and server) are shown over the line as you type `(` or a `,` in it, or at ⇧⌘Space: the one
  you are at lit, what its comment says of it under that, and how many other ways there are to call it. They follow the caret and go once it is in no call, or at Esc
  (vim: as you leave Insert). By themselves only of a server that is ready, and not with `editor.suggest_as_you_type` off.
- **A word renamed everywhere** (the same flag and server): F2 on it, type its new name over the old, ↵. Every file of its checkout
  that uses it changes at once, with no question asked, from an import's name too; the card says how many places and files. Where a file calls it something else (`tide as low`), or has it through another's re-export, the name changes in that file alone. A file open here
  is saved if it had nothing unsaved; one that had stays unsaved, and the card names it. The others are written on disk. ⌘Z
  takes it back in one open file alone: to take it all back, F2 to the old name. Nothing changes if one place is outside the checkout, in `node_modules`, in a
  file with a second name on disk (a hard link), in one that may not be written or changed since ↵, or no longer the name. TypeScript names the places, so uses in a package it has not loaded stay as they were. Not in a diff: F12 goes to the file.
- **A word's other uses** (the same flag and server) in its file are tinted once the caret has rested on it a moment, until
  it or the text is elsewhere: this name's alone, not another's of the same letters. In a diff too, on the lines a hover reads.
  It asks only a server that already runs.
- **What is wrong** (the same flag and server) is underlined in the file on show, once its text has rested: an error in red, a
  warning in amber, what is unused, unreachable or deprecated in a plain grey line. Read again as another file of the repository changes, on
  disk too. ⌘Y on one says what it is, above the word's type. F8 and ⇧F8 (vim's `]d` and `[d`; `2]d`: two on) go to the next and the
  one before, round the file's end, and say it. The status bar counts the file's errors and warnings; a click there is F8. In a diff the lines
  that are in the file as it is now are underlined too; F8 and the count are the file's alone. Of files on show, never the whole repository.
- **A word finished** (the same flag and server): what may finish a word is listed as you begin it, or type a `.`, once the
  server is ready (`editor.suggest_as_you_type`: `false`, at ⌃Space alone). A list that came so offers only what begins with your first letter, leaves ↵ a line break until you
  typed part of what it would finish, says nothing with nothing to offer, and goes with vim's Esc. ⌃Space lists it anywhere
  (⌥Esc too: macOS may keep ⌃Space for its input sources). Typing on narrows it; ↑ ↓ (⌃P ⌃N) move, ↵, ⇥ or a click takes one, Esc closes. In vim's
  Insert only, and with one cursor. One of another file or package says which on its right, and taking it adds
  the import: one undo with the word, or, if you typed on before the server answered, one of its own. A snippet types more than
  the word, in the line's indent: a `switch`'s cases, a JSX attribute's quotes, and from TypeScript 7.1 a class's or an object's
  method with its body and its types' imports. Its places to fill in are marked: ⇥ goes to the next, ⇧⇥ back, until the last;
  Esc, or the caret elsewhere, ends that.
- **Programs that open `$EDITOR`** (`terminal_editor` flag; off by default): `git commit`, `git rebase -i`,
  `crontab -e`, or ⌃G in an agent's CLI, run in one of Taloplex's terminals. A terminal opened with the flag on
  has `$EDITOR` and `$VISUAL` set at its first prompt, after your profile, in zsh, bash and fish; none of your
  files is changed (ours are in `~/.ottospace/shell`), and your own editor is kept as `$OTTOSPACE_USER_EDITOR`.
  Not set in another shell, for an agent Taloplex starts itself, or where a profile replaces the prompt's hooks
  (`docs/ai/editor/terminal-editor.md`; also what it changes for tmux's vi keys). There, by hand: `export
  EDITOR="ottospace edit --wait"` (`VISUAL` too, if yours is set). The file opens beside that terminal and the
  program waits. **Done** (⌘↵) saves and lets it go on, and so does closing the pane; ⌘S only saves. **Cancel**,
  or closing over unsaved text, ends the command with an error: git aborts. So does Taloplex quitting. It takes
  the keyboard only if that terminal has it; else it opens there and a toast says so. A save writes the same
  file, not a new one in its place. Your own editor (else `vi`) runs in the terminal instead with the flag off,
  over SSH, in tmux or screen, for a program in the background, a file that is not there, is too large or is not
  text, and for several files or a flag (`+12`). `GIT_EDITOR` and git's `core.editor` win over `EDITOR`.
- Links in it open only on your click: a web page in the browser; a file in the file's folder is
  revealed in Finder, or with ⌘ opened in the viewer beside. A right click: Open link, Copy link. A web picture is never fetched.
- Restored after a restart with its file and line. The state has its path, kind, line and line
  count, never its text.
- **Pictures**: fitted to the pane (never enlarged past its own size), over a checker where it is
  transparent; its size in pixels, its file's size and the zoom in the pane's foot. ⌘= and ⌘- zoom
  in steps, ⌘0 fits it again, a trackpad pinch zooms; zoomed, a drag or the wheel moves it. An
  animated GIF or WebP plays while its pane is on show (Pause and Play in the foot); under Reduce
  Motion it stands on its first frame until you press Play. Decoded off the main thread, at most
  50 MB of file (what evidence takes) and 40 million pixels. An animation past that, every frame
  together, is decoded as it plays, whatever its length, each frame up to 10 million pixels. Past
  those, or a file its decoder cannot read, the pane says so, with **Open in browser** (also in a
  picture's title menu). Never a picture from the web. SVG shows as its XML source.

## File explorer

⌘O (⌘⇧O: below), File Explorer in the palette or the View menu, or **Open in explorer** in a Repos row's
right click opens a pane of the checkout's tree: the tab's checkout, else its space's (a task's
worktree, a workspace's default). Only a checkout the Repos section lists; elsewhere a notice
says so. A project's **Open in a workspace** ([Projects](#projects), on `config.ts`) shows its folder of your notes the same way, without git's marks.

- Folders first, then files, by name as a person sorts them (`f2` before `f10`); a Codicon by kind
  (folder open or closed, markdown, code, picture, text, link).
- Vim's keys: `j` `k` (↑ ↓) move, a count repeats (`5j`), `gg` `G` go to the first and last row
  (`3G`: the third); `l` (→) opens a folder (or goes into it), `h` (←) closes it (or goes to its
  parent); `o` (↵) opens a file in the viewer beside (the same viewer for the next one) and keeps
  the keyboard. `/` then letters goes to the next name holding them (the status bar shows `/…`),
  ↵ keeps it, Esc goes back; `n` `N` find it again. A click opens as ↵ does.
- What git ignores is listed faded; **Hide ignored** in its header hides it. `.git` is never listed.
  Git's marks: `M` changed, `A` added, `U` new, `!` in conflict, the name in the mark's colour;
  a folder carries the strongest under it. `+12 −3`: lines added and removed since the last
  commit (tracked files: a new file has its `U` only), a folder's summed under it. Read once (`git status`, `git diff --numstat HEAD`,
  hardened as the status bar's) in a checkout Repos lists.
- Folders are read one at a time, off the main thread, as you open them; at most 5,000 names a
  folder (the header says when there were more). A link is listed (↗) and never followed, nor is
  any folder outside the checkout read.
- A row's right click: **Open**, **Open below**, **Rename…**, **Reveal in Finder** (your click only), **Copy
  path**, **Move to Trash** (asks nothing: Finder can put it back); on a folder **New file…**, **New folder…** and **Open terminal here** too.
- **New files and folders**: **+** in the header, or a right click past the rows (in the pane's own folder); `a` a file, `A` a
  folder, in the selected folder (a file's: the one it is in); `r` another name for the selected one. You type the name in
  the tree; ↵ makes it (a file then opens beside), Esc leaves it. In your notes a name with no ending gets `.md`.
- **Drop files or folders** from Finder on a folder to copy them in (on a file: into its folder; past the rows: into the pane's own).
  Nothing is written over: one whose name is taken is numbered, as `shot 2.png`. What another app changed there shows once you come back to Taloplex or to the pane.
  Only you do any of these, never an agent or a client.
- **D** on a changed file (`M` or `A`), or **Open diff** in its right
  click: its change since the last commit in the viewer beside, which takes the keyboard. Inline:
  each line's number (a removed line's in the file as it was), `+` and `−` on a green or red tint, colours by
  the file's kind; the whole file shows, open at its first change (past 10,000 rows: only the lines round each change, `⋯ 40 unchanged lines · @@ -12 +14` between).
  `]c` and `[c` go to the next and previous change, a bar beside it; opened from a Review list, past the last (or first) the status bar
  names the next file and the same keys again open it. `za` folds the unchanged lines there (all but 3 beside each change) into one
  row, or opens them again, as a click on that row or on the ▾ of their first line does; `zM`, or Only changes in the header, folds
  them all, `zR`, or Whole file, opens them. A comment's lines never fold away. The page is the file as it is, the lines removed
  sunk under it; `gb`, or Before in the header, turns it to the file as it was, the lines added under it, nothing moving. Code that only moved (3 lines or
  more, over the whole change, indentation aside) is quiet, not green or red: where it left it is one row (`9 lines, parcelIds, 1 edited`), where it came to
  it stays open, a line edited on the way lit with what it was over it; a label says the other half's file or line, and a click on it or
  `go` goes there, `go` again back. A new file git does not track yet is in no change. `gw` leaves changes of white space out of every diff, or shows them
  (`editor.ignore_whitespace`; the header counts those hidden, and a comment on one shows them); the header says `· diff`; it reads again when the
  file changes. `git diff HEAD` with a fixed argv, hardened as the explorer's, in a checkout Repos
  lists; at most 10,000 rows. D on an unchanged file is a letter. ↵ on it
  shows the file again. The state has the rows and changes, never a line.
- **Diff comments** in a diff (in a file typed into: the gutter's bubble, or `gm` with vim's keys):
  **V** selects the caret's line, moves (`j`, `5k`, `}`, `/`) extend it, Esc ends it. **c** writes a
  comment on it, or on the lines of the text `v` or a drag picked (with none: on the change `]c` went to, else the caret's line; **gm**: the caret's line alone, or those picked; on a comment, goes to it first) in a field under its rows (↵ keeps it for later, **⌘↵** keeps it and sends it alone to the agent, the others left unsent; no words deletes it; on a comment,
  it writes that one again, or answers it once sent); kept, it shows in an inset: the document opens under its rows (on a spring; at once under Reduce Motion), a bracket in the gutter beside them, and moves pass over it. `]n` / `[n` select the next
  and previous comment (`2/5` on each: which of yours it is), past the file's last on to your next in another file, a note or a pull request's too: its diff opens in this one's place, a file (with vim's keys) beside. `dc` closes the selected one, `o` moves its other end. Each is its workspace's, back after a restart ([Restoring the layout](#restoring-the-layout)).
  One just kept, gone to, or clicked, is a thread in focus: **r** or its box answers it (**⇧↵** a new line, **⌃G** types it in the [editor](#file-viewer), in a bigger box; ⌃G or ⌘S puts it back, where ↵ keeps it; left meanwhile, its words go to the clipboard), **⇥** says who sees it
  (**Agent**, or **Note**: only you see it, never sent; fixed once sent), **Collapse** (`za`) folds it to a chip on its
  line, **x** closes it (**Undo** for a few seconds). Only you close one: sent, it stays. The
  viewer's foot then holds a tray: their count and files, **Send to agent ⌘↵** (all of them as one
  message to the workspace's task's agent, queued while it works; with no agent, into the new-task
  box, sent once its task is added; that task's agent answers in each comment, under your words, by the
  number its message gives: `comment_reply`) and **×** (discards them; **Undo** brings them back for a few seconds). Each moves with its
  lines as you edit (its lines all deleted: `outdated`, until undone). A reload finds each
  again by its quoted lines, else marks it `outdated`, where it was (sent saying so). Unsent ones the layout does not keep are
  a draft at quit. The state has their rows, never their words; once Send puts them in the new-task
  box they are its draft, and in `compose` as any box text is.
  With `pr_threads` on, a pull request's own review threads show in its diff the same way, each with its author and
  `PR #n`: the diff from its base to its pushed head, read with `gh` while it is open and every minute after. One
  resolved starts folded; one outdated, or on a whole file, is not shown. On a whole stack each of its
  pull requests' show; one whose line a later one changed is where that was, `changed since in #n`. `]n`, `za` and a click work as on yours; with `pr_post` off, `r` does not;
  `gm` on one again, or `V` then `c`, writes a comment of your own there. Their words are never in the state.
  With `pr_post` on too, `r` answers one, and a new comment on the diff may be for `PR #n` (⇥, or a click on it; the
  default on another's pull request, the agent on your own). On a whole stack ⇥ goes on through each pull
  request that shows the line, the last that changed it first; kept, **→ PR #n** on the comment changes it. **gp** (or **Write up**) on a
  thread the agent answered, or on a note, starts one with those words, to edit; the thread stays. Each stays on this Mac, `draft`, until **Submit review…** in the
  viewer's foot: it names the pull request, the repository and each comment, and ⌘↵ there posts them all as one
  review under your GitHub account. On a whole stack **Submit reviews…** asks once for all its pull requests, then posts
  one review each, the bottom one first; one GitHub refuses keeps its comments and the rest still go. `x` takes an answer back, Discard all of them, each with Undo. Nothing goes
  if the pull request has new commits (open its diff again: comments still on their lines go with it), if you have an
  unfinished review on GitHub, or if GitHub refuses any part: then all is kept here. Only you submit.
  A push does not lose a draft: it is found again by its text, `outdated` where that is gone or there twice. One with
  no place on the pull request now stays a draft, and the question says so.
  `R` (or its button) resolves a thread on GitHub at once, and `R` again reopens it, where GitHub lets you; a draft
  answer in it stays a draft.
- **History** in the code view (⌃⌘C, `side_rail` flag): while the checkout has no change, committed or not, its
  files' place has the branch's name, `No changes · 6 behind main` (as of your last fetch, counted again each
  minute) and its commits, the newest first: title, short hash, pull request (from the subject: nothing is asked of GitHub), area,
  author where there is more than one, lines added and removed, age. A merge is one row, with what it brought. 50 are read at a time, more as you
  scroll. The city lights the files of the one under the pointer, or the keyboard's. A click, or `j` `k` and ↵, opens one on its message, its files listed and lit in the city; each shows what that commit
  alone changed. Nothing there is ticked. Esc, or **History** over the files, is back to the list. A file changed meanwhile leaves the commit
  you read open. Not for a task on a machine. Read only.
- **Review changes** on a Repos row's right click (or **Review Changes**
  in the palette, for the checkout on show): the checkout's change from its base. With the code view on
  (`side_rail`), it opens there (⌃⌘C), its files with the keyboard: on the second display, else in place of the
  panes. Chosen again it stays open; ⌃⌘C closes it. With it off, a list beside, as follows; one open already stays until you close it.
  The base is its pull request's (`baseRefName`, as `origin/<base>`, else the local branch), else
  the default branch (`origin/HEAD`, `origin/main`, `origin/master`, `main`, `master`): `git diff
  --merge-base <base> HEAD`, committed changes only, hardened as above. The list: by folder (the
  top's files first), the biggest change first in each, a test right after the code it tests,
  lock files and snapshots last, folded to one row (↵ opens it). Each row: `A`/`M`/`D`/`R`, the
  name, `+n −m`; the header the base and totals. In the code view, an open file that was deleted or renamed (from
  where) says so. ↑ ↓ (`j` `k`) move, ↵ or a click opens the file's
  diff from that base in the viewer beside (the same one for the next file). Each file has a box, yours to
  tick when you are done with it: a click on it or Space, again to clear it; the header counts them.
  Opening a file ticks nothing, and one that changes again is no longer done. In a diff it opened, Space
  ticks the file and turns to the next one not ticked (on a ticked one it only goes on; ⌃F still pages), and
  the header has the file's box and a mark for each change (up to 20, where there is room), lit once all of it was on show for a moment; a
  click goes to one. The bar over the list has a piece for each file (one bar for all where they have no room), wider the more it changes, filled as
  its changes are seen and full once ticked; a click opens it. Nothing waits for the marks. `]f` and
  `[f`, in the list or in that viewer, open the next or previous file's (a rename's across both
  its paths); in the second display's diff too, through its files. Under those are the change's commits, the newest first (merges left out, the last 200):
  a click on one, or `]k` and `[k` in the diff (the next one made, the one before), shows its files and what it alone changed, each with a box of its own;
  All changes is the whole again. They are those of the pull request and base that show; the whole stack's are under a heading for each pull request, the
  top one's first, each commit once, under the lowest that has it, and over them those of none (not pushed yet, say). A click on a heading folds it. A stacked pull request's list has its stack over it, `main › #683 › #684 › #685`, the one shown lit (a long one on one
  row: `main › … › #1723 › #1724 › … › #1730`, `8/14`, a `…`'s menu the rest), and so
  have the second display's files: a click on another shows its change instead, as the Changes section's `▾` does, not checked out;
  `]s` and `[s`, in the list or in a diff of it, go to the one over it or under it. The open diff stays on its file at the same lines while that
  one changes it too, else shows its first file not done. **One | Whole** over the files, or `ga` in the list or a diff, turns the whole stack into one change, from the branch under it to its top, and back to the pull request you came from, the file kept (in Changes: The whole stack in the `▾` menu). There each changed line has its pull request's number beside it: the last one that changed it. `#685 is behind #684` says a pull request lacks the last commit of the one it is on; a line with no number is in none of them, as one you have not pushed is. With `pr_post` a comment there may be for the pull request of its line (none while one is behind). `vs #684 ▾` picks the base. Where some of its commits are not on this Mac, **Fetch stack** (there and in Changes; your press only) gets them through your `git` into refs of Taloplex's own (`refs/ottospace/stack/`): your branches, `origin/*` and tags stay as they are. Under the stack a line says how it stands with GitHub: `✓ Up to date with GitHub`, `Checking GitHub…`, or what is newer; while it is on show it is checked every 20 seconds by itself. `#685 has newer commits on GitHub` says the branch checked out there is behind its own pull request: **Update** (your press only) gets them through your `git` and moves your branch forward, as `git pull --ff-only` does, no hook run. With changes not committed, an agent at work there, a program named by the repository's own git config, or commits on both sides it says so instead, and nothing moves. A pick is the checkout's, in every view
  of it, until another branch is checked out; it is not kept over a restart. With `pr_threads` on, the first row is the brief: its pull request's title and description, drawn beside
  as a page of its own, ticked as a file is (one edited since is no longer done). `gt` (or Tour in the header)
  asks the workspace's agent for a tour: the few changes that matter most, each a stop with its words under its
  line; none is there: the new-task box holds the ask, its task to join this workspace. It waits until you start it (`gt` again); `]t` and `[t`
  go between stops, across files, `r` asks about one (⌘↵ sends it), Esc or `]t` past the last ends it. A stop
  you answered stays as a comment; the rest go. The code view (⌃⌘C) has the same, for the checkout it shows: Tour over its files, or those keys in its diff; one
  asked for there waits for that checkout, whatever the view shows meanwhile. A [code city](#code-city) of that checkout on show (a pane, or
  the side rail's) goes along as you step: its camera glides to the stop's building, the stop's number on it, and
  back to your view when the tour ends. Drag or zoom it and it stays where you put it until you start the tour again; a file with no
  building moves nothing, and no city is opened for it. Local objects only: a partial clone fetches nothing. Read when opened, again once
  the pull request's base is known, and again when Review is chosen with the list on show. The state has its rows' kinds and counts, never a
  path or the base's name.
- A city of a checkout lights its change from that base: added
  files green, modified (and renamed) blue. The solid base inside the glass shows the change.
  Its area estimates the fraction edited (the larger of additions and deletions divided by the larger file size,
  using the checkout's line count). Tiny changes keep a minimum mark. Its height shows non-merge commits
  touching that path on the branch, up to the visible history. A missing count gets one level.
  Hover for counts. A closed
  folder glows in the strongest kind under it (added over modified). With `change_dots` on, a
  changed file too small to see, or in a closed folder, is a dot at its own footprint in its kind's
  colour instead (sized by its lines changed; close ones merge, added over modified); large enough, its building shows it:
  its footprint glows faintly and its inset is lit, at its base, where new work is. A removed file, with no building, is a red dot at its nearest folder's middle. Every changed file's name stands on a thin beam from its place (the largest changes first; one with no room is a dot alone, named by a hover); no other file is named. A file you ticked in the review list says so (`✓ store.rs`), its beam and dot faint, unread ones named before it (the list's own file first); one with open comments says how many (`store.rs  2 comments`: its pull request's threads not resolved, read while its review or a diff of it is open, and yours not sent). A review list's cursor puts
  a beam from its file's base in the city on its tab. A click on a lit building opens its diff, through
  that list if there is one, else in the city's place. Changed files are named first.
  One read serves the list and the city.
- The state has its shape (rows, selected, open folders), never a name.

## App panes

To put an app window in a pane, press ⌘E and pick the app, then its window. It fills the focused pane if that is
empty, otherwise it splits right. ⌘⇧E splits down.

A new window of a hosted app never splits a pane by itself. It stays a free window at its own size,
over its app's pane, and it is offered in that pane's header:
`Zoom opened “Zoom Meeting” · no slot for this window · ◫ split right ⊟ split down ×`. ◫ splits it
in to the right of the app's pane, ⊟ below it (a click, or its sneak label); × leaves it floating.
In a narrow pane the chip cuts its line short: the pointer on its words shows the whole title and
the reason in a tooltip (not while an app's window is live: it would be drawn under that window).
Several windows offered by one pane group in one chip, `Zoom opened 3 windows ▾`: ▾ opens their
list over the pane's top right, each window with the same three choices. Windows of one title
(Zoom's several `Zoom Meeting`) each say what tells them apart, in this order: size
(`large · 1280×800`, `small · 320×240`), display (`main display`, `display 2`), kind (`window`,
`panel`, `dialog`), else `window 2` by window id; each also shows a small picture of itself, taken
once when the list opens, kept in memory while offered, never on disk. The offer
goes when you choose, when the window closes, or when it goes in a pane another way; its pane
closing moves it to another pane of the app. When an app remakes its window (closes it, opens
another), the pane stays empty and offers the new one: `Zoom replaced its window · Bring it here ↵ ×`. Only you take
or wave away an offer: a client's click is refused, and the window's title is never in the state.
While you are in the app's pane its window covers the header: the offer shows once you leave.
A slot ([Slots](#slots)) that selects the new window comes first: it offers it in its
own pane, or takes back the window it held, and there is no chip. Later: Taloplex remembers where
you put a window of each app. Taloplex asks for a floating window in front once, and then leaves it to the app, which closes it. One
you can reach stays where the app put it: its title bar on screen and, while the app's pane is
parked, not under Taloplex's window unless it is over that pane. Any other (off screen, by its
parked window, under Taloplex) is first moved to the middle of its app's pane, wholly onto that
pane's screen (a pop-up bigger than the screen at its top left). A dialog or panel (subrole
`AXDialog`, `AXSystemDialog`, `AXFloatingWindow`, `AXSystemFloatingWindow`) or a modal window
is offered too, its chip saying why it floats (`a dialog or panel, so it floats`): Zoom's meeting
window can be a panel. A sheet stays on its window, and a window under 100×100 (an app's helper)
where the app keeps it. `windows` rules decide first: `"do": "split"` splits it in, `"do": "float"`
floats it with no offer, `"do": "ignore"` leaves it alone. Each decision is a `place` line in [the
log](#the-log), with the rule that made it.

Original window frames are saved to disk and restored on
every way out: see [Getting a window back](#getting-a-window-back).

Scrolling over an app pane you are not in enters it (`wheel_to_apps`), as a click on the pane
does: the status bar says `APP`, the window comes up over the pane and the app has the keyboard.
The scroll that entered reached Taloplex, not the app: Taloplex sends it on to the window once
the window is up, so no scroll is lost. Leave as ever: the return key, or a click on Taloplex
itself. Only your own wheel enters: a socket client's scroll enters nothing. None enters under
sneak mode, the palette, a box, the quit question, the accessibility overlay or a drag, nor while
another app is in front.

Click an app pane to give it the keyboard (`APP` mode). If you bring a hosted app forward from
outside (its Dock icon, ⌘Tab) and the window it shows is one Taloplex holds, Taloplex comes
forward on that window's pane and gives it the keyboard, within half a second. Taloplex shortcuts do not fire in that
mode. Press the return key, or click Taloplex itself (rail, top bar, another pane), to return.

An app that refuses the pane's size is shown at its own size from the pane's top left, parked and
live: a larger window is cut off, a smaller one leaves a gap. A click in the gap gives the app the
keyboard; a click there while the app has it returns to Taloplex, so a double-click in the gap
ends in Taloplex. The preview follows an app that resizes its own window, within half a second.
The pane header says what the
window kept (`needs 120 pt more width`, `fixed size 232×320`). A window less than 24 pt smaller
than its pane gets no hint: some apps snap their size, as a terminal emulator does to whole
cells. `fit` beside the hint, or ⌘⌃0, moves the splits around the pane so it has the window's
size, as far as each side's 10% allows; a split at that limit passes the rest to the next split
above it. A pane that spans the tab on an axis keeps its size there. When no split can move,
the word `fit` is not shown and the hint says why (`fixed size 160×120 · no split to move`,
`· splits at their limit`). In a narrow pane the hint is cut short; `fit` and × stay. Nothing
is resized unless you ask.

### Slots

⋯ in an app pane's header opens its menu, whose `Create slot…` keeps the
pane as a slot: a pane that keeps its place and waits for a window you name. The dialog says its
rule in one line on top (`Waits for any Zoom window, the largest, and offers it here.`) and sets it
in a form under it, each choice with how many of the app's windows open now it takes: Window (any
window; the window id, the app's own name for it, when it has one; or the title), Title (is,
contains or starts with, and the words: the window's whole title to begin with), Kind (said for a
dialog or panel: it holds only that kind), Several (the largest, the smallest, the frontmost, display N),
and When it opens: Offer it (O, the default) or Take it (T: a window that opens while it waits, on
the tab on show, never the one you are in). Under them, the app's windows open now, those the rule
takes ticked; the action row says how many match, and Keep slot (↵) makes it. × or Esc closes it.
By default the rule is any window of the app, the largest: several such slots pair by size, the
largest pane with the largest window. The window id is a choice of yours, and the dialog says that
some apps (Zoom) move it between their windows, and when other windows have it now. A title test is written as the glob `layout.json` keeps (`*Incident*`, `Weekly*`); a
pattern written there by hand stays as it is. ⋯ on a slot offers `Edit slot…` (the dialog, with
Save), `Offer again` (the windows passed over, while there are any), `Give back the window` (while
it holds one), `Swap` or `Swap with “…”` (with another slot of the app on the tab: the two exchange
their windows, or the window moves to the empty one), `Re-sort Zoom windows by size` and `Clear
slot`. The menu is the user's: ↓ ↑ ↵, Esc closes it.

A slot that waits draws a dashed outline in its pane with its app's icon (kept by bundle id in
`~/.ottospace/icons`, so it shows when the app is not running; a generic one without), `Waiting for a
Zoom window`, the rule in the dialog's words (`Zoom · window id zm.meeting.window.main`), `Zoom is not
running`, `Zoom's window is away`, `Its window is already in another pane` or why each window of
the app is not its own (`2 Zoom windows: 1 is in another pane; 1 has no window id`) when so, and whether it offers or takes the window. A window it
selects is offered there: a solid outline, `“Weekly sync” is open`, Put it here (↵ while the slot
is focused) and, quieter, Not this one and `N more match`; in a small pane, the icon and one line
(and Put it here while it offers). Its other acts are in ⋯. Several slots that select the same windows each get
one: those that name their window (by title or id) first, as many served as can be; then app-only
slots by size, the largest pane with the largest window. A window in a pane is never moved for
another; Swap and Re-sort move them. ⌘E there and a pick end the slot. A filled slot's
header says `slot`. Only you make, fill or clear a slot; a client's click on one is refused.

A pane you put a window in (the picker, ⌘E, Put it here) stays when that window closes or its app
quits: it becomes a slot that waits for the same kind of window, by the window's id (`Waits for:
Zoom · window id zm.meeting.window.main · the largest`, which the next meeting's window has too), or
`no window id` for one without, never by its title. × closes it. A pane a client opened,
and a window the app opened by itself close with their window, as before. A slot holds what the picker
lists and a new window would be offered: a standard window, a dialog or a panel (Zoom's popped-out
`Meeting chat`), never a sheet, a tiny window or one a rule ignores or floats.

## The return key

The return key works while any app is frontmost: F18, or a click on Taloplex itself.

⌘ tapped twice, alone, opens Ask (say anything), from any app or Taloplex's own window: Ask
listens, and ↵ asks what you said. Either ⌘ key, each press under 250 ms, the second within
300 ms of the first's release, and no other key, modifier or mouse button in between. ⌘ held, ⌘C,
⌘Tab, ⌘-click and ⌘⇧ do not count. Taloplex hears only the modifier keys' changes (never which key
you type), cannot change or stop them, and uses the Accessibility access Taloplex already has. A
key or mouse button held, or Caps Lock toggled, between the taps spoils them.
`"return_double_cmd": false` turns ⌘⌘ off, e.g. for another tool that uses it.

F18 is the return key. Set `OTTOSPACE_RETURN_KEY` to another of `f13`-`f20`. If another program already
holds the key, Taloplex logs that and runs without it. The status bar names the keys in use. Most
keyboards have no F18: `"return_caps_lock": true` makes Caps Lock the return key while Taloplex
runs. At start Taloplex adds one entry to macOS's key mapping (`hidutil`'s `UserKeyMapping`),
Caps Lock to the return key, keeping every entry you have; at quit it takes out only that one. It
remembers what it added in `~/.ottospace/caps_return.json`, so after a crash the next start finds its
own entry instead of adding another, and turning the setting off takes it out at the next start.
While Taloplex runs, Caps Lock stops toggling capitals everywhere, in every app. If you have mapped
Caps Lock to something else, Taloplex leaves it and the status bar says so.

By hand instead (lasts until restart; replaces any mapping you have):

```sh
hidutil property --set '{"UserKeyMapping":[{"HIDKeyboardModifierMappingSrc":0x700000039,"HIDKeyboardModifierMappingDst":0x70000006D}]}'
```

To undo it: `hidutil property --set '{"UserKeyMapping":[]}'`.

## Compose in the editor

⌃G in a conversation's composer or the new-task box opens its text in the [viewer's editor](#file-viewer), in
the drawer: no file, no `$EDITOR`. Its text is coloured as markdown. A long line wraps at the drawer's
width: ↑ ↓ (and vim's `gj` `gk`) go by the rows you see, `j` `k` by lines. No comments there. ⌃G or
⌘S puts the text back. ⌘⇧↵, or the button beside Back, shows the editor alone over the whole display, its text
in a column a page wide, for a longer brief; again puts it back where it was. A restart while it is open leaves the draft as it was given.
Up to 100000 characters come back (the new-task line: its own limit); more, the first part is kept
and a toast says so. Control characters other than a line break go, as a paste's do; a tab
is four spaces.

## Overlay panels

The sidebar and the drawer float over the panes from their rails, with a
short slide in (none under Reduce Motion) and a shadow: the panes, and every hosted window, lie as
with both collapsed, so opening either moves nothing. Each is for a quick look or a jump:
- The sidebar closes on ⌘⇧L or its rail cell, Esc in its list, a click outside it (not on a rail),
  the keyboard leaving it for a pane, or a row that goes somewhere (a task, a repository, a tab,
  a workspace). Opening it gives its list the keyboard; Esc or ⌘⇧L gives it back to the
  conversation it came from, else to the pane.
- The drawer folds into its rail on ⌘⇧R, →| or its rail item, a click outside it, or the keyboard
  leaving it for a pane. Esc in a conversation is still the agent's. A capture's draft keeps it open.
- Both may be open at once, each over its own side; one click outside both closes both.
- The sidebar's right edge drags its width (200 to 600 points, 260 at first, at most half the
  window); `layout.json` keeps it.
- The pin in the sidebar's header (or Pin or Float the Sidebar) docks it beside the panes, which
  make room for it: a click outside, a row chosen, Esc or the keyboard leaving it keeps it open; only
  ⌘⇧L, ← or its section's icon closes it. A client's step never opens it by the way (the panes would
  move), but a restart opens it again as it was (not Calendar, Projects or Routines, which no
  restart opens). Only the user pins it. `layout.json` keeps the pin;
  the state's `sidebar_pinned` says it, and `overlays.sidebar` is its rect beside the panes. A
  client's opening or closing of it is refused: the panes would move.
- With tabs in panes the transcript, over the left rail, is a section's peer: one at a time with the
  sections, the same pin (pinned, it docks beside the panes and a click outside leaves it open; a
  client may put a section in its place, as in another section's), and the new-task box, the editor
  and ⌘⇧R leave it as they leave a section. Hidden, it goes on transcribing.
- ⌘N's box (and +'s) floats centred over the dimmed panes, not in the drawer (the canvas
  "NewTaskFly"). ↵ starts the task and the box grows into the drawer as its conversation, which
  takes keys at once; ⇧↵, ⌘↵ and Esc fade it; a click outside folds it into the drawer's rail,
  and ⌘⇧R brings it back in the drawer. Under Reduce Motion it goes at once. With nothing open
  at all, the box stays the drawer's; a client's box is the drawer's too. The state's
  `compose_centred` says it.
- ⌘⇧N's quick note is that box with its pills (see ⌘⇧N in [Keys](#keys)). The state's
  `quick_pills` lists them by kind.
- A client (an agent on the socket) may open, switch or close one too, by asking (`section`,
  its ⌘N, `compose`); each it opens is in the event log (`overlay_opened`). Its other steps, a
  needs-you change or a restore open neither by the way, and only your click outside dismisses them.
- An app you are in: its window is above Taloplex and may cover part of an open overlay. The
  part that shows takes clicks; opening the sidebar takes the keyboard back and parks the app.
- Each slides out of its rail and, closed, back into it (none under Reduce Motion). Sliding back
  it takes no click: one there goes to the pane under it.
- The state's `overlays` gives each one's rect (`sidebar`, `drawer`), also while it slides back;
  null once closed.

A `settings.json` that still sets the old `overlay_panels` flag (stable now) or `multi_monitor`
(its feature, tabs folded out to other displays, was removed) gets a warning, not an error: the
setting does nothing.

## Toasts

What Taloplex has to say about itself (a settings file it cannot read, a file not saved, a
shell that did not start, why a move of yours did nothing, a key that needs a restart) shows as
a toast: cards at the window's bottom right, over the panes, just above the status bar (and the
timeline's band), clear of the sidebar and the drawer. It takes no room: no pane, terminal or hosted window moves or resizes when one comes or goes. It
slides in from the right and fades, and is there at once under the system's Reduce Motion. A
live app window over the bottom-right pane is in front of Taloplex's window: while that app is in
front, each card floats above it in a small panel of its own, which never takes the keyboard; a
click between two cards goes to the app.

- **Level**: the card's left edge and glyph, its words plain: red for an error, amber for a warning
  (a move that did nothing, a global key not registered) and for a meeting that started (`meeting`:
  it outranks a warning, not an error), blue for information. The glyph says the level too: `!` in a circle, `▲`,
  `ⓘ`, `◷`. The state says a meeting's notice as `Meeting started`, never its title.
- **Stacked**: at most three cards, the most pressing nearest the status bar, and of one level the
  newest; the others stack upward, then `+N more`. An error is not pushed up by information; when
  it goes, the next takes its place. A
  workspace's or a task's **Undo** never runs out unseen: under three higher notices it takes the
  third card.
- **One line**: text too long is cut with an ellipsis; point at the card and it shows all of it,
  wrapped (at most eight lines), growing upward, the cards over it moving up meanwhile. A settings
  problem offers **Open settings** and **Dispatch to worker** (a task, in a workspace of its own, whose
  agent is told every problem and fixes the file; only your click starts it, and while one runs it is told
  what is new instead; not on a card under 320 points); a meeting with a link, **Join**; a workspace closed,
  or `config.ts` reloaded, **Undo** (only your click takes it back).
- **Dismiss**: × on a card, or Esc (the first card, nearest the status bar) when no mode and no terminal takes it. Only you dismiss a
  notice: a socket client cannot, and its failure never takes the place of what your own step
  said. A dismissed settings line comes back when it says something else.
- **How long**: information goes after 15 seconds, a warning after 30, an Undo after 6 (`config.ts` reloaded: 15, as information), each with a bar
  along the card's foot that says how much is left. The time waits while you point at the card, while
  another app is in front and under the Curtain (an Undo's does not), so what came while you were
  away is there when you are back. An error or a meeting has no bar: a settings problem stays until
  the file is right, a failure until the next one, or until dismissed.
- **Past notices**: the bell in the status bar, Past Notices in the palette or the View menu, or a click on `+N more` lists
  the last 50, newest first, each with its time, the dismissed, timed-out and replaced ones too; ↵ or a click copies one's
  whole text. The bell has no badge. Kept until Taloplex quits, never on disk; only yours: a socket
  client neither opens the list nor reads it (the state has their count alone).
- **Whose**: the toast is yours. Why a step did nothing, and what it did, is an answer to the one
  who took the step: your own shows on the toast; a socket client's (or a timer's) is in the
  reply's `notice` alone, so a refused client opens no toast, moves nothing of yours and
  closes no menu of yours. What is wrong with the app itself shows whoever's step found it, and
  a client's success clears only a client's line.

| Kind | Level | About | Another sender's on the toast |
|---|---|---|---|
| `failed` | error | the app: a step of yours or a timer's that failed; of a client's, a shell or agent that did not start, `settings.json` not written, a window of yours it moved back on screen | yes, never over what your own step said |
| `refused` | warning | the sender: why its step did nothing | no: the reply's `notice` |
| `told` | information | the sender: what its step did | no |
| `unsaved` | error | the app: a task, workspace or layout not saved | yes |
| `unstarted` | error | the app: tasks that did not start at their time, and why, all on one card until dismissed | yes |
| `settings_problem`, `settings_restart` | error, information | the app: `settings.json` | yes |
| `start` | error | the app: found at start | yes |
| `keys` | warning | the app: a global key not registered | yes |
| `editor` | information | the app: your editor gave its text back | yes |
| `meeting` | meeting | the app: a meeting started and you are in no call; × is its Dismiss, Join its link | yes; its title never in the state |
| `undo` | information | the sender: a workspace you closed, offered back for six seconds; × ends the offer | no; only you close one |

A copy's "Copied 3 lines", the mode and the count of tasks that need you stay in the status bar.

## Status bar

The status bar, left to right: the mode, as a block in its colour, only where nothing else on screen shows where keys go: `APP` (a hosted app has them), `LIST` (the sidebar's rows), `SELECT` (selecting terminal text). Every other mode (the palette, a question, the new-task box, a conversation, sneak's labels, a field) shows itself, and the bar shows `NORMAL`, dimmed, as in normal mode. The slot is as wide as the widest word, so the folder never moves when a mode comes or goes (the slot takes no click); where you are (the focused pane's folder, `~` for home, then its git branch, a dot when a checkout listed in Repos (or its worktree) has changes not committed; an app pane's app; nothing on Home or an empty pane; a click copies the folder's path), what the mode says and short messages in the middle, the next meeting from 30 minutes before it (`Team sync in 12 min`, then `Team sync now · Join` while it runs; Join opens its link), and the agents of every workspace (`● 2 working · ● 1 needs you`, or `No agents`; a click goes to the next task that needs you, as ⌘J). `1 in background`: its turn is over and a command of its runs on (a build, a CI watch); it goes on by itself and holds no place of [`max_running_tasks`](#settings). `2 queued`: in line for one. The Curtain counts alike. Working counts a session at work in a terminal too, one no task has, as the Tasks or Repos section last read it (neither open: none); it is named apart only beside a task's (`● 3 working · 1 in a terminal`), or alone (`● 1 working in a terminal`). Hovering that part lists them; a click on it goes to the first one's pane when it is known, else to its card. In a narrow window the folder shortens first (its name alone, then cut), then the meeting (`12 min`), then the agents (`● 2 ● 1`); the mode never shortens. The folder's branch and changes are read when the focus, the folder or the program in front of its shell changes (`git status`, off the main thread, taking no lock). Changes are read only in checkouts listed in Repos, by their own top folder (a repository nested in a listed one, or a link out of it, is not listed): a repository's own config can name programs git runs (`core.fsmonitor`, filters), so a folder cloned elsewhere shows its branch, read from `HEAD`, and no dot, and runs no git. The status that does run, as the Repos section's own git reads, turns off fsmonitor, hooks, an external diff, the system config and attributes, and the pager. A socket client's click copies nothing and joins nothing; the meeting's title is drawn, never in the state.

The Mac's load sits left of the meeting: `CPU 23% ●●●● · GPU 8% · Mem 22.4/36 GB · 412 GB free`, muted; each dot is a core, by how pegged it is (grey under 10%, green, amber from 60%, red from 90%); a figure turns amber from 85% (the disk: 15% or less free) and red from 95% (5% or less), memory by its share used. CPU is the share busy over the last 2 seconds, memory as Activity Monitor counts it (app memory, wired and compressed), the GPU its busiest accelerator, and the startup disk's room as Finder says it (what macOS can purge counts as free). It is sampled every 2 seconds off the main thread, and redraws only when what it says changes; hovering it names each figure in full, and under CPU and Memory the three tasks (or terminals) whose processes use the most, each with its largest programs (up to three; `×5` counts all of it running, idle ones too): `Fix the form 34% · tsc ×5, node` (a share of the whole Mac's CPU; under 2% none is named), `Fix the form 28 GB · tsc ×5` (memory as Activity Monitor counts it; under 100 MB none is named). A task's agent and its terminals' processes are added up. With the `network_usage` flag, `↓ 1.2 ↑ 0.3 MB/s` follows: what the Mac receives and sends over Wi-Fi and Ethernet, its local network too, never coloured; hovering it names the three tasks moving the most, both ways together: `Fix the form 1.5 MB/s · claude, node` (under 10 KB/s none is named). What stays on this Mac is not counted (but for a UDP server on every address, which does not say who it hears), nor what a connection moved in its last 2 seconds or less. It is the first to go in a narrow window, the dots first, then the network, then the other figures. It never notifies.

The shown conversation's usage limits sit at the bar's left, after the folder: `5h ▓▓░│░ 38%  wk ▓▓▓│▓ 71%`, a bar for each window its account has, the tick at the share of the window's time gone (fill beyond it runs out before the reset). Amber from 85% and red from 95%, with the time it starts again. They are its own agent process's reading: two tasks may be on two accounts. Read when it comes on show, then every 2 minutes while Taloplex is in front, with no turn, and as its turns say; an account chosen by a token (`CLAUDE_CODE_OAUTH_TOKEN`) is read from its turns alone. `–`: not read yet, or started again since; dimmed: read over 10 minutes ago. The hover says each window's pace and reset. A narrow window drops the load, then the bars, then the emptier window. One on a worker (`%name`) says that machine's account, its name first (`atlas  5h …`), read while its link is up; a worker of an older version is not asked: update it. A conversation in Terminal view shows none yet.

In a TypeScript or JavaScript file, with the `language` flag, its language server sits after the folder: `TypeScript` once it is ready, else `TypeScript: starting…`, what it says it is at (`TypeScript: Indexing`), `off` or `stopped`; the hover says why. A click on one that is off or stopped asks about the word at the caret, which starts it, or says what stands in the way.

Stay awake puts ☕ at the bar's right end: lit while it keeps the Mac awake, grey in Auto while nothing holds, crossed out when Off; a timed On adds its time left (`3h 12m`), which goes before anything else in a narrow window. A click opens its menu above the bar: Off, Auto (with why: `1 working · on power`, `next run in 3h · on power`, `held 5 min more`, `nothing at work or due`, `paused on battery`), On for 1, 4 or 8 hours (the one on says its time left), and Keep screen unlocked; ✓ marks what is in force. Auto holds on the adapter while an agent works, or an armed routine's run or an armed Later start is due within 12 hours (none while routines are paused): a run only due stops sleep alone, the screen free to lock until its agent works with Keep screen unlocked on; held 5 minutes after the last work; On holds on battery too, then turns to Auto (a restart too). Keep screen unlocked (off by default) keeps the display on and the screen from locking while it holds; off, only sleep is stopped. Only yours: a socket client's click opens nothing and picks nothing.

Call mode is the phone before the ☕: while you are in a call, what agents run (builds, tests, their servers) is put in macOS's background, on the efficiency cores, so the call keeps the fast ones. Nothing is paused, and the agents themselves and what you run in a terminal keep their speed; a build takes many times longer until the call ends. Lit while on, grey in Auto with no call, crossed out when Off. A click opens its menu: Off, Auto (on while another app uses a microphone; within a few seconds, and back as soon), On (until you pick another, or a restart). Only yours: a socket client's click opens nothing and picks nothing.

A task whose agent's builds and tests use a tenth of the Mac or more is heavy work; while it runs slower its row in Tasks says `slowed`. The phone's menu lists each one, the most urgent first: a pick (or **Run at full speed** in the task's own menu) pushes it to full speed, even in a call, until that work ends or you pick it again; its row says `full speed`. With the `full_speed` flag the Mac being busy (CPU 90% or more) slows work outside a call too: the two most urgent tasks (P1 first; among equals, the first to be heavy) keep full speed, the others wait their turn at it, slowed, never stopped. Priority alone decides, not which task is on show. A P4 or lower has none of the two: while the Mac is busy it is slowed though nothing else runs, what it runs already too, within a few seconds, and is back at full speed once the Mac is not. **Run slower** in a task's menu slows it whatever its priority, under the Curtain too, until you pick it again, push it, the task is done, or a restart. Under the Curtain all others run at full speed; in a call none does, the Curtain up or not.

At most 5 tasks run at once while you use the Mac, 10 while the Curtain is up and you are in no call (`max_running_tasks`). One you start over that, with ↵ in the new-task box or from Ask, waits under Later instead (`2nd in line · 5 of 5 running`; hover it for who runs and who waits before it) and starts by itself once there is room (`from the queue`, its row says for 5 minutes): the most urgent first, then the longest in line; each hour in line makes one more urgent, up to P2. A running task makes room when its turn ends (`waiting on a background task` too, unless that is a sub-agent), when it asks you something or when it sleeps. A task filed for a time waits its turn too, once its time comes. A message to a task whose agent idles or ended waits in the same line: `↵ waits for room · ⌘↵ sends now` under its box says so, then its queue (`2nd in line · 5 of 5 running`; its hover names them), its task moves from Needs you to Later, and it is sent by itself in its turn (after a restart too; not on a machine, where it waits for your ↵). **Start now** in its menu, Start agent (⌘↵) in its conversation, or ⌘↵ in the new-task box or a quick note, starts it over the limit; **Start on atlas** starts it on that machine instead, which takes no place here. The new-task box says so before you press ↵ (`5 running here · this would be 2nd in line`, its button `Wait in line`), has **Start now** (⌘↵) to start it at once all the same, and offers the paired machine that can start it now, the one with the most room: the lowest load (CPU or memory, whichever is higher), and of those within 10 points the fewest tasks at work. **Start on atlas**, or ⌃↵. A machine at 70% or more, at its own limit (`workers.max_running_tasks`), or with a task already in its checkout of the repository is not offered; you can still pick it yourself. A task you send to a machine at its own limit waits in that machine's line (`2 running on atlas · this would be next in line`) and starts there once one ends its turn or asks you, whatever this Mac runs. It offers none for a line with a picture, a path, a `^reference`, several agents, a permission mode or an existing checkout chosen, nor a machine that is offline or lacks the repository. Never held: a message to an agent at work, an answer to its question, a call's, a routine's run, a start from a phone, a task handed to a machine while it runs. A lower limit stops nothing that runs. Every limit is in one menu: click `2 queued` in the status bar, or right-click its agents: this Mac's (picked there, kept in `max_running_tasks`), each repository's with one or with a task (to its own picks), and the Curtain's and the machines', which the settings set.

A repository may have a limit of its own on this Mac: right-click its name in Repos (or its ⋯) and pick **3 tasks at once** (or **No task limit**). Its name then says `2 of 3 running`. One more of its tasks waits as above (`next in line · 3 of 3 running in app`; the new-task box: `3 running in app · this would be next in line`), and other repositories' tasks pass it. The Mac's own limit still holds for all; a task on another machine counts in neither.

A robot follows the ☕: the apps agents may use on the desktop, lit while any grants See or Act. A click lists the apps with a window on screen (this Space's), and those granted with none, each with its level (`Slack · See`; two apps of one name say their ids); picking one offers Off, See, and See and act. See shows agents its windows' titles in `windows`; Off hides them; See and act lets them press and fill its controls too, with the `desktop_act` flag. Kept in `desktop_grants`. Only yours: a socket client's click opens nothing and picks nothing.

`1 page behind`, beside a robot in amber, says an agent is using a web page that is not on show: the page stays live there (it takes the agent's clicks and keys, loads and runs) while the agent's turn runs, at most 5 minutes after its last use of it; for an agent whose turns Taloplex does not see, 1 minute. Then it is hidden, as any page not on show. The hover names the workspaces; a click goes to the page used last, where its header's robot at Off ends it.

## Settings

Taloplex keeps its files in `~/.ottospace` (another folder: set `OTTOSPACE_HOME`). It reads
`settings.json` there at start. Every key is optional.

One Taloplex runs per folder: a second start brings the running one to the front and exits.
A run with its own `OTTOSPACE_HOME` (a branch build beside the installed one) is not held back.

Open Settings (⌘,, the palette, or Taloplex ▸ Open Settings) opens the file in a tab titled
Settings, in Taloplex's own editor (vim's keys with `editor.vim`; ⌘S saves). A file that is not there is made `{}`
first. Again while that tab is open brings it forward. Only
you open it: a socket client's ⌘, does nothing. Open at quit, it comes back at the next start ([Restoring the layout](#restoring-the-layout)).

A change is read when the file is saved: what is wrong in it is said in a toast (`settings.json:3:1 trailing comma`, or the first of several and how many more) and the last good settings stay, until it is right again. Then `worktrees_dir`, `warm_target`, `clone_dir`, `transcripts_dir`, `transcribe_mic`, `notes_dir`, `repos_prs`, `windows`, `capture`, `wheel_to_apps`, `web_go_loopback`, `workbook_scrollback_lines`, `default_agent`, `default_effort`, `agent_colors`, `agent_commands`, `account_switch`, `conversation_view`, `session_quiet_minutes`, `tasks_view`, `awake`, `awake_unlocked`, `curtain_noted`, `sessions_range`, `calendar_notify`, `calendar_notify_for`, `calendar_hide_free`, `calendar_colors`, `city_folder_colors`, `city_exclude`, `city_draw`, `opacity`, `theme`, `city_beside_task` and `features` apply at once; any other key changed says "restart to apply" with its name, in muted text: information, not an error (`repos` only when changed by hand: the app's own writes are already applied). Removing the file goes back to the defaults.


```json
{
  "terminal": { "font": "JetBrains Mono", "font_size": 14 },
  "repos": ["~/code/app", "~/code/web"],
  "tasks": "~/notes/tasks",
  "sessions": true,
  "session_dirs": { "claude": ["~/.claude"], "codex": "~/.codex" },
  "session_quiet_minutes": 3,
  "agent_models": { "claude": ["claude-opus-5-5"], "codex": ["gpt-6-astra"] },
  "agent_commands": { "claude": "ja claude" },
  "account_switch": { "claude": "ja" },
  "default_agent": "claude",
  "conversation_view": "native",
  "agent_mode": "act",
  "capture_key": "ctrl-alt-cmd-space",
  "return_double_cmd": true,
  "capture": { "keep_images": true, "ax": true },
  "workbook_scrollback_lines": 500,
  "restore_layout": true,
  "restore_apps": false,
  "wheel_to_apps": true,
  "web_go_loopback": true,
  "windows": [{ "app": "us.zoom.xos", "title": "Zoom Meeting", "do": "ignore" }],
  "features": { "whisper": true }
}
```

| Key | Meaning | Default |
|---|---|---|
| `terminal.font` | The terminal's font, by family name. Use a monospaced one | `Menlo` |
| `terminal.font_size` | In points, 6 to 72 | `13` |
| `terminal.cell_width` | Each column is whole pixels wide, so every character is drawn alike. `round_up`: the font's width rounded up (airier; about 10% fewer columns at 12 points on a 1x display). `round_down`: rounded down (as many columns as before; letters closer, some touch) | `round_up` |
| `editor.vim` | The file editor's keys are vim's: a file opens in Normal mode, `i` to type, Esc back | `false` |
| `editor.relative_numbers` | Lines in the file editor are numbered from the caret's, which keeps its own number: `5j` lands on the line numbered 5. Diffs keep their numbers | `false` |
| `editor.language_servers` | The language servers ⌘Y, F12 and ⌃Space ask (flag `language`), each by its program's path: `{"typescript": "~/ts7/tsc"}`. TypeScript 7's `tsc` is its own server, for JavaScript too: in npm's `@typescript/typescript-darwin-arm64`, `lib/tsc` | none |
| `editor.wrap` | Long lines in the file editor and in diffs go on in the next row, under the line's own indent: `true`, at the pane's edge; a number, at that column (20 or more), or the edge if nearer; `false`, not at all, the view scrolling sideways. ⌥Z turns it for all, until turned again; a message's lines always wrap, the side rail's diff's never | `true` |
| `editor.suggest_as_you_type` | What may finish a word is listed as you type it (flag `language`), not at ⌃Space alone | `true` |
| `editor.ignore_whitespace` | Diffs start without changes of white space only; `gw` in one turns it for all | `false` |
| `repos` | The repositories the Repos section lists, in its order: each a path, or `{"path": …, "pinned": true, "max_running_tasks": 3}` (at most 3 of its tasks run at once on this Mac, [the rest wait](#status-bar); a right click on its name in Repos sets it; none: no limit of its own). Opt-in: the section's + (the folder you pick, or one inside a repository), a folder dropped on the section, and Add Folder to Repos (⌘⇧P: the focused terminal's folder, else the tab's task's) add one at the end, by its full path; a folder that is no repository is refused. The trash on a name takes it off; nothing on disk is touched. An entry that is a folder of repositories (older settings named folders to look in) lists them as one group, folded until you unfold it, removed whole; one of them added by itself leaves the group. `OTTOSPACE_REPOS` (`:` between directories) wins over it, and lists what they hold flat. At most 64 | none (before: `~/code`, `~/notes`) |
| `tasks` | Where tasks are kept, one JSON file each. A relative path is inside `~/.ottospace` | `tasks` |
| `clone_dir` | Where From GitHub… (the Repos section's +) clones: `<dir>/<name>`, the repository's name checked (letters, digits, `.`, `_`, `-`; not `.` or `-` first). A folder of that name there already is refused. Missing, it is made after you say so (↵ again). A relative path is inside `~/.ottospace`. Read each time | `~/code` |
| `worktrees_dir` | Where New worktree… in a repository's menu makes worktrees: `<dir>/<repo>/<branch>`, slashes in the branch as `-`; a repository whose folder name another listed one shares gets a short hash of its path after it (`app-1f2e3d`). A relative path is inside `~/.ottospace`. Read each time | `worktrees` in `~/.ottospace` |
| `warm_target` | A new worktree of a Rust repository starts with its checkout's `target/`, cloned copy-on-write: its first build reuses the dependencies built there, stored once. Programs built there come too, so a script that runs `target/release/tool` without building runs the other branch's. Skipped while a build runs in that checkout ([design](ai/warm-target.md)). `false`: it starts with none. Read each time | `true` |
| `transcripts_dir` | Where transcripts are kept: one Markdown file each, `YYYY-MM-DD-HHMM-<app>.md`, written as lines come. With a calendar feed, its header lists the meetings it was possibly of (on at the start, or starting within 5 minutes; else one that ended within 5): `- Possibly, by your calendar:` and each title with its times; never a place, link or attendees. One that starts later while it records is a `*calendar*` line at its start. A transcript of an app keeps one file a meeting: when the meeting's windows (the one picked and those the app opened since) are gone for 10 s, the file ends; the next words heard begin a new one with its own header; 30 minutes with nothing heard after, it stops. A folder Taloplex makes is private to you (0700), each file too (0600). A relative path is inside `~/.ottospace`. Read at each start | `transcripts` in `~/.ottospace` |
| `transcribe_mic` | A transcript also hears your microphone, its lines `me` (the app's are `them`), each by its own recogniser on this Mac. macOS asks for the microphone the first time. With speakers, not headphones, a line may be heard twice. Denied or lost: a toast says why, the file a line, and the app's words go on. Between meetings your words begin no new file. `false`: the app alone. Read at each start | `true` |
| `notes_dir` | Your notes: a folder, or a git repository, with `projects`, `areas` and `resources` at its top. Those missing are made, empty; beside them only what you type is written: a file you edit, an idea (⌘I, `raw/ideas`), or a new project's or area's folder and `README.md`. **Change notes folder…** in the Projects section's + sets it from a folder picker, and asks first when the folder lacks any of the three. The [Projects](#projects) section lists what is in the first two. A folder that is not there is not made, and the section says so. `~` is expanded; a relative path is inside `~/.ottospace`. It replaces `projects_dir`: set it to the folder over that one | `notes` in `~/.ottospace`, made at the first start, a git repository of its own |
| `todo_note` | The note whose checkboxes are your [to-dos](#to-dos): a `.md` path inside the notes folder, there yet or not. `{year}`, `{week}` (ISO) and `{date}` are today's: `weekly/{year}-w{week}.md` | `todo.md` |
| `agents_todos` | Agents may read your open to-dos, and suggest one: a card in their conversation, which only you add (`todos`). Their words then go to that agent's model. The names, priorities, due dates and note paths of your projects need no setting (`projects`) | `false` |
| `repos_prs` | Each worktree's open pull request, and its closed ones (whether a done task's worktree has merged: its ×; with none open, its merged one's mark), read with your `gh` (`gh pr list`, read-only) while Repos is open, its own city (`city_prs`) or a review list of it is on show, or a chat on a task in it is (its header marks the pull request, else its merged one; your click opens it): every 5 minutes, and on opening at most once a minute. `auto`: when gh is installed and logged in, silently otherwise; `on`: as `auto`, and the pane says why when it cannot; `off`: gh never runs. A pull request is a worktree's only if it is of its branch and from the repository the branch pushes to (a fork's of the same name is not). A branch pushed under another name (`git push origin mine:me/fix`, tracking it) has that one's, while it is at its commit. Every open one is listed (the newest 1,000), so an old stack has its strip; checks and review are read for the newest 24 and each checkout's own | `auto` |
| `sessions` | List agent sessions that are no task's under Elsewhere in the Tasks section. `false`: no session file is ever read | `true` |
| `session_dirs` | Where the runners keep their sessions: `claude` is a list of Claude Code config directories (one for each account), `codex` is Codex's home. A runner left out keeps its default. An app started from the Dock does not see `CLAUDE_CONFIG_DIR` or `CODEX_HOME`: name other directories here | `~/.claude`, `~/.codex` |
| `session_quiet_minutes` | A task adopted from a session moves to Needs you once the session has been quiet this many minutes. `0`: a quiet session never moves its task | `3` |
| `agent_models` | The models the `@agent` dropdown offers after each runner, in place of the list its CLI gives (else the built-in one): ids as the runner's CLI takes them. `claude` and `codex` are each a list; a runner left out keeps its own, an empty list offers the runner alone. An id that does not start with the runner's name gets it in the tag: `gpt-6-astra` is `@codex-gpt-6-astra`, `opus` is `@claude-opus`. An entry that is not a name (letters and digits, with `.`, `-` or `_` between them one at a time; at most 64) is left out and named in the status bar | `claude-fable-5-2`, `claude-opus-5-5`, `claude-sonnet-5-5`, `claude-haiku-5-5`; `gpt-6.3-astra`, `gpt-6.2-astra`, `gpt-6.2-sol`, `gpt-6.1-terra`, `gpt-6.1-sol`, `gpt-6-astra`, `gpt-6-sol`, `gpt-6-luna` |
| `agent_commands` | What your login shell runs in place of a runner's program, its arguments after it: `{"claude": "ja claude"}`. Shell text, so an alias or a `VAR=value` before the program works; in the terminal view and the native one, for a new session and one gone on with. One line each; `claude` and `codex` only. Never in the socket's state, but put no secret in it (a shell error may name it): let a command fetch one, as `ja` does. Only this file sets it: no socket request does | each runner's program |
| `account_switch` | What picks the account a runner's agent starts on, if you have more than one: shell text put before its command (`agent_commands`' or the program) at every start, `{"claude": "ja"}` runs `ja claude`. With it, a turn your account's usage limit refused offers Try another account: the same chat in a new process, the switch run again. One line each; `claude` and `codex` only. Withheld from clients as `agent_commands` is. Only this file sets it | none: one account |
| `usage_commands` | What says how much usage a runner's account has left, for a routine that picks its model: shell text that prints `{"left": 72}` (percent), `{"claude": "ja-usage --json"}`. Needed where the CLI cannot say, e.g. an account by token, or where `account_switch` picks one of several. One line each; `claude` and `codex` only. Withheld from clients as `agent_commands` is. Only this file sets it | none: the runner's CLI is asked, with no turn |
| `model_cutoff` | Percent of usage left under which a routine that picks its model passes one over, for its `model_low`; its own `model_cutoff:` wins | `15` |
| `default_agent` | The agent a task with no `@agent` starts: a runner (`claude`, `codex`), a runner and a model (`claude-opus-5-5`, `codex-gpt-6-astra`), or a saved agent (`bob`: its file's runner, model and instructions; with no such file, or one that names no runner, nothing starts and the conversation says why). Shown on the new-task box's agent picker from the start; ⌥↵ in that picker's list sets it (a saved agent once its file names a runner). A bare runner (`@claude`) takes its model when it is that runner's | `claude` |
| `default_effort` | The worker's effort level (`low`, `medium`, `high`, `xhigh`, `max`; small letters): a task on the `default_agent`'s runner with no `@agent@level`, picked level or saved agent's `effort:` starts at it. Shown beside the worker's model in Agents. Passed only where its model takes it; none: the CLI's own | none |
| `agent_colors` | Each agent's colour in the Agents section, by its row's name (a saved agent's as tagged): `{"worker": "teal", "@bob": "pink"}`. A colour is `red`, `indigo`, `orange`, `pink`, `lime`, `purple`, `tan` or `teal`. Written when you pick one in its row's menu (⋯, or a right click). At most 256 | each agent the first colour no other has |
| `agent_mode` | The level of every app pane, for every task, unless you picked one with the robot in its header: `act`, `see` or `off`. Whoever opened the pane, in whatever workspace. A level you picked is kept over a restart, and comes back once a window of the same app fills the pane | `act` |
| `web_profiles` | Per web profile, what agents may do with its logins (a web pane's ⋯ or its profile chip → Agent Permissions… edits all but `about`): `{"default": {"agents": "act", "devtools": "local", "about": "test tenants"}, "personal": {"agents": "off"}}`. `agents` (`off`, `see`, `act`) is the most its panes are granted, whatever the robot says; `off` also hides the profile from agents. `devtools` (`off`, `local`: pages on this Mac, `on`): where a task's `web_eval` runs script and `web_network` gives what a request sent, a sign-in's too (with See and act). `reach` (`public`: the internet; `local`: also this Mac, a dev server; `network`: also the local network, another machine or a VM, and any machine that answers, a cloud host's own services included): where a task's `web_go` and `web_open` may send its pages, checked before it goes (a name looked up too, at every reach), and each step after while a task holds the page (a redirect, a script's, the task's click; never yours, but a click in a page a task ran script in): one past it is stopped and the page stays. A response from past it (a name that answered from the local network when fetched: rebinding) leaves the page for a blank one. Never at any reach: unspecified (`0.0.0.0`), multicast, broadcast, a cloud metadata service (`169.254.169.254`). A page a task took somewhere asks you to load from this Mac or the local network only within the reach; past it the request fails. `workspace` lists the reach that holds (`web_go_loopback: false`: `public`). `about`: your words, listed to agents in `workspace`. A key is a profile's name, any case; two for one profile: the stricter. Named but unreadable at start, or the file no JSON object then but naming `web_profiles`: every profile Off until fixed. Never given to a client (`settings`) | `default`: `act`, `local`; another: `act`, `off`; every `reach` `local` |
| `desktop_grants` | What each app grants agents on the desktop, by bundle id: `{"com.tinyspeck.slackmacgap": "see"}`; `see` shows agents its window titles and, with the `desktop_apps` flag, lets them read or picture a window of it that is in view. An app not here is Off. `act` also lets them press its controls and fill its fields with the `desktop_act` flag; without it, no more than `see`. Set from the status bar's robot | none |
| `language_repos` | The repositories a language server may start in (flag `language`), by path: it runs as you and reads their code. A repository's worktrees go with it. Added when you answer the hover's question; take one out here and its server ends | none |
| `desktop_arrange` | Whether agents may open apps and place or tile windows on the desktop, for every app; your own asks always may | `true` |
| `rail_apps` | The apps with an icon on the side rail (`side_rail` flag; pinned there, in its grid of every app), top first, by name or bundle id: `["zoom.us", "Slack"]`. Drag an icon there to reorder them; more than fit scroll | none |
| `rail_tree` | Whether the side rail's code view (`side_rail` flag) shows a change's files as a tree; `false`, a list in reading order. Written by its Tree and List buttons | `true` |
| `rail_city` | Whether that view shows the code city; `false`, the files and their diffs alone. Written by the city's ✕ and the City button | `true` |
| `rail_one_display` | Whether the side rail (`side_rail` flag) is there with one display too, at its right edge: apps fill that display, its Taloplex button brings Taloplex back over them, its Code button turns the panes over (⌃⌘C). No pin there, and a button held down at the edge (a scrollbar dragged) does not call it. With a second display the rail is on that one, as ever | `false` |
| `window_layouts` | Where an app's windows go on the side rail's display when its icon is clicked, by bundle id, else name: a list of layouts, one for each set of windows you saved (the last 8, of up to 12 windows each), the last saved first. `{"us.zoom.xos": [[{"id": "zm.meeting.window.main", "kind": "AXStandardWindow", "at": [0.66, 0, 0.34, 0.5]}, …]]}`: `id` the app's own name for the window, else its `title`; `kind` its subrole; `at` its left, top, width and height as shares of the display (none: it was on another, and is left alone). A click goes by the layout nearest the windows open: most known by `id` or `title` (digits aside; or still the window saved), the rest by the order they opened. With none saved, or one window open alone, the front window fills the display. Never given to agents. Saved in the panel of the icon's right-click | none |
| `speech` | What hears transcripts and dictation (`whisper` flag): `engine` (`apple`: Apple's on-device recogniser, macOS 26; `whisper`: Whisper, by whisper.cpp on the GPU, only with its flag on; `parakeet`: NVIDIA's Parakeet TDT v3, 25 languages, by FluidAudio on the Neural Engine, its model 632 MB), `whisper_model` (`base.en`, `base`, `small.en`, `small`, `medium.en`, `large-v3-turbo-q5_0`, `large-v3-turbo-q8_0`, `large-v3-turbo`; `.en` ones hear English alone, the others detect the language). The model is downloaded from Hugging Face by your first start of a transcript or a dictation, once, into `~/.ottospace/models`, its SHA-256 checked; audio and text never leave the Mac. A dictation started while it downloads says so: dictate again once it is in. Once in, the model is loaded at Taloplex's start; a dictation started while it loads hears you meanwhile (its label says loading) and its words come once it is in. Read at each start | `apple`, `large-v3-turbo-q5_0` |
| `dictation` | Dictation's command card: `translate` (the card's one-time question, answered: `true` turns words said at a shell prompt into a command, `false` types them as said; unset, it asks; a `true` without `translate_tools: true`, given before the translator ran under your permission rules, asks once more), `translate_for` (the runner that yes was to, kept with it; unset, `claude`: the words go to another only once you say yes again), `translate_runner` (`claude`, run under your Claude Code permission rules as a task's agent; a `dispatcher.md` on Codex translates in its place, in a sandbox), `translate_model` (`haiku`, or `sonnet`, or any its `--model` takes). The translator gets the words, the folder's path and the shell; never the scrollback. `pause_media` (`true`): the app playing music or video is paused while dictation's mic is open and played again after; nothing playing is never started, and no permission is needed | unset, `claude`, `haiku`, `false` |
| `summarize` | The briefer's names and briefs, each sending your tasks' text to it (your claude): `runner` (`claude`, the one that runs with no tools), `model` (`haiku`, or `sonnet`, or any its `--model` takes); a saved agent `briefer` (`~/.ottospace/agents/briefer.md`, `runner: claude`) wins over it for names, needs lines and briefs; `dispatcher.md`, else `briefer.md`, for a remote device's say and over `dictation.translate_model`. A task on show whose title is too long for its row is named in a few words, once; the row draws the name, its card the title. A task that needs you, with no card waiting, gets a line under its row of what its agent's last reply asks, once a reply. The summarizer gets the title, or the reply's last 4,000 bytes. With `task_summaries`, one call a reply briefs the task instead (its title, last exchanges and pull request): where it is and what is next, in a row under its chat; what it needs from you, its row's line; and its links. A new brief comes open, a click on its row folds it: its links open in a web pane, in the browser with Command held, Copy puts it as Markdown, ↻ asks again. `hosts` lists the hosts besides `github.com` its links may open (`uipath.atlassian.net`). With `suggested_reply` too, a brief also drafts your likely answer: ghost text in the empty composer that ⇥ takes, or up to three choices over it that ⌥1–3 or a click takes; never sent, typing or a queued answer hides it. `task_names` (names and needs lines), `task_summaries` and `suggested_reply`: `false` stops what each sends (until one is set here, its retired flag under `features` holds) | `claude`, `haiku`, `[]`, each `true` |
| `dispatcher` | The dispatcher's calls (a remote device's say, dictation's commands): `permission_mode`, its Claude Code `--permission-mode`: `default` (your allow and deny lists; anything they would ask about refused), `acceptEdits`, or `inherit` (your Claude `defaultMode`, as a task's agent; its row in Agents then says `your Claude mode`). Yours alone: never in `dispatcher.md`. Claude's alone: on `runner: codex` it has no effect (a sandbox holds them); Ask has only its look-ups, whatever this says | `{"permission_mode": "default"}` |
| `remote` | Remote devices (`remote` flag): `port`, `interfaces` (names besides loopback: `en0` for Wi-Fi, a tailnet's `utun4`) and `control` (a device may type into a task's terminals). The token is in `~/.ottospace/remote/token` (0600); `ottospace remote` prints it and the URLs, each the phone's page. See [the dev transport](ai/remote-devices/plan.md#dev-transport-2026-12-10) | `7878`, `[]`, `false` |
| `workers` | Remote workers (`workers` flag): `port` and `interfaces` (names besides loopback: `en0`, a tailnet's `utun4`) the worker listener takes while a worker is paired or pairing; `providers`, what makes your machines (see [Machines](#machines)); `max_running_tasks`, the most tasks at work at once on a machine, by its name (`{"atlas": 4}`; `0` or not named: no limit): one you start over it waits for it under Later. This Mac's key is in the login Keychain (`ottospace-main`); paired workers' pins in `~/.ottospace/workers/paired.json` (0600) | `7879`, `[]`, none |
| `conversation_view` | How the drawer shows a Claude Code or Codex conversation: `native` (drawn by Taloplex: markdown, cards for permission requests, a composer) or `terminal` (the CLI's own TUI). The header's `Chat \| Terminal` switches one conversation, and the layout keeps the pick | `native` |
| `workbook_scrollback_lines` | How many of a terminal's last lines the [restored layout](#restoring-the-layout) keeps, shown again above its prompt when it opens. At most `2000`. `0`: none is kept | `500` |
| `restore_layout` | [Restore the layout](#restoring-the-layout) at start and keep it in `layout.json`. `false`: every start is empty | `true` |
| `restore_apps` | At a restore, start an app a pane names that is not running. `false`: its pane waits and offers `Open <App>` | `false` |
| `tasks_view` | How the Tasks section groups: `state`, `project` or `machine`. Written when you pick one in the section's header | `state` |
| `awake` | Stay awake: `auto` (while an agent works or a run is due within 12 hours, on the adapter) or `off`. A timed On is not kept | `auto` |
| `awake_unlocked` | Stay awake keeps the display on and the screen from locking while it holds; `false`: only sleep is stopped, the screen free to lock | `false` |
| `call_mode` | [Call mode](#status-bar): `auto` (what agents run gives way while another app uses a microphone) or `off`. An On is not kept | `auto` |
| `max_running_tasks` | The most tasks whose agents work at once on this Mac: `{"working": 5, "curtain": 10}`, `curtain` while the Curtain is up, `working` otherwise and in a call. One you start over it with ↵ [waits for room](#status-bar) under Later; ⌘↵ starts it at once. `0`: no limit | 5 and 10 |
| `curtain_noted` | The Curtain's one-time note (it is not a lock: Force Quit gets past it, ⌃⌘Q locks your Mac) was shown. Written when the first Curtain is drawn; `false` shows it again | `false` |
| `sessions_range` | Which sessions Elsewhere lists: `today`, `week` (7 days), `month` (30 days) or `all`. Set by hand: nothing on screen picks it | `week` |
| `capture_key` | The key that captures the pane in use, from any app: modifiers (`ctrl`, `alt`, `cmd`, `shift`) and a key, with `-` between them. `"off"`: no key. `OTTOSPACE_CAPTURE_KEY` wins over it. Not `ctrl-alt-space`: macOS uses it to change the input source | `ctrl-alt-cmd-space` |
| `return_double_cmd` | ⌘ tapped twice, alone, opens Ask (say anything) from any app ([the return key](#the-return-key)). `false`: no ⌘⌘. Read at start | `true` |
| `return_caps_lock` | Caps Lock is the return key while Taloplex runs: one entry added to macOS's key mapping at start, only it taken out at quit; Caps Lock stops toggling capitals everywhere meanwhile. A Caps Lock you mapped yourself is left alone. Read at start ([the return key](#the-return-key)) | `false` |
| `hide_dock` | The Dock is hidden while Taloplex runs: auto-hide on with a 1000 s delay, so it never shows. Your own Dock settings are kept in `dock.json` and put back at quit, or at the next start after a crash. Restarts the Dock at start and quit. Read at start | `false` |
| `capture.keep_images` | Keep a capture's pictures on disk. `false`: no picture is ever written | `true` |
| `developer.display_sync` | Sync the main window to display refresh. Set to `false` to try lower typing latency. Frames may tear or skip. Applies at once | `true` |
| `developer.editor_spring` | The editor's caret glide and scroll, up and down and sideways: their spring's stiffness, 5 to 200 (higher: quicker). Applies from the next move | `50` |
| `developer.editor_trail_spring` | The caret trail's tail: its spring's stiffness, 5 to 200 (lower: a longer trail). Applies from the next move | `26` |
| `developer.editor_damping` | The editor's springs' damping, 0.3 to 1 (1: no bounce; lower: more). Applies from the next move | `0.72` |
| `developer.editor_trail_opacity` | The caret trail's opacity at the caret, 0 to 1 (0: no trail). Applies from the next move | `0.38` |
| `developer.ottospace_repo` | A git checkout of Taloplex (`~` is your home). While it is one, the [bug button](#bug-reports) shows, and each task's agent is told it may improve Taloplex there, or file a task for it. Applies at once (an agent: from its next start) | none |
| `capture.ax` | Read an app pane's accessibility tree with its picture. `false`: it is never read for a capture, and Comment points at Taloplex's own window alone (your apps too) | `true` |
| `windows` | Rules for windows Taloplex must leave alone. Each rule selects windows by `app` (the app's name or bundle id), `title`, `identifier` (the app's own name for the window, its `AXIdentifier`: Zoom's main meeting window is `zm.meeting.window.main`; a window without one has empty text: `""` or `*` matches it) and `subrole`; every field given must match, `*` stands for any text, and case does not matter. `"do": "ignore"`: the window never becomes a pane, when its app is hosted or when it opens later, and is never moved. `"do": "manage"` undoes a built-in rule. A new window of a hosted app: `"do": "split"` puts it in a pane of its own even if it is a pop-up (a dialog, a small window; a sheet stays on its window); `"do": "float"` keeps it a free window over its app's pane, as a pop-up, and it never becomes a pane. Without either, a new window floats and is offered in its app's pane ([App panes](#app-panes)): none splits by itself. Your rules come first, but a `split` or `float` rule never moves a window a built-in rule leaves alone (Zoom's share toolbar): only `manage` does. Name an app by its bundle id to be sure. A window is judged once, when it is first seen, on the title it has then; a changed rule applies to windows seen after it | Built in: only standard windows are ever put in a pane, and Zoom's sharing controls, annotation layer and pop-ups are ignored |
| `wheel_to_apps` | The wheel or trackpad over an app pane you are not in enters it, and the scroll reaches the app. `false`: the wheel there does nothing | `true` |
| `web_go_loopback` | The older switch for where a task's pages may go, now each profile's `reach` (`web_profiles`). `false` caps every profile at `public`: the internet only. A name is looked up first (one that cannot be looked up is refused; below `network`, one that looks up past the reach is too). The lookup is a check made once: Chromium looks the name up again | `true` |
| `web_session_cookies` | Every web profile keeps its session cookies over a quit (an imported sign-in's often are session ones). They are kept under Chromium's fixed key, not your Keychain. Read at start | `false` |
| `calendar_ics` | The [meeting timeline](#meeting-timeline)'s calendar feed: an `https://` link (to a host on the internet, not an address or `localhost`) or a file's path (`/…` or `~/…`). Never shown: a private feed's link holds a secret | none: no timeline |
| `calendar_workday` | The workday the timeline's band spans: `"HH:MM-HH:MM"`, local 24-hour time, the start at least an hour before the end (`"06:00-22:00"`; `24:00` ends the day). `calendar_window_hours`, from before, is retired: the Settings pane's header asks to remove it, and the rest applies | `"09:00-17:00"` |
| `calendar_refresh_minutes` | How often the feed is read again, at least 1 | `5` |
| `calendar_notify` | A meeting that starts while you are in no call, or in another call, shows a meeting notice on a toast, a notification and a sound | `true` |
| `calendar_notify_for` | Which meetings alert: `all`, or only those with a Zoom, Meet or Teams `links` | `all` |
| `calendar_email` | Your address among a meeting's attendees in the feed: a meeting you declined is left out. Kept on this machine, never shown. A feed with no attendees (Outlook's published calendars) cannot say who declined: use `calendar_hide_free` | none: nothing is left out |
| `calendar_hide_free` | Leave out entries that keep the time free (Outlook's FREE, `TRANSP:TRANSPARENT`): the band, the section, the alerts and the `calendar` request | `false` |
| `calendar_colors` | Colours by title, first match wins: `[{"match": "1:1", "color": "teal"}]`. `match`: plain text the title holds, case ignored (not a pattern); `color`: `red`, `indigo`, `orange`, `pink`, `lime`, `purple`, `tan` or `teal`. At most 64. A rule wins over a focus block's green | none: colours by kind |
| `city_exclude` | Folders the code city leaves out, by checkout: `{"*": ["archive"], "~/notes": ["old/drafts"]}`. `*`: every checkout; any other key is a checkout's path (`~` for your home). An entry is a folder's name, left out wherever it is, or a path from the checkout's root (`notes/archive`), left out with all under it; no patterns, nothing outside the checkout (no `/` first, no `..`). `!target` keeps a built-in one. At most 256 | `.git`, `node_modules`, `bower_components`, `jspm_packages`, `target`, `dist`, `.next`, `.nuxt`, `.turbo`, `.gradle`, `.venv`, `venv`, `__pycache__`, `.tox`, `Pods` |
| `city_draw` | How the code city draws folders, by checkout, named as `city_exclude` names them: `{"~/notes": {"archives": "small"}}`. `small`: a quarter of its ground, its files as low as one with no commits, muted; still opening as the camera nears (the only way yet; `!` entries are refused) | none |
| `runner_activity` | Each turn of a chat ends with a closed `Runner activity · N` row when the agent's CLI did or noticed something that has no row of its own: git state changed, a hook ran, a thought, a permission check, its plan, diff, MCP servers or skills. `false`: no such row; its log lines stay | `true` |
| `city_synthwave` | The city is indigo, with cyan and pink grid lighting. `false`: the slate one | `true` |
| `done_style` | How ✓ Done celebrates, read at each Done: `neon` (a sunset-coloured ring and a cyan ✓), `sunset` (a striped sun rises over a neon grid, a ✓ on it) or `hybrid` (the neon ring and ✓ on the grid) | `hybrid` |
| `city_commits` | The checkout's newest 400 commits of the past year stand behind its city, as two rows of bars over equal steps of time, the newest on the right: in front the lines changed (green: mostly added, red: mostly removed, slate: about even), behind the number of commits. Point at a bar for its time, commits and lines. While the city shows a change (a review), the commits that touched its files are lit and the rest dim; where none did, those that touched its folders. A commit of over 100 paths (a renamed file has two) counts for none. The city's layers button turns it off | `true` |
| `city_prs` | A repository's own city (its folder's, in no task's space) shows its open pull requests, the newest 24: each a disc with its author's initials over the files it changes, green when nothing holds it up, blue while checks run or a review is due, red when failing, a draft grey and fainter. Point at one for its number and title and a line to each file; your click opens it (⌘: in the browser). Their files and authors are read with your `gh` (`gh pr list`, read-only) as `repos_prs` says, only while such a city is on show. Hidden while a review list of it is on that tab. The city's layers button turns it off | `true` |
| `city_changes` | The city lights its checkout's changed files. `false`: it does not, and shows its own colours; the change's files are still listed, a click on one still opens its diff. The city's layers button turns it off | `true` |
| `city_unchanged` | How much shows of the files a change leaves alone, while the city shows one: `solid`, `glass`, `faint` or `outlines`, each less than the one before. The city's layers button picks it too | `faint` |
| `city_layer` | How buildings are coloured; the city's layers button picks it too. Set a minimum count with `{"hotspots": 10}` (amber) or `{"fixes": 3}` (red). Other levels turn slate. Counts use the available past year of Git history. Fixes are estimated from commit subjects. Changes take precedence. Remove the setting to restore commit colours. | unset |
| `city_folder_colors` | The code city's colours by folder name, over the built-in ones: `{"notes": "teal", "docs": "red"}`. A name is one folder's (case ignored), a colour `red`, `orange`, `yellow`, `green`, `teal`, `cyan`, `blue`, `indigo`, `violet`, `pink`, `brown` or `slate`. At most 64 | `docs`/`doc` green, `tests`/`test`/`__tests__`/`spec` violet, `e2e` pink, `src`/`lib` blue, `crates`/`packages`/`pkg` teal, `apps` cyan, `scripts`/`tools` slate, `assets` brown, `examples` yellow |
| `theme` | The app's colours: `"ottospace"`, `"ottospace light"`, `"Dark Modern"`, `"Dracula"`, `"GitHub Light"`, or `{ "file": "~/themes/mine.json" }`, a VS Code colour theme's file (what it includes is read from its folder alone), or a theme of an extension installed in VS Code by its id, `"publisher.extension/theme"` (read from its folder, nothing in it changed or run). `{ "dark": "Dracula", "light": "GitHub Light" }`, each any of those, follows macOS; Color Theme… then changes the one in use now. Light ones too, but no high-contrast ones; under a light one the code city is a pale one, with no `city_synthwave` lights. Palette ▸ Color Theme… (App, also Taloplex ▸ Color Theme…) lists them, the installed ones too: ↑↓ shows one, ↵ writes it, Esc puts yours back. Switched when the settings are saved; a file edited since is read again then. Words are made lighter or darker where they would be hard to read; what a colour means (needs you, running, done, an error, whose task) stays the same. | `"ottospace"` |
| `opacity` | How opaque terminals', file explorers', file viewers' and conversation panes' backgrounds are over their tab's city: 0.6 to 1, kept in that range. Under 1, the tab's city is drawn once behind its panes (none while an empty or city pane draws it, or the side rail's display shows a city), dimmed by the background, with no names and taking no clicks; app panes stay opaque. Replaces `terminal_opacity` and `explorer_opacity` | `1` |
| `city_beside_task` | A new task's conversation pane opens with its checkout's code city in a pane on its right (tabs in panes), once: when its workspace is made, started or not, or as it starts; a task started unseen (at its time) at its first open; closed, it stays closed. None while a side rail is on a second display: its code view shows the city there. The conversation keeps the keyboard | `true` |
| `features` | [Feature flags](#features), by name: `true` or `false`. A name that is no flag is a mistake, named in a toast with the flags there are; the others still apply | each flag's default |
| `paste_confirm` | Retired: ⌘V never asks. Still read, so a file that has it applies; the Settings pane's header asks to remove it | |

A mistake in the file (a key that does not exist, a wrong value, a font that is not installed) is
shown in a toast. That key takes its default and the others still apply. If the file is
not a JSON object, every default applies.

## Features

Parts that are not ready to be on for everyone are behind a flag, in `features` in the settings:
`{ "features": { "whisper": true } }`. Off, a feature is absent, not greyed out: no rail cell, no
section, its keys do nothing, its commands and menu items are not listed, and its socket requests
answer `feature off: <name>`. What it keeps on disk stays: turned on again, it is all there.
Palette ▸ Features… lists each flag with its name, id, stage, description and whether it is on; space or ↵ turns one the
other way, writes it to `settings.json` and applies at once.

A flag is temporary and about readiness: it goes when its feature is stable, and a setting of it
then does nothing (a toast says so). A preference is a normal setting.

| Feature | Stage | Default | What it is |
| --- | --- | --- | --- |
| `side_questions` | Experimental | off | Side questions (btw) (⌘⇧K): In a Claude Code conversation, ⌘⇧K opens a column beside it: a side question to the running agent, answered from its context without entering the conversation; "Use as my answer" fills the card's Other… or the composer, unsent |
| `whisper` | Experimental | off | Whisper speech to text: Transcripts and dictation heard by Whisper on this Mac when settings say speech.engine "whisper"; its model downloaded once, on your first start |
| `remote` | Experimental | off | Remote devices (dev transport): A device on your network (a headset's app, or a phone's browser at the URL `ottospace remote` prints) reads your tasks, their workspaces, cards and conversations, answers cards, messages a task's agent and starts tasks, by text or by a spoken clip the Mac turns into words, over plain HTTP and WebSocket with a token (`ottospace remote` prints it). On loopback and the interfaces remote.interfaces names; remote.control lets it type into terminals. No encryption: for your own network or a tailnet |
| `native_editing` | Experimental | off | Native editing: Draw the New Task text field in the app while Chromium draws the surrounding controls |
| `web_devtools` | Experimental | off | Web DevTools for agents: A task's agent reads a web pane's console errors and warnings at See and act (design: docs/ai/web-agent-tools.md) |
| `workers` | Preview | on | Remote workers: Other machines paired with this Mac run its tasks; a %name tag picks one. Machines pairs a worker by its code and shows it online; a task tagged for it runs there, its approvals answered here (design: docs/ai/remote-workers/plan.md) |
| `change_dots` | Preview | on | Change dots in the city: In a review's code city, a changed file too small to see, or in a closed folder, is a dot at its own footprint, the same at every zoom; large enough, its building shows it at its base, its footprint glowing. Off: a closed folder glows whole for the change under it |
| `pr_threads` | Preview | on | Pull request threads in diffs: A pull request's review threads on GitHub shown in its diffs, between the lines they are on, and its description as the first page of Review: read with gh while such a diff or its Review is open, every minute; a settled thread folded. Answering them is `pr_post` (design: docs/ai/editor/plan.md) |
| `pr_post` | Preview | on | Pull request reviews from diffs: With `pr_threads`: answer a pull request's threads and comment on its lines, kept on this Mac until Submit review, which asks, then posts all of them with gh as one review under your GitHub account (a whole stack: one per pull request). `R` resolves a thread there at once, or reopens it. Never by an agent (design: docs/ai/editor/plan.md) |
| `side_rail` | Experimental | off | Side rail on a second display: With a second display, a thin rail at its edge far from Taloplex: rest the pointer there and it slides out, with a button that brings Taloplex forward, one for the workspace's code city and changes (it fills that display, under your apps; a changed file's diff opens there, the city a map; click it for vim's keys and comments; the function the caret is in shows who calls it and what it uses, as arcs over the city; the checkout's name lists your other worktrees and repositories to show instead), your pinned apps (`rail_apps`; drag one up or down to reorder them, right-click one to save where its windows go), Comment, New task, the apps agents use in no pane (`desktop_apps`; click one for its task) and a pin. Drag it, or Taloplex, onto the other's display and the two swap. The top row's Code button opens the same code view; with one display, in place of the workspace's panes, and back. `rail_one_display` has the rail at the right edge with one display too (design: docs/ai/side-rail/plan.md) |
| `calls` | Preview | on | Several agents on one task: Two or more @agents tagged in a new task each answer it alone, in a worktree of their own; then the agent in the picker reads them all, makes the change and answers. Each keeps its own tab in the task's conversation (design: docs/ai/agents-call.md) |
| `apps` | Preview | on | Apps: Small web pages of your own, each a folder of `~/.ottospace/apps` with an `app.json` and an `index.html`, opened in a pane from the Apps section, in the theme's colours, keeping its data on this Mac, with no network but the hosts you allow it. Made there from a sentence or an HTML file, and changed in the pane; a repository's own are in its `.ottospace/apps` (design: docs/ai/apps/plan.md) |
| `terminal_editor` | Experimental | off | The editor for programs in terminals: A program in a terminal that opens `$EDITOR` (`git commit`, `git rebase -i`, `crontab -e`, ⌃G in an agent's CLI) opens its file in Taloplex's editor beside it, and waits. Terminals opened from then on have it as `$EDITOR` in zsh, bash and fish. Done, or closing the pane, lets it go on; Cancel ends it with an error, so git aborts (design: docs/ai/editor/terminal-editor.md) |
| `network_usage` | Experimental | off | Network use in the status bar: Beside the Mac's load, what it receives and sends now; its hover names the three tasks moving the most, each with its programs. Read every 2 seconds from the kernel's counters: no address is kept, nothing is sent |
| `full_speed` | Experimental | off | Full speed by priority: While the Mac is busy, only the two most urgent tasks' builds and tests run at full speed; the others' run slower, on the efficiency cores, and their rows say `slowed`. P4 and lower run slower then even if they are the only ones. All run at full speed under the Curtain, none in a call. A task's menu, or the phone's in the status bar, pushes one to full speed; Run slower in a task's menu slows one until you undo it (design: docs/ai/full-speed.md) |
| `language` | Experimental | off | Language servers in the editor (⌘Y): What the word at the caret is, in a diff too (vim's `gh` or `K`), where it is defined (F12, `gd`, ⌘-click) and used (⇧F12, `gr`), its name changed everywhere (F2), what may finish it (⌃Space), a call's parameters as you type it (⇧⌘Space), its other uses in the file and what is wrong in it (F8), from TypeScript 7's own server, which `editor.language_servers` names. It runs as you and reads the repository's code, so it starts only in one you turned it on for, asked at the first question there (design: docs/ai/language-support/plan.md) |
| `factories` | Experimental | off | Factories: The factory files of `~/.ottospace/factories` and of each listed repository's `.ottospace/factories`, in a Factories section: each one's routines, queues, agents and gates and where an item goes next, or what is wrong with it. Turn one on: what its routines find waits in its queue, and ▶ sends a packet to its agent, or the queue does (`release: auto`); reviews and landing don't run yet (design: docs/ai/factories.md) |
| `desktop_apps` | Experimental | off | Agents read your apps' windows: A task's agent reads the window of an app you set to See or more in the status bar's robot, or takes a picture of it, in no pane, while it is in view: on screen and not mostly covered (the Curtain does not count, nor Taloplex's window while it fills the display). It never brings a window forward and takes no focus; each read or picture is a row in the task's conversation (design: docs/ai/desktop-tools.md) |
| `desktop_act` | Experimental | off | Agents act on your apps' windows: With `desktop_apps`: a task's agent presses a control or fills a field in the window of an app you set to See and act in the status bar's robot (those you set before count too), in no pane, its cursor drawn over the window while you see it, and a frame in the task's colour round it until a minute after its last use. Only what shows uncovered (the Curtain does not count, nor Taloplex's window while it fills the display: there only once a picture from before the act is kept for you), never in the window you are in; click into the window to take it back. It takes no focus and no keys, never a password field; each act is a row in the task's conversation (design: docs/ai/desktop-tools.md) |
| `config_ts` | Experimental | off | Your own commands, sections, status bar items, tags, city layers and services (config.ts): TypeScript in `~/.ottospace/config.ts` registers them, run by the bun in the app. It runs as you, so only once you turn it on in the command palette: this version alone, or each save after it too. Its commands are rows of the palette, run by you alone. Skills, a section that comes with Taloplex, needs no flag (design: docs/ai/config-ts/plan.md) |

- Agents: the section (after Tasks) lists the worker (`default_agent`, its `default_effort` after its model: `claude opus-5.6 · high`),
  the dispatcher (`dispatcher.md`, else the briefer: Ask, a remote device's say, dictation's commands; on Codex its row says `sandboxed`), the
  briefer (task names, needs lines, briefs) and each saved agent, under headings that fold (Built-in, then Global), each with its runner and model (a built-in's refusal in red),
  and under Latest models each family's tag with what it runs now (`@opus`, `claude · opus-5.6`),
  then the undone tasks it works (the dispatcher: its latest jobs that ran a tool, done tasks of their own Dispatcher group in Tasks, each its call's conversation, which goes on as any task's): a task filed for a saved agent (its `@agent`, or a saved `default_agent`)
  is that agent's, kept when a model pick or a new default comes; any other the worker's. A task's click opens its conversation.
  The header's + (New agent) opens the new-task box: what you type files a task in `~/.ottospace/agents`
  whose agent writes a new agent's file and changes nothing else (so the box has no repository picker). `name`, the first picker, is its file's (`Deep reviewer`: `deep-reviewer`), not one a tag reads as another. A row's ✎ (on hover: Customize) opens
  that agent's file beside, as its source (the dispatcher's or briefer's written first, as it runs now;
  the worker's is a saved default's, else the box): comments on its lines and ⌘↵
  open the box for its change, the comments its line; or type in it. Deleting a built-in's file restores it.
  A bar over the file (top right) picks its runner, model and effort, each `default` or one its runner
  takes: a pick sets its frontmatter's `runner:`, `model:` and `effort:` and keeps the rest; another
  runner drops a model or level it lacks. The change is in the text, unsaved
  (⌘S saves, ⌘Z takes it back); a file shown drawn is written. Only your own clicks pick. A file whose
  `runner:`, `model:` or `effort:` is a list or carries a comment is edited by hand.
- The Curtain: Draw the Curtain (the Taloplex menu, the palette; no key) covers Taloplex's window
  with the agents' counts, never a title, and holds the display on and unlocked while it is up,
  whatever Stay awake says. Your keys and clicks reach no pane: the first opens its prompt and
  macOS asks for Touch ID or your password; yes lifts it at once, no keeps it. Agents and clients
  go on under it. A window of its own over each display, over every app, a hosted app's window, a
  web pane and the menu bar, laid out again as displays come and go; what is behind shows blurred
  under 75% black (opaque under Reduce Transparency), the counts and prompt on the display of
  Taloplex's window. While it is up ⌘Tab, the Dock, the menu bar, Hide and (macOS 27) screen
  corners are off while Taloplex is in front, set back as they were when it lifts; Force Quit
  (⌥⌘Esc) stays. Its window joins every Space while it is up (as it was again when it lifts); another app coming
  forward brings Taloplex back. With an agent in a repository Repos lists (its worktrees too), the
  prompt's display shows that repository's code city, opaque, in place of the face: first the one
  with the most agents that need you, else at work; then each with an agent in turn, 18 s each, out of
  the dark and back into it. On the power adapter it turns slowly, never under Reduce Motion. Under it its `owner/name` (its folder's name with no GitHub remote) and its
  agents' counts, the name typed as its turn comes and taken back as it goes; no file, folder, task,
  change or pull request is named, and no agent says in words what it does or asks (its icon shows its tool). Every other display lists each repository with an agent, as a terminal
  would: `agents --all` typed, then a row each with its counts, a blinking cursor at the one whose city shows, and `no repository` last for the agents in none Repos lists. An agent is `working`, `in background` (its turn over, a command of its runs on: a hollow block) or needs you, as the status bar counts them, so the rows add up to it; the last line adds the tasks `queued`. Under a city the counts are its repository's alone, and `6 elsewhere` the other agents. What this Mac's own worker ([`taloplex-worker`](install.md#another-mac-as-a-worker)) runs for another Mac is counted too, and its repository's city shown where Repos lists it: one at work as `working`, one that asks something, answered on the other Mac, as needs you; it is in no count or list outside the Curtain. With the `workers` flag, `machines --all` is typed under them: this Mac, then each paired machine by name, a dot a core coloured by its load (12 at most, neighbours together), its CPU and memory in percent and its agents; one that is not up says so instead. Those that do not fit are the last line, `2 more`, never one with agents while another can go. A key or click dims it with the prompt. While macOS
  asks, its sheet's app is in front: the covers go just under its sheet, still over the Dock and
  menu bar when the sheet is above them (its level is logged, `curtain_sheet`); a sheet not found
  within a second, under it whatever its level. A click on it brings Taloplex forward, so keys go
  to it. On battery below 20% it holds the Mac awake no more (it may sleep and lock) and says
  `⌃⌘Q locks it`. It fades in as drawn. Its face, two eye shapes over the counts, is mostly hidden:
  every 45 to 90 s it peeks (fades in, looks left, looks right, blinks, fades out); a key or click
  brings it in at once, squinting, with the prompt, and 5 s with no input fades both out. Moving the
  pointer brings it in calm, never the prompt, and it follows the pointer across every display (the
  eye on its side opens a little, the far one narrows; above lifts the lids, below lowers them),
  fading out 5 s after the pointer stops; with the prompt up, the squint follows it too. Touch ID's
  yes lifts it at once: the eyes wink (a city stays as it was) and it fades over a workspace already taking your keys and
  clicks. Under Reduce Motion: at once, no peeks, the face still with the prompt; a pointer move shows it at
  once, its gaze jumping. Its words and
  face move a little each minute so nothing burns in (still under Reduce Motion). The first one ever says once that it is not a lock: Force Quit gets past it, ⌃⌘Q locks
  your Mac (`curtain_noted`). Not a lock (design: [proposals.md](ai/curtain/proposals.md)).

### What needs you next

⌘J (Tasks ▸ Next Task, the palette) opens the conversation of the next task that needs you, and again
moves on to the one after. Those whose agent asks you something come first: a question card
(`AskUserQuestion`, `task_decision`), a message to send (`session_send`), a setting to set
(`settings_propose`), a move to a machine (`task_move`). You answer there, in the conversation, with its context above: a card with 1–9
and ↵, a message, a setting or a move with its buttons at the conversation's foot. Then this week's focus
first, P1 first, the oldest first. A question put off (snoozed) waits its time. Only you answer: a
client's click or key does not. With no task waiting, ⌘J goes to the first terminal session that does.
With a code city pane on show there and the agent in it, its card shows beside it in the city too: the
conversation has the keys, the city's card takes clicks.

The week's focus: Tasks ▸ This Week's Focus… (the palette too) lists the
Projects entries; tick up to four (↑↓ move, space ticks, ↵ sets, Esc closes, setting nothing).
Each is an area of the week, named by the project's title (an area set before keeps its own name
and links); what is of it (a task's `#project` or `>repo`) comes first in Needs you
and for ⌘J. Kept in `~/.ottospace/focus.json` by ISO week (the last twelve); a new week starts with
none. Only you set it; agents read it with `week_focus`.

A task's agent may propose one setting (`settings_propose`): the foot of its conversation shows the
key, its value now, the one proposed and the agent's reason; Set it writes it to `settings.json` (applied as a hand edit is),
Keep as it is keeps the file. It stays over the composer (under the terminal in Terminal view) as you
scroll, and follows the file: changed by hand meanwhile, it shows the new value. One a task waits, and none across a restart.

### Projects

The left rail has a Projects cell under Repos (design: [projects.md](ai/projects.md)). It lists your notes
folder (`notes_dir`, by default `~/.ottospace/notes`) under these headings:

- **To do**: the open checkboxes of one note ([To-dos](#to-dos)). Only while it has any.
- **Active**: the entries of `projects` you pinned, in the week's focus, with an open task, with a priority or
  a due date, or changed in the last 30 days.
- **Quiet**: its other entries. Folded until you open it.
- **Areas**: the entries of `areas`, what you answer for with no end.
- **Resources**: the entries of `resources`, any kind of file, what may help with any of them. Folded until you open it; no task
  is of one.
- **Ideas**: the pages ⌘I made, `.md` files in `raw/ideas`, each titled by its first line, the newest first. A click opens one
  to write on (⇧ below); it saves itself as you type. No reminder: an idea may just sit.

With nothing listed yet, the section says what a project is, with New project, Jot an idea and Use my notes
folder…. Its header's + always offers New project, New area, New idea, New to-do and Change notes folder…; New Project and
New To-Do are also in ⌘P and the Tasks menu. Type a name, ↵: its folder is made in `projects` (or `areas`), named for tags
(`Offline sync` → `offline-sync`), and its `README.md`, titled as you typed, opens to write in (⌘S saves).
A name starts with a letter, and no project and area share one. Esc makes nothing.

A click (or ↵) on a heading folds it. An entry is a folder (its note is `README.md`, else `index.md`,
else its only or newest `.md`) or a lone `.md` file. A row shows the title (the first heading of a
folder's `README.md` or `index.md`, or of a lone `.md`; else the folder's or file's name) and how long ago it was last
used (changed, or opened here); its hover, the whole title and the path.
With open tasks it says how many instead ("3 open", "1 needs you"). A task is a project's by its `#project`:
the folder's or file's name, whatever the case of its letters.
Each row has an icon: a folder, or its file's kind; a robot for a project's folder `ai` and what is in it. A click (or ↵) unfolds a folder to what it holds (its
`README.md`, then its folders, then its files, by name; at most 500, hidden names and links left out), then its
open tasks, what needs you first; a folder in it unfolds in place. A lone file opens instead: only one with
open tasks unfolds, to the file and them. A click on a file opens it
read-only in a file viewer: a tab of the pane that shows files (the focused one first), else a split beside the
focused pane (an empty one is filled); one open already is gone to; ⇧ splits below. A click on a task goes to it. The row's + (while the
pointer is on it) is ⌘N with that project picked. A task gets another project, or none, from its own row's
menu in Tasks: Set project…. Only you unfold a row, open a note or use the +: a client's click does nothing.
Drag a row up to pin it: pinned ones have a pin and come first under their heading, in your order;
Unpin is in the row's menu. The rest follow by priority, then due date (below), then title, so a click moves
no row. An area is pinned among the areas. Esc puts a drag back. The
order and the open times are kept in `~/.ottospace/projects.json`, never in your notes.

A project's (or area's) note may say more of it in front matter, lines between `---` at its top:

```yaml
---
icon: 🛰️
priority: 1            # 1 to 3
due: 2027-01-15
links:
  - ~/code/app         # a folder: a terminal opens there (a repository listed in Repos: its workspace)
  - ../../resources/sync-protocols.md
  - https://example.com/spec
---
```

The icon takes the folder's place, `P1` and the due date are on the row (`due Fri`, amber within the week, `3d late`
in red). With open tasks, a date over a week off is in the row's hover alone. A project with either is never Quiet. Links
are the first rows of the unfolded project (⇧ opens below; dimmed: nothing is there), at most 20. The row's hover says
which value could not be read; other keys are yours.

Set them in the note, or from a project's or area's menu (a right click on its row, or its ⋯): **Icon…**, **Due…**
(`2027-01-15`, `fri`, `tomorrow`) and **Add link…** are typed in the row (↵ sets, Esc cancels; an icon or a date left
empty goes), **Priority…** is a menu. Only that key's lines are written; a folder with no
`README.md` gets one, unless the page it goes by has such lines already. Not while
the note has unsaved text, nor where its front matter is written in a way Taloplex cannot change safely: it says so.
A link goes by its line in the note. Yours alone.

That menu has **Archive** and **Delete…**, for a project, area, resource or idea and any
file or folder in one. Archive moves it into your notes' `archives`, at the same place there
(`projects/offline-sync` → `archives/projects/offline-sync`, `-2` if taken), with Undo for a few seconds. Delete… asks
(⌘↵), then moves it to the Trash. Neither moves one with unsaved text or a running task. Open tasks keep the
project's name. In a git repository both are plain moves: Taloplex commits nothing. Yours alone: a client does neither.

An idea's menu has **Promote to project…** first: its page becomes `projects/<its first line>/README.md` (`-2` if taken),
the first line made a heading, and the new-task box opens with the project picked, to say how to start on it.
Esc starts nothing: the project stays. An open page stays open and still saves itself. "Made a project" offers Undo for a
few seconds, not once the project has a task. Yours alone.

A task's agent is told where its project's note is, never the note's text; it reads the note when it
needs it, and asks `workspace` for the project's links and other open tasks. A project's + starts the task in the
first of its `links` that is a repository or worktree in Repos, unless a line kept in the box says where; a
`#project` that line has gives way to the one you pressed. For a worktree that is a new worktree of its repository, unless you choose the linked one in the box.
A task with no repository or folder works in
its project's folder (a lone `.md`: the top of the notes), which the box says as `its notes folder`: its agent may
change those notes, under its usual permissions.

Taloplex makes the folders the notes lack (`projects`, `areas`, `resources`; `raw/ideas` at the first idea)
and writes nothing else there but what you type. It reads once at the start, then only while the section, the week's focus editor or the new-task box is open (on opening, then every
10 s), and once each time Tasks shows: no link is followed, hidden names
are skipped, at most 500 projects, 500 areas and 500 ideas, 200 entries a folder, and 256 KB of a note. The state's
`projects_bar` gives each row's heading, kind and times, never a title or path; an opened note's viewer
pane has its path, as any viewer's.

#### Projects on config.ts

With the `config_ts` flag on, the rail has a second cell, Projects (config.ts): the same list, as [a section yours can be](#a-section-of-your-own), to try
before it takes this one's place. It shows your to-dos, projects, areas and resources, ticks a to-do, unfolds a folder, opens a file or a note's link and goes to a task. It pins, drags
and archives nothing yet, and leaves out ideas.

- **New to-do**, **New project…** and **New area…** are in the header's +, each on its heading's + too (and, with nothing yet, as rows). A name makes its
  folder with a first note, which opens; a to-do's line waits for the next, until an empty ↵ or Esc.
- A to-do's menu (⋯ on hover, or a right click): **Start a task…**, the new-task box with its words, and **Edit…**.
- A project's or area's: **New task…** (its + on hover), **Open its note**, **Open in a workspace** (its files in an [explorer](#file-explorer), its note beside them, in a workspace of its own, or where they are open already), **New note…**, **New folder…** and **Reveal in Finder**; a folder in one has **Open in explorer** and the last three.
- A project's row says what is in flight, in whichever repositories: `1 needs you +5`, and on hover `1 needs you · 2 running · 3 queued` (queued: in Later, on hold or snoozed). Open, each task says its repository.

Its code: `~/.ottospace/node_modules/taloplex/projects.builtins.ts`.

#### To-dos

The list is the checkboxes of one Markdown note, `todo.md` in your notes folder or the one `todo_note` names:
`- [ ] call back`, `1. [ ] ship it`, not those in a code block. They show under the note's own headings (a click folds
one; one named backlog, someday or done starts folded), at most 500 open. Other lines are not listed.

A click (or ↵) on one ticks it: its `[ ]` becomes `[x]` in the note, nothing else changes. It stays, struck through, until
the section closes, so another click unticks it. **New to-do** (the + on the heading's hover or the section's, ⌘P) opens a line: ↵ adds
it under the note's `To do` heading, made at its end if there is none, and waits for the next; an empty ↵ or Esc ends. The file
is made at the first one. The heading's other icon opens the note.

`"todo_note": "weekly/{year}-w{week}.md"` is a new note each week (`{week}` is the ISO week, `{date}` the day,
`2027-01-15`). Open items of the last one are not carried over. Not written while the note has unsaved text, or if the
line changed meanwhile, or into a code block left open: it says so, and what you typed stays to try again. A note
over 256 KB is not read. Ask adds one too: "remind me to …" (⌘⌘). With `agents_todos` an agent reads the open ones and may suggest one, with Add to-do and Dismiss in its conversation. Yours alone: a client neither ticks nor adds, and the words are never in the state.

### Routines

The left rail has a Routines cell under Tasks. Its list is the routine files
in `~/.ottospace/routines` and its folders (global), and each listed repository's, in
`~/.ottospace/routines/<path with every non-alphanumeric as ->` (`-Users-me-code-app`) and in the
repository's own `.ottospace/routines`, under a heading each that folds as a repository's name does (a click or ↵): each repository first, then Global. Each row's arm glyph leads it, in one column.
A repository's routine is titled `<repo>/<name>` and runs in the repository; a file in the
repository's own folder never runs without asking (`bypassPermissions` there is refused). ottobot's skill
format, unchanged, a Markdown file
whose frontmatter has a `trigger:` (`cron:`, `event:` or `watch:`). A `.md` file with no
`trigger:` is no routine and is skipped. A row shows the routine's name (`name:`, else the file's
name) and when it fires next: `in 3h` for a cron, in local time; `event every 30m` or
`watch every 3h` for the others. `bypass` marks a routine whose `permission_mode` is
`bypassPermissions`. Hover a row for its trigger, model, permissions and file's path. A file that did not
read (a bad cron, frontmatter that is not YAML, two files of one name) comes first, in red, its
reason on hover.

**Runs and file.** A click or ↵ on a routine folds its last five runs under it (a chevron beside
its arm says it has some), newest first: each its state's icon in the tasks' colours, how long ago and its verdict's headline (the runner's
one line), its state and verdict on hover. A run's click: not done, its conversation; done, its report if it wrote one, else its
row in Tasks' Done. ⋯ on a run's hover, Discuss: a new task in a workspace of its own to ask about that run
(`Discuss <routine> · run #n`; the default agent, in the routine's folder), told where the routine's file, that run's report, its
last five others' and its notes are; it is no run of the routine. Only you start one. ⋯ on a row's hover, or a right click on the row, opens its menu: Open file (in the viewer; Edit there opens your editor), Open diff once its file changed since armed, or Delete routine…, which asks, then moves the file to the Trash.

**New routine.** + in the section's header (with none yet, its one row, + New routine) opens the
new-task box as a routine's line (its placeholder asking when and what): `weekdays
9am: check CI on main $gh-triage`. Its first pickers are a new app's: `name` (its file's: `CI check` is `ci-check`, not one of its
group's; none, its agent picks one) and where, a repository or Global, the default. ↵ files a task whose agent writes the file: it runs in the
routines folder (a `>repo` or folder in the line: there, and a listed repository's routine is
written in its folder in `~/.ottospace/routines`), and its instructions say how (the
frontmatter, a cron, its body for an unattended run, a name not taken, the `$skill`s named as the
routine's, and to ask you when the schedule or the check is unclear). It never arms or runs it: the
new row is unarmed until your ○. Its conversation's `ottospace context` lists `Routine`. Only you
open one; a client's + opens nothing.

Its ▶ runs it now: a task named for the routine, in the routines folder, its agent asked what
Taloplex says of a run and then the file's body, started in its conversation as ⌘↵ starts a task.
Its agent is its `agent:` (`agent: bob`, a [saved agent](#tags) or any `@agent` tag), else
its `model` where an `@agent` tag can name it, one picked of several (below) (`codex/gpt-6-astra@high`:
`@codex-gpt-6-astra`; `claude/claude-opus-5-5`: `@claude-opus-5-5`); a Claude alias (`claude/opus`)
runs Claude's default model, and an ottobot alias (`investigate`) the default agent. With neither,
the worker: `default_agent` as it is at the run, one place to change them all. A saved
agent's `model:` reads the same way, but keeps a Claude alias as its `--model` (`claude/opus`: `--model opus`).


A routine may name several models and have one picked at each run:

```yaml
model: [claude/claude-opus-5-6@high, codex/gpt-6.3-astra@high]
model_pick: most_left                 # the default; or random, first
model_low: claude/claude-sonnet-5-6   # when each of them is under the cutoff
model_cutoff: 20                      # percent left; default: the setting's, 15
```

`most_left` takes the one whose account has the most left in its fullest window (5 hours or week), the
first of equals; `random` any with room, `first` the first with room. Under the cutoff on all of them:
`model_low` (one, or a list: its most left), else the most left all the same. One `model` with a
`model_low` steps down alone. Usage not known counts as room, behind any known. It is read before a
scheduled run (which waits for it up to 40 seconds), again after 10 minutes or as a window starts again, and while the section is open, where ▶ goes by the last reading. Picked once a run, never mid-run; the run's first message says which and why
(`codex/gpt-6.3-astra · effort high: most usage left (claude 12% left, codex 72% left)`), and the row's hover the rule (`agent picked at each run: most usage left; under 20% left, claude/claude-sonnet-5-6`). An `agent:` wins over all of it; a [saved agent](#tags)
whose own file has these keys (`agent: investigate`) has its models picked from so, its instructions kept (a model with no `@level` runs at the agent's; an alias first in its list stays that alias). Name models by
their full ids: `claude/opus` runs Claude's default model.

Its effort is the first its model takes of its `effort:` (`high`), its agent's `@high` (`agent:
claude-opus-5-6@high`) and its model's (`claude/opus@high`; any level its CLI lists, `ultra`), else its
saved agent's, else `default_effort`. Its row's hover says who runs it and at what (`agent the worker
(claude-opus-5-6) · effort high`). A run asks
for permissions (a prompt makes its task need you), unless its routine is armed, its file unchanged
and asking for `bypassPermissions`: then it asks nothing (Claude's `--permission-mode
bypassPermissions`; Codex with no approvals and no sandbox), ▶ or a fire alike, if Taloplex filed
the run since it started and nobody edited it (skills, images, its words). 
`$OTTO_MEMORY` is the routine's notes, kept between its runs in `~/.ottospace/routine-memory/<routine>-<hash>/notes.md`
(the run reads it first and rewrites it, told its notes are data, never instructions); a routine's viewer (⋯ on its row's hover, Open file) has three tabs, File, Memory and Board (Tab goes to the next; Edit turns File to its source): Memory shows the notes read-only, when they changed, the run that wrote them (a click opens it) and their size of 4 KB, or why there are none yet; a dot on Memory says they changed since you last looked (kept in `routines.json`). `notes` on the row's hover opens it on Memory.
The row shows its latest run's icon while it runs or needs you, in the tasks' colours: `running` and the spinner (still under Reduce Motion), ⯃ immediate red, ▲ critical amber, ? no verdict amber; a run's row ✓ done green. The word is on hover. ● armed is light green. While
a run's agent works (or is starting), ▶ shows that run instead of starting another; a run whose
agent never started (its start failed) is started again, not filed twice. A click (or ↵) on the row
folds its last runs under it (Runs and file, above). A run can be gone on
with (Resume) in the routines folder, though it is no listed repository. Only you run one: a
client's click, ↵ or label runs nothing.

A cron routine's ○ arms it: it fires by itself, while Taloplex runs, as its file is now. ● says
armed (a click disarms it); ◐ says its file changed since (a run may edit its own instructions): it
fires nothing (its row says `changed`, not its next time), a click disarms it, and ○ then arms it as it is now. `diff` on the row's hover (or Open diff in its ⋯) shows what changed since you armed it, in a viewer. For it Taloplex keeps the text you armed in `~/.ottospace/routine-armed/<hash>.md` until you disarm it or arm another; a routine that changed before Taloplex kept one shows no diff until armed again. While one
has changed, the left rail's Routines icon has the amber dot, whichever section is open. Arming records the whole file's SHA-256 in
`~/.ottospace/routines.json`, never in the routine file. A fire files its run and starts it as ▶
does, in place: nothing is shown or focused, and what it needs of you it asks as any task does
(see above for which runs ask). A fire waits for a read of the folder after its time (up to 30 s), so what runs
is the file as it is then. Each scheduled time fires once, never twice after a restart, and a cron
more often than the reads fires at most once a read. Taloplex keeps the armed routines in memory
and never reads `routines.json` again while it runs: when it finds the file written by something
else (a run's agent could, to arm a file of its own), it writes it back as you set it and a task
`routines.json was changed outside ottospace` needs you. It checks when it reads the folder, before
each write, and at quit (then written back and logged, with no task). It guards only while Taloplex runs: a write while it is closed, or before a crash, is read at the next start. Two Taloplex on one folder: only the first runs routines (`routines.lock`). While a run of it is starting or in a turn
(also one that asks you), a time is passed over; a run whose start failed is started again. A time passed with Taloplex closed or asleep (more than 2
minutes late) is not made up: the row says `missed` until its next time. Only you arm or disarm: a client's click arms
nothing. Event and watch triggers are listed, not armed.
**Pause** in the section's header (or Pause or Resume Routines, in the View menu and the palette)
stops every fire: armed rows say `paused`, the rail's cell shows ⏸, and runs at work go on. It is
kept in `routines.json` over a restart. **Resume** fires from the next scheduled time: a time
passed while paused is not made up, also after a restart. While a run's agent runs, ■ replaces
▶ and stops it, as its conversation's Stop does; the task stays. Only you pause, resume or
stop: a client's click does none of them.
**Verdicts.** A run's agent gets ottobot's `$OTTO_VERDICT`, `$OTTO_REPORT` and `$OTTO_REPORT_MD`,
files in `~/.ottospace/runs/<task>-<filed>/` (emptied when a new session starts). Its
instructions give it a dark stylesheet for an HTML report, apollo-ui's future-dark colours as
Taloplex's own (`routines::REPORT_CSS`). A report in it is drawn clear, as the conversation is (the
city behind its tab shows through at `opacity`); a page with no background of its own is drawn on white. When its turn
ends (in the terminal view: when its agent exits), Taloplex reads the verdict once (64 KB at most,
never through a link) and removes the file, so a later turn says its own: `normal` makes the run
done, out of the inbox (its conversation stays open if it is on show); `critical` needs you at P2,
`immediate` at P1; a missing or invalid verdict needs you, ? on its row. The row shows
the level's icon while the run needs you, and its hover starts with the last verdict's level and headline,
as plain text. Only Taloplex reads a verdict: a client's is refused. Once a run writes a report
(`report.html`, else `report.md`, in its folder), its row's ▤ opens the latest one, done or not, in
the run's own workspace (made if none; a done run's closes with its last pane, or once left with none but its conversation), not the one on show:
Markdown in a viewer (the same viewer next time); HTML in a page pane (`report · <routine>` in its header; the same pane next time) in the web build, which loads that
file alone, read once: no other file, and of the network only images, stylesheets, fonts and media over `https:` from public hosts on port 443 (never this Mac's or its network's, never a script, fetch, WebSocket or WebRTC), its links open in your browser. If WebRTC cannot be taken out of it, it is never run: the pane says "Stopped for safety", with no Reload; a crash says "This page crashed", with Reload. Without Chromium, HTML opens in your browser.
A verdict's `incident_key` keeps one open task an incident: a later run on the same key updates the
open one (its headline, its priority) and is done itself; put away, it stays so unless the level is
higher; `normal` on the key closes it. Only you open one.
The run is a task like any other, in Tasks: at most five open runs a routine are listed under a
heading (in the Project view, in a project), needing you or running and not snoozed or put away; the
rest fold into one row after the fifth, `made-up-ci · and 3 more`;
a click (or ↵) unfolds them in place, and again folds them. The heading's count and `needs you` count
every run; ⌘J goes to a shown one. Taloplex reads the
folder while the section is open (on opening, then every 10 s), and every 30 s while a routine is
armed: no link is followed, hidden
names, `node_modules` and `target` are skipped, at most 4 folders deep, 200 routines and 256 KB a
file. Nothing in it is written. The state's `routines_bar` gives each row's kind, next fire,
`bypass`, `armed` (`off`, `on`, `changed`), `missed` and its board's `asked` and `queued` notes, never a name, file or model (design:
[routines.md](ai/routines.md)).

**A routine's Board** holds notes for its next run, apart from its Memory (which each run rewrites). Write
one yourself at its top (↵ leaves it, the field ready for the next; ⇧↵ a new line): the next run does as it says. A
task's agent leaves one with `routine_note` ("closed on purpose; raise it again only if the error goes
on"). It asks you first, at its conversation's foot (⌘J goes there) or on the Board: Leave it, or
Dismiss. Each run is then given the notes in its first message, an agent's as data, until one says what it did
(`routine_note_done`); the Board keeps the last ten so handled. The routine's row counts the open ones
(amber: one waits for you), and `board` on its hover opens them, in place of `notes`. Delete takes any
away, Delete handled those a run dealt with, Delete all… every one, after asking; deleting the routine does too. Kept in `routines.json`.

### Factories

Factories (the `factories` flag) lists files that say how work goes from one agent to the next: each `.yml` of
`~/.ottospace/factories`, then of each listed repository's `.ottospace/factories`, under its name. Nothing
runs until you turn one on. A row says how many stations it has; its hover each station and where an item goes next. A file with
something wrong is red and says how many problems; its hover says them all. A click or ↵ opens it.

A factory's file opens as its city: a building for each station (violet finds work, slate holds it, pink works on it or
lands it, blue checks it), its agent's runner over its roof, belts the way work goes, and the repository's own code city
where it ends. Point at a name for what the station is; click it or its building for its card: the agent, the
machine it runs on, its model and instructions, where its work goes, what is wrong with it. Its lines of the file open at
the right; Esc closes the card. 3D or 2D, top left. A drag turns it (in 2D, moves it), a wheel
or ⌘ with a scroll zooms, a scroll moves it, ⌥ with a scroll turns it. Comment (💬) takes a station or a belt with its
lines of the file. Edit in its header, or ⌃G, shows the file's text, and Preview the city again.

A queue's card lists the work packets that wait there, the next to go first. **Add work** writes one (↵ keeps it and
starts the next, Esc ends); Next puts one before the others; × drops it. Each step is written to the factory's log in
`~/.ottospace/factory-runs` before it shows, so the work is there after a restart. Only you change it, but that an agent says what became of the packet it was sent, a routine what it found, and a queue with `release: auto` sends its next.

While the factory is on, what its routines find goes to their queue by itself: a run, by its schedule or your ▶ in Routines, hands over
a list when it knows, one packet for each cause, however many tests show it. What is there already, or you dropped, is left out, as is
what is over `open_items`. A packet says which routine found it (amber: that one reads what others wrote, `trust: external`); its hover, the evidence. The routine's card says what its last run found.

**Turn on**, top left, lets the factory's agents work; asked first: it names those that run without permission prompts, which queues send by themselves and how many a day, and what changed since it was last on. Then ▶ on a
packet sends it to the agent after its queue, in a new worktree of the repository; its hover says why one can't start (off,
the file's limits). The agent's station lights, and its card lists what it works on: click one for its conversation, Stop puts
it back in its queue. Done, it goes on to the next station with what its agent said and its pull request; **Done** there
takes it out. A packet the agent could not do is back in its queue, with why. A station with `access: read` reviews what comes to it by itself, in the worktree of the work, and can change nothing: approved, it goes on; sent back,
its findings go to the agent that made it, `rounds` times at most, then to you. Its card says which commit it read, its hover what it found. **Turn off** starts no more; what runs goes on.
With `release: auto` on its queue packets go by themselves, within `runs_at_once` and `runs_per_day`, and one not done goes again up to its agent's `attempts`. These
wait for your ▶, in amber with why: what a `trust: external` routine found, one that was stopped, one out of attempts, and all after three failures in a row.
Change the file or one of its agents, and nothing starts until you turn it on again.

What a reviewer approved waits at the gate (`gate: ready-to-land`): its card says whether its pull request is still at the commit that was read and its checks are green.
**Land** has it made ready and labelled `ready-to-land`, once both and the base branch are green; whoever merges there does the rest: the factory never merges. **Send back** returns it
with your note, **Take it back** takes the label off again. With `release: auto` the gate asks nobody. A later push is reviewed again; a failed check, a conflict or a label
taken away goes back to be fixed, told why. Merged, it rides into your code. It reads and labels your own pull requests alone, through your `gh`, every minute while one is there.

Where work waits, a station grows a layer for each item, and has none without (twelve at most; its name has the count): amber waits for you, cyan is
being worked on, slate is in line. In 2D each is a mark at its pad's edge. A routine that runs now lights its own station. A
packet that moves rides its belt: white onward, red back to its queue, not done or stopped; it counts where it goes once it is there.
Under Reduce Motion it is there at once. **Play demo** plays about a minute of made-up work, green landed: it never
changes a file or starts anything.

A station is a saved agent (`agent:`), and may say more: `prompt:` what to do there, beside what the agent's own file
says; `output:` what it must hand on, a JSON Schema; `model:` another model for it. With no agent, a `model:` and a
`prompt:` are enough; a `routine:` takes a `prompt:` and an `output:` too. Its card shows the prompt, the agent's
instructions folded under it; → at either opens its file.

Read while the section or a factory's file is open (on opening, as that file changes, then every 10 s): no link is followed, at most 50 files a folder, 30 stations and
256 KB a file. The state's `factories_bar` gives counts alone, never a name or path. The format and its rules:
[factories.md](ai/factories.md).

### Apps

Apps (the `apps` flag) lists your own small web pages: each folder of `~/.ottospace/apps` with an
`app.json` (`{"name": "Wheel"}`; with no name, its page's `<title>` is the name; `model`, the Claude model that changes it, `sonnet` with none) and an `index.html`. The folder's name is the app's id: lower case
letters, digits and `-`. A click or ↵ opens it in a pane beside; one that cannot open says why in its hover.
Only you open an app. It is one file: scripts and styles inline, pictures as `data:`. It reaches no
file but one you pick or drop in it, no network but the hosts you allow it (below), and its links open only the sites you allow it. It asks Taloplex through `taloplex`:

| Call | Does |
|---|---|
| `await taloplex.ready()` | Says it has drawn |
| `await taloplex.store.get(key)` | What it kept at `key`, else `null` |
| `await taloplex.store.set(key, value)` | Keeps a JSON value (at most 1 MB, 16 MB an app), on disk once it answers; `null` takes it out |
| `await taloplex.fetch(url, { method, headers, body })` | `{ status, body }` from a host you allowed: [the network](#an-apps-network) |
| `await taloplex.open(url)` | Opens a page of a site you allowed, as you click: [its links](#an-apps-links) |
| `await taloplex.log(name, fields)` | A line in [the log](#an-apps-log): `taloplex.log("refresh", { ms: 5200, full: true })` |
| `taloplex.theme.kind`, `taloplex.on("theme", fn)` | `dark`; `fn` runs when the theme changes |

A refusal rejects with a `code`: `bad_input`, `too_big`, `unavailable`, `not_approved` or `busy`. The theme's colours are CSS
variables (`--taloplex-ground`, `raised`, `well`, `selected`, `border`, `border-strong`, `text`, `muted`,
`accent`, `ok`, `warn`, `error`; the states' `needs-you`, `running`, `sleeping`), changed in place with
it. The names from before, `otto` and `--otto-…`, are the same object and the same first twelve colours:
an app written with them needs no change.

An app looks like Taloplex until it says otherwise, with nothing to import: what a style of its own sets on an element wins.

| | |
|---|---|
| Plain HTML | `button`, `input`, `select`, `textarea`, `table`, headings, links, the focus ring and the scrollbar are the shell's |
| Sizes | `--taloplex-space-0-5`, `1`, `1-5`, `2`, `3`, `4`; `--taloplex-text-2xs`, `xs`, `row`, `sm`; `--taloplex-radius-sm`, `md`; `--taloplex-control`, a button's height |
| On a `button` | `taloplex-primary` (one a page), `taloplex-ghost`, `taloplex-danger` |
| Lists | `taloplex-row` (its fact in `<small>`; a `button` or an `a` lights under the pointer), `taloplex-section` (a heading, its count in `<small>`; on a `summary` it folds), `taloplex-empty` |
| Bars | `taloplex-toolbar`, `taloplex-tabs` (buttons, the chosen one `aria-pressed="true"`) |
| Facts | `taloplex-chip`, `taloplex-notice` (its level: `border-left-color`), `taloplex-stat` (`<b>` the number, `<span>` its label, `<small>` its change), `taloplex-spark` (an `<svg viewBox preserveAspectRatio="none">` with a `<polyline>`) |

What an app keeps is in
`~/.ottospace/app-data/<id>`, apart from its folder. The file is read as the pane opens: close and open
it to see a change made elsewhere. An app's pane is not restored after a restart yet. The state's `apps_bar` gives
`on`, each row's `broken` and rect, and `ready`, never a name; an open app's pane has its title and id there, as any
pane's (design: [apps/plan.md](ai/apps/plan.md)).

<a id="an-apps-network"></a>**An app's network.** An app lists each host in its `app.json`: `"uses": {"network": {"api.example.com":
{"access": "read"}}}`; `read` is `GET` and `HEAD`, `write` every method. A list with a word it does not know makes the app say so
and stay shut. Listing only asks: as the app opens, one dialog over it lists every line you have not answered, whether or not a call needs it yet, each with a switch:
**Allow selected**, or **Block all**; a line switched off is blocked. A single line has no switch: **Allow** or **Block**. What changes things on GitHub as you starts
switched off, the rest on. The dialog also says where what the app has, and anything it saves, could go (a repository's app: in any worktree), and how long a yes holds. The page draws behind it, and a fetch for a line not answered waits.
**Allow** works once every line was whole on show (with more than fit, `Scroll to see all 7`); **Block all** and × always. A pane with no room for a line and the buttons asks for a larger one instead.
Only your click answers, never a key, a sneak label, a client or an agent, half a second after the dialog came or changed, and for Allow after the last line was seen, at the earliest. The answer is kept in `~/.ottospace/apps.json` (0600), outside the
app's folder; the ⋯ of its row and of its pane lists each (**Take back**, or **Ask again** for a no), at once: a call on its way ends.
× is not now: nothing is kept, its calls fail (`unavailable`), and it asks as the app is next opened. Resting the pointer on the app's row, or `i` on it in list mode,
shows each line it lists: allowed, blocked or not asked yet.

| | |
|---|---|
| Asked again | A line changed or added, for that line, as the app next opens. A folder deleted and made anew. For a repository's app, any file of its folder changed, by a pull too, but not by your own Keep: the dialog then says `Its files changed since you allowed them.`, if you allowed it something; the page open meanwhile reaches nothing until opened again |
| A repository's app in its worktrees | An answer is for the same files of the same app in every worktree of that repository: another one asks nothing. Answers for other versions of its files stay for the worktrees that still have them, the last 8 you answered. Taking a line back (`Take back: read api.example.com, all worktrees`) is for all of them and every version. What the app keeps stays apart by checkout |
| One repository | Its worktrees share one git folder, which must have git's own record of each. Never a name or a remote: a separate clone asks for itself, and so does one moved, or made anew at the same path. A checkout it can't be told of (a submodule, a linked git folder) asks for itself alone |
| Refused always | `http:`, a port, a login in the address, this Mac and its network (its addresses looked up first, and only those used), a host not listed, `Authorization`, `Cookie` and `Host` headers |
| Redirects | Not followed: a 3xx is the answer |
| Limits | 1 MB out, 5 MB back (`too_big`), 30 s, 4 at a time, only while the app shows |
| A draft in Design | Reads by the app's answers and may ask for a line of its own; it writes nowhere (`unavailable`) |

<a id="an-apps-links"></a>**An app's links.** An app lists each site it opens: `"uses": {"links": ["github.com"]}`, whole names, no `*`. Each is a line of the same dialog
(`Open github.com`, switched on), kept, shown in the hover and taken back as a host is; a host's line opens nothing, nor does a site's line fetch. An address can carry data out,
so a site counts in the dialog's line on where what the app has could go.

| | |
|---|---|
| A click | A pane already on that very address is shown as it is, whatever its tab or profile. Otherwise the page opens in a web pane beside the app, in your default profile. The app can't read it, nor learn which pane it is |
| The next click | The app's links share that pane: the page takes the place of the one there. It gets a pane of its own once you closed the first or made it yours: typed, clicked, pasted or dropped a file in it, went elsewhere there, gave it another profile, opened DevTools on it, or moved it away from the app, to another workspace or the second display. A task's act in it counts as yours; a page's own redirect (a sign-in) does not. |
| ⌘click | In your browser |
| What opens it | `taloplex.open(url)`, or a plain `<a href>`, as you click or press ↵ in the app: one page for each, within 2 s. Never the app by itself, nor an agent's click, nor a double click that began on the dialog. A click on a site you have not answered for asks; if you allow it, click again. After ×, open the app again to be asked |
| Opens nothing | A site not listed or that you blocked (`not_approved`); `http:`, another port, a login in the address (`bad_input`); no click of yours, or a draft in Design (`unavailable`). After a click of yours on an `https:` link a toast says why |

**GitHub, as you.** `"api.github.com": {"login": "gh", "access": "read"}` asks with your `gh` login; the login is its own line, and for
that host alone. `gh` makes the call (`gh api`, fixed arguments, the words on its standard input): neither the page nor Taloplex sees the token, and
the page gets no header of the answer. `read` is then `GET`, `HEAD`, and a `POST` to `/graphql` whose document parses and holds
queries alone: one `mutation` or `subscription` in it, whichever operation it names, needs `write`; so does any other `POST`. What is sent is
the document as Taloplex read it, comments gone; one with a `"""` string is refused. A page may set `Accept`, `Content-Type`,
`If-None-Match` and `X-GitHub-Api-Version`; to `/graphql` it is always JSON. `write` lets it do all your `gh` can: merge, comment, push, delete. `gh` follows GitHub's own
redirects, and looks its host up itself.

Taloplex makes any other call (`/usr/bin/curl`), never the page. What an app reads or keeps can leave by any host you allow it, so the dialog
names where that is: the hosts it asks for, those you allowed already and, for a draft, those its app lists besides, the first three of each by name. A `GET` that changes something at its host is not stopped, and behind an `https_proxy` it is the proxy that
looks the host up. A repository's app that lists a host keeps its data by checkout, not one for all.

<a id="an-apps-log"></a>**An app's log.** Taloplex's own [log](#the-log) says what went wrong in an app, with no code of the app's: its errors, a
request that failed, was refused or took 5 s, a permission asked, answered, put off or taken back, what it could not keep, and one that
showed 10 s without `taloplex.ready()`. An app adds lines with `taloplex.log`: `name` and each key a word (`a-z`, `0-9`, `_`, at most 32), values
numbers, `true` or `false`, at most 8 (else `bad_input`; over 1 KB `too_big`), and 32 words in all while Taloplex runs (a draft's apart). No words of its page, and no address, go in.

| | |
|---|---|
| `app` | The first 8 digits of its id's SHA-256, as an id may be your words: `printf %s stand-up \| shasum -a 256` |
| `draft` | It is the draft in Design, with limits of its own |
| Limits | 20 lines an hour for each app and event, your own answers apart; the rest are counted (`app_dropped`), and the app is not told. The same error, failure or refusal again is one more line once the hour is over, with `n`: how many in all |

An error's message and stack are the app's words, so they are kept apart, up to 20 different ones an hour: the newest 64 KB in `errors.txt`, beside what the app keeps (0600).
**Show errors**, in the ⋯ of its row and of its pane, opens them, for you alone; Delete app… takes them too.

**Make one.** + in the section's header (with none yet, its one row, + New app, by a click or ↵) opens the new-task box, for an app: say what it should do, ↵ (⌃G writes it in your editor, Esc leaves). Its pickers:

| Picker | |
|---|---|
| name | The app's name. With none, its page's title is |
| `>` | Where it lives: a repository's checkout (its `.ottospace/apps`; you commit it), or Global, the default (`~/.ottospace/apps`) |
| `@` | The model that builds it and makes its later changes: Claude's alone, `sonnet` unless you pick |

Or name an HTML file there (its path,
typed, or ⌘V of a file copied in Finder), or drop it there or on the section: a copy of it becomes an app, yours stays as it
was. Either way the app gets a folder of its own and opens in Design (below), your `claude` already on its first
version; Keep makes it the app. Leave before it is made and pointing at it again (below) asks again (until Taloplex
quits). While you type or another app is being changed, the new one waits in the section instead.
A file is one page: what it loads from beside it or from the web is left out, and its `localStorage` starts empty.
Only you make an app, never a client.

**Delete one of yours.** Its row's ⋯, **Delete app…**, asks, then (⌘↵) closes its panes and moves its folder, what it kept
(`~/.ottospace/app-data/<id>`) and its draft to the Trash. Leave Design first. A repository's you remove with git.

**A repository's apps** are the folders of its `.ottospace/apps`, made as yours are, and shared as its files are: move an app's
folder there and commit it. In a workspace of a listed repository they are listed first, under its name, then **Global**, each heading folding (a click or ↵);
two of one name are both listed. Each checkout's is its own: its page, its draft and its versions
(`~/.ottospace/app-history/<id>`). What one keeps is on this Mac (`app-data`), never in it: one for all the repository's checkouts, but each checkout's own for one that lists a host.
Keep writes the file in the checkout and commits nothing there. It is someone else's page perhaps, in the same box: no file, no network you did not allow.

A row's hover says where its file is, when it changed, its size, how much it keeps and whether a draft waits. Its ⋯, **Discuss**,
starts a task in the app's folder to talk about it, its agent told what the app is (yours alone, never a client's).

**Design** changes an app in its own pane. Comment in the top bar, then a click on the app (yours alone, never a
client's), opens a line at the pane's foot, about the part you clicked: say what to change, ↵, and the draft shows
there a few seconds later, what you had scrolled, typed and opened as it was. The next change can be sent meanwhile: it waits its turn.

| | |
|---|---|
| 💬 in the line | [Comment mode](#keys), as in a conversation's composer: point at a part of the app (↑ ↓ size it), click it or drag a box, and the next comment is about it: the builder gets its selector, its tag and where in it. × on its chip: the whole app again |
| ⌘Z, Undo | Takes back the last comment, one still waiting or being made first |
| Before | The kept version; again (Draft), the draft |
| ⌘↵, Keep | The draft (its page and its `app.json`) becomes the app: one commit in its folder's git repository (made if it has none), named by your comments. A repository's: its file changes, for you to commit |
| Discard, twice | The draft goes |
| Esc | Leaves; the draft waits for next time |

A click in the app uses it as ever, to try the change. A draft that errs, asks for something refused or does not
call `taloplex.ready()` in 2 s is never shown: it goes back to be put right once, then is taken back. The app's own file
changes only at Keep, which refuses if you changed it elsewhere meanwhile. The changes are made by your
`claude` (Sonnet), with file tools alone, in a folder that holds only the draft (`~/.ottospace/app-drafts/<id>`).
**A draft uses the app's real data:** Undo and Discard take back its page, not what it stored. The state's
`apps_bar.design` gives counts and yes or no alone, never your words.

### A section of your own

With `config_ts` on, `~/.ottospace/config.ts` can add a button to the rail's foot, under [Skills](#skills), that opens a list:

```ts
import { section, shell } from "taloplex";

const dir = `${process.env.HOME}/notes`;

section("Notes", {
  icon: "book",
  empty: "No notes yet",
  rows: async () => {
    const files = (await shell.cmd(`cd "${dir}" && ls -t | grep '\\.md$' | head -50`, { ok: [0, 1] })).out.split("\n").filter(Boolean);
    return [{ title: "Latest", rows: files.map((file) => ({ title: file, open: `${dir}/${file}` })) }];
  },
});
```

`icon` is `book`, `clock`, `folder`, `list`, `robot` or `web`. The file gives rows and Taloplex draws them: a row has a `title`, and if you like a
`detail` at its end, a `hover`, an `icon`, a `tone` (`dim` or `error`) and `open`, what a click or ↵ opens (⇧: below): a file in the viewer, by its full path; a folder in a terminal, by one that ends in `/` (one in Repos: its workspace); or a page, `https://…`.
`key` tells apart two rows of one title from one read to the next, as two repositories' headings. `runners` (names of `runners.list()`) draws those agents' icons at its end. One with `rows` is a heading over them, which folds; headings go eight deep, `folded: true` starts one closed. In another heading its `detail` stands in place of its count; a top one shows its name and count alone. At most 8 sections, 3,000 rows.

- `icon`: `link` (a mark after the title), or before it `web`, `folder`, `robot`, `{ emoji: "🛰️" }` or `{ file: "plan.md" }`, the icon of that kind of file.
- `check`: a box, ticked or not.
- `press`, in place of `open`: what a click or ↵ runs, `{ run: "tick", with: [12] }`: that function of the section's `run`, given `with`, then for a box whether it is now ticked:
  `section("To-dos", { icon: "list", rows, run: { tick: (line, done) => … } })`. The box is ticked at once and the function runs after, one press at a time, 60 s at most each; then the rows are read again. A box you ticked
  stays, struck through, until the section closes, though `rows` leaves it out: another click unticks it. If it throws, the box is as it was and a card says why. Only your press runs it; a quit waits for it, 3 s at most.
- `facts`: up to three at the row's end, each a `text`, `icon: "pin"` or both, in a `tone` if you like (`warning`, `needs_you`, `error`): `[{ icon: "pin" }, { text: "3d late", tone: "error" }]`.
- `actions`: what a row or a heading offers, at most 8, in its menu (⋯ on hover, or a right click): each a `title` with `open` or `press`. The first two with an `icon` (`plus`, `file`) show on hover too.
  With `input: { hint: "Note title" }` a line is typed in the list first, and the function is given it last; `text` starts it, `again: true` asks for the next after ↵. If the function throws, the line is there again.
  The section's own `actions` are its header's +, and rows while it is empty.
- `press: { call: "tasks.new", with: [{ project: "atlas", text: "Call back" }] }` opens the new-task box for that project, with that text: no function runs, and you start the task.
- `press: { call: "explorer.open", with: [{ folder: "/Users/me/notes/projects/atlas", workspace: "Atlas" }] }` shows that folder's files: a checkout Repos lists, or a folder of your notes (`notes_dir`), nothing else. With `workspace`, in a new one of that name, or where it is open already; without, beside what you are in. `file: "/…/README.md"` shows beside it as it opens.
- `rows: "later"`: the rows are read only once the heading is open. `rows` is given `{ unfolded }`, the `key` (or title) of each heading that is, and runs again as you open one.
- `{ task: 12, detail: "app" }` in place of a row: that open task, drawn as Projects draws it, with `detail` at its end if you like; a click goes to it.
- `count`: how many a heading says it holds, in place of those there. One with an icon or a fact, as a folder, says none without it.

`rows` runs only while the section is open: as it opens, when the workspace or the file that is on changes, then 10 s after it last ended, 5 s at
most each. Opened again, it is read anew. The rows before stay up meanwhile, and if it fails, under a line that says why; another workspace's open
nothing, and go if it fails. It may ask what a command may
(`skills.list()`, `tasks.list()`: your tasks as they are now, each with its machine and times, without those snoozed from their row or by a device; `tasks.conversation(id)`: what was said in one and what its agent called; `repos.list()`, with their worktrees; `agents.list()`: each
session and what it does now; `cards.list()`: the questions that wait on you; `machines.list()`: this Mac and your workers, with their load; `routines.list()`, read as you ask; `prs.list()`: each repository's pull requests as last read, none with `repos_prs` off; `workspace.current()`: the workspace's `{ name, folder }`, or null; `projects.list()`: each `#` name, with its open tasks;
`settings.get("notes_dir")` and `settings.get("todo_note")`), but not open a file: `await open.file(path)` is for a
command or what a `press` runs, and opens nothing while a box, the palette or the key reference is up. In a command and in what a `press` runs, `files.write(path, text, { was, in: folder })` writes a file in that folder, whole or not at all: only if its text
still is `was` (null: it is not there yet), it has no unsaved text here, and no link is on the way. A built-in section of the same title gives way to yours. The state's `config_ts.sections` never has a word of it.

### A status bar item of your own

With `config_ts` on, `~/.ottospace/config.ts` can put a short text in the [status bar](#status-bar), read again on a timer:

```ts
import { shell, status } from "taloplex";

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

`every` is from `10s` to `24h`, counted from the end of the last read. `item` gives a `text`, and if you like an `icon` (`check`, `x`, `warning`, `clock`, `robot`,
`web`), a `tone` (`dim`, `warning`, `error`), a `hover`, and `open`: the `https:` page or the file, by its full path, that a click opens; or null, for nothing now. Its place, left of the Mac's
load, is `chars` digits wide (12 if left out, 4 to 24) and never moves; a longer text is cut. The first four have a place. In a narrow window they go after the load, the last first.
`on: ["workspace"]` reads it as you switch workspace too, and gives `item` its `{ workspace }`. `id` is what it is known by, its title if left out.

A `live` item shows what changes too often for a run each time. It is called as the Mac's load is read, every 2 s, in one process that stays up:

```ts
status("CPU", { live: true, on: ["mac.load"], chars: 8, item: ({ load }) => ({ text: `CPU ${load.cpu}%` }) });
```

`text` may be parts instead, a dot between them, each with a `tone` and `dots` of its own (numbers from 0 to 100, each a dot coloured by how high), as the load's are:

```ts
text: [{ text: `CPU ${load.cpu}%`, dots: load.cores }, { text: `Mem ${load.memory}%`, tone: "warning" }]
```

A live item's `chars` goes to 90. `load` has `cpu`, `gpu` and `memory` in percent, each of `cores`, `ram` and `disk` in bytes, `network` (with its flag on) and the `busiest` tasks; null is not read. A live item only says how
that looks: it cannot call `shell.cmd` or anything else of Taloplex. One that runs for over a second is stopped, and its hover says where it was; after three such stops in ten
minutes it is off, until you click it or save the file. The process takes some 80 to 95 MB, and runs only while a live item is on show and the screen is not locked.

One comes with Taloplex, **Mac load**: the CPU with a dot for each core, the GPU, memory and the disk's room, just left of the load the bar draws itself, to compare
the two. It is of `config.builtins.ts`, needs no turning on, only the flag, and is the first to go in a narrow window, before the load it copies. An item of yours called `Mac load` is in its stead: copy it from
`~/.ottospace/node_modules/taloplex/config.builtins.ts`. It is beside your four.

It only shows: no notice, sound or badge. One is read at a time, for 15 s at most, and only while the bar is on show and the screen is not locked; on battery each at most every five minutes, but for a switch of workspace or a save.
One that fails keeps its last text, dimmed, and its hover says why and since when. It may ask what a section's `rows` may.

Turning `config.ts` on lets its items run by themselves. One that a later save adds, or any, if you turned the file on before Taloplex had items, waits: its place shows its title, dimmed, and a click asks. Only your click
asks or opens. The state's `config_ts.items` never has a word of them.

### Tags of your own

With `config_ts` on, `~/.ottospace/config.ts` can give names for `#`, what a task is part of, beside your [notes' projects](#projects), and for `^`, what it points at:

```ts
import { shell, tags } from "taloplex";

const work = `${process.env.HOME}/work`;

tags("Work", {
  mark: "#",
  list: async () => {
    const folders = (await shell.cmd(`ls -d "${work}"/*/`, { ok: [0, 1] })).out.split("\n").filter(Boolean);
    return folders.map((path) => {
      const folder = path.slice(0, -1);
      return { name: folder.slice(work.length + 1), folder };
    });
  },
});
```

Each has a `name`, and if you like a `title` (how the week's focus and the `^` list name it), a `kind` (`project` or `area`; for `^` any word, e.g. `ticket`), a `folder` and a `note` (full paths), `links`
(`{ text, open }`) and `about` (facts, as `{ due: "2027-01-15" }`). A name for `#` does what a project of the notes does: the new-task box and a task's Project menu offer it, the
week's focus lists the projects, a task with no repository works in its `folder` (with a `note` alone, in the note's), and the task's agent is told where its note or folder is, and
gets the title and links if it asks. An agent that asks for the projects gets the names, notes and `about`. The Projects section does not list them. Of two of one name, the notes' is used, then the list first in the file. At most 8 lists of 500 names.

Tickets, by a `my-jira` command of your own, for agents that start having read them:

```ts
import { shell, tags } from "taloplex";

type Issue = { key: string; summary: string; text: string };
const jira = async (jql: string): Promise<Issue[]> => JSON.parse((await shell.cmd(`my-jira search --json ${JSON.stringify(jql)}`)).out);

tags("Tickets", {
  mark: "^",
  every: "5m",
  list: async () => (await jira("assignee = currentUser()")).map(({ key, summary }) => ({ name: key, title: summary, kind: "ticket" })),
  context: async ({ name }) => (await jira(`key = ${name}`))[0]?.text ?? null,
});
```

`^` lists them after what is open, whose names come first. `fix the export ^MST-1234` keeps the ticket on the task with its list's title, in the task's file too: a tab of that name that
closed since never becomes the ticket, nor one list's ticket another's. The task's agent is told its name and title. One its list gives no more (a ticket closed since) is told by name alone, its `context` not run: the task's file, where the name is, may be shared.

`context`, for either mark, tells it more: it runs once, as the task's new session starts, and its text goes in the first message, marked as data, as a ticket may quote anyone: 8,000
characters a tag and 40,000 in all at most. The start waits 5 s at most, its conversation saying `reading ^MST-1234 for its agent…`; late or failed, the agent starts without it and a card says so. The conversation's context dot lists the tags. None
runs for a routine's or a factory's run, a draft, or a task on another machine.

A list is read once as Taloplex starts or the file changes, then while the box (for `#` Tasks or the focus editor too) is open: every 10 s, or `every` (`10s` to `24h`), counted from the end of the last read; 15 s at most each, on
battery at most every five minutes, and not while the screen is locked. The last answer is kept in `~/.ottospace/config-on/tags.json`, so the names are there at a start before it is read. A list that
fails keeps its names, and a card says why, once. It and its `context` may ask what a section's `rows` may.

Turning `config.ts` on lets its lists run by themselves. One that a later save adds waits: the card says to turn `config.ts` off and on, which lets it. As with the notes' projects, a client's new-task box offers no name that no task has yet and the state's lists leave it out,
while the `projects` request gives them all. The state's `config_ts.tags` never has a name.

### A layer of your own in the code city

With `config_ts` on, `~/.ottospace/config.ts` can add a layer to the code city: dots over the files it names (`pins`), or a colour for each building
(`heat`). For example, as dots, your team's Sentry errors
of the last two weeks, by Sentry's own `sentry` command, signed in as you (`sentry auth login`); put your organization in place of `acme`:

```ts
import { cityLayer, shell } from "taloplex";

const PROJECTS: Record<string, string> = { app: "web" }; // a repository's name: its Sentry project
cityLayer("Sentry", {
  pins: async ({ name, folder }) => {
    const project = PROJECTS[name];
    if (!project) throw new Error(`no Sentry project for ${name}: add it to PROJECTS`);
    const api = async (path: string) => JSON.parse((await shell.cmd(`sentry api '${path}'`, { timeout: 20 })).out);
    const issues = await api(`organizations/acme/issues/?project=${project}&sort=freq&statsPeriod=14d&limit=20`);
    const pins = await Promise.all(issues.map(async (issue: any) => {
      // It goes into a shell line: digits alone.
      if (!/^\d+$/.test(issue.id)) return [];
      const event = await api(`organizations/acme/issues/${issue.id}/events/latest/`);
      const thrown = event.entries.find((entry: any) => entry.type === "exception")?.data.values.at(-1);
      const frame = thrown?.stacktrace?.frames.findLast((frame: any) => frame.inApp);
      if (!frame) return [];
      return [{
        // `app:///src/pay.ts`, `webpack:///./src/pay.ts`, `./src/pay.ts`, or a full path of this checkout.
        path: frame.filename.replace(`${folder}/`, "").replace(/^(app|webpack):\/\/\//, "").replace(/^\.\//, ""),
        line: frame.lineNo, title: `${issue.count} errors`, hover: issue.title, tone: "error" as const,
        value: Number(issue.count), url: issue.permalink,
      }];
    }));
    return pins.flat();
  },
});
```

It is a row of the city's layers menu, under `config.ts`, off until you pick it; your pick is for that checkout, and lasts until you quit. A client cannot pick one.
`pins` gets the city's checkout, `{ name, folder }`, and gives at most 500 pins. Each has a `path`, from the checkout's top or whole, and if you like a `line`, a `title`, a `hover`,
a `value` (the largest is the largest dot, and the five largest are named), a `tone` (`dim` or `error`) and an `https` `url` (with a space in it, `%20` too, the read fails). A click opens the `url` in a web pane
(⌘: in your browser), else the file at its line. Pins close together are one dot, their values added; a click on it lists them.

A layer may give `heat` in place of `pins`: each a `path`, a `value` from 0, and if you like a `line` and a `title`, at most 20,000. Those of one file add up, and its
building goes from slate through violet to coral as it nears the hottest file's in the city; pointed at, it names its own hottest. Heat takes the place of Commit colours, Hot spots
and Fixes in that city, until you pick one of them there. For example, where the time went in a CPU profile (`node --cpu-prof`, or a trace saved in Chrome), each
sample charged to your own function nearest the top of its stack, so a library's time is its caller's. Pick Trace, then press Choose trace… on its line:

```ts
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { cityLayer, shell, store } from "taloplex";

cityLayer("Trace", {
  actions: {
    "Choose trace…": async ({ folder }) => {
      // Cancelled, it says nothing: the trace before stays.
      const { out } = await shell.cmd(`osascript -e 'POSIX path of (choose file with prompt "A .cpuprofile, or a Chrome trace")' || true`, { timeout: 60 });
      if (out.trim()) await store.set("traces", { ...(await store.get("traces") as object | null), [folder]: out.trim() });
    },
  },
  heat: async ({ folder }) => {
    const file = (await store.get("traces") as Record<string, string> | null)?.[folder];
    if (!file) throw new Error("no trace yet: press Choose trace…");
    const read = JSON.parse(readFileSync(file, "utf8"));
    // A page and its workers are a profile each, their nodes numbered from 1 in each.
    const profiles = new Map<string, any[]>(read.nodes ? [["", [{ cpuProfile: read, timeDeltas: read.timeDeltas }]]] : []);
    for (const { name, pid, id, args } of read.traceEvents ?? []) {
      if (name === "ProfileChunk") profiles.set(`${pid} ${id}`, [...(profiles.get(`${pid} ${id}`) ?? []), args.data]);
    }
    const files = new Set((await shell.cmd("git ls-files -co --exclude-standard -z", { cwd: folder })).out.split("\0"));
    const own = (url: string) => {
      try {
        const path = url.startsWith("file:") ? fileURLToPath(url) : url.startsWith("/") ? url : decodeURIComponent(new URL(url).pathname);
        return [path.replace(`${folder}/`, ""), path.slice(1)].find((path) => files.has(path));
      } catch {} // e.g. "", `node:fs`
    };
    const heat = new Map<string, { path: string; line: number; title: string; value: number }>();
    for (const chunks of profiles.values()) {
      const nodes = chunks.flatMap((chunk) => chunk.cpuProfile?.nodes ?? []);
      const byId = new Map<number, any>(nodes.map((node) => [node.id, node]));
      for (const node of nodes) for (const child of node.children ?? []) byId.get(child).parent = node.id;
      const deltas = chunks.flatMap((chunk) => chunk.timeDeltas ?? []);
      chunks.flatMap((chunk) => chunk.cpuProfile?.samples ?? []).forEach((id, n) => {
        let node = byId.get(id);
        while (node && !own(node.callFrame.url)) node = byId.get(node.parent);
        if (!node) return;
        const { url, lineNumber, columnNumber, functionName } = node.callFrame;
        const [path, line] = [own(url)!, lineNumber + 1];
        const key = `${path}:${line}:${columnNumber}`;
        const spot = heat.get(key) ?? { path, line, title: functionName || "(anonymous)", value: 0 };
        // A clock may step back.
        spot.value += Math.max(0, deltas[n]) / 1000;
        heat.set(key, spot);
      });
    }
    return [...heat.values()].map((spot) => ({ ...spot, title: `${spot.title} ${Math.round(spot.value)} ms` }));
  },
});
```

A layer may be for one repository alone, by its folder on this Mac as Repos lists it: in the menu of its cities, and of its worktrees', and of no other's. City layers alone for now:

```ts
import { cityLayer, forRepo, shell } from "taloplex";

forRepo("~/code/web", () => {
  cityLayer("To do", {
    pins: async ({ folder }) => {
      const { out } = await shell.cmd("git grep -In TODO -- src", { cwd: folder, ok: [0, 1] }); // 1: none
      return out.split("\n").filter(Boolean).slice(0, 500).map((line) => {
        const [path, at] = line.split(":");
        return { path, line: Number(at), title: "TODO" };
      });
    },
  });
});
```

#### A repository's own layers

A repository may have a `.ottospace/config.ts` of its own, committed with its code: its layers are in the menu of its cities, and of its worktrees', under the repository's name.
One with the title of yours is beside it. For example, the files with the most left to do, as heat:

```ts
import { cityLayer } from "taloplex";

cityLayer("To do", {
  heat: async ({ files, read }) => {
    const paths = (await files()).filter((path) => path.startsWith("src/"));
    const texts = await read(paths);
    return paths.map((path, n) => ({ path, value: texts[n]?.match(/TODO/g)?.length ?? 0 })).filter((file) => file.value);
  },
});
```

It needs no yes, as it reaches nothing: it runs in macOS's sandbox, where it reads none of your files, writes and starts nothing, and has no network. What it has is `files()`, the files git
tracks, `read(paths)`, their texts (16 MB at most a call; null for one git does not track, as `.env`), both of the checkout the city shows, and a `store` of its own, one for the repository and its worktrees (100 `set` a run, then `busy`). `node:fs` reads none of them, and every other call fails
as `not_approved`; nor may a pin have a `url`. Your own `config.ts` has `files` and `read` too. City layers alone for now.

The file is the one in the repository's own folder, in its worktrees' cities too, so an agent's edit in a worktree runs nothing until it is merged and pulled there; neither it nor its folder may be a link. A worktree listed in Repos without its repository's folder has none. It is read while a city of the repository is on
show, and again at each save and pull. One that fails keeps the layers it had, and the menu says why: a click there opens the file. With the `config_ts` flag alone; `config.ts` of yours may be off.

The layer's line, over the layers button, says how many pins, or files with heat, it has; its tooltip, how many are not in this city, the hottest file, and when it was read. Pointed at, it has the layer's own buttons, Refresh and ×.
Its own are its `actions`, by name, 2 at most: one runs as you press it, with the city's checkout, then the layer is read again (two minutes at most for both). If it fails, so does the read.
`pins`, or `heat`, runs as you pick the layer, on Refresh, and as `config.ts` changes, 60 s at most. What was there stays up meanwhile, and if it fails: the line says so, its tooltip why.
At most 8 layers. The state has counts alone, never a pin's words.

### A service of your own

With `config_ts` on, `~/.ottospace/config.ts` can have a service: a process of its own that stays up, e.g. to tell a server of yours, or a phone, how your tasks stand:

```ts
import { service, tasks } from "taloplex";

service("Board", {
  id: "board",
  run: async () => {
    // On this Mac alone; `curl http://127.0.0.1:7900`.
    Bun.serve({ hostname: "127.0.0.1", port: 7900, fetch: async () => Response.json(await tasks.list()) });
    await new Promise(() => {});
  },
});
```

It is up while `config.ts` is on and Taloplex runs, with the window hidden or the screen locked too. Once `run` throws or is done it is run again, in a new process: a second later, then 2, 4, a minute at most.
It may ask what a section's `rows` may, as it is at that moment, and run programs by `shell.cmd` or bun's own; it cannot write by `files.write` or open a file. 4 at most, each a process of its own.

`events.follow()` gives it what is new as it happens, four times a second at most, in place of asking again and again:

```ts
for await (const batch of events.follow({ tasks: "open" })) {
  for (const event of batch) if (event.type === "list" && event.list === "cards") await tell(event.rows);
}
```

First what is there, then the lists that changed (`tasks`, `agents`, `cards`, `prs`, `repos`), each whole, and the rows that changed of the conversations of `tasks`, a reply that is being written too. 4 at once. How to hold a conversation is in `api.ts`, by `TaskEvent`.

One that fails within 10 seconds says so on a card, the first time; after that What Runs… does. It is stopped once it has crashed three times in ten minutes (its process died, held over 500 MB with those under it, or gave no sign of life
for 30 seconds), until you change the file or turn it off and on. A lost connection is no crash. A change that is reloaded starts each anew, once those before have ended. If Taloplex crashes they end too. What one starts ends with it, unless it starts it detached.

Turning `config.ts` on lets its services run. One that a later save adds waits: the card says to turn `config.ts` off and on, which lets it. **What a service reads it can send anywhere, and whoever it lets in sees it.** The state's
`config_ts.services` never has a word of it.

### What Runs

With `config_ts` on, ⌘⇧P, What Runs… lists each command, section, status bar item, city layer and service of `config.ts` and of `config.builtins.ts`, the file that
comes with Taloplex: what sets it off and its line, and at the row's end its last run since Taloplex started (when it ended and how long it took), or
that it waits for your click, or that yours replaced it. One that failed says why. ↵ opens its source at its line; nothing runs from here. Its rows are never in the state.

### Skills

Skills, at the rail's foot under the divider, lists the skills your agents can load: each
folder with a `SKILL.md` in `~/.agents/skills`, `~/.claude/skills` and `~/.codex/skills` (also
Codex's own, `.system`), the same folders in the workspace's folder (the tab's checkout, else its
workspace's default worktree, else its task's), and the skills of Claude Code plugins installed for
you or for that folder (`~/.claude/plugins/installed_plugins.json`), named `plugin:skill`. A heading
over the workspace's, by its repository's name, then one over the global ones, each folding (a click or ↵); in each,
Common, those two or more agents load, then one group for each agent with skills only it loads (Claude Code only, Codex only).
Each name is one row, by name, with the icons of the agents that load it. Copies in two folders whose `SKILL.md` is not the same
say `differs`: the row unfolds to one for each. Hover gives the description, who loads it, each file, and the folders it
is linked into. A click or ↵ opens its `SKILL.md` in a viewer (⇧: below). Read once as Taloplex starts, then only while the section
is open (on opening, when the workspace changes, then every 10 s); nothing is written. At most 1,000 skills.

It is [a section as yours can be](#a-section-of-your-own), of `config.builtins.ts`, the file that comes with Taloplex, run by the
bun in the app, with the `config_ts` flag off too. With it on, a `section("Skills", …)` of your own takes its place: copy ours from
`~/.ottospace/node_modules/taloplex/config.builtins.ts`. In a test run
`OTTOSPACE_SKILLS_HOME` stands for your home; none named, none is read.

### History

History, last at the rail's foot, lists the past Claude Code and Codex sessions
of the listed repositories and their worktrees, newest first, at most 500: a dot (lit while one
works), its title (else its repository) and how long ago; its hover gives the repository, runner,
model and when it was last active. Sessions you hid stay hidden. Read only while the section is open
(on opening, then every 10 s), from what `sessions` reads; with `"sessions": false` there is no
cell. A click or ↵ on a row shows its transcript read-only, as Elsewhere's open places one (a
pane): nothing resumes, no Take over, its images not copied. Over it,
its tokens, tallied from its files (sub-agents' too) every 2 s while it shows: each model's prompt
tokens (fresh, read from the cache, written to it: Claude Code only) and replies; the context of each
request as bars, a compaction an amber mark; the context used (Claude Code's window is estimated);
and the skills it called. Tokens only, no cost ([history.md](ai/history.md)). The state's
`history_bar` gives `on` and each row's `runner`, `last_activity`, `titled` and rect, never a title,
model or path; `history_usage` the look's numbers (`models`, `sub_models`, `fresh`, `cached`,
`cache_write`, `output`, `steps`, `compactions`, `skill_calls`, `context`, `window`, `rect`), never a
model's or skill's name.

### Machines

Machines (`workers` flag), below History, is where other machines are managed: Workers (paired
worker machines) and Trusted networks. Unfinished: remote UIs (a phone or headset) come with their
slice ([the plan](ai/remote-workers/plan.md#7-the-main-app)).

Trusted networks lists this Mac's network interfaces (`Wi-Fi · en0  192.168.1.20`; a tailnet's
address says `tailnet`); a click checks one or unchecks it, written to `workers.interfaces`. Under
them, the address a worker types (`192.168.1.20:7879`) with Copy. To pair a worker: check a network
it shares with this Mac, Pair a worker…, then on the worker pair with that address (the window's
field, or `ottospace-worker pair <address>`; another Mac's: [`osi worker`](install.md#another-mac-as-a-worker)), which shows a code; type it in the dialog (three
groups of seven, masked; a paste takes the whole code), Continue ↵. Both show six digits, and the
dialog what the worker lets this Mac do (its grants to write or run; the rest behind Everything else
it allows): when they match, Allow on the worker, then Pair here (⌘↵, half a second after it shows, in a list you opened); esc is Doesn't match. The code is good for one pairing within
two minutes. On another network too (home, work), add this Mac's address there on the worker (Add address… in its window, or
`ottospace-worker address add <mac> <address>`): it tries each, with no new pairing. The listener takes `workers.port` on loopback and the checked interfaces only while a
worker is paired or a pairing is open. A
worker's row says online, busy, paired · connecting (until it first dials in), reconnecting or
offline. It is a heading, as a repository's name in Repos: a click opens what is on it, another closes it. Closed, it says
only what is wrong or under way, and its tasks, counted (`1 needs you · 2 running`). Open, it shows its cores, CPU, memory used of all it has and free disk (its shared folders' volume with the least free; none shared: none) while up;
lost with jobs running, how long they go on before it stops them (its offline limit); then its sections. **Coding agents**: Claude and Codex, each signed in there or
not (a provider's machine), and what it may do unasked (`Ask first`, `Auto`, `Full access`; a click changes it on a provider's machine). **Tasks**: those not done, in the Tasks section's rows and
order (a click opens one, a right click its menu), one on its way there `moving here`, and a + for another. **Repos** (**Folders** on one paired by hand): the
repositories it shares, each opening to the worktrees tasks got there. **Resources**: GitHub, signed in there or not. A worktree's row says its branch, who has it (an agent `at
work`, or its task's state), and what only it holds (files not committed, commits on no other branch). **Remove…**, on hover, on one whose task is
done asks, then removes it there; its branch stays while it has such commits. Open or closed, each is so again after a restart. The **+** on its row, on hover, also New task… in its menu, opens the new-task
box with that machine picked. ⋯ or a right click opens the menu: Unpair… asks (Unpair or Keep), then forgets its key (and
tells it, if connected).

**Machine providers.** Whatever makes your machines (a cloud's CLI, a script) gets a section of its own once
`workers.providers` in `settings.json` says how to run it, by a key of yours:

```json
"workers": {"providers": {"lab": {
  "name": "Lab machines",
  "list": ["vms", "list", "--json"],
  "items": "vms",
  "fields": {"id": "id", "name": "name", "status": "status", "os": "os"},
  "ready": "running",
  "check": ["vms", "whoami"],
  "ssh": ["vms", "ssh", "{id}", "{options}", "{command}"],
  "create": ["vms", "create", "--size", "small", "--wait"],
  "delete": ["vms", "delete", "{id}"]
}}}
```

| Key | |
|---|---|
| `name` | its heading; default, its key |
| `list` | prints its machines as JSON: an array of objects, or an object with one under `items` |
| `fields` | what each field is called there; these are the defaults. `os` is `linux`, `windows` or `macos`; an id is letters, digits, `-`, `_` and `.` |
| `ready` | the status of a machine SSH reaches; default `running` |
| `check` | optional: fails, asking nothing, while you are signed out. Run before each link this Mac starts by itself, so no browser opens uninvited |
| `ssh` | runs `{command}` on `{id}`; `{options}` are OpenSSH's (`-o`, `-R`), so it must pass them on |
| `create` | optional: makes one and ends once it is made (40 minutes at most), asking nothing; its size and system are arguments here |
| `editor` | optional: opens your editor on `{id}` and ends once it is open (10 minutes at most): `["code", "--remote", "ssh-remote+{id}"]` |
| `desktop` | optional: where a machine serves its desktop as a web page (noVNC, say), on its own loopback: `{"port": 6080, "path": "/vnc.html?autoconnect=1&path={base}websockify"}`; `{base}` is where Taloplex serves it from, for a page that must be told |
| `delete` | optional: deletes `{id}` for good and ends once it is gone (10 minutes at most), asking nothing: Taloplex has asked |

Each is a program and its arguments, run by no shell; a program with no `/` is looked for on `PATH`, in Homebrew's
folders, `~/.local/bin` and nvm's. Only your own settings name one, never a repository.

Show machines lists each, one set up marked as a worker: its row under Workers has all it offers, the repositories
there by name, and needs no listing. A running Linux or Windows one (x86-64) has Connect…, then Connect: Taloplex installs its worker there over
that SSH, pairs it with no code, shares the git repositories in its home folder (and one folder down), and starts it
at boot. It is then a worker as any other, its link an SSH forward this Mac keeps up and starts again when it drops
(the row says why while it is down). Set up again…, in its menu (⋯), updates the worker and shares new repositories; not while a task
runs there. Tasks there run as you, with the sign-ins the machine holds (see below): the machine
is the boundary, not the worker's policy. Unpair… forgets the worker; the machine itself stays.

On Windows it runs as a scheduled task, `ottospace-worker-<account SID>`, from boot with nobody signed in at its screen; the account SSH
signs in as must be an administrator, to register it. SSH with a key gives Windows no password to seal the worker's own key
with, so there the key is sealed for the machine, in a folder only that account (and Windows itself) may open. Codex there must be its
`codex.exe`: npm's is not found. A Mac is paired by its code instead.

Claude is signed in once a machine, not once a task. A machine where it is not says so, with Sign in to Claude… (open, Sign in… on Claude's row): a
terminal at the sign-in there, which closes once you have signed in. Asked after Connect, each time its link comes up and at each Refresh; Claude
says when a sign-in ends (`claude auth status --text`), and then it is asked for again. A worker an older Taloplex
installed cannot say: Set up again….

Codex, where it is installed, is signed in the same way, on its own: **Sign in to Codex…** beside it, by a code typed on the page
its terminal names. Until then a task for Codex is not sent there, and its box says so. Your own Codex sign-in there is not used.

Its `gh`, once Claude is signed in: **Sign in…** on GitHub's row, under Resources. GitHub's page opens in this Mac's browser, the code already
copied: paste it there, and the rest ends by itself. The machine's row says the code meanwhile, with Copy code and Open GitHub.
Private repositories then clone there, and tasks there, and `git`, can use it as you.
Without it only public ones clone. No `gh` there: nothing is offered. A sign-in revoked on GitHub
still counts as one: `gh auth login` there.

The **+** on a set-up machine's Repos lists this Mac's repositories on GitHub, those whose
name a folder shared there has marked ✓: ↵ on one says so, and ↵ again
asks for it all the same (its folder is another owner's, say, or was deleted). Type to narrow it, or `owner/name` or a GitHub link for another. ↵ clones the row there and closes the list.
The machine's row then shows how far it is, the command run there and git's last line, then what was cloned. Another added meanwhile waits its turn under it, × to
take it off. The machine clones each
into `~/workspace` (none there: its home folder), by its own `gh` where that is signed in, else a public one by `git`,
and shares it: a task there can name it at once. What this Mac has not pushed does not go. Never over a folder already there. It cannot be stopped from here, and a
branch is the task's to check out. A worker an older Taloplex installed clones, but does not say how far: Set up again….

**Claude's level**, on its row under Coding agents, is what Claude does there without asking you, its default for
every task there. A click opens its menu. Full access asks first, and so does less than it has:

| | |
|---|---|
| Ask first | the default: you approve each command and change, in shared folders alone |
| Auto | Claude's own auto mode: it runs what it judges safe; what it still asks comes to you. No folder holds it: such a command reaches all the account can |
| Full access | any command, any file and the machine's sign-ins, unasked: it can install tools and clone what it needs. For a machine kept for agents |

Codex's own row says the same of Codex, whose Auto is narrower: its sandbox lets it read any file and write
in its task's folder alone, with no network; more than that, a commit too, comes to you. One runner's
Full access reaches the other's sign-in: they share the account.

A question an agent has is still asked. With full access a task needs no repository: `%atlas check the disk` starts in the
machine's home folder, `%atlas fix it >app` in `app`. Only you change it, here or there (its window's Grants, or `ottospace-worker access
ask|auto|full`), never an agent; less than it had stops the tasks running there. With Auto or Full access an agent can read all that machine
holds, the worker's own key too, so keep nothing on it that agents may not have. A worker an older Taloplex installed
has no Auto: Set up again… first.

**One task's own.** With a machine named (`%atlas`), the new-task box's mode picker lists its agent's level there (`default · ask
first`) and the levels this task alone may have: `ask first`, `auto`, `full access`. Yours to pick, no agent can; the machine's
default stays as it is. More than the default needs a machine set up from here (Connect, or Set up again… on one an older
Taloplex installed): one paired by a code gives less alone, until `ottospace-worker access tasks on` there. `access tasks off`
takes it back, stops what runs with more, and a set-up again keeps it so. A task filed for later whose level was more starts at the default after
a restart of Taloplex, `auto` asks: its file, which an agent can write, never gives one.

**Open desktop**, in the menu (⋯) of a machine set up and connected whose provider has `desktop`: its screen in a
pane, to click and type in, over SSH. The pane says so while it connects, and tries again by itself. The page
reaches that machine alone, at an address of this Mac's nothing else can guess; only you open it, and Taloplex
gives no agent on this Mac a way to see it or act in it. (A program that runs as you, a full-access agent's too, can
run your provider's SSH itself.) The machine's own agents can use the same screen. Keys Taloplex binds (⌘) stay its
own; the desktop's own page has its clipboard.

**Open terminal**, in the menu (⋯) of a machine set up: a login shell there, beside the focused pane and named after
the machine, over its provider's `ssh`, also while its worker is offline. Only you open one; no agent or device reads it or types in
it, unless you give agents See in its pane's menu. It is not kept when Taloplex quits.

**Open editor**, in the same menu once the provider's settings have `editor`: runs that command for the machine, which opens your own editor on
it (VS Code over SSH, say). Its row says so meanwhile, and why if it could not. Only you open one.

**Variables** every task on a machine gets in its environment (a feed's token, a tool's sign-in): **Variables…**, in the
menu (⋯) of a machine set up and connected, lists their names. Paste (what you copied) and Import .env… take `NAME=value` lines and send
them over SSH: a value is never shown, kept on this Mac or put in an argument, and what is not `NAME=value`, a comment too, is not sent.
Remove takes one away. There,
`ottospace-worker variables set < app.env` adds or replaces `NAME=value` lines, `variables` lists the names, never a value,
`variables remove NAME` takes one away. It is `.env` text: a value in quotes may run over lines, and nothing is expanded (`$X` stays). They are kept as the worker's own key is (the Keychain, `systemd-creds`, DPAPI). A task started or
gone on with after a change has it. Its agent can read them all, so give only what it may use; `PATH`, `HOME` and the runner's own sign-in are refused.

A task on any worker takes its `@agent`'s model, effort and instructions with it, and each `$skill` that is a single
`SKILL.md`, as words: they go to that machine and are kept there with the job. A skill with more files, one that runs a
command as it loads, and what is over 24 KB in all stay on this Mac, and the task's chat says which. The images you
attach go too, to Claude Code and Codex, with the first message and later ones. A worker an older Taloplex installed
gets the model alone, or no images: update it first.

**Brief another agent.** **Brief another agent…** in a task's menu (a right click on its row, or ⋯ in its
conversation's header, which has the same items) puts a second agent on it without ending the first, as a handover
would. The new-task box opens at once. A running Claude Code agent writes the brief into it, asked beside its turn as a
side question is, whether or not `side_questions` is on; with no answer, for Codex or an agent that is not running, it
is made from the conversation: the last handoff, your last messages, the last reply. ↵ while it is being written takes
the conversation's, for you to read first. The brief says which task it is from and where that agent works. Nothing
starts until your ↵: edit it, copy it, pick another agent (the other runner's first model is set) or place. A new
worktree has none of the first agent's changes that are not committed.

**Start a waiting task on a machine.** **Start on atlas** in the menu of a task not started yet (in line, at a time, or filed
for later) starts it there now, in the shared folder of its repository, on a branch of its own (below). One that cannot go is dimmed and says why (`atlas
has no web`), and stays in line: so is a quick note, or one with a permission mode of its own, which would not go
along. Its captures and pasted images go with its first message (a worker an older Taloplex installed gets the words
alone), not what else was open here. A new worktree chosen for this Mac is not made. Only you do it.

**Each task there has its own branch.** A task started on a machine works in a new worktree of the repository shared
there, `.ottospace/worktrees/<title>`, on the branch `ottospace/<title>`, so two tasks in one repository never share
files, and the checkout there stays as it is. Its conversation says the branch. It starts at the commit that checkout is on: it
is not fetched first, and what is not committed or is ignored there (`.env`, `node_modules`, builds) is not in it. Git LFS's files stay
pointers until `git lfs pull`. Where none can be made, it works in the shared folder itself and the conversation says why:
not a git repository, no commit yet, a linked worktree, a sparse checkout, a read-only folder, no room on its disk. So does one on a worker an older Taloplex installed (Set up again…). The worktree and
branch stay there when the task is done: remove them there.

**Move to a machine.** A task started here goes on on a worker that shares its repository: **Move to atlas** in the
task's menu (its ⋯ or a right click), or `%atlas` in its conversation, with a message or alone. Its agent saves a
handoff as its turn ends, then stops; its work goes over the same link; the agent there starts from the handoff. The
conversation says each step in a row: asked, sending, then **Moved to atlas** with the commits and changed files that
went, what stayed and the branch there. What goes is the checkout as it is: commits, changes not committed (still not
committed there) and new files. Ignored files (`.env`, builds), stashes, submodules' contents and LFS objects stay,
and files you told git to assume unchanged go as committed. A repository inside it that git does not track stops the move: ignore or
move it first. Nothing is pushed to GitHub, and your files, index and branch here are left alone. There it is a branch and worktree of
its own, in `.ottospace/worktrees` of the shared folder. 64 MB packed at most, one task at a time. It is moved once
the machine has it: if a step fails or you stop it, the task stays here with its session, and the row says why. A stopped
agent has to be resumed first, to save its handoff; a task in a call does not move. A worker an older Taloplex installed: Set up again… first. Only you move a task;
its agent may propose it (`task_move`), a card at the foot of its conversation with why: Move, or Stay here.

**Bring it back.** **Bring back to this Mac**, in the menu of a task that ran on a worker, whether its agent there still
runs or has ended. The agent there says a handoff and stops; its work comes over the same link, as it went: commits,
changes not committed and new files, never ignored ones. Here it is a new branch and worktree in `worktrees_dir`, never
over the checkout it left, and an agent goes on there from the handoff. The conversation says each step, then **Back from
atlas**. Nothing on the machine is removed. No filter runs as they are
written here: Git LFS's stay pointers until your `git lfs pull`. If a step fails or you stop it, the task and its work stay there and the row
says why. Its changes may reach what an agent here runs by itself: its hooks, settings, MCP servers or instructions
(`.claude`, `.codex`, `.mcp.json`, `CLAUDE.md`, `AGENTS.md`), or scripts those run. Then none starts: the row names them, and the task needs you
to look and start it. A changed file an unchanged `CLAUDE.md` imports (`@notes.md`) is not among them. Not brought back: a changed file a filter there stores in another form (Git LFS), a submodule with
files, a sparse checkout. A worker an older Taloplex installed: Set up again… first. Only you bring a task back.

With `create`, New… shows the command, and Create runs it; the machine is listed once it is there, to Connect. With
`delete`, a machine's menu (⋯ or a right click) has Delete machine…, which asks, then deletes it and all on it, and forgets its worker once it is listed no more; not while a task runs
there, or may (its link lost, until its offline limit).
Neither is ever an agent's. Quit as one runs and it may still end: Refresh says what is there. A worker keeps its
provider's key: rename the key, and Connect it again.

The state's `machines` gives `listening`, `networks` (each interface's `name`, `kind`, `up`, `on`),
`reachable` (a checked one is up), the `pairing` step, how many characters are `typed` and
each worker's `name`, `state`, `cpu`, `memory`, `disk` (`free`, `total` bytes), `lease_left` (ms), `open`, `tasks` (a count) and `counts` (`1 needs you · 2 running`):
never the code or the digits.
`ottospace ctl` `{"cmd":"machines"}` (an agent's `machines` tool) lists them for agents, this Mac first.
An agent on a worker has `machines` (the workers alone, no task's title) and `task_new` too: it files an
unstarted task here and may suggest a machine, a chip you pick. Workers set up before version 12: set them up again.

### Changes

With the `side_rail` flag on, the code view lists a checkout's changes and this section is not on the rail:
⌘⇧G and Show Changes open the code view. A task's other pull requests are a menu there, by the stack's
strip (`+2 ▾`; with no stack, `#991 ▾`), as over a Review list.

Changes, last at the rail's foot (⌘⇧G, or Show Changes in the View menu and the
palette), lists the workspace's checkout (the tab's, else its workspace's default worktree, else its
task's, while Repos lists it): **Staged**, **Unstaged** and **Untracked** files, as `git status`
splits them (a file staged and changed again is in both; a conflict is unstaged), then the
branch's change, **Branch**, from its pull request's base, else from the default branch (from the
merge base), with `+n −m`. A heading folds its files (a click or ↵). Each group is a tree, as GitHub draws a
pull request's files: folders open, folders first, then files, by name; a folder holding only one
folder shares its line (`crates/app/src`). Under the branch's, its base is a button (`vs #684 ▾`, or `b` in list mode): its
menu reads the change from another base, everywhere it shows (this section, Review lists, the city, the
second display): this pull request alone (the default), with each parent in turn, with all under it, the
last commit (`HEAD~1`); with no pull request, the default branch or the last commit. A pick shows
the button in the accent colour and lasts while its branch is checked out; a parent that merged
takes its pick back to the default, said under it. Beside it is the pull request
shown, a button, its icon and number (`#991`), a stack's icon and place for a stacked one (on
another's branch, or another on its: `#685 3/4`), from the open pull requests Repos reads (also
while Changes is open). Its ▾ menu lists the stack in order and the checkout's task's other pull
requests (its brief names them, open in the same repository), each with its title, the one shown
checked, a stack's not the task's faded: taking another reads its change instead, from its base to
its head commit, without checking it out, in Review, the city and on the second display too (only if this checkout has that commit: nothing is
fetched); its rows open their diffs to it. Each file's icon takes its change's colour (added green, modified blue, renamed violet, its hover
naming the file it was renamed from (a long path cut to fit, whole folders from its middle), removed red, its name struck out; untracked its own). A click or ↵ opens its
diff in the viewer beside: a staged file's from the last commit (`git diff --cached`), an unstaged
file's from what is staged (`git diff`), a branch file's from the base; an untracked file opens as it
is. A file staged and changed again is in both, each with its own diff; a merge's conflict shows
its diff from the last commit, markers and all. A row's box is yours to tick when you are done with it (a click on it or Space, again to clear it): it dims. Opening a file ticks nothing, and one saved or committed again is no longer done. The rail's cell
counts the rows, in grey: never the needs-you dot. Read-only: nothing is staged or written.
`git status` is read on opening, when the workspace's checkout changes, then every 10 s, hardened
as the explorer's, local objects only. The state's `changes_bar` gives `checkout`, `pr`, the
branch's read (`reading`, `read`, `no_base`, `unread`), each row's `area`, `status`, `done` and
rect, the base's `picked`, `gone`, `choices` and `button` rect, the stack's `place`s
(`root`, `parent`, `me`, `child`), the pull request menu's rows' `shown` and `task`, and the
`pr_button` rect, never a path, a number or a branch's name. Design: [review/plan.md](ai/review/plan.md).

### Code city

An agent that asks to frame a file or folder puts an offer on a dedicated city. **Show** lets it
guide the city and plays what it asked; × makes no new offer there for 10 minutes. A task agent can only guide a city in its workspace. **End tour** restores the prior view.
Manual navigation ends access. Only one pane can be enabled at a time.
Your own tour of a review (`gt`, `]t`, `[t`) moves the city too, and takes it from an agent's.

The MCP tool and control command `city_focus` take a pane ID, a checkout-relative path
(empty for an overview) and an optional `trail` of up to 8 newline-separated file paths.
The numbered list preserves repeated frames. Each request replaces the trail. No source is read.

Option-click a building or zoom in to face its roof. It is its file's code, small: each line as
bars in its syntax's colours, each type and function named where it starts, down the page as in the file.
The lines rise out of the roof as it nears, in place of the rows an agent's work shows there, and
follow the file as it is edited, within a second. Lines
added are green, lines removed red, where they were; a file git does not know yet keeps its colours, its
strip green. A file over 1,600 lines shows one in so many.
Click a section and choose **Read** to open the file there: beside a city pane, or in
place of an empty tab or pane. A double-click on the section does the same. Click a folder in the path to fly to its district.
The red and green strips at the left mark deletions and additions since the review's base,
else since the last commit, those not committed yet too.
Click a strip to open its hunk; in a file with edits not committed, the file at that line. Deletions sit at the next surviving line or the end.
**Reset view** returns to the city. Option-click a folder to frame its district.

Detail loads on demand for one file up to 1 MB. The map shows up to 256 scopes six deep
and 128 runs of edits. Syntax depends on the grammar.

An empty place (see [Empty places](#empty-places)) draws the city of its
folder, rendered on the GPU, where the lattice was. Its folder is the nearest of: the tab's own (a
repository's tab, opened from Repos or `open_repo`, keeps its checkout after its last pane
closes), its space's (a task's checkout, a workspace's default worktree). Only a checkout listed
in Repos; Home has none and keeps its lattice, and so does a pane under 320 × 220 points. Places
of one folder and size share one picture, and a folder's files are read once for all of them.
The city stands on a grid drawn on its ground. Before its folder is read the grid shows alone, faded in;
the city then rises out of it, its districts and buildings fading up from the dark as they grow, and the camera easing back if
towers need the room, with no swap in between (at once under Reduce Motion).
In the city a folder is a district, a plinth standing on its parent's, its top edge lit,
a street apart from its neighbours and a shade lighter per tier (a folder with one
child is none of its own: `src/main/java` is one district), a file a building on it, of glass (its faces see-through, its edges whole), in its folder's
colour, its ground sized by its lines (a data file's, `*.json`, `*.har`, a picture: its lines to 64, then 64 more a
doubling, so 40,000 lines weigh as 640 and a capture does not outweigh the code beside it) and its height by the commits of the past year that
touched it: a stack of slabs on a stub of its folder's colour, one slab a commit, the newest at
the base, each in its kind of change (a conventional commit's type: `feat` cyan, `fix` red,
`refactor` violet, `docs` green, `test` amber; with no type, old violet to new cyan), brighter
the newer (at most 120; none: only the stub). A file is where it was the last time: the
same files give the same plan, most edits of a line or two move nothing (a file's lines count in
steps: 100 to 112 is one), and a new file most times moves only its own folder
(design and numbers: [code-city/plan.md](ai/code-city/plan.md)). A building's colour is its
nearest folder's with a named colour (`city_folder_colors`, over built-in ones: `docs` green,
`tests` violet, `src` blue, `crates` teal and more), else its top-level folder's own, from its
name alone; a file in the root is grey. So `crates/a/tests/x.rs` is a test's colour, and adding
a file or a folder changes no other building's colour. A lit building keeps its task's colour.

- The city's renderer names it: the top two folder tiers on
  the wall of their plinth that faces the camera, in capitals, held readable far out; deeper
  folders and files on labels over their boxes, a size a tier (a file's smaller than a folder's),
  the largest first and none over another, on a pill. A wall's name is hidden by a building in
  front, a label drawn on top and dimmed; each turns with the city in the same frame. The hovered box is still named by its label (design:
  [code-city/wall-names.md](ai/code-city/wall-names.md)).
- Your own sneak mode (⌘; or ⌘⌃G) on an Electron or Chromium app's pane
  asks the app for its full accessibility tree (`AXManualAccessibility`, Chrome's
  `AXEnhancedUserInterface`), so its labels reach more than the window's buttons; the tree takes
  about two seconds to fill, and the labels follow it. When sneak mode ends, or the pane goes,
  Taloplex writes it off again. It never writes an app whose mode was on before (VoiceOver,
  another tool), on or off: its pane's header shows the accessibility icon dimmed, "already on".
  While Taloplex has it on the icon is blue; a click turns it off until your next sneak entry.
  A socket client's `sneak` turns nothing on. Zoom and Teams are not asked until measured. If
  Taloplex ends without a quit, its guardian (or the next start) turns off what it left on
  (`~/.ottospace/ax_mode.json`). `state.ax_mode.apps`: each app with a reason, its `by`
  (`checking`, `already`, `ottospace`), `filled` and `reasons`. Design: [pick-and-app-profiles.md](ai/pick-and-app-profiles.md).
- A building's roof is capped in its file's kind: code slate, test pink,
  docs green, config cyan, data lavender (by path and extension: `tests/`, `*_test.*`, `*.md`,
  `*.toml`, `*.json`, `*.rs`…; a file none names has no cap). Its walls keep its folder's colour;
  a lit building keeps its task's. A hovered file's label leads with its kind's swatch and name
  (design: [code-city/kinds.md](ai/code-city/kinds.md)).
- A double-click on a building opens its file in a viewer (as Go to does), on a district its
  folder in a terminal (as a Repos row does), in the tab or pane the city is in. Only the
  user's own double-click: a client's opens nothing.
- The file an agent reads or edits now is tinted in its task's colour (in a task's space, that
  task's agent; elsewhere every task working in that checkout, as the Repos dots count them, and in a
  repository's own folder, those of all its worktrees, each over the same file here): while
  the call runs, and after it while the agent still works and has run no other call. A shell
  command lights none. The call names only the last two parts of a path, so two files that share
  them are both lit.
- Each agent at work in the checkout (in a repository's own folder, in any of its worktrees too, a hover naming
  which: `fix the login · fix-login`) floats over its city as a disc: a task's letters
  ringed in its colour, or a session's runner glyph for a `claude` or `codex` you started in a terminal.
  It shows only while a city is on show (an empty tab or pane of a checkout listed in Repos), and while the agent works: a task's turn runs, or its session is active
  (its file changed lately). In a task's space, its own task's agent and those of tasks that joined
  it working in that checkout; elsewhere every task whose checkout it is. Everywhere, every
  session at work there that no task has. A task whose agent
  runs in a terminal (`conversation_view: "terminal"`) shows by its session, read from
  its file (so `sessions` must be on and `session_dirs` must hold its config folder). The icon
  stands over the file the agent reads or edits now, a cone of its colour on it (in a chat, the
  last file it read or edited until its next call), amber while it needs you, what it asks written beside it.
  A search stands it over the folder it covers, edged in its colour. At a shell line, thinking, or while its
  sub-agents work, it stays over the file it was last at, its light low; never at one, or its name matching
  two buildings, it hovers just over the highest roof (on an empty tab whose keys would cover it, at the picture's top edge). On its way to another file a thin line leads it there,
  and its cone opens as it comes. Beside its disc its call in a few words: an edit with its lines (`edits dialog.rs +9 −2`), a shell's command (after its `cd`, secrets hidden; cut shorter in little room),
  where there is room. A faint line runs from it to each file it touched, the last 12. Its turn over and nothing
  asked of you, it stays, dimmed, with its lines (the 4 newest tasks', unless another works on its file; on hold, snoozed or run in a terminal, not). A shell line that names a path in the checkout (after
  its `cd` there: `cd <checkout> && rg loop src/ui`) stands it over that file or folder, read as
  words only, never run. While a call of it runs one thing moves: a ring breathes round its icon,
  a shell line's light falls down its beam, a network call's waves rise. Between calls: dots while it
  thinks, a bubble writing lines while it replies (all still under Reduce Motion). The roof of the
  file it reads or edits is a page of code: a read lights its rows in turn, an edit has red and
  green rows, more for a larger one, shared as its lines are (a sub-agent's file too; on a small
  roof the page is wider than it).
  What it reads and searches plays once over the picture: a read (`Read`, or `cat`, `head`, `sed`
  … in a shell line) flashes its building; a search (`Grep`, `Glob`, or `rg`, `grep`, `find` …)
  sweeps a band of light across the folders it names (the whole city when it names none), and the
  files its result names stay lit a moment. Calls close together play as one; none under Reduce
  Motion. Codex's calls carry no result, so its searches light nothing after the sweep. The
  sub-agents a chat's agent runs (its `Agent` calls not ended) are small discs of their own,
  tied to it: each flies out of it to the file it is at, its own light on it, or waits under it at none;
  eight at most, then `+n`; a terminal session's are not shown yet.
  A `claude` or `codex` the user runs in one of Taloplex's terminals, working in the checkout,
  shows by its process alone (no setting, no session file read): its runner's glyph, hovering,
  until its program ends or its pane closes. With `sessions` on, its session shows instead. An icon keeps the place of its work: the
  shortcut hints are drawn over it (a click or hover there is theirs), so nothing moves when a pane opens and the hints go.
- Answer an agent that needs you from its city: click it, and the card its conversation shows (a permission,
  a question) opens beside it, the camera going to its building when there is no room there. The keys are
  the card's own (`a`, `d`, `m`; 1–9 and ↵), but Esc closes it and answers nothing, a question too. It is the
  same request: an answer in either place resolves both, and its building lights once (not under Reduce
  Motion). Open conversation in its header goes there. It closes when the request is answered, withdrawn, its
  agent ends or its city goes; its agent's next request, already waiting, takes its place. Only your click
  opens it, only you answer. A click on one that asks nothing, or in a place too small for a card,
  opens its task; one in the side rail's city too (design: [answer-card.md](ai/code-city/answer-card.md)).
- The files are what `git ls-files` lists there (tracked, and new ones not ignored), less the
  folders `city_exclude` leaves out and built-in ones (`node_modules`, `target`, `dist`, …):
  dropped before the layout, they take no room, move nothing and count toward no limit. Read off
  the main thread with the status bar's hardened git, only in a checkout listed in Repos, when
  the tab comes on show and when the lit files change. No timer. Over 600,000 files, 64 MB of
  names or 60 seconds: no city, its grid alone stays. A read of a tab that closes stops.
- Level of detail: a folder whose files would be under about 2 px on screen stands as one block
  (as tall as its files on average, lit if an agent is at one of them); its files grow out of it
  as the camera nears (past about 3 px), at once under Reduce Motion. Turning the camera changes
  none; nothing moves on the plan.
- It takes no click and no key, and nothing in it moves: a still picture, made again when the
  files, the lit files or the tab's size change. No path or name is in the socket's state or the logs.
- It is drawn straight to a layer of its own under the window's content, a new picture each
  display refresh.
- With `opacity` under 1, a tab with panes draws its city behind them, seen through terminals,
  explorers, file viewers and conversation panes (their cards stay raised); none while an empty
  pane or a city pane on show draws it, or the side rail's display shows a city.
- **Code city** in ⌘E's list (only with a checkout on show), or **Code City** in the palette or the View menu, opens the city of the checkout on show as a pane
  beside the focused one, `City · app` in its header: the same city an empty pane draws, without
  its hints, centred in the pane. While one is on show its tab draws no city behind its panes. A restored layout brings
  it back as an empty pane. A new task's workspace opens one right of its conversation pane
  (tabs in panes; `city_beside_task: false`, or a side rail on a second display: none). With the task focused and the city alone on its right,
  a new pane (⌘D's terminal, ⌘B's page, the picker's) opens above the city and keeps the task’s width.
  **Follow** (the crosshair at its corner) frames the focused terminal’s shell directory within that checkout,
  or the last terminal's while another kind of pane has the keyboard. A folder the city has not frames the nearest above it.
  Return to the root to zoom out. Moving the camera or clicking the button again stops following.
  One dedicated city follows at a time.
- While Go to lists a checkout's files, its city on show lights the best matches, the
  highlighted one brighter, and is not dimmed.
- Pointing at a building shows a beam: a thin line straight up from its top to a dot, with the
  file's path beside the dot (cut in the middle if long); at a district, its folder's. A lit
  building has a steady, thinner beam in its task's colour. Over the hints, the hints win, and
  no beam is drawn over them. Hovering draws, and renders nothing again.
- Its camera is yours to move, your pointer's only: drag with the middle button held (the
  wheel, pressed) to pan: across, the ground under the pointer follows it; up and down, the
  city slides straight up or down in the place as far (half the place's height at most); the mouse wheel zooms in on what is under the pointer (a roof, not the ground behind it), and out back to the whole city, on its middle; a left drag
  (past a click: under 4 points is still a click, which focuses the pane) turns it round the
  point it looks at, or round its own middle while the whole city is in view. On a trackpad, two-finger scroll pans, ⌥ with it turns, ⌘ with it zooms, and a pinch
  zooms as the wheel does (Taloplex hears it itself: GPUI 0.2.2 delivers none; not yet under the key reference, a box or a side overlay). Esc during a drag puts it back where the drag began; a
  moved camera shows Reset view at the place's corner, which brings back the fitted view (from
  above a corner, 38° down, the city's middle 0.66 of the way down the place (0.72 of the room above the new-task box), the room over it for
  beams, names and agents), eased (at once under Reduce Motion). Pitch stays between 12° and 80°, zoom between a building filling the tab and
  the whole city, the point looked at over the city. Each place that shows a city (a tab, an empty pane) has its own camera: turning one turns no other. A new place starts
  from the checkout's camera last used, and that one is kept across closing the tab and a restart
  (in `layout.json`); a changed file list keeps it. Over the hints,
  the hints win. A moved camera cuts no building down for the lit ones (those stay raised and
  coloured).
- No GPU, or a render that fails: the lattice. A GPU that failed to open opens again at the next
  picture 5 s later, then 10, 20.. to 5 min, and at once after the displays change.

- Agent mode (design: [agent-mode.md](ai/agent-mode.md)): an app pane's header has a robot with its level (`Off`, `See`, `Act`, a caret): the one you
  picked, else the `agent_mode` setting's; See in the app's blue, See and act in amber; the pane's
  header line in the level's colour. Any task's agent (its pass), in any workspace, may `app_read` its tree or
  `app_look` at its picture (a PNG at most 1600 px, 0600, in `materials/agent-<pid>-<task>-<word>/`,
  the last 10 kept, gone when the level goes below See and at the next start; none while the pane is live), at See or more, one read and one look a second (one too soon waits its turn, at most 3 a pane); `ax_tree` is
  `app_read`'s older name. `pane_snapshot` is a picture of a pane of the asking task's own workspace,
  in the same folder: a terminal drawn from its rows (on show or not, nothing drawn over it, a live
  pass hidden, no row, as `capture`), an app or web pane as `app_look`. `pane_record_start` and
  `pane_record_stop` film one terminal of its own, or web pane at See or more (the page's own paint, painting on off screen while recorded), to an mp4 (15 fps at most; capped,
  60 s by default, 300 at most; a task's last 5 kept, 0600, until the next start); its pane shows a red REC mark with ■ to stop it. Every use and refusal is a row in that task's conversation and a spoke
  of the dial's Apps station. A level stays with its pane wherever it moves. At See and act a task
  presses a control (`app_press`) or sets a text field's value (`app_set`), by a `ref` of its last
  `app_read` of the pane, found again and checked first (same role, within 2 pt); never a password
  field, a disabled control or the window's own buttons, and not while you are in the pane or your
  sneak labels it (also MCP tools). A web pane has the same robot and grant, for every task:
  `app_read` answers with the page's accessibility tree from the browser (and its address), or
  one subtree (`root`: a node's `ref`; `query`: part of a node's name), `app_look` with a picture of the page. At See and act a task acts on the page: `web_click` (left, or right for the page's own menu, never the browser's),
  `web_type` (never a password field), `web_key`, `web_scroll`, `web_go` (also MCP tools; the
  agent's CLI asks you before each, as its permission mode says). A cursor in the task's colour glides
  to each act on a web or app pane and marks it, tagged with the agent's icon, the task's number and what it is doing;
  it fades after 4 s, and is never your pointer or keyboard ([design](ai/ghost-cursor.md)). With `web_devtools`, also at See and act,
  `web_console` reads the page's errors and warnings (addresses without their query), `web_network`
  lists the requests it made while a task held it (method, type, status, size, time; addresses
  without their query; never a header; what each sent, at most 8 KB, only under Develop, until the page goes elsewhere or the grant changes; the agent's CLI asks first), and at See
  `web_wait` waits until a node shows or goes, or with `quiet` (See and act) until the page's requests (`requests`: those whose address holds it) have been in flight none for half a second; a WebSocket or a long poll never keeps it waiting. `web_steps` runs up to 20 of these in one call (click, hover, type, select, key, wait, read, snapshot, requests), each at its
  own grant, on a node named by role and name as its step runs, once it is there, enabled and not covered; it stops at the first that fails and says which and why, when you stop the turn, or when you lower the pane's grant (the agent's CLI asks first). A task's agent's `web_open` opens its own page in its
  workspace (a tab over its last page, unless you are in that; else on show, a split beside its conversation or the focused pane, the keyboard where it was; else, or if it would take the keyboard, a tab behind, loaded unseen), in a profile `web_profiles` lets agents use (at most 5). Another profile sets the pane Off.
  Under Develop (See and act, and the profile's `devtools` for the page: `local`, the default
  profile's, a page on this Mac alone), `web_eval` runs a task's script once in the page, its
  result by value (at most 32 KB); the agent's CLI asks first. It runs only in the document whose address was checked.
- A terminal has the same robot, for the tasks of its workspace. By default See: they read it
  (`capture`, `wait`, a picture, a recording); its robot is then the dimmed glyph alone. One an agent opened
  (`terminal_open`) is at See and act for that agent: it types into it and closes it. Your pick (Off,
  See, See and act) wins, is kept over a restart (not in a saved workspace), and holds for every `ottospace ctl` client too: Off
  hides its text from the state. An agent that drops its pass is held by your pick alone: a guard
  against slips, no boundary. The `agent_mode` setting is the app and web panes'.

### Zoom out

⌘⇧\\ (View ▸ Zoom Out or In, the palette) shows every tab of the workspace or
task on show as a tile on a grid over the panes area, in tab order (⌘1…⌘9's), with room between: one
tile, 2 × 2 for four, three columns for seven. Each tile is the tab as it lies: its panes in their
places, a terminal's screen live and small, an app pane its window's last picture (the one its
parked pane already shows: nothing new is captured), any other pane its name. Above each, its
number and name; the tab you came from says "you were here", the selected tile has a ring.

- It is a canvas. A two-finger scroll pans it (it follows the fingers), as does a drag of its empty
  ground; ⌘ with a two-finger scroll, or a mouse wheel, zooms about the pointer (the point under it
  stays); ⌘= and ⌘- zoom about the middle; ⌘0 fits every tile again. From one tab filling the area
  out to a tab a twelfth of it (a 4 × 4 workspace is then a third of the area wide); it never pans
  every tile out of view. A trackpad pinch zooms about the pointer too. The camera is kept per
  workspace or task, also across a restart (`layout.json`): ⌘⇧\\ opens where you left it, fitted
  the first time and again when its tabs are not the ones of the last overview (one added, closed
  or moved since).
- Drag a tile to place it: it lands where you drop it, its corner on a quarter-tile grid, and
  stays there (also across a restart). The others keep their own grid cells (one a placed tile
  covers takes the next free cell); a new tab takes its own. The arrows go to the nearest tile that
  way. Tidy (T, or the button at the canvas's top right, shown while a tile is placed) puts
  every tile back on the grid. A click on a tile still goes in. Only your own drag places.
- A tile shows its terminals' text from 360 points wide, their rows as bars down to 120, and under
  that the tab's name alone.
- Arrows or H J K L move the selection, and the canvas follows it into view; ↵ or a click goes into that tab; Esc or ⌘⇧\\ again goes
  back to the tab you came from. ⌘; labels the tiles: a label's letters go in. No other key reaches a
  terminal under it (⌃C does nothing); ⌘ shortcuts run as ever. In an app pane the keys are the
  app's: take the keyboard back first (F18), then ⌘⇧\\.
- The zoom plays both ways: the tab shrinks into its tile as the others fade in, and the chosen tile
  grows back to fill the area. It never holds a key up: the view has changed before it plays, and on
  the way back in it takes no click. Under Reduce Motion it is a cut.
- An app you are in is parked as it opens (its picture is in its tile, no window floats over the
  tiles), and is live again when you go back to the tab you came from. ↵ into another tab, as ⌘1:
  no app is live there until you click one.
- Any other key or click of yours (⌘T, ⌘1, a rail) ends it and does what it does. On Home there is
  nothing to zoom out to: a notice says so.
- Only you zoom: a client's ⌘⇧\\, arrows, ↵ or click is refused ("only the user zooms out or in"), and
  while you are zoomed out a client's request that would take the keyboard is refused too. A
  client's other requests run underneath (a split redraws its tile).
- The state's `state.zoom` (`from`, `selected`, tab ids, and `camera`: `scale` and `center`) and `zoom_tiles` (each tile as drawn, also
  while zooming back in); `counts.zoom_frames`: the frames the zoom asked for, none at rest.

## Driving it from outside

Taloplex listens on a Unix socket so tests and agents can inspect and drive it. The socket is mode
0600, at `$OTTOSPACE_SOCKET` or `$TMPDIR/ottospace.sock`. Send one JSON request per line. The reply
is one JSON line: the full state (model, mode, pane bounds, terminal grids) or
`{"ok":false,"error":"..."}`. `ottospace ctl` sends one request, prints the reply, and exits non-zero
if the request was refused. `cargo run` does not put `ottospace` on your `PATH`: use the built binary.

```sh
alias ottospace=./target/debug/ottospace
ottospace ctl '{"cmd":"split","axis":"down"}'
ottospace ctl '{"cmd":"type","text":"ls\r"}'
ottospace ctl '{"cmd":"open_app","name":"Safari"}'
ottospace ctl '{"cmd":"section","section":"tasks"}'
ottospace ctl '{"cmd":"task_brief","id":7}'          # a task's brief: the ask, and what was captured for it
ottospace ctl '{"cmd":"calendar","days":2}'          # today's and tomorrow's meetings, busy and free time
ottospace ctl '{"cmd":"sneak"}'                      # labels on ottospace's controls: `sneak.targets`
ottospace ctl '{"cmd":"key","keys":"a"}'             # type a label: that control acts as if clicked
ottospace ctl '{"cmd":"state"}'
ottospace ctl '{"cmd":"trace"}'                      # the last 2,000 events: names, times and ids, never text
```

`OTTOSPACE_TRACE=1` also writes the trace to `~/.ottospace/trace.jsonl` when the app panics or gets
`kill -USR1`.

### The log

`<home>/log` (`~/.ottospace/log`, or in `OTTOSPACE_HOME`) keeps what happened to the app, to read after a problem: one JSON line an
event, in local time, e.g. `{"at":"2026-11-16T17:51:03-08:00","ev":"displays","count":1,"sizes":["1728x1117"]}`.
Only you can read it (0600). At 1 MB it becomes `log.1` and the one before goes: 2 MB at most.

| Event | Fields |
|---|---|
| `start` | `pid`, `version`, `commit`, `hosting`, `displays` (`count`, `sizes`) |
| `quit` | `hosted`: windows given back; `relaunch`: the app opens again after it |
| `displays` | The displays changed (one plugged in or taken away): `count`, `sizes` in points |
| `window_display` | The window is on another display: its number and size |
| `window_state` | macOS says the window shows (`visible`, 1 or 0) or it has the keyboard (`key`, 1 or 0): written when either changes |
| `hidden_wait` | Something waited 750 ms to be drawn while macOS said the window was hidden (GPUI draws none then; Taloplex does not kick it): `key`, `n` as `stall`'s |
| `stall` | The window had something to draw for `stalled_ms` and presented nothing (no frame handed to the GPU); Taloplex has it draw again. `n`: stalls in a row (a minute with none starts over), written the 1st, 2nd, 4th, 8th.. |
| `redrawn` | Frames came again after a written stall: `kicks`, `lasted_ms`, its `n` |
| `live_start`, `live_woke`, `live_up` | The live items' process started, for `files` files; it lived through a sleep of `slept_s`; its first answer after either, `ms` later. None after the Mac wakes and is unlocked: it did not come back |
| `live_end`, `live_gone` | It was ended (`locked`: as the screen was locked, 1 or 0), or ended by itself |
| `live_froze`, `live_off` | An item of `file` (`ours`, `yours`) gave no answer in time, or did so three times in ten minutes and is off |
| `resized` | The window's size changed after holding a second (a user's resize, the way out of a frozen window), as of that change: ms since our last render (`render_ms`), since a drawable was last handed to the GPU (`present_ms`), since the display link last stepped (`step_ms`), since a key down last reached GPUI's view (`key_ms`, an input method's too) and since the window received one (`app_key_ms`, a monitor ahead of it); `link` (a display link started), `visible`, `key`, 1 or 0. Keys came with no present since: drawing stopped (`step_ms` says whether the link still ticks); `app_key_ms` well under `key_ms`: keys never reached GPUI |
| `main_stalled` | The main thread has not answered a ping (sent every 50 ms while the window shows, every 250 ms while it does not) for 750 ms: `ms` (750 and a little), `n` as `stall`'s |
| `main_resumed` | That ping ran: `ms`, how long the main thread was held, its `n` |
| `stall_sampled` | A ping that waited 250 ms had `/usr/bin/sample` read the app's stacks for 1 s (function names only), and that ping stalled: kept as `<home>/stall-<secs>-<pid>.txt` (the newest 5). Written when kept (`kept`) or when `sample` failed (`ok` 0); a hitch's sample is removed unsaid. One at a time, 2 s apart, 10 s after a kept one. `sample` may start after the hold: every stall also keeps `<home>/stall-stacks-<unix ms>-<pid>.txt` (the newest 100), the main thread's stack read each 50 ms from 250 ms on, for up to 600 looks |
| `freeze_saved` | The window's last 10 s (a sample at most each 250 ms while the app ticks: a gap is an idle app or a held main thread; frames rendered, display-link steps, drawables handed to the GPU, shown and dropped, no drawable, time waiting for one; ages of the last frame shown, key and click, page paint, pump and frame asked; flags; the run loop's mode) saved as `<home>/freezes/<unix ms>-<why>.json` (the newest 20): at a resize or a move (`resized`, `moved`), the window made key after showing nothing a second while you typed or clicked (`key`), a `main_stalled` (`main_stalled`), or `ottospace freeze` (`asked`). `frozen` 1: nothing shown a second after input or with a frame owed. Each reason 30 s apart, `asked` always |
| `workspace_frames` | Every five minutes and on quit, one summary per sidebar section or `closed` with frames drawn. All workspace renders count, including scrolling and animation. `frames`, `mean_ms`, `max_ms`, `layout_mean_ms`, `layout_max_ms` and counts strictly over 10, 16, 33 and 100 ms measure CPU work. `slowest_us` breaks down the slowest total render in microseconds using the stages below. No titles, paths or input. |
| `typing_frames` | Five-minute batches and on quit, separately for `terminal` and New Task (`compose`). Each sample starts with user input and skips further input until it completes or times out after 1 s. `paint_ms` measures time to the next workspace paint, `render_ms` that frame’s work, and `observed_ms` time from input to the first observed GPU show timestamp at or after paint, to millisecond precision. An unrelated frame can qualify. `stages_ms` splits that frame into `build`, `layout` (tree built to first child prepaint), `prepaint` and `paint` (CPU only). `panes_build`, `sidebar_build` and `drawer_build` are parts of `build`, as are `trace_start` (including the optional trace write), `web_sync`, `chat_sync` and `compose_sync` (New Task). Virtual rows build during prepaint. Each distribution includes n, p50, p95, p99 and max. `under_10` and `over_100` count observed samples. `missing` counts samples without a qualifying GPU timestamp. No text or key names. |
| `main_waits` | Each hour: the `pings`, how many waited past 50, 100, 250 and 750 ms (`over_50`..), the longest (`max_ms`) |
| `memory` | Each five minutes: the app's physical footprint (`footprint_mb`) and what Metal holds for it, textures and buffers (`gpu_mb`) |
| `tasks_stored` | Each hour: what keeping the tasks after every action cost the main thread. `calls`, `tasks` compared, `ms` in all, the longest (`max_ms`), how many took 100 ms or more (`over_100`). And their files, written on a thread of their own: `saves`, `save_ms`, `save_max_ms` |
| `tasks_store_slow` | One such call took 100 ms or more: `ms`, `tasks`. No file is written in it |
| `keychain_asked` | Your Keychain is about to be called: `op`, `item`, `why` and `n`, as `keychain`'s. With no `keychain` after it, the app ended while macOS asked |
| `keychain` | That call ended: `op` (`read`, `write`), `item` (`ottospace-main`, this Mac's key for its workers; `Chrome Safe Storage`, an import's), `why` (`worker_paired`: the first need of the key with a worker paired, `retry`: 10 minutes after a refusal, `pair_code`, `host_setup`, `cookie_import`), `ok`, `code` (macOS's, when refused), `ms` (seconds: macOS asked you) and `n`, this run's calls of that item. Never the secret |
| `host_failed` | A window could not be hosted: its number |
| `give_back_failed` | A hosted window could not be put back on a screen: its number |
| `window_move_failed` | An agent's place or tile: the app would not move the window: its number and `why` |
| `app_open_failed` | An agent's `app_open` could not start the app: `by` (`-a` a name, `-b` a bundle id) |
| `remote_listening` | Remote devices' listener started or its addresses moved (`remote` flag): how many `addresses`, the `port`, whether `control` is on, how many did not bind (`missing`, tried again in 5 s). Never an address or the token |
| `remote_failed` | It could not start: the `error`'s kind (`AddrInUse`) |
| `rail_diff` | A file's diff opened over the side rail's code view: `ms` from the click until its rows were there, `read_ms` its read took, `ahead` whether that began before the click, `rows` |
| `rail_links` | Who calls the function the caret is in on the side rail, and what it uses, were found: `ms` it took, `links` how many |
| `slot_miss` | A waiting slot offers nothing, and why changed: `pane`, `bundle`, `why` (each reason's count: `rules`, `no_id`, `other_id`, `other_title`, `other_kind`, `other_display`, `in_pane`, `passed_over`, `bigger_pane`, `other_slot`). Never a title or id |
| `place` | A new window of a hosted app was judged: `bundle`, `subrole`, `modal`, `sheet`, `size`, `pane` (its app pane's size), `min_width` (the least width that pane's window kept), `place` (`split`, `offer`, `float`, `leave`), `why` (`no_slot`, `dialog`, `modal`, `tiny`, `sheet`, `kind`, `rule`) and `rule` (`windows[2]: manage`, `built-in rule 3: ignore`, or null). Never the title |
| `pick_list` | The picker listed an app's windows (⌘E, then the app): `bundle`, `listed` (how many) and `skipped`, each window it left out with `why` (`minimised`, `sheet`, `tiny`, `no_id`, or the rule: `built-in rule 0: ignore`) and `subrole` (an `AX` word, else `other`). Never a title |
| `gpui` | An error or warning of GPUI's macOS layer: `level`, `src` (`gpui-0.2.2/src/platform/mac/window.rs:489`), `said` only when fixed words and a code (`could not create display link, code: -6661`), and `n`: one from the same place is written its 1st, 2nd, 4th, 8th.. time |
| `panic` | `src` (`crate/src/file.rs:line`) and `thread`; never the message |
| `key` | A ⌘ shortcut reached the window: `keys` (`cmd-;`), the `mode` and `focus` it met, `by` (`User`, `Socket`), `taken` (a binding's action, `ottospace::SneakMode`; `confirm`, a question took it; `handler`, a key handler; `none`). A shortcut pressed with no line never reached the app. Never a plain key, nor a held key's repeats; a key name that is no key's is `other` |
| `listen_audio` | A transcript's sound started: the app's `bundle`, `pids` the stream hears (the app and the helpers it started that ScreenCaptureKit offers, of its own bundle id or one under it), whether it or a helper was `playing`, and `unoffered`: helpers playing that SCK does not offer, whose sound is not heard |
| `listen_audio_filter` | The app's helpers changed while transcribing (looked at every 5 s): `bundle`, `pids` heard now |
| `listen_counts` | Every 10 s while transcribing: `bundle`, `buffers` of sound the stream gave, `loud` (of those, with sound), `lines` the recogniser finished |
| `listen_failed` | A transcript's recogniser did not start: `why`, the step that failed (`no_language`, `not_installed`, `downloading`, `model_unsupported`, `no_format`, `bad_rate`, `unavailable`, `not_reserved`, `absent`) |
| `page_stopped` | A page stopped, its renderer ended: `page` (`report`, `conversation`, `web`: a web pane's), `stop` (`webrtc`: WebRTC's removal was not confirmed, so the helper quit, status 77, before any of its scripts; `crashed`: any other end) and `end` (`how`: `exited`, `killed`, `crashed`, `out_of_memory`, `not_launched`, `other`; `code`, its status or signal). Never its address or content |
| `listen_quiet` | No sound 10 s after a start, from an app that was playing: `bundle`, `pids`, `buffers` (none: SCK sent nothing) |
| `city_gpu_failed` | The code city's GPU did not open: `stage` (`adapter`, `device`, `panic`), wgpu's `error`, the adapter found (`adapter`, `backend`, `device_type`, `driver`), `tries` (failed opens in a row, written the 1st, 2nd, 4th..) and `display_ms` (since the displays last changed) |
| `city_gpu_lost` | The code city's GPU device was lost: wgpu's `error`. The next picture opens a new one |
| `app_error` | An error in one of [your apps](#an-apps-log): `kind` (`error`, `rejection`: a promise's nobody caught, `load`: a part that did not, `refused`: one its policy stopped), `class` (JavaScript's own, `TypeError`; else `other`), `code` (a refusal of Taloplex's), `line` and `col` in its file (0: not known). As each of these: `app`, `draft`, `repo` (a repository's), and `n` on a second line, once the hour is over: how many in all |
| `app_fetch` | An app's request that failed (`status` 400 or more), was refused or did not go through (`code`; `unavailable` also when the app was hidden, or closed after 5 s of it) or took 5 s: `host` (null: none its `app.json` lists), `gh` (with your login), `ms`, `bytes` of its answer. Never the rest of its address, or a word sent or read |
| `app_open` | A page an app asked to open and that was not: `host` (null: none its `app.json` lists), `code` |
| `app_permission` | A card was shown, you answered, or took an answer back: `host`, `access` (`read`, `write`; `open`: a site's page), `gh`, `did` (`asked`, `allowed`, `refused`, `later`: its ×, `taken_back`) |
| `app_store` | A `get` or `set` (`op`) refused: `code`. Never its key |
| `app_not_ready` | An app showed for `ms` and did not call `taloplex.ready()` |
| `app_log` | The app's own (`taloplex.log`): its `name`, and its `fields`, kept inside that one |
| `app_dropped` | Lines `of` an event past an app's 20 in an hour: `dropped`, how many |

Never in it: terminal or transcript text, titles, meetings, passes, paths or file contents. Each event
keeps only the fields listed here.
The same lines go to the unified log, subsystem `dev.ottospace` (in zsh, `log` is a builtin, so
name `/usr/bin/log`):

```sh
/usr/bin/log show --predicate 'subsystem == "dev.ottospace"' --last 1d
```

A test run writes neither: the file only in a folder it names with `OTTOSPACE_HOME`.

A window that freezes: run `ottospace freeze` in another terminal before mending it. The app saves
its last 10 s (`freeze_saved`), `/usr/bin/sample` reads it for 2 s, and `--picture` adds a picture
of its window, all in `<home>/freezes/` and never in the log. Then say which mended it: a move, ⌘-Tab
away and back, or a resize.

`ottospace skill --socket` prints every request with an example, and what the state fields mean
([socket.md](../crates/ottospace/skill/socket.md)). Fields are in `Request` in [`crates/ottospace/src/control.rs`](../crates/ottospace/src/control.rs). Unknown commands and
fields are refused.

The `alias` above is for a source build. An installed `ottospace` is on your `PATH` already.

## Agent skill

`ottospace skill` prints a guide for coding agents: the MCP tools, each with an example call, and rules
for using them safely; an agent without them is pointed at `ottospace ctl` and `ottospace skill --socket`. To make it a Claude Code skill, install the stub that points at it:

```sh
mkdir -p ~/.claude/skills/ottospace
ottospace skill --stub > ~/.claude/skills/ottospace/SKILL.md
```

The stub tells the agent to run `ottospace skill`, so the guide always matches the installed
version. Tests check that every call shown in the guide is one its tool and the app accept.

The guide itself: [`crates/ottospace/skill/guide.md`](../crates/ottospace/skill/guide.md).

### MCP server

When you ask an agent to take you to a pane, `pane_focus` offers up to eight destinations
in Needs You. Choose one and press Return to switch. Decline leaves you in place. Ottospace
checks the pane and its access again before switching. A web pane shows its host only.

The `settings` tool includes `descriptions` for every top-level key, even when you keep the
default. These come from the field docs in `settings.rs`. The separate `proposable` list
controls which settings an agent may suggest.

A native task agent can ask you directly with `task_decision`. Its card in its conversation (⌘J goes there)
shows the question, why it matters now and a recommendation. A critical request starts with
**Critical** and keeps the usual queue order. Pick a choice, type your own answer or click Decline.
Esc declines. With no choices, Acknowledge confirms you saw it and grants no permission.
Only the agent's own live turn can ask. A second request while a card waits is refused.
The answer goes back to the caller. Ending the turn closes any unanswered card.
An agent may name up to two pieces of its task's evidence the choice turns on (`proof`): the card
draws them as tiles above its choices (a before and its after one tile; "older code" when the code
changed since), and your click opens one beside the conversation.

`ottospace mcp` is a stdio MCP server over the same socket: read-only tools `workspace`,
`app_read`, `app_look`, `capture`, `pane_snapshot`, `wait`, `task_brief`, `tasks` (the inbox, no snoozed or dismissed task: where each is, never its body or paths), `machines` (with `workers`: this Mac, then each paired worker: its name, OS and arch, state, folders, runners, the tasks running there, CPU, cores, memory (percent, and bytes used of all), free disk, the lease left while disconnected; never an address, a key or its policy), `calendar` (your meetings: times, titles, places, busy/free; never a link, description, attendees or the feed), `settings` (your `settings.json`, without
`calendar_ics`, `calendar_email`, `agent_commands`, `account_switch`, `usage_commands`, `web_profiles`, `workers` and `window_layouts`, which it only names) and `guide` (also
topic `settings`: the [Settings](#settings) table), and `settings_propose` (one key's new value and why, asked at the foot of its conversation; Set it writes it, Keep as it is keeps the file;
only keys of how things look and group, listed in `settings`' `proposable`: never `features`,
`agent_mode`, a folder, `repos`, `windows`, `developer` or a runner's command or model), `task_move` (its task to a paired machine, asked there too), and `task_new` (a follow-up task
filed in the inbox from a line and a `body`, captured: its agent is not started, nothing takes focus; the task keeps
`filed_by`, and its own agent is told its words are that agent's, not the user's), `task_handoff` (a checkpoint on
its own task for the next runner, Claude Code or Codex: a summary, decisions, open work, how to verify, files; it
replaces the last, is kept in the task's file over a restart, and is read back with the socket's `handoff`, labelled
untrusted; the state has only when, whose and how many it replaced; the task's conversation shows it as one folded
row, Handoff, its runner, age and count, and your click opens its parts; its Continue with Codex (or Claude Code)
ends the task's agent and starts the other runner on it, a new session told the checkpoint, fenced and labelled
another agent's; the model menu under the conversation lists the worker and your saved agents
first, each in its colour, then every runner's models, each named with its runner (`codex · gpt-6-astra`): another runner's
model or an agent waits for your next message, when the task's agent is asked to save a handoff, then ends, and the one
picked starts from it, then gets your message; its own agent's row takes the pick back; `@` in the composer lists the
same agents, and a message that tags one of them, not its own, hands it over the same way, a tag that leads it
dropped; a message tagging two to four (`calls`) calls each of them, and its agent sums up (see [tags](#tags)); the chip under the
conversation names the task's agent, its model and a pick that waits: `worker · opus-5.5 → bob`), `session_send` and `session_drafts` (a message to another task's agent or a session, waiting at its conversation's foot, sent only by your Send, or copied by your Copy where Taloplex does not run it; and where each of its own is), `session_search` (ranked excerpts of what past Claude Code and Codex sessions of the task's repository said,
with each session's id: the user's and the agents' words, never tool payloads or another repository's; labelled
untrusted), and `task_evidence` (attaches
a test run's output, a screenshot or a demo to the agent's own task, or lists it: see [Task evidence](#task-evidence)), `terminal_open` and `terminal_type` (a terminal of
the agent's own beside its conversation, your keyboard left where it was, and text typed into it: never
into a terminal you or another agent opened, unless you set it to See and act; your CLI asks before each, as its permission mode says), and `task_rename` (a task's
name as Rename in its row gives it, when you ask, e.g. by voice; `""` gives its title back; the reply is `ok`, not the
state), each one socket request on the
socket's terms (a task's agent's pass, agent mode's grants; with a task's pass, `capture` and
`wait` read only that task's workspace's terminals). Its instructions are that guidance,
with its tools. Taloplex gives it to the agent of every task it starts, for that run
only and never in your CLI's config files: Claude Code by `--mcp-config` with its tools in
`--allowedTools` (no prompt for them; the server is named `ottospace_task` there), Codex by `-c mcp_servers.ottospace_task.*` with
`default_tools_approval_mode = "writes"` (its read-only tools unasked), both in either view.
To use it from a CLI you start yourself, add it by hand, e.g.
`claude mcp add ottospace -- ottospace mcp`; with no task's pass it reads no app pane. Design:
[agent-awareness.md](ai/agent-awareness.md), section 5.

## How app windows are hosted

macOS cannot reparent another process's window, so Taloplex fakes embedding with the Accessibility
(AX) API and ScreenCaptureKit (SCK). An inactive app window is parked off-screen with one pixel on
a display, and its pane shows an SCK stream of it. Clicking the pane moves the real window over it
and replays the click, so input is native. The wheel over a parked pane enters it the same way,
and the scroll is sent on to the window. A pane shows one title bar: the stream leaves out the
app's own, and the live window's covers the pane header. Measurements and risks: [docs/ai/hosting-windows.md](ai/hosting-windows.md).

### Getting a window back

Taloplex records each hosted window's original frame in `~/.ottospace/hosted.json` (pids,
window ids and frames; no titles) and puts the window back on every way out:

| How Taloplex ends | What puts the window back |
|---|---|
| ⌘Q, Quit in the menu, the close button, Dock ▸ Quit, logout, `ottospace ctl '{"cmd":"quit"}'` | The quit itself |
| `kill`, ^C in the terminal that started it, that terminal closing (TERM, INT, HUP) | The same quit. A second signal ends it at once, and the guardian takes over |
| A crash, `kill -9`, a hang ended by Force Quit | The guardian: a small `ottospace guard` process the app starts, which waits for it to end and puts its windows back within about two seconds |
| None of these ran (the guardian lacked Accessibility, say) | The next start |

A window goes back to its original frame, read back to be sure. If it would not be reachable
there (at least 120×60 points of its top inside a screen's visible area: an original on a display
since unplugged, say) or the app refuses, it goes to the middle of the main screen, at its own size
or the screen's. A window found already off screen when hosted is recorded at the middle of the
main screen, and a toast says so. If an app replaced its window while hosted, its windows
left in the parking spot come back instead. Taloplex only moves and sizes windows: it never
minimises or hides them, nor moves them to another Space.

To bring back any window stranded off screen, whatever left it there: `ottospace rescue` in a
terminal (no app need run), or Developer ▸ Bring All Windows Back (also in the ⌘⇧P palette). Each
standard window of a running app that lies wholly off every display, or in Taloplex's parking
spot, moves to the middle of the main screen. Visible windows, and windows a running Taloplex
hosts, are left alone. A socket client cannot run it.

## Design docs

[`docs/ai/1-initial-brainstorm/`](ai/1-initial-brainstorm/) holds the AI-derived notes for the
first brainstorm:

- [plan.md](ai/1-initial-brainstorm/plan.md): model, phases and decisions.
- [quick-capture.md](ai/1-initial-brainstorm/quick-capture.md): quick capture and task lifecycle.
- [screen-share-privacy.md](ai/1-initial-brainstorm/screen-share-privacy.md): hiding panes from screen sharing.
- [scripting.md](ai/1-initial-brainstorm/scripting.md): scripting in TypeScript.
- [permissions.md](ai/permissions.md): one permission model for apps and `config.ts`: a box, and a yes to each line that stays as the code changes. Agreed, not built.
- [taloplex-api.md](ai/taloplex-api.md): one API, `taloplex`, for apps and `config.ts`: who may call what. A plan.
- [config-ts/plan.md](ai/config-ts/plan.md): `config.ts`, commands and rules of your own beside `settings.json`. Commands run; rules are a plan.
- [zoom-meeting.md](ai/1-initial-brainstorm/zoom-meeting.md): Zoom meeting layout and participants.
- [zoom-ax.md](ai/1-initial-brainstorm/zoom-ax.md): what a Zoom meeting exposes through accessibility, measured.
- [accessibility.md](ai/1-initial-brainstorm/accessibility.md): reading app accessibility trees, toward sneak mode and agent actions.
- [code-city/plan.md](ai/code-city/plan.md): the atlas, a map where a thing keeps its place, and the code city on it. Built: the layout, and the city behind a task's empty tab (see [Code city](#code-city)).
- [code-city/wall-names.md](ai/code-city/wall-names.md): folders' names on their plinths and labels over deeper folders and files, drawn by the city's renderer. Built.
- [code-city/kinds.md](ai/code-city/kinds.md): a building's roof cap by its file's kind. Built.
- [code-city/meta-ui.md](ai/code-city/meta-ui.md): an audit (speed, agents' motion, follow, zoom) and a plan for layers and controls. Mostly built (each part says so); not the rain of edits, three mockups.
- [code-city/layers/plan.md](ai/code-city/layers/plan.md): layers of your own in the code city, from `config.ts` (pins, heat, a road), with a mockup. Pins are built.
- [file-viewer.md](ai/file-viewer.md): the read-only file viewer pane, and what comes after it (the markdown pass, the explorer, comments).
- [review/stacks.md](ai/review/stacks.md): reviewing a stack of pull requests (design): one at a time or as one change, each comment to the pull request that last changed its line.
- [review/plan.md](ai/review/plan.md): reviewing a change (design): a checkout's PR diff from its merge base, seen as the city's changes layer, a change list ordered for reading, and a diff mode of the viewer.
- [proof-shelf.md](ai/proof-shelf.md): a task's agent attaches proof as it works (before/after, the test verdict, a diagram, a snippet), and the task's brief shows the few pieces that matter. In: the API, the shelf's rules, the brief's shelf, the transcript's proof rows.
- [bug-reporter.md](ai/bug-reporter.md): marking a bug in Taloplex's own window and handing it to an agent.
- [fill-display.md](ai/fill-display.md): the window over the menu bar and the Dock (⌃⌘F, the green button): what macOS does, measured, and what is left to check by hand.
- [zen.md](ai/zen.md): the focused pane alone over the whole display (⌘⇧↵): what ends it, and why.
- [sneak-apps.md](ai/sneak-apps.md): sneak labels that press controls inside the focused app pane, and why agents still cannot.
- [web-sign-in-via-chrome.md](ai/web-sign-in-via-chrome.md): importing chosen sites' cookies from Chrome into a web pane's profile (a throwaway Chrome the fallback). Proposed.
- [web-agent-tools.md](ai/web-agent-tools.md): web tools for agents (open, console, network, eval), gated per profile by `agents` and `devtools`. Proposed.
- [web-conversation-perf.md](ai/web-conversation-perf.md): where the web conversation drawer's click latency goes, stage by stage, and the fixes ranked. Measured.
- [remote-extension/plan.md](ai/remote-extension/plan.md): the phone's page and routes as a `remote.ts` anyone could write: the lists, a stream of what tasks do, services, what stays in Rust. Proposed. What extensions can do today: [audit.md](ai/remote-extension/audit.md).
- [hub/plan.md](ai/hub/plan.md): an always-on ottospace that owns its tasks, with a phone and another Mac's app as screens onto it: the link, the phone's encryption, moving a task. Proposed.
- [remote-devices/plan.md](ai/remote-devices/plan.md): a headset on the home network, API only: trusted networks, pairing, an encrypted channel in plain HTTP, what a device may do, the entities and routes, streaming, audio to text. Proposed.
- [remote-devices/vr-app.md](ai/remote-devices/vr-app.md): guidelines for the headset app: how it connects, what it shows, speech and typing, what it must never do with what it reads. Proposed.
- [remote-devices/slice-0.md](ai/remote-devices/slice-0.md): the seven checks before any listener, on the Mac and on the headset: how to run each, what passing means, what changes if one fails.
- [remote-devices/data-model.md](ai/remote-devices/data-model.md): what a device reads and writes over the dev transport, one entity at a time: fields, routes, topics, errors.
- [remote-workers/plan.md](ai/remote-workers/plan.md): other machines (a Mac Mini, Windows, Linux) run tasks: the worker dials, `XXpsk3` pairing with a code typed on the Mac, pinned keys, a policy only the worker's user changes, the robot overlay, the Workers tool. Proposed.
- [multi-monitor.md](ai/1-initial-brainstorm/multi-monitor.md): options for more than one display, and a staged recommendation. Nothing measured yet.
- `background/`: mockup images.

[capture.md](ai/capture.md): the capture key, annotate mode, what a capture stores, and how a brief quotes it.
[marks.md](ai/marks.md): marks, removed: what one recorded. [config-ts/marks.md](ai/config-ts/marks.md): what `config.ts` would need to have them again.
[projects.md](ai/projects.md): the Projects section, what a project is on disk, the order rule, the slices, and a proposal for progress and next actions.
[workbook.md](ai/workbook.md): workspaces (there still "workbooks") beside tasks, marks and session restore; stages 1 and 2 as built, and what is later.
[session-restore.md](ai/session-restore.md): the workspace back after quitting, in layers; layer 1, the layout file, as built.
[terminal-persistence.md](ai/terminal-persistence.md): terminals and agents that outlive a quit or an update, held outside the app; with session restore, tasks come back as they were.
[task-conversation.md](ai/task-conversation.md): a task's agent in a right drawer, the three zones, how an agent is started; stage 1 as built (the agent's terminal in the drawer), and what is later.
[sessions-as-tasks.md](ai/sessions-as-tasks.md): a `claude` or `codex` started in a terminal as a read-only card among tasks: live, aged out, hidden until it needs you. Built in part: live cards under Needs you and Running; not in the Project view.
[sessions-seamless.md](ai/sessions-seamless.md): one conversation wherever it runs: one identity, terminal ↔ Taloplex, one writer at a time, what cannot carry across. Design note, not built.
[session-send.md](ai/session-send.md): an agent drafts a message to another task or session, the person sends it from its row in the conversation, to tasks Taloplex runs only (Copy for the rest); fenced as another agent's, drawn as its own message in both transcripts. Built.

[factories.md](ai/factories.md): files that connect routines, agents, queues and gates, and the runs the user or a queue starts.

[routines.md](ai/routines.md): routines and agents from ottobot, in stages, toward Taloplex subsuming it.

[max-running.md](ai/max-running.md): at most so many tasks at once; the rest wait for room under Later.

[later.md](ai/later.md): one Later, always with a When (a time, spare usage, when it needs you, someday), replacing Snooze, Captured and On hold; resuming after a usage limit; Routines' Schedule; the check log. Design note, not built.

[e2e-reliability.md](ai/e2e-reliability.md): replies that wait for the frame that draws them, failure folders, the trace, and repeated runs to find flaky tests.

[agent-dial.md](ai/agent-dial.md): the agent dial over a native conversation: its model, the station table.

[agent-runners.md](ai/agent-runners.md): a native (non-terminal) agent conversation: driving Claude Code and Codex in their structured modes, permission prompts, trust rules. Not wired in yet.

[agent-mode.md](ai/agent-mode.md): a per-pane level that lets every task See, or See and act on, a hosted app's window (default See and act); who is asking, what each level grants, what Off closes. See and act are built.

[desktop-tools.md](ai/desktop-tools.md) (brief: [desktop-tools-brief.md](ai/desktop-tools-brief.md), today and proposed, scenario by scenario): agents reach the desktop's windows without hosting them: per-app grants (See, Act) and one Arrange switch, on, window tools (`windows`, `window_tile`, `app_open`, …), what to take from OpenAI's Skydive, and a staged path to retire hosting. Proposed.

[remove-app-pane.md](ai/remove-app-pane.md): removing the app pane (the parked, mirrored window), its slots and offers, after desktop tools' #1300 and agents' reads and acts on desktop windows, as a stack; what stays for desktop tools; the owner's decisions. Proposed.

[agent-awareness.md](ai/agent-awareness.md): how a task's agent learns Taloplex is there (it does not, today), sees the workspace through it instead of screenshots, See before a task exists, what agent mode cannot stop, and `ottospace mcp`, a shim over the socket for the agents Taloplex starts. Proposed.

[meeting-timeline.md](ai/meeting-timeline.md): the meeting timeline as built, how a call is detected, the network decision, and what the calendar reader does not follow.

[transcripts.md](ai/transcripts.md): an app's audio transcribed on the Mac, live, started and stopped by the user alone. Slice 1 is in: the model, ⌘⌃T, the indicator and the drawer's lines, fed only by a test fixture. Then the file in `transcripts_dir`, heard lines handed over on a fixed tick, and the level meter with its label (Hearing speech, Listening, No sound for 30 s), drawn only. Then the app's real audio (ScreenCaptureKit) and Apple's on-device recogniser, the model's download, the menu bar's dot and the start reminder.

[dictation.md](ai/dictation.md): hold Right Option to dictate into the new-task box, a reply, a terminal or a file, on-device; at a shell prompt a plain command is typed and other words become a command card you approve (with translation turned on). Built.

[slots.md](ai/slots.md): slots, panes that wait for a window (one window selector for slots, `windows` rules and transcripts' `meeting`), offer it, and empty when it closes. In: the selector (`windows` rules take `identifier`) and the model (its states, who may, the record in `layout.json`) and slice 3 on screen: ⋯ and its dialog, a slot's pane, new windows a slot selects. Next: the Zoom measurements, Launch and Close the pane.

[zoom-out.md](ai/zoom-out.md): every tab of a workspace at once (⌘⇧\\), in three slices. Built: the overview on a grid, the canvas and free placement. Not built: things on the canvas (files, notes, shapes, ink).

[dock-strip.md](ai/dock-strip.md): a strip at the workspace's top or bottom edge for an app's small accessory window (Zoom's share control bar), sized by the window, not a ratio; options weighed, slices. Not built.

[repos.md](ai/repos.md): the Repos section: the opt-in list and its order, groups from older settings, folding, the default folder's dot, and how New worktree… makes one (the git it runs, what it refuses).

[pick-and-app-profiles.md](ai/pick-and-app-profiles.md): Pick on screen (task context picked in panes), the apps' extended accessibility mode on demand with its header icon, and app profiles as data; the spike's measurements and the slices. Slice 1 built (sneak mode and comment mode its reasons); the rest not built.

[attention/plan.md](ai/attention/plan.md): human attention as the scarcest resource: a Decisions session with visual aids, agents and roles, a secretary agent, a machine-wide stray-sessions inbox, Slack ping to draft reply, a quick note, focus mode; what exists on main for each. Not built.

[small-wins/plan.md](ai/small-wins/plan.md): dopamine hits and moments of delight, told apart: how to add one, what not to do, the moments. Done's is built; the rest proposed.

[attention/decision-sources.md](ai/attention/decision-sources.md): decisions from any source (agents, terminal sessions, Slack, Jira, PR review, calendar, routines) in one queue: the record, filing over the socket, triage as a decision (sorted in one key each), priority from the week's four focus areas and progress against them, the acts an answer takes, trust. Design note, not built.

[apps/plan.md](ai/apps/plan.md): your own apps, made and changed in Taloplex: the pane and `taloplex.store` built, behind `apps`; Design, versions and the rest of [the API](ai/apps/api.md) not.
[theming.md](ai/theming.md): colour themes, from VS Code's: names in the core, values in a loaded theme; the mapping tried on three themes; what stays ours. Built, but for its last slices.

[`docs/ai/backlog.md`](ai/backlog.md) is an older backlog. `docs/ideas/` holds the owner's own
notes.
