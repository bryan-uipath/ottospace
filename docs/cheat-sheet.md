# Taloplex cheat sheet

One page for daily use. ⌘/ shows the keys inside the app, the ones you have not learned first; those you know fold into `Known` (↵ opens it). Full detail: [reference.md](reference.md). Install and update: [install.md](install.md).

## Start

```sh
ottospace            # opens on the Repos list
```

- First run: grant your terminal Accessibility (Taloplex will not start without it) and Screen Recording (for app panes), in System Settings ▸ Privacy & Security.
- Repos lists each repository's name over its checkouts, one line each: a dot (lit while an agent works there, amber while a task there needs you, one pulse per commit), the branch, `default` on the repository's own folder. The chevron (or a click on the name) folds a repository; a count shows while folded, and a dot after it while something there works (amber: needs you). → at a name's end, always shown, goes to its own folder's workspace, as a click on its `default` row, folded or not, and opens the new-task box there for that repository. Point at a name: + opens the new-task box for it where you are, the trash stops listing it, ⋯ (or a right click) has New worktree… (an existing branch, or a new one from HEAD) and its task limit. Click a row: the workspace of that checkout (its default worktree, else one with a task there), else a new, empty workspace for it, named for its branch: its city, and no terminal until you open one. A workspace's new terminals and tasks start in its default worktree; tasks of one workspace in different worktrees name theirs on their rows. A task whose agent makes a worktree and works there follows it (its workspace too, when it is its one task). A row a task works in carries the task's badge until it is done (Terminal, on hover, opens a terminal anyway). A worktree the new-task box made says `done`, its dot an ×, once its tasks are done and its pull request merged (or it never had one); so does any other whose own pull request merged at its commit, not locked and with nothing in it: click × to delete it (asked first). A done task shows only in Tasks' Done: not on a row, nor on the top row, where its workspace stays under its name.
- The status bar's far left names the mode only where nothing else shows where keys go: `APP`, `LIST`, `SELECT` (⌘⇧C). Else a dimmed `NORMAL`: a palette, a question or a field shows itself. After it, where you are (the folder, `~/code/app · main ●`, a dot for changes in a checkout listed in Repos; a click copies the path), its right end the Mac's load (`CPU 23% ●●●● · GPU 8% · Mem 22.4/36 GB · 412 GB free`, a dot a core, amber or red when high; its hover names the three tasks using the most CPU and the most memory; with the `network_usage` flag `↓ 1.2 ↑ 0.3 MB/s` follows, and the hover's tasks moving the most), the next meeting (`Team sync in 12 min`, `now · Join`) and the agents (`● 2 working · ● 1 needs you`, `● 3 working · 1 in a terminal` with an agent at work in a terminal, `1 in background` while only a build of its runs, `2 queued` in line for a place; a click goes to the next that needs you, one on `in a terminal` to that agent), the phone (call mode: agents' commands run slower while you are in a call; a click: Off, Auto, On, and each task slowed: a pick runs it at full speed; with `full_speed`, P4 and lower are slowed while the Mac is busy and the Curtain is not up, and **Run slower** in a task's menu slows another), ☕ (a click: Off, Auto, On for 1/4/8 hours, Keep screen unlocked), and the robot (a click: each desktop app's Off or See for agents); `1 page behind` shows while an agent uses a web page not on show (a click goes there); the version is under About Taloplex (⌘⇧P, or the app menu) and the hover of the bar's empty middle.
- A card at the window's bottom right, over the status bar (a toast), is a notice, its left edge and glyph coloured: red an error, amber a warning (`▲`) or a meeting that started (`◷`), blue information. Up to three stack, the most pressing at the foot, the others upward, then `+N more`; nothing moves for them. × dismisses a card, Esc the lowest one; a settings problem offers Open settings, a meeting Join.
- Stuck in an app? Click Taloplex's rail or top bar, or press F18 (see [the return key](reference.md#the-return-key)); `"return_caps_lock": true` makes Caps Lock the return key while Taloplex runs (no capitals lock meanwhile). The status bar names the keys in use.

## Panes and tabs

| I want to | Press |
|---|---|
| Split with a new terminal | ⌘D right · ⌘⇧D down |
| Choose what goes in a new pane (terminal, file or app) | ⌘E (right) or ⌘⇧E (below), type to filter, ↵. Typing also offers installed apps that are not running. A running app then lists New window (closes with its pane) and its windows: pick one |
| Edit the picker's filter or the new-task line | As any Mac text field: ⌥←/→ words, ⌘←/→ line, ⇧ selects, ⌘A, ⌘C/⌘X/⌘V, ⌘Z/⇧⌘Z, ⌥⌫ a word, ⌘⌫ the line; click, drag, double click |
| Move between panes | ⌘⌥ arrows or ⌘⌥ H J K L · ⌘] ⌘[ cycle |
| Move to the rails and back | The keys of the row above, on past the panes: left to the section list, then the rail; right to the conversation. On the rail ↑↓ move, ↵ opens, Esc goes back |
| Resize the pane | ⌘⌥⇧ arrows or ⌘⌥⇧ H J K L: the split moves that way · ⌘⌃= evens all out · or drag the divider between panes (double-click evens it, Esc puts it back) |
| Give an app the room its window needs | ⌘⌃0, or `fit` in the pane header: shown when the app refused the pane's size and a split can move |
| Swap the pane with its neighbour | ⌘⌃ arrows or ⌘⌃ H J K L |
| Move the pane to another tab | ⌘⇧⌥1 … ⌘⇧⌥9. US keyboard layout only (US, ABC): on others the keys do nothing |
| Read a file | ⌘E, File…; ⌘-click a path in a terminal (`a.rs:12-14`: those lines marked; Esc unmarks) or a file link in the chat; `open_file`. `j`/`k`, `10j`, `gg`/`G`, `3G`, ⌃D/⌃U in a diff, drawn markdown or with `editor.vim` · code and text: type in the file; ⌃G or Preview draws markdown, Edit back to its source; a diff's after opens beside. It reloads when the file changes |
| Open a link in a terminal | Hold ⌘ over it: underlined (an OSC 8 link shows its address); ⌘-click opens it in a web pane beside, ⌘⇧-click in the browser. `http`/`https` only. A chat's link, a brief's chip or a pull request's mark opens in a web pane on a click, in the browser on ⌘-click |
| Read a pane's header | A terminal's directory, and its program while one runs (`app-api · cargo test`); an app's icon and window title |
| Rearrange with the mouse | Drag a pane by its header: onto another pane's edge to split there, its centre to swap, a tab to move there. Esc cancels. Dragging an app you are in parks it: click it to go back in |
| Close the pane | ⌘W |
| New tab | ⌘T: its empty pane offers Open an app, Terminal, Browser, File explorer (with a checkout) and New task; ⌘D fills it with a terminal |
| Hide Taloplex | ⌘H |
| Quit | ⌘Q, or the window's close button. Asks first while a terminal or an agent runs ("Running") or a draft has words ("Unsent"; click a row to go to it): ↵, Q or ⌘Q again quits; Esc, any other key or shortcut cancels and does nothing else. Shells at a prompt and drafts of only spaces do not count. Dock ▸ Quit and logout do not ask |
| Start empty next time | File ▸ Start Fresh. Otherwise the tabs, splits, the tab on show and the drawer come back after quitting (`restore_layout`), and task agents that were running resume |
| Find an action by name | ⌘⇧P: type part of its name, ↵ runs it. Or the menu bar |
| Select in a code viewer | Click, drag, ⇧-click, double-click a word; arrows move (⌥ words, ⌘ ends, ⇧ extends); ⌘A all, ⌘C copies, Esc clears |
| Edit a file in its viewer | Type; ⌫ (⌥ or ⌃W word, ⌘ line), ⌘X ⌘V, ⌘Z / ⇧⌘Z; ⌘S saves (● unsaved); ⌥-click or ⌥⇧↓ ⌥⇧↑: one more cursor, ⌥-drag (vim: ⌃V) a column, ⌃N the word's next place too (⌃X skips one), every key at each (Esc: one); changed on disk meanwhile: Keep mine, Take theirs or Show diff; the gutter's speech bubble comments |
| What may finish the word you type (as below) | Listed as you type, or ⌃Space or ⌥Esc; ↑ ↓, ↵ or ⇥ takes one, Esc closes. In a snippet ⇥ ⇧⇥ go between its places |
| The parameters of the call you type (as below) | Shown as you type `(` or `,`, or ⇧⌘Space; Esc closes |
| Where else its file uses a word (as below) | Rest the caret on it: the others are tinted |
| What is wrong in the file (as below) | Underlined; F8 / ⇧F8, or vim's `]d` / `[d`, go to the next / the one before and say it |
| Where its repository uses a word (as below) | ⇧F12, or vim's `gr`: a list, type to narrow it, ↵ goes to one; ⌃- comes back |
| Rename a word everywhere its project uses it (as below) | F2, type the new name, ↵; Esc leaves it |
| Where a word is defined, underlined as the caret rests on it (as below) | F12, a ⌘-click, or vim's `gd`; ⌃- (vim: ⌃O too) comes back |
| What the word at the caret is, in TypeScript and JavaScript, a diff's too (`language` flag, `editor.language_servers`) | ⌘Y, or vim's `gh` or `K`; the first time in a repository ↵ turns its server on; Esc closes |
| Vim's keys in the editor (setting `editor.vim`; `editor.relative_numbers` numbers lines from the caret's; `editor.wrap`: long lines wrap at the edge, a column, or not; ⌥Z turns it) | Opens in Normal (a block): `hjkl wbe WBE ge 0^$ gg G`, `H M L` on show, `zt zz zb` scroll the line there, `*` `#` the word's next place, `f F t T` and a character (`;` `,` again), `{ }` by paragraph, `%` (the other bracket), counts (`3j`, `12gg`); `gm` comments, or goes to the comment there, `]n` `[n` go between comments (there `r` answers, ⌃G a bigger box, `x` closes, ⇥ who sees it), `za` folds one, `zM` `zR` all; `i a I A o O` type (`3o`: three times), `R` types over, Esc back; `d c y` with a motion, doubled, or a text object (`ciw`, `di(`, `yap`), `D C Y x s`, `p P`, `r ~ J > <`, ⌃A ⌃X (a number up or down, `5⌃A`), `gu gU g~` (case), `gv` (select again), ⌃O ⌃I (back to before a jump, and on), `ma` `'a` (marks), `gi` (type where you last did), `.` again, `u` ⌃R (`y` copies to the clipboard too); `v`/`V` select; `/` `?` search, `n`/`N`; ⌘ keys work throughout |
| Zoom a picture in a viewer | ⌘= ⌘- or a pinch; ⌘0 fits it; zoomed, drag or scroll to move it. A GIF's Pause / Play in its foot |
| Inspect a web page (DevTools) right / below (web bundle) | ⌥⌘I / ⌥⌘⇧I on the page, or its header's ⋯; again goes back and forth |
| Open a web page right / below (web bundle) | ⌘B / ⌘⇧B, type its address (or a file's `/path`), ↵. ‹ › ↻ in its header, ↗ opens it (a local file too) in your browser; ⌘L, or a click on its address, to type another; its profile chip picks whose logins |
| Browse the checkout's files | ⌘O: the File Explorer (⌘⇧O below). `j` `k` `gg` `G` move, `l` / `h` open and close folders, `o` or ↵ opens a file beside, `/` finds a name (`n` `N` again). Ignored files faded; Hide ignored in its header. `a` new file, `A` new folder, `r` rename (or **+**); drop files from Finder to copy them in. Right click a row for Move to Trash, Reveal, Copy path, Terminal here |
| See a changed file's diff | D on it in the File Explorer (or Open diff in its right click): the whole file beside, its changes since the last commit marked; `]c` / `[c` next and previous change (in a Review, on to the next file), `za` or a click folds unchanged lines, `zM` / `zR` (or Only changes / Whole file in the header) all of them, `gb` the file before or after, `go` from moved code to where it came from or went (`za` folds it), `gw` hides or shows changes of white space, ⌥Z wraps long lines or not |
| Go by a file's breadcrumbs | Click a folder, module, type or function in its header, or `gs` (a diff, or vim's keys): `j` `k` in the list, `h` `l` along the path, ↵ goes |
| Print the diff keys | [diff-keys.html](diff-keys.html): open it in a browser, ⌘P, one page |
| Comment on a diff's lines | In a diff (vim's motions move its caret): `gm` comments on the caret's line, as in a file (c too: after `]c`, on that whole change); or V (or `v`, a drag) selects, moves extend it, then `gm` or c (⌘↵ asks the agent that one now; ↵ keeps it for later: it shows under its lines, `r` answers it; ⇧↵ a new line, ⌃G the editor in a bigger box, ⌃G back); `]n` / `[n` next and previous comment, on into other files: `r` answers, ⇥ Agent, Note or `PR #n` (on a whole stack, each that shows the line), `gp` writes an answer or a note up for the pull request, `x` closes (Undo), `za` folds, `R` resolves a pull request's on GitHub (`pr_post`); ⌘↵ with none being typed sends all kept to the agent, which answers in each; the tray's × discards (Undo) |
| Review a checkout's change | Review changes in a Repos row's right click (or the palette): with the side rail on, it opens in the code view (⌃⌘C; see Read a change on a second display). With it off, a list: its change from the PR's base (else the default branch), in reading order, the PR's description first (`pr_threads`); ↵ a file's diff, Space or its box marks it done (again clears it); in the diff, Space marks it done and turns to the next not done, the header's marks light as you see each change, and the bar over the list says how far you are; `]f` / `[f` next and previous file, `]s` / `[s` the stack's pull request over and under (or click it in the strip), `ga` the whole stack as one change and back; `gt` asks the agent for a tour of what matters most, then takes it (`]t` / `[t` stops, `r` asks, Esc ends; a city on show goes along, until you move it). Its city lights the change (added green, modified blue, the rest glass); a click on a lit building opens its diff |
| Find a file in the workspace | ⌘P ⌘P, or ⌘P `/`: the checkout on show's files; type part of the name, ↵ opens it, ⌘↵ below |
| Go to a task, workspace or checkout | ⌘P: type words of its name, number, pull request (`7645`), prompt, repository, worktree, state or a page it has open, ↵ goes there. Tab lists its files. `>` for commands |
| Read a task done | ⌘P, words of it, ↵ reads its conversation; ⌘↵ takes it up again |
| Go back to the task before | ⌘P ↵ |
| Edit the settings | ⌘, (Open Settings): `settings.json` in the editor, in a tab of its own; ⌘S saves and applies |
| See what an app exposes to accessibility | Focus its pane, ⌘⇧P, "inspector": its tree in a panel on the right, counted by role. Click a row to outline it |
| Switch tab (of the focused pane) | ⌘1 … ⌘9 · ⌘⇧] ⌘⇧[ · ⌃Tab |
| Switch task or workspace | ⌘P, or its row in Tasks |
| Go to Welcome (the home screen, off the top row) | Go to Welcome in the palette |
| Back to the workspace you were on (a new task's or bug report's opened) | ⌃-, or ‹ on the top row; ⌃= (or ⌃+, ⌃⇧-), or ›, forward again. Right-click ‹ (or hold it) for the last 10 |
| Tabs in panes | A task's conversation and the inspector are panes, each pane with tabs of its own; the top row heads the workspace: repository › worktree, its title, pull request. Tools sit at the foot of the left rail. Where this sheet says the drawer, read the conversation's pane |
| Conversation as a page | A native conversation is drawn by a page of Taloplex's own: transcript, header, composer, permission and question cards, the model menu; and the new-task box, its where and who as one-click rows. Without Chromium it says why, with Relaunch; its agent runs on, and a request waits |
| New workspace | ⌘T on Welcome |
| Hide the task on show (a workspace: close it) | ⌘⌃W. A task's row in Tasks, or go-to (⌘P), opens it again |
| Close the tab and its panes | ⌘⇧W |
| Rename a tab | Right click it ▸ Rename, or double-click its title, or ⌘⇧P ▸ Rename Tab: type, ↵. Empty gives the automatic name back |
| Every tab of the workspace at once, as tiles | ⌘⇧\; arrows or H J K L select, ↵ or a click goes in, Esc or ⌘⇧\\ back |
| Zoomed out: zoom, pan, fit | A pinch, ⌘-scroll or a wheel zooms, two-finger scroll or a drag pans; ⌘= ⌘- ⌘0 |
| Zoomed out: place a tile, tidy | Drag a tile; T (or Tidy) puts them all back on the grid |
| See a checkout as a 3D city, the file its agents are at lit | An empty tab or pane of a task, a workspace with a default worktree, or a repository's tab |
| Highlight busy files or likely fixes in the city | Its layers button (bottom right) ▸ Hot spots or Fixes. `city_layer` in the settings sets the minimum count |
| See when commits landed, and how much they changed | The ridge round the city, the newest on the right: point at a bar. In a review, those that touched its files are lit. Its layers button ▸ Commit skyline turns it off |
| Make a change stand out in its city | The city's layers button ▸ Unchanged files: solid, glass, faint or outlines; ▸ Changes turns the change's colours off |
| See where the open pull requests change a repository | Its own folder's city: a disc each, over its files. Point at one for its title, click to open it. Its layers button ▸ Pull requests turns them off |
| Name a building or district of the city | Point at it |
| Open a building's file (viewer) or a district's folder (terminal) | Double-click it |
| Make a folder of the city quieter (`archives`, `old`) | `city_draw` in the settings: `{"*": {"archives": "small"}}`: a quarter of the ground, low and muted |
| See the city behind a terminal, explorer, file viewer or conversation pane | `opacity` under 1 (0.6 to 1) in the settings: the tab's city shows through, dimmed, unnamed (not while an empty or city pane shows it) |
| Keep the code city in view on a second display | Features… ▸ Side rail: its Code button fills that display with the front workspace's city and its changed files. Apps open over it; the button brings it back over them, then closes it. It follows as you switch workspaces; click the checkout's name for your other worktrees and repositories, and its pin to keep one as you switch; a new task then opens no city pane of its own |
| See the code city and changes with one display | Features… ▸ Side rail, then Code in the top row, or ⌃⌘C: they take the panes' place, a changed file's diff too, committed or not. `j` `k` go through the files, ↵ opens one, Esc goes back. ⌃⌘C again, and the panes are back. With a second display the same button opens them there |
| Put a terminal, a conversation or a web page on a second display | Features… ▸ Side rail, then ⌃⌘O, or Move to display two in its ⋯ menu: it fills that display, a window among your apps', and its neighbours take its room. ⌃⌘O again, or Bring back, returns it to its place |
| Keep an app's windows arranged on a second display | Side rail: arrange the app's windows there, right-click its icon, Save current layout. Each set of windows has its own: Zoom with its chat open, and without. A click on the icon puts them there; right-click shows where each will go, at full size. Undo last move undoes a click, Delete saved layout drops it. Nothing saved: the front window fills the display |
| Look through a branch's history | ⌃⌘C with nothing changed: the branch, how far behind its base it is, and its commits. `j` `k` and ↵, or a click, opens one on its message; `]f` goes on to its files, `]k` `[k` to the commit after or before; Esc is back |
| Read a change on a second display | ⌃⌘C, then `j` `k` and ↵: no mouse. Or Features… ▸ Side rail: its code button, then a changed file, or a lit building: its diff opens there, the city a map (✕ hides it, City brings it back). Tree, or List in reading order (the biggest change of a folder first, a test after its code); lock files and snapshots are last, folded, and Space skips them until opened; a file's or a folder's box, or Space on its row, marks it read; Space in the diff marks it read and opens the next not read; the bar over the files fills as you go, the header's marks light as you see each change. Click the diff and it has the keyboard: vim's keys move its caret, `V` picks lines, `gm` or `c` comments on them, as in any diff; `]f` `[f` go to the next or previous file; under the files are its commits: a click, or `]k` `[k`, shows what one alone changed, All changes the whole again (the whole stack's are by pull request); Esc gives the keyboard back. With no change it has the branch's history: see Look through a branch's history. ⌘; labels its files and buttons, from either display. The function the caret is in shows who calls it (gold) and what it uses (violet) as arcs over the city; click its name over the files to list them |
| Keep apps a click away on a second display | Features… ▸ Side rail: its grid lists every app, those last used first; the pin at an app's corner keeps it on the rail (as many as you like: more than fit scroll; drag one up or down to reorder; `rail_apps` in the settings). A click brings the app to the front and fills that display |
| Keep apps a click away with one display | Features… ▸ Side rail, and `"rail_one_display": true` in the settings: rest the pointer at the right edge. A click on an app fills the display with it; the Taloplex button at the top brings Taloplex back |
| The code city in a pane | ⌘E Code city (or ⌘⇧P Code City): the checkout's city beside the focused pane (no city behind then). each new task opens one beside it (`city_beside_task: false`, or a side rail on a second display: none) |
| Move the city's camera | Middle drag (wheel held) pans, wheel zooms, left drag turns; trackpad: scroll pans, ⌥ scroll turns, ⌘ scroll zooms. Esc mid-drag puts it back; Reset view (its corner) brings back the overseeing view |
| Fill the whole display, over the menu bar and Dock | ⌃⌘F, the green button, or the expand button at the top right (again to restore) |
| Zen: this pane alone, full screen | ⌘⇧↵ (again, or the button in its header, to leave); ⌘] and ⌘⌥ arrows show the next pane |

## The bar on the left (Repos, Tasks, Calendar, Routines, Skills, Changes, Projects; History while sessions are read)

| I want to | Do |
|---|---|
| Open a section | Click its icon on the rail |
| Collapse the bar, or open it again | ⌘⇧L (the section open last), or a click on the open section's icon; collapsed, a click on an icon opens that section. A short window folds the rail's tools and the transcript into one …: click it for their list |
| Pin the bar beside the panes, or float it again | the pin in its header, or Pin or Float the Sidebar |
| Use it from the keyboard | ⌘⌃E (the open section, else the first), then `j` `k` move · `gg` `G` first, last · ⌃D ⌃U half a page · `5j` a count · ↵ open · ⇧↵ open below · Tab next section · Esc leave |
| Read the lists again | Close and open the section, or ⌘⌃E: Repos is read when it opens |
| Add something | + in the bar's header: a new task in Tasks, a repository in Repos (Local folder…: pick its folder, or one inside it; From GitHub…: clone one; it goes at the end of `repos` in the settings) |
| Add a repository | Repos lists only what you add: its + (↵: Local folder…), "Add a local folder…" while it is empty, a folder dropped on it, or ⌘⇧P ▸ Add Folder to Repos (the focused terminal's folder, else the tab's task's) |
| Clone from GitHub | Repos' + ▸ From GitHub… (or "Clone from GitHub…" while it is empty): paste `owner/name` or a link, ↵. It goes in `~/code/<name>` (`clone_dir`) with your `gh`, and is listed. Esc stops it; a click outside hides it |
| Stop listing a repository | Point at its name in Repos: the trash. Nothing on disk is touched. While a task works there it asks first (↵ unlists, Esc keeps it). A folder of repositories from older settings is one folded group: its trash takes it off whole |
| New worktree | Right-click a repository's name in Repos (or its ⋯): New worktree…, type a branch, ↵. It goes in `~/.ottospace/worktrees/<repo>/<branch>` (`worktrees_dir`) and opens as its own empty workspace |
| Delete a worktree | Right-click its row in Repos: Delete worktree…, then ⌘↵ or Delete worktree (↵ alone does nothing; Esc or Keep it keeps it). Its folder goes, its branch stays; git keeps one with changes, and the notice says why. Close its terminals, mark its task done or dismiss it, and Unlock worktree if locked, first |
| Fold a repository | Its chevron, or ← / → in list mode |
| Reorder repositories | Drag a name in Repos, folded or not: a bar shows where it lands, Esc puts it back. Kept in `repos` in the settings |
| Delete every done worktree | Repos' header `N done` (or Delete Done Worktrees…), then ⌘↵: each goes, its branch stays; git keeps one with changes, and the toast says which |
| A worktree's pull request | Its `#number` at the row's end, and in a chat's header under its title: muted draft, ✓ ready, amber waiting, red failing. Hover for checks, review and merge; click opens it (via `gh`, `repos_prs`) |
| See your projects, areas and resources | Projects on the rail lists `projects`, `areas` and `resources` of your notes (`~/.ottospace/notes`, or `notes_dir`): active, quiet (folded), areas, resources (folded), ideas. Click unfolds one to its files (a click opens one read-only, ⇧ below) and open tasks; + on its row starts a task in it; right-click a task ▸ Set project…; drag a row up to place it; right-click a row (or its ⋯) ▸ Archive or Delete… |
| Keep a to-do list | Projects ▸ + ▸ New to-do (or ⌘P): type, ↵, the next, Esc. They are the checkboxes of `todo.md` in your notes, or of `todo_note` (`weekly/{year}-w{week}.md`); a click ticks one in the note. `agents_todos`: agents may read them and suggest one, which you add |
| See what changed | ⌘⇧G: the code view (Features… ▸ Side rail). With that off, Changes at the rail's foot: staged, unstaged and untracked files, then what the branch adds to its base (its pull request's, else the default branch), each under a heading that folds. A click opens its diff beside; Space or its box marks it done, again clears it. `b`, or `vs … ▾` under Branch: read the branch from a parent, all under it or the last commit. `#985 ▾` there (a stack: `#685 3/4 ▾`): review another of the task's pull requests or its stack's |
| See your agents | Agents on the rail lists the worker, the dispatcher (a device's say, dictation), the briefer (names, briefs) and each saved agent (`~/.ottospace/agents/<name>.md`), Built-in then Global (each heading folds), each agent a row in its own colour with what it runs and its tasks under it (the dispatcher's: its jobs that ran a tool, also Tasks' Dispatcher group); a click on the row folds them, its ⋯ on hover (or a right click) picks its colour (`agent_colors`). A task's click opens its conversation |
| See your factories | With the `factories` flag, Factories on the rail lists the files of `~/.ottospace/factories` and your repositories' `.ottospace/factories`: hover one for its stations, or what is wrong with it. A click opens it as a city: click a station for its agent and, at the right, its lines of the file, 💬 to ask for a change, ⌃G for its text. A queue's card: Add work, Next, ×. Play demo shows made-up work move and pile up. **Turn on**, then ▶ on a packet, sends it to its agent; what its routines find comes to the queue by itself |
| Open your apps | With the `apps` flag, Apps on the rail lists your own small pages (`~/.ottospace/apps/<id>`: `app.json`, `index.html`). A click opens one in a pane, in the theme's colours; its hover says its file, its ⋯ (or a right click) › Discuss asks an agent about it, Delete app… moves one of yours to the Trash. + opens the new-task box for an app: say what it should do (⌃G: in your editor), or give an HTML file's path (or drop the file on the section) for a copy; pick its name, where it lives (Global, or a repository) and its builder's model. A repository's own (`.ottospace/apps` in it) come first in its workspaces |
| Change an app of yours | Comment in the top bar, click the part you mean, say what to change, ↵. 💬 in the line points at another part. ⌘Z takes it back, Before shows the kept version, ⌘↵ keeps it, Esc leaves with the draft kept |
| See your skills | Skills on the rail lists every skill your agents can load: the workspace's repository's under its name, then Global, each heading folding (click or ↵), and within each Common (two or more agents load it), then each agent's only. One that says differs has copies that are not the same: it unfolds to them. A click or ↵ opens its SKILL.md (⇧: below) |
| See past sessions | History at the rail's foot lists your listed repositories' past Claude Code and Codex sessions, newest first; hover one for its repository, runner, model and when it was last active; click one to read it, read-only, its tokens, context and skills over it |
| Make or change an agent | Agents' + (a new one), then say what you want: an agent writes its file. A row's ✎ on hover opens its file beside (a built-in's written first, as it runs now): comment on lines (the gutter's bubble; `gm` with `editor.vim`) and ⌘↵ files them as its change, or type in it; the bar at its top right picks its runner, model and effort (⌘S saves). Deleting a built-in's file restores it |
| Hand a task to another agent | The conversation's model menu lists the worker and your saved agents first, each in its colour, then both runners' models (`claude · opus-5.5`, `codex · gpt-6-astra`). Another runner's model or an agent takes over at your next message: the task's agent saves a handoff (`task_handoff`), ends, and the one picked starts from it, then gets your message. A long menu scrolls. `@` in the composer lists the same agents: a message that tags one (`@bob fix it`) hands it over the same way, its leading tag dropped |
| Have several agents review in a running task | Tag two to four in a message: `@astra @opus review this`. Each answers alone; the task's agent sums up and changes nothing until you say what to take |
| See what a task's agent did in your apps | **What it did** in the task's menu, or a click on what it did in the conversation, with the `desktop_apps` flag: each step with its pictures, ← → to go through them |
| Brief a second agent on a task | **Brief another agent…** in the task's menu (right click its row, or ⋯ in its conversation's header). The new-task box opens and the running agent writes the brief into it, its turn going on; Codex's is made from the conversation. Edit it, copy it, or ↵ starts it, on the other runner unless you pick another. The first agent keeps working |
| Move a task to a machine | **Move to <machine>** in its menu, or `%machine` in its conversation. Its agent here saves a handoff and stops; its commits, changes not committed and new files go over; the agent there goes on. The conversation says each step, then **Moved to …** and the branch. Ignored files stay |
| Bring a task back | **Bring back to this Mac** in its menu. Its agent there says a handoff and stops; its work lands in a new worktree here, and an agent goes on. If its changes reach hooks, settings or instructions, it waits for you to look and start it |
| See what an agent remembers | `~/.ottospace/agents/<name>.memory.md` (the worker's `worker.memory.md`): its notes, general and per repository, saved by the agent itself (`agent_memory`, a quiet `Remembered · …` row in its conversation) and given to each new session. **Memory** on its Agents row (hover) opens it (Worker's: the saved `default_agent`'s, if set). Edit or delete any line |
| Make an agent of your own by hand | `~/.ottospace/agents/bob.md`: `runner:` and `model:` in its frontmatter, its instructions below. `@bob` in the new-task box starts that runner and model, told them, with the `$skill`s its runner loads |
| Note a machine's quirks | **Memory** in its menu (⋯ in Machines), or `~/.ottospace/machines/<name>.md` (this Mac's `this Mac.md`): a line each, given to every new session there; agents there save theirs too. No secrets |
| See your routines | Put ottobot's routine files in `~/.ottospace/routines`, or + in its header (or + New routine with none yet): say when and what, an agent writes the file, you arm it. Routines on the rail groups them under headings that fold, each repository then Global (`~/.ottospace/routines/-Users-me-code-app` or the repo's `.ottospace/routines`; its runs work there), each by when it fires next, files that did not read first (a click opens one, to fix it); `bypass` marks one that runs unasked once armed. Hover for its trigger, model, who runs it at what effort (none named: the worker, `default_agent`; `agent:`, `effort:` in its file; several in `model: [a, b]`: the one with most usage left, `model_pick: random` any, `model_low:` when all are under `model_cutoff`) and file. ▶ runs it now as a task (it asks for permissions, unless armed with `bypass`); a click folds its last five runs under it (a run's click: its conversation, else its report, else its row in Done; its ⋯ (or a right click), Discuss: a new task to ask about that run, given its report, the last five others' and the notes); `diff` on the hover of one marked `changed` shows what changed since you armed it; ⋯ on hover (or a right click): Open file opens its viewer, or Delete routine… moves it to the Trash after asking; its viewer has File, Memory and Board tabs (Tab switches; Memory: its notes, `$OTTO_MEMORY`, kept between runs, the run that wrote them, a dot when changed); `notes` opens it on Memory. **Board** (`board` on the row while one is open): notes for its next run: write one at its top (↵), or an agent leaves one (`routine_note`) and you let it through (Leave it) or not; the run says what it did; Delete, Delete handled or Delete all… removes them. ○ arms a cron routine to fire by itself while Taloplex runs (● armed, light green; ◐ file changed, its row `changed`: disarm, then arm again); `missed` when Taloplex was closed. **Pause** in its header stops every fire (⏸ on the rail; Resume makes up no time); ■ on a working row stops its run. A run's verdict (`$OTTO_VERDICT`) decides: `normal` is done, `critical`/`immediate` need you at P2/P1, none valid needs you (`no verdict`); a row shows its run's icon (`running` and the spinner, ⯃ immediate, ▲ critical, ? no verdict, ✓ done), the word on hover. One open task an `incident_key` (only a higher level brings a put-away one back; `normal` closes it). ▤ opens its latest report in the run's own workspace (Markdown in a viewer; HTML in a pane, network off, in the web build, else the browser). Tasks lists five open runs a routine; `and N more` unfolds the rest |
| Close the bar | × in its header |
| Click anything without the mouse | ⌘; or ⌘⌃G: every control gets a letter label (a × gets two), beside a small control and outlining it, and so do the buttons and text fields of the focused app pane, in orange, two letters or more. Type it · ⌫ takes a letter back · Esc or a wrong letter leaves. An orange label presses that button in the app, or puts you in its text field. An Electron or Chromium app is asked for its full tree while you are in the mode (the header's accessibility icon; click it to turn it off) |

## Apps

| I want to | Do |
|---|---|
| Put a running app's window in a pane | ⌘E (⌘⇧E: split down), pick it, then its window or New window |
| Start an app that is not running | ⌘E, type its name, ↵ |
| Type in the app | Click its pane. The status bar turns `APP`; Taloplex keys stop |
| Scroll the app | Wheel or trackpad over its pane: it enters the app (`APP`), as a click does, and the scroll reaches it |
| Come back | Click Taloplex itself, or F18 |
| Say anything (Ask) | ⌘⌘, talk, ↵ asks, ⌘⌘ again adds more, Esc cancels, from any app: a task starts at once in a new worktree ("later": only filed), "idea: …" is kept in your notes, "remind me to …" is a to-do there (Undo on the card), "hide the Dock", "Slack left, Chrome right", "bring Slack back" or "split this pane" is done here, while it asks, Make it a task (a click) starts your words at once; ⌘⌘ on an answer replies, ↵ makes it a task (the button shows ↵ while it does: not over a terminal, a page, a file or a message begun); ↵ sends its proposal, Esc drops or closes the card (from another app: ⌘↵, ⌥Esc); a message, new task, idea or to-do left alone moves to Needs you (⌘J), any other proposal is dropped (left from another app, it asks again when you are back) |
| Give the window back to macOS | Come back to Taloplex first, then ⌘W on its pane: the window returns to where it was |
| Find a window lost off screen | `ottospace rescue` in a terminal, or Developer ▸ Bring All Windows Back |

A new window of a hosted app never splits a pane by itself: it floats over the app's pane at its own size, and the pane's header offers it (`no slot for this window · ◫ split right ⊟ split down ×`). ◫ or ⊟ splits it in that way; × leaves it floating. Cut short in a narrow pane, its words show the whole title and reason on hover. Several group in one chip (`opened 3 windows ▾`); ▾ lists them, windows of one title told apart by size, display or kind, with a small picture. ⋯ in an app pane's header opens its menu; `Create slot…` keeps it as a slot: it waits for the window you tick (`Waits for: Zoom · window id …`), offers it (Put it here, or ↵), or with Automatic takes it. A pane you put a window in stays when the window closes, a slot waiting for that kind of window (× closes it). Several slots of one app each get a window, the largest pane the largest; ⋯'s Swap and Re-sort by size move them. A dialog or panel is offered too.

## Workspaces

A workspace is a named set of tabs, for a context. One open when you quit comes back with the
layout; one you close is gone, Undo aside. Home, the welcome screen, is not on
the top row: it holds no pane. Each item on the row says what goes on in it: a task's badge
breathes while its agent works and is amber while it needs you; a workspace shows its one app's
icon, else a dot, lit while a session works in its worktree. What you open there (a pane, ⌘T, a Repos row) gets a new
workspace; tabs of nothing (a dismissed task's, a client's) go to the workspace selected last.

| I want to | Do |
|---|---|
| Make a new, empty one | ⌘T on Welcome: "Workspace 2", one empty tab, selected. It never takes the tab on show |
| Reorder | Drag its space on the top row: the order is kept. A task's tab of no workspace drags anywhere and keeps its place. Esc puts it back |
| Close it | Its ×, ⌘⌃W, or close its last tab: off the list; Undo on a toast for six seconds. A terminal in it runs a program: asked first |
| Go to it | Go-to (⌘P), its name, ↵ |
| Rename it | Right click its item on the top row (or its …) ▸ Rename |

Which keys you use is counted in `~/.ottospace/keys.json` (your own presses only). Help ▸ Reset
Key Counts forgets it.

## Tasks

| I want to | Do |
|---|---|
| Start a task | ⌘N, type a line, ↵: its agent starts in the drawer on the right, beside your workspace. The + on the Tasks bar or the top row opens the same box; its pickers (where, agent, effort, permission mode, when) show what ↵ uses: click one, or Tab through them, to change it; those with no room are in "…" |
| Start a task in a repository's empty tab | Just type, the box is open at the tab's foot; Esc blurs it, a click brings it back |
| Show the agent a bug on screen | In the box (⌘N or ⌘⇧N): ⌘⇧M (or +, a snapshot), circle or comment on the pane, ↵: it is a pill in the box, and in the task's brief |
| Change the default agent | ⌘N, Tab to the agent picker, ↓ to one, ⌥↵ |
| Set an agent's effort | `@claude-opus-5-6@high` in the line, or the effort picker beside the agent's; in a conversation, the chip beside the model's. The worker's: `default_effort` |
| Set an agent's permission mode | `manual`, `accept edits`, `plan` or `auto`: the mode picker in the new-task box, or the mode chip in a conversation (Claude Code at once, Codex from its next turn) |
| Start a task in a new worktree | ⌘N in a repository's workspace, type a line, ↵ (`New branch` is the default; ⌥⌘N for the checkout you are in, which joins your workspace, its tabs kept): the task opens in a new workspace, git makes a branch with a two-word name (`brisk-otter`) and its agent starts there. A name a branch has already: the next pair |
| Start a task on a branch that is there | ⌘N, click where (the repository's name), `Existing branch`, the branch: in its checkout, or a worktree made for it; its top row changes the repository |
| Add a task for later | ⌘N, type a line, ⌘⇧↵. It keeps the worktree choice for when you start it |
| Start a task elsewhere while this Mac is at its limit | ⌘N, type a line, ⌃↵, or the box's **Start on** button: on the machine it offers. ↵ puts it in line here |
| Show the agent a picture | Copy it (⌘⌃⇧4 for a screenshot), then ⌘V in the new-task box or the conversation's box: a chip; ↵ sends it with the message |
| Say more than a title | ⌘N, the title, then ⇧↵ or ⌥↵ and more lines: its agent is asked them after the title |
| See what ↵ will do, and the tags | The pickers say who and where; "?" or ⌘/ shows the tags, ⌘/ again every key |
| Start a task where the box was opened | It always is: switch space with the box open and it says "This task goes to A · Switch to B"; ↵ starts it in A, Switch (or ⌘N) sends it to B. By default (a new worktree or workspace) it gets its own workspace, of A's repository or folder |
| Use the bar while writing a task | Click as usual: a rail icon or a fold leaves the box as it is; a click on a tab or a pane puts the line aside until the next ⌘N; a switch of space keeps the box open, pinned where it was opened |
| Write a message in the editor | ⌃G in the composer or the new-task box: its text in Taloplex's editor, in the drawer (vim's keys with `editor.vim`; long lines wrap: `gj` `gk` by row). ⌃G, ⌘S or Back puts it back (not sent; ↵ sends). ⌘⇧↵ there: zen, the editor alone, full screen, and back. A request meanwhile waits: a line says so, answered once the editor closes |
| Edit what a program in a terminal opens (`git commit`, ⌃G in an agent's CLI; `terminal_editor` flag, then a new terminal) | ⌘↵ or Done saves and lets it go on, as closing the pane does · ⌘S only saves · Cancel: the program gets an error |
| Talk to a task's agent | Click the task (or ↵ on it): its conversation shows in the drawer. Not running: Start agent (⌘↵), or Resume session once it ended (a click never starts one). ⌘L moves the keyboard in and out (on a web page it is the address: ⌘⌥→ past the last pane goes in), and only you put it on a request that waits; ⌘⇧R (or → in its header, or a click on its item on the rail) collapses the drawer into its rail, or opens it again; Stop the Agent (palette) ends the agent; drag its left edge to resize; ⌘⌥R (or \|← in its header) pulls it out over the panes to an edge, and back |
| Let a repository run at most so many tasks at once here | Right-click its name in Repos: 1 to 10 tasks at once, or No task limit (`max_running_tasks` on its entry of `repos`) |
| Start a task while 5 run already (10 under the Curtain; `max_running_tasks`) | ↵: it waits under Later (`next in line · 5 of 5 running`; hover: who runs, who waits) and starts by itself when one ends its turn or asks you. ⌘↵, or Start now in its row's menu (right-click), does not wait; **Start on <machine>** starts it there. A machine has its own limit and line: `workers.max_running_tasks` |
| Change how many run at once | Click `2 queued` in the status bar, or right-click its agents |
| Reply to an idle task while 5 run already | ↵ waits in the same line, by priority, its task under Later · ⌘↵ sends now |
| Change a task filed for later | Click it: the chips at its conversation's foot pick its agent, repository, and this checkout or a new worktree, before Start agent. Its menu (⋯, or a right click on its row) has Set repository… too |
| Get a closed conversation back | ⌘⇧R (it opens what it collapsed: the transcript, the new-task box), its item on the rail, or click the agent chip at the right end of the tab row (the top row, with one tab): the badge and what the agent does (`Working · cargo test`, `Needs you`), amber while it needs you. A click on the selected space on the top row opens it too |
| See what an agent is doing | The lights in a native conversation's header: the picture, one status sentence, a light per tool station (Files, Shell, Network…), coloured once used, filled while a call runs, a bar for its use, a red dot for a failure since your last message; the context's number from 70% and the context bar on the header's edge. Hover for counts and tokens. A click on the picture or ⌘⇧A collapses the row to a marker beside the title. Sub-agents: faces under the picture, "+n" for the rest; a click shows that sub-agent's own calls, Esc goes back |
| Chat with Claude Code or Codex in the drawer | ↵ send (while the agent works: queued, sent in order when it is done; in a session no task owns, into the turn), ⌘↵ send now (into the running turn; with messages queued, all of them and what you wrote as one message; Send now over them sends the queue alone; hover a queued message for Edit and ×), ⇧↵ or ⌥↵ new line, Esc leaves; Esc, or Stop in the header (Done's place) while a turn runs, stops the turn. Once the agent ended, ↵ or Resume session (at the composer's right) goes on with its session (↵ on an empty box also sends what was queued); an ended agent says why, a stop and its resume are one thin divider, and Show details opens what its program printed. Hover a message: Copy, Copy as Markdown; a code block has its own Copy, an opened call's input and output one on hover. Drag to select text (double-click a word, triple-click a line), ⌘C copies, ⌘A all of the transcript (after a click in it), Esc clears. An edit shows its diff under its call. A link opens on your click only; right click it for Open link, Copy link. A call's file path: click to open it beside. A picture: click to see it big (← → its message's, ↵ in a pane, Esc), ⌘-click a viewer beside. A permission card: `a` allow (this one request), `d` deny, `m` deny with a message (Claude Code only), `s` show all (needed before `a` on a long one); ↵ does nothing there. A question card: ↑↓ or `j`/`k` move, space picks, `1`–`9` pick a row, type on Other… for your own words, ↵ sends (several questions: ↵ answers and goes on, ⇥ / ⇧⇥ between, Review's ↵ sends; one left goes as no answer), Esc declines. With `side_questions` on, ⌘⇧K: a side question to the running agent, in a column beside the conversation (↵ asks, Esc back; "Use as my answer" fills the card's Other… or the composer, unsent; × closes; Claude Code only). `Chat \| Terminal` in the header switches to the CLI's TUI and back (`conversation_view` sets the default). Under the title, where the agent runs: repository › worktree › folder (hover it for the whole path); the model, with a mode that acts unasked, at the drawer's foot (`haiku-5.5 · auto`): click the model to switch the running agent to another, from its next step (Claude Code only); hover the title for mode and time |
| Take the agent's likely answer (`summarize.suggested_reply`, with `task_summaries`; on by default) | Once its brief lands, in the empty composer: ⇥ takes the ghost text; when the agent offered choices, ⌥1–3 or a click on a chip takes one. Never sent: edit it, ↵ sends. Typing hides it, and so does your answer waiting in the queue |
| Finish a task's conversation | ✓ Done in its header (or ⌘↵ in it while the agent idles; in a task never started ⌘↵ starts it): done, its agent stopped (mid-turn too), off the rail; Undo on a toast for 6 s, or New task here ⌘N. Its own worktree (made by the box) is removed unless dirty or in use; the branch stays. Hover Done to see which worktree and whether it goes. The composer's Stop stops only the turn |
| Keep it working, come back later | Snooze in its header while its agent runs: off the rail, the agent goes on; under Later in Tasks (`when it needs you`, mid-turn too); back on the rail at the next thing that needs you (its turn ends, it asks, it exits). Its menu also snoozes for 1 hour, 3 hours or until tomorrow 09:00: back at that time alone. Opening its row keeps it snoozed; your message or answer in Chat ends the snooze |
| Switch between running agents | Its row in Tasks, or ⌘P |
| See a task's tabs | Click its row, or ⌘J for the next that needs you: its space |
| Let tasks see an app pane | Every app pane is at See and act for every task by default (`agent_mode` setting). The robot in the pane's header, or ⌘⌃V, changes one pane: Off, See, See and act (presses controls, sets text fields). Every read is a row in the reading task's chat |
| Say what tasks may do in a terminal | The robot in its header, or ⌘⌃V: Off (none reads it), See (the default: its workspace's tasks read it), See and act (they type into it too; a terminal an agent opened starts there for that agent) |
| What agents may do in a web profile | A web pane's ⋯ or its profile chip → Agent Permissions…: agents, DevTools, where they go. Or `web_profiles` in the settings: per profile, the most agents get (`agents`: `off`, `see`, `act`), `devtools`, `reach` (where agents may send its pages: `public`, `local` the default, `network`) and `about` (your words on its logins). `off` hides the profile from agents |
| Let a site load from `localhost` | Click Allow on the card over its page (no key does); its ⋯, Ask Again About Local Access, takes it back |
| Let an app use the network (`apps` flag) | As it opens, switch each line on or off and click Allow selected (no key does; × not now); Take back in its ⋯, its pane's or its row's in Apps. What it may do: rest on its row, or `i` in list mode |
| Transcribe an app pane's audio (macOS 26) | ⌘⌃T starts on the focused app pane, and stops it from anywhere. Any app, in a pane or not: the transcript on the drawer's rail, Transcribe a window… (the app playing sound first). Today's finished ones (a minute or more, a line heard) are listed there, under Earlier today, each a click from read-only. While on: a red dot and ■ (stop) in the header of the pane heard (each pane of an app picked), on its workspace and tab, selected or not, and on the drawer's rail (click any for the drawer's lines and the time). The drawer's header shows the level and says Hearing speech, Listening or No sound for 30 s, with ⏸ (pause; ▶ resumes) and ■ (stop), each saying on hover what it does (Pause or Resume also in the palette and the menu bar's dot). Kept as Markdown in `transcripts_dir` (its header names the calendar's meetings on at the start): its path under the header opens it read-only |
| Dictate | Hold Right ⌥ and talk: the words go into the new-task box, a reply, a terminal or a file at its caret, heard on this Mac. In an open task no click is needed; ⌘⌘ asks the dispatcher instead |
| Point at something for a task ("this message", "this error") | ⌃⌥⌘Space, from any app: the pane in use freezes as a picture. Drag to circle, ⇧-drag a box, ⌥-drag a line, click to type a note. ↵, type what you want, ↵ starts it (⌘⇧↵ for later). Esc leaves the picture; Esc in the title cancels the draft. The task keeps the pictures and the text under what you circled as its brief: [Capture](reference.md#capture) |
| Report a bug in Taloplex (`developer.ottospace_repo` set) | ⌃⌘B or the bug at the top right: drag a box round it, type a comment; Whole app; ⌘↵ sends it to an agent in a new worktree; Esc cancels |
| Capture a second pane into the same draft | While drawing, click the other pane. Or press ⌃⌥⌘Space again |
| Give an agent a task's brief | In a terminal of the task: `ottospace ctl "{\"cmd\":\"task_brief\",\"id\":$OTTOSPACE_TASK}"` |
| Tag the task | In that line: `#project` · `>repo` · `@agent` · `%machine` (a paired worker) · `/path` · `$skill` · `^reference` · `p1` … `p9`. A dropdown finishes the tag at the cursor: ↑↓ move, ↵ or Tab takes the highlighted row (↵ never starts a half-typed tag), Esc closes it. A tag's cap under the line types its mark. [All tags](reference.md#tags) |
| Call several agents (`calls` flag) | Two to four tags: `@bob @alice why is login slow? >app`. Each answers alone, then the picker's agent makes the change. `+shared` among the tags lets them see each other's terminals and pages. A mode picked is every agent's that has modes |
| Add files to the task | Drag them from Finder onto the box, click +, or copy in Finder and ⌘V: each becomes a `/path` |
| Run the agent in a folder | Type `~/`, `/` or (with a `>repo`) `./`, and take a folder from the dropdown: "runs in ~/notes/ ×" shows it. The path stays in the title |
| Point the task at a tab, a pane or an app | `^name` in the line, or ⌥-click the tab or pane while the box is open |
| A task's tabs | Its space, behind its badge on the bar. Starting a task (↵) gives it its own, in the same folder or a new worktree; ⌥⌘N first (`Existing branch`, `this workspace`), or an empty workspace, puts it where you are, tabs and all untouched: a workspace may hold several, sharing its folder. From Home it opens its own, with one empty tab; ⌘T joins the space on show; drag a tab onto another space; palette: Move Tab to… |
| Answer an agent from its code city | Click it while it needs you: its card opens beside it. `a` allow, `d` deny, `m` deny with a message, or 1–9 and ↵; Esc closes it, answering nothing; Open conversation goes there |
| The next task that needs me | ⌘J: its space and chat; again: the one after |
| A `claude` or `codex` I typed in a terminal waits on me | Counted in `needs you`; ⌘J with no task waiting focuses its pane |
| See terminal agents with my tasks | Each live one is a card under Needs you or Running, read-only; Hide until it asks again in a new turn (Show peeks, Unhide brings one back); ended ones stay dim a few minutes |
| Jot a note for later, with the meeting and transcript | ⌘⇧N, type, ↵ (⌘↵ starts it now, in a new worktree or this checkout: ⌥⌘N). It is filed under the project in front; × on its #project leaves it untagged |
| Start a project | Projects ▸ + ▸ New project (or ⌘P, New Project): its name, ↵, and its note opens to write in. New area is beside it |
| Give a project an icon, a priority, a due date or links | Right-click its row, or its ⋯: Icon…, Priority…, Due…, Add link…. Or at the top of its `README.md`, between `---` lines: `icon: 🛰️`, `priority: 1`, `due: 2027-01-15`, `links:` with `- ~/code/app` under it. Links are rows under the project: click to open. Its + starts a task in the first linked repository |
| Jot down an idea | ⌘I (⌘⇧I below, ⌘⌃I in a new workspace), type: a page beside you, saved in your notes as you type; ⌘W closes it. Find it under Projects ▸ Ideas |
| Make an idea a project | Right click it under Ideas, Promote to project…: its page is the project's note, and the new-task box asks how to start |
| Go through what waits on me | ⌘J: each task whose agent asks first, answered in its conversation (a question: 1–9 pick, ↵ send; a message, a setting or a move: its buttons at the foot), then the rest of Needs you |
| Set this week's focus | Tasks ▸ This Week's Focus…: tick up to four projects, ↵; what is in them comes first in Needs you and for ⌘J |

| See what needs me at a glance | Home (Go to Welcome) is the home screen: under its house and the word Welcome, a list of what goes there (Open an app ⌘E, Terminal ⌘D, Browser ⌘B, New task ⌘N: click a row or press its key; every empty tab or pane shows the same list on the grid (File explorer ⌘O too where it has a checkout), a pane only Open an app and File explorer, and a tab's New task starts there), up to three tasks under Needs you, and a node for each of the first 12 listed tasks. Left to right is the project; within a project the older task is farther; the colour is the state. No node sits under the text, so a small window shows fewer. Hover a node for its title; click a node or a row to open its conversation |
| See the inbox | Tasks on the rail (an amber dot on its icon while a task needs you): Needs you, Running, Sleeping (its agent wakes itself: `wakes in 12m`; **Wake now** at its conversation's end), Later, Done today, Done (older, folded). Click a heading to fold it, or ⌘⌃E, move to it, ↵ or space. A task waiting on cards lists them under its row (`? question · 2 of 3`, `⚠ Wants to run: …`, `+N more`): click one to answer it in the drawer |
| See tasks by machine | Machine in the Tasks header, once a machine is paired: this Mac, then each machine. A name's + is a new task there |
| See tasks by project | Project in the Tasks header (State goes back): a group a `#project` with a bar of its states, then "no project". A name's + is a new task in it. Today's work is under the list |
| See a task's time and tokens | Hover its row: started, agent time, workspace, tokens by model |
| See agent sessions that are no task (a Claude Code or Codex started by hand) | Tasks on the rail, under Elsewhere (folded at first: click its heading; the last 7 days, `sessions_range` for another): one line a row, its title (else repository) and runner; hover for what it does now, the model, when last active. A click shows its conversation in the drawer: Resume session goes on with it, unless it is at work in another terminal (then watched: its calls and edits, a message at a time). Hover a row: Track makes it a task (its conversation too), Hide removes it until the next start. [More](reference.md#sessions) |
| Rename a task | Right click its row (or ⋯ in its conversation's header) ▸ Rename: type, ↵. Empty gives its title back |
| Set its priority | `P3 ▾` in its conversation's header, or right click its row ▸ P1 to P5: the inbox sorts by it; the row says it unless P3, the default |
| Cancel a waiting task, stop a running one | Right click its row ▸ Cancel task, or Stop agent; Cancel is also on its hover and in its header |
| Snooze 1 hour / hold / dismiss / undo | ⌘⌃E on Tasks, then `s` / `h` / `x` / `u`. By mouse: Snooze (1 hour, 3 hours or tomorrow 09:00) and Done on a row you hover, Clear on a done one (hold is `h` only); "Undo" then shows at the top for 6 seconds |

The status bar shows how many tasks work and need you. Tasks are kept in `~/.ottospace/tasks`, or the `tasks` setting.
A tag counts only if its name is known (`>repo` in the Repos list, `@claude` or `@codex`, a model family's newest as `@opus` or `@astra`, a runner with a model as `@claude-opus-5-5` or `@codex-gpt-6-astra`, a skill that is installed, a path that exists); any other word stays in the title.

From a shell or an agent:

```sh
ottospace ctl '{"cmd":"task_new","line":"fix zoom flicker #canvas >flow-workbench @claude p1"}'
ottospace ctl "{\"cmd\":\"task_add\",\"title\":\"review my PR\",\"state\":\"needs_you\",\"tab\":$OTTOSPACE_TAB}"   # a task tied to the tab this shell started in
ottospace ctl '{"cmd":"task_set_state","id":1,"state":"needs_you"}'   # running, needs_you, done, ...
ottospace ctl '{"cmd":"task_list"}'
```

## Terminal text

| I want to | Do |
|---|---|
| Scroll back | Wheel or trackpad · ⇧PageUp ⇧PageDown · ⇧Home ⇧End |
| Clear the terminal and its history | ⌘K |
| Select | Drag · double-click a word · triple-click a line · ⇧-click extends · Esc clears |
| Copy / paste | ⌘C / ⌘V: the copied cells pulse and the pane says "Copied 3 lines". A paste goes at once, line breaks too |
| Let a terminal's program copy | It asks in the pane's header: ⌥⌘C copies, ⌥⇧⌘C always for this pane, in the terminal you are in; or click |
| Give a file to the program | Drag it from Finder onto the terminal (or the drawer's message box): its path is typed, quoted, no ↵ |
| Select with the keyboard | ⌘⇧C, then `hjkl` move, `v` select, `y` copy, Esc leave |

Scrolling is the program's own inside full-screen programs (vim, less).

## Drive it from a shell

```sh
ottospace ctl '{"cmd":"state"}'                                   # everything, as JSON
ottospace ctl '{"cmd":"split","axis":"down"}'
ottospace ctl '{"cmd":"type","pane":3,"text":"cargo test; echo done-7f3a-$?\r"}'
ottospace ctl '{"cmd":"wait","pane":3,"pattern":"^done-7f3a-[0-9]+$","timeout_ms":600000}'
ottospace ctl '{"cmd":"capture","pane":3,"history":true}'
ottospace skill                                                    # the guide for agents
ottospace skill --socket                                           # every request and state field
```

A shell started by Taloplex has `$OTTOSPACE_PANE` and `$OTTOSPACE_TAB`: the tab it started in.
If the pane was moved to another tab since, this gives the tab it is in now:

```sh
ottospace ctl '{"cmd":"state"}' | jq --argjson pane "$OTTOSPACE_PANE" '.state.tabs[.tab_panes | map(any(. == $pane)) | index(true)].id'
```

## Settings

`~/.ottospace/settings.json`, read at start. ⌘, (Open Settings) edits it in the editor; on
save a toast says what is wrong (`settings.json:3:1 trailing comma`) or which keys need a
restart, and the rest applies at once:

```json
{
  "terminal": { "font": "JetBrains Mono", "font_size": 14, "cell_width": "round_up" },
  "repos": ["~/code/app", "~/code/web"],
  "tasks": "~/notes/tasks",
  "sessions": true,
  "session_dirs": { "claude": ["~/.claude"], "codex": "~/.codex" },
  "session_quiet_minutes": 3,
  "agent_models": { "claude": ["claude-opus-5-5"], "codex": ["gpt-6-astra"] },
  "agent_commands": { "claude": "ja claude" },
  "account_switch": { "claude": "ja" },
  "capture_key": "ctrl-alt-cmd-space",
  "return_double_cmd": true,
  "capture": { "keep_images": true, "ax": true },
  "windows": [{ "app": "us.zoom.xos", "title": "Zoom Meeting", "do": "ignore" }],
  "features": { "whisper": true }
}
```

A mistake in a key (one that does not exist, or a wrong value) shows in a toast: that key
takes its default and the others still apply. If the file is not a JSON object at all, every
setting takes its default.

`sessions`: `false` reads no agent session files. `session_dirs` names where Claude Code and Codex keep them, if not `~/.claude` and `~/.codex`. `session_quiet_minutes`: a task adopted from a session moves to Needs you after the session has been quiet this long (default 3; 0 never). `agent_models`: the models `@` offers after each runner, as its CLI names them, in place of the list its CLI gives at start (Recheck Models in the palette asks again). `agent_commands`: what your shell runs in place of a runner's program (`ja claude`: an alias works); only the file sets it. `account_switch`: what picks your account, put before it at each start (`ja`); with it, a chat a usage limit stopped offers Try another account. `usage_commands`: what prints `{"left": 72}` for a routine that picks its model; `model_cutoff`: the percent left under which it passes a model over. A chat a usage limit stopped also offers Resume at the window's reset (`continue`, a minute after).

`features`: [feature flags](reference.md#features), each `true` or `false`; ⌘⇧P ▸ Features… writes them. A flag is temporary and about readiness; a preference is a normal setting.

`capture_key`: the key that captures the pane in use (`"off"` for none). `return_double_cmd`: `false` turns ⌘⌘ (Ask) off. `return_caps_lock`: `true` makes Caps Lock the return key while Taloplex runs. `hide_dock`: `true` hides the Dock while Taloplex runs. `capture`: `keep_images` `false` writes no picture; `ax` `false` reads no accessibility tree for a capture.

The Calendar section (at the rail's foot under the divider, with Skills, only while `calendar_ics` is set) draws a day as Outlook's day view: blocks as tall as they last, overlaps side by side, over an hour free pressed into a band (`2 h free`), all-day events in a strip at the top, and now's line across in the accent colour with the time; it opens with now in view, and ⌘⌃E starts on the meeting that runs (else the next); `‹ ›` in its header (← → in list mode) go a day back and on, 7 each way, `Today` (`t`) comes back; ↵ or `Join` opens a meeting's link. Its rail cell has an amber dot near a meeting, a filled badge while its notice stands.

`calendar_ics`: your calendar's feed (an `https://` link or a file) for the [meeting timeline](reference.md#meeting-timeline): a band of the workday (`calendar_workday`, `"09:00-17:00"`) above the status bar, hover a block for its details (now's tick: the next meeting and when the feed was read), a pulse from 10 minutes before, and at the start, if you are in no call (or still in an earlier one), a meeting notice on a toast (Join, × to dismiss) and a notification. `calendar_notify: false` turns alerts off; `calendar_notify_for: "links"` alerts only meetings with a meeting link; `calendar_email` (your address in the feed) leaves out meetings you declined; `calendar_hide_free: true` leaves out free entries (a feed without attendees); `calendar_colors` colours by title (`[{"match": "1:1", "color": "teal"}]`). On the band calls sit in lanes over faint blocks of time held; a block that starts with `Focus` or `Deep Work` and has no call link is green.

`windows` rules name windows Taloplex leaves alone (`ignore`), or say where a new window of a hosted app goes (`split`, `float`), by `app`, `title`, `identifier` and `subrole`: [reference](reference.md#settings).

`repos`: the repositories Repos lists, in its order, none until you add one. Older settings named folders to look in: a folder of repositories there shows as one folded group (remove it, add the ones you use); `~/code` and `~/notes` are no longer looked in by default.

`OTTOSPACE_REPOS` (directories, `:` between them) wins over `repos`, and lists what they hold flat. `OTTOSPACE_HOME` names another folder than `~/.ottospace`.

## Not there yet

- Quitting ends what runs in terminals: tabs, splits and folders come back, with their last lines and the command offered on the prompt, not the programs. An app that is not running is not started: its pane offers `Open <App>` (`restore_apps: true` starts it).
- Filing a task starts nothing: no agent and no worktree. The task gets its first tab when you open it.
