# Editor: from the file viewer to a lightweight editor

Merged from three brainstorms (`brainstorm-fable.md`, `brainstorm-opus.md`, `brainstorm-astra.md`).
Owner's ask, 2026-12-20: grow the read-only viewer into a lightweight editor; vim-inspired but
insert by default, vim (Normal by default) opt-in; smooth scroll and cursor glide;
selections and motions very visible; changes selectable and commented; GitHub PR comments inline,
read and posted, with back-and-forth navigation.

## Decided

- **The owner, 2026-12-20:** reverses `review/plan.md`'s "Nothing posted to GitHub" (2026-11-25).
  PR review threads are read inline, and in time posted from ottospace.
- **The owner, 2026-12-20:** a hard-linked file is written in place (every name keeps the change),
  not swapped.
- **The owner, 2026-12-20:** one buffer per file, keyed by its real path, shared by every pane on
  it (PR 3b, `editor/shared`); PR 3 kept one per pane.
- **The owner, 2026-12-20:** three-way merge of unsaved text with an agent's write is deferred;
  the conflict foot (Keep mine / Take theirs / Show diff) stands.

- **The owner, 2026-12-22:** comments are drawn in an *inset*: the document opens between two lines
  onto a lower floor, shadowed by both edges, tight (half a row above and below), the gutter going on
  through it (`comments-mockup.html`). Code lenses use the same inset later.
  A bracket in the gutter runs beside the lines a comment is for and turns into it. No header row:
  who sees it and its state sit at the right of its first line, its actions on the reply's row.
- **The agent answers** in the comment (`comment_reply`, by the number its message gives), only the task's it was
  last sent to, never closing it. No notice: its turn's end is one already.
- **Kept** in `layout.json`, with their workspace: they live and go as it does. A number is not given twice (until Start Fresh), so an
  agent's late answer cannot reach another comment.
- **Resolve:** `R` or its button on a GitHub thread, at once, `R` again reopens it. Not `x`: that takes a draft answer
  back, and pressed twice would change what others see.
- **After a crash** unsaved text is back, not offered: over the file as one change, so ⌘Z is the answer no. Kept in
  `~/.ottospace/unsaved`, a file each, by the one instance that holds `routines.lock`; let go by a save, a close or
  a yes to the quit question that named it, never by a client's quit or a signal. Until it is in the editor, what is on
  disk stays, for good if its file is never opened again.
- **One register:** `y`, `d`, `c` and `x` fill it, `p` puts it; `y` alone is on the clipboard too, so a `dd` never
  replaces what was copied elsewhere (⌘V pastes that).
- **The owner, 2026-12-22:** vim's comment keys: `gm` new, `]n` / `[n` next and previous, `za` / `zM` /
  `zR` collapse one, all, open all; on a thread `r` replies, `x` closes. Only the user closes one.
- **The owner, 2026-12-22:** a new comment on your own change goes to the agent; on another's pull
  request, to GitHub. Every thread names who sees it (Agent, Only me, PR #n), fixed once shared. ⌘↵
  sends the agent's alone; a PR's are posted only by Submit review, which asks first.
- **The owner, 2026-12-22:** to design once insets land: moving through a diff in the editor (next and
  previous change, before / after), its deleted lines perhaps drawn in insets.
  Mockup: [diff-mockup.html](diff-mockup.html), its keys agreed by the owner 2026-12-23. The page is one side, whole; the other side's lines lie in
  insets. All open to start with, unchanged lines too, so the context shows (the owner, 2026-12-23); `za` or a click folds one
  stretch, `zM` leaves only the changes, `zR` opens everything (folding: done). `]c` / `[c` go on to the next file when pressed again at the last change,
  `]f` / `[f` by file, `gb` flips before and after with the caret's line held on screen (done; the other side's rows stay in their place, drawn sunk).
- **The owner, 2026-12-23:** (done: `crumbs.rs`, `gs`) at the top, the file's full path, then what holds the line in the file (module, type, function), each
  part easy to go from. In the same mockup: a click, or `gs`, lists the changed files of a folder, or the types and functions beside one
  with what changed in each. It speaks of the caret's line, or of the first on show once the caret is scrolled out of sight.
- **The owner, 2026-12-23:** a diff can leave out changes of white space only; said while it does.
- **The owner, 2026-12-23:** to design: a review mode. Files marked complete collapse (as on GitHub); a progress bar of
  the files reviewed, the brief one of the things to read; after the first read, a tour of the key changes, and comments
  that ask an agent about them, not posted (yet). To build on: the review list (`review/plan.md`), whose tick is the
  user's own (built: a box they tick and clear; opening ticks nothing); threads for the agent; the city's tour. Built: Space, the bar, the meter, the brief (the pull request's description; none without one) as the first page. Built too: comments (the pull request first on another's, else the agent; a note, `gp`), and the tour (`gt`, `]t` / `[t`, esc). Mockup: [review-mockup.html](review-mockup.html): one page at a time (the owner, 2026-12-23: no single long page), the brief first, Space reads it and turns to the next unread, a meter of the changes in the file seen so far
  (the owner, 2026-12-23; a change on show and still for a moment; never blocks), a one-page view maybe later, a comment asks the agent first (another's pull request itself: 2026-12-28), ⇥ makes it a note only the user sees (the owner, 2026-12-23), then one for the pull request;
  `gp` writes an answer or a note up for the pull request.
- **The owner, 2026-12-22:** scrolling never moves the caret, vim's keys on or not (a terminal editor's
  limit, not ours): out of sight, a glow at the edge says which way it is.
- **The owner, 2026-12-22:** to design: several cursors, and a gesture for them (was a non-goal).
  Proposed (`cursors-mockup.html`): ⌥ click adds one, ⌥ drag a column, ⌃N the word's next place (⌘D splits a pane), ⌃X skips one,
  ⌥⇧↓ ↑ the next line, ⌃V vim's block; every key acts at each, one `u` for all, Esc back to one.
- **The owner, 2026-12-25:** that mockup is good; `V` makes cursors too: `I` at each line's first letter, `A` at its end, none on
  an empty line. Lines deleted: a line goes once, however many cursors are on it; each cursor lands on the line that takes its
  place; those that land on one place are one; `u` brings back the lines and the cursors.
  Done: ⌥ click, ⌥⇧↓ ⌥⇧↑ and every key at each (`cursors.rs`, `model/cursors.rs`: each takes a turn as the main one, its text for `p`
  its own); ⌃N and ⌃X, ticks at the edge; ⌥ drag, ⌃V (`Cursors::block`: its corners; its lines' cursors made
  again at each move), `V` with `I` `A`. 5,000 cursors at most: each key's time goes by their square. Not as vim: Esc leaves a cursor on each line; `I` on
  a line too short for the block types nothing there, nor does `A` past its end.
- **The owner, 2026-12-23:** wants the editor and diffs in other places. Proposed, after breadcrumbs: first an
  editor with no pane and no file behind it, laid over what asks for it (⌃G in the message box, then the
  new-task box and comments); then a diff of any two texts in a pane, first a routine against the one last
  approved (today only its hash is kept). A conversation keeps its small diff cards; a click opens the diff.
- **The owner, 2026-12-23:** a diff says when a block only moved, within a file or from another, not as new code. Picked from
  `moved-mockup.html`: one row where it left, open and quiet where it came to, `go` between the two. Our own matching
  (`moves.rs`, over the whole change's `-U0` patches), not `git diff --color-moved`: that leaves out a line edited on the
  way, and takes a lock file's lines for a move.
- **The owner, 2026-12-22:** relative line numbers, a setting (done: `editor.relative_numbers`, the caret's line its own number). ⌃G opens this editor in
  place of `$EDITOR`, and the `editor` flag goes, after vim's operators and crash recovery. Files: done, the flag
  retired (`$EDITOR` only for a file no viewer takes). Messages and the new-task line: done (`model::editor::DRAFT`, a view of no pane
  and no file), their long lines wrapped (`wraps.rs`: a line's next rows are held as an inset). Later: `dgj`, `⌘←` by row.

- **The owner, 2026-12-24:** soft wrap in files, at the edge or at a fixed column (done: `editor.wrap`, on by default). A
  wrapped line's next rows are `Insets::wrapping`'s, before any comment under it. Diffs too, folds and moved code
  with them, and ⌥Z turns it everywhere until turned again (done, 2026-12-25). Later: the side rail's diff; `0` `$` by row.
- **Vim audit, 2026-12-24** (the owner's ask): each key, and 4000 made-up runs of the keys we have, through vim 9.1
  and through the model. Of the runs 3899 end with the same text and caret.
  - Added since: `*` `#`, `zz` `zt` `zb`, `H M L`, `ge` `gE`, `_` `-` `g_`, ⌃D / ⌃U / ⌃F / ⌃B where the view cannot go; `gu` `gU` `g~`,
    Visual's `u` `U`, `gv`; ⌃O ⌃I `''`, marks, `gi`; a count before `i a I A o O`, and `R`; ⌃A / ⌃X (`nrformats=bin,hex`; not `g⌃A`). `d*`: not yet. A case operator over nothing (`gU0` at a line's start) does nothing; vim's takes a letter.
  - Missing, most used first: `( )`, `[{` `]}`, ⌃E / ⌃Y,
    `gJ`, `O` in a block, named registers, macros, `:` (`:w`, `:s`), `is` `it`, `=` `gq`.
  - Not as vim: ⌃F keeps the caret's row; after `o`, Esc, `u` the caret is at
    the line's end; `di(` in `()` leaves the caret before it; `>` guesses the indent from the text (one odd line can change it); a
    change that did nothing (`X` at a line's start) still becomes `.`'s. `v$` never takes the break: ours by choice.

- **PR threads, 2026-12-22** (`pr_threads`): a thread is a `DiffComment` from GitHub, so steps, folds and
  insets are the same. Placed by side and line at the head read, only where the line still has the text it
  was written on (`diffHunk`). Outdated ones are not drawn yet: Review is to list them.

## Proposed (owner to confirm)

1. Review keys (`j k V c ]c ]n`) stay in read-only diff views. Since (2026-12-27, the owner: vim's motions in a diff, and one
   editor for the side rail's too): a diff has a caret over its rows, only read (`model/diff_caret.rs`); `j k V` are vim's there. An editable file, insert mode, uses
   the gutter `+` and a comment chord, plus a next / previous chord over one stop list (comments,
   then hunks). Chords chosen in PR 8 after a key audit: not ⇧⌘M (the new-task box's ✎,
   `ComposePen`) and not F8 alone (Play/Pause on a Mac keyboard unless fn is held).
2. With the flag on, every eligible source or text file opens editable. Patches, rendered
   markdown and pictures stay read-only (markdown gets a Source toggle; a diff row's "Edit file"
   opens the working file at its new line; a removed row, at the nearest surviving line; none for a
   deleted file).
3. Crash recovery of unsaved edits: required before `editor` moves from Experimental to Preview
   (on by default).

## Shape

- **Buffer** (`ottospace-core`, hand-rolled, no rope: the core's dependency rule; the viewer's
  5 MB cap holds). Lines with grapheme-safe positions, one `replace(range, text)` primitive, EOL
  style and final newline kept (open and save untouched: byte-identical). One buffer per file,
  shared by every pane on it; each pane its own cursor, selection, viewport. Never in the state.
- **Undo**: a log of inverse changes grouped by typing run, paste or vim operator; bounded by
  bytes; a saved mark so undoing to it clears the dirty dot. Not `edit.rs`'s whole-text snapshots.
- **One command vocabulary, two keymaps.** `editor.vim` off: modeless; `vim.rs` never called, no
  mode label, Esc changes nothing. On: opens in Normal; mode label in the pane footer; macOS
  shortcuts still work. A motion resolves to a destination and a range: movement, selection,
  operators and flashes all read it. The editable buffer's keymap is new; `vim.rs` stays as the
  viewer's, the explorer's and diff comments' scroll keys.
- **Save and agents' writes.** Clean buffer: reloads silently, keeps position. Dirty: never
  reloads or overwrites; save carries the last read's stamp, a mismatch shows a foot: Keep mine /
  Take theirs / Show diff. No autosave, no auto-merge. Saving is the user's alone
  (`Origin::User`); the socket never writes a file.
- **Writing safely.** Buffers are keyed by the canonical path (`CLAUDE.md` and `AGENTS.md`, a
  symlink, are one buffer). The temp file is written beside the symlink's target, its mode copied,
  then renamed over the target, never the link. A hard-linked file is written in place. The stamp
  check and the rename cannot be one step, so an agent's write between them would be lost: the
  displaced bytes are kept until the next read, and a stamp that changed after the rename shows the
  conflict foot with them. PR 3 tests a write injected between check and rename, and a save
  through a symlink.
- **Syntax on edit** (PR 4, `recolour.rs`): the keystroke drawn at once with the last colours
  moved through the edit (never plain, never the lexer for a grammar's file); tree-sitter
  `Tree::edit` + a budgeted reparse off the main thread, one at a time; a result for an older
  text is kept and the edits since moved into it.
- **Animation is the shell's**, over a model that already moved: cursor glides on motions, snaps
  on typing; scroll eases; a new target bends the motion from where it is painted, at its speed;
  long jumps cover the whole distance on the same spring. Flashes (yank, delete seam, landing line) follow the clip pattern: timed state in the core
  (`Model::clip`), the light computed by the shell (`clip_lights`).
  Reduce Motion: at once; `counts.editor_frames` zero at rest.
- **Visible ranges**: strong visual-mode fill with anchor and head marked; linewise fills the
  gutter; operator-pending previews its range; yank flashes ~180 ms; active search match distinct.

## Comments and GitHub

- Builds on `model/diff_comments.rs` (`V`, `c`, `]n`, the tray, ⌘↵ to the agent). Adds: gutter
  drag / shift-click to select, comments shift with edits, one stop list (local notes and PR
  threads, then hunks) for `]n` and the next chord, crossing files in Review's order.
- **Read** (`pr_threads` flag): a fixed `gh api graphql` query of a PR's review threads, paged,
  bounded. Placed by `review::Row`'s old/new lines at the reviewed revision, never by path and
  line alone; ambiguous or moved: outdated, listed in Review. Bodies untrusted, never in the state.
- **Post** (`pr_post` flag, last): reply to a thread, a new comment on a selected range, resolve.
  Local drafts batch into one pending review submitted by one explicit act (the user's, with a
  confirm naming the PR and count), never one write per keystroke or by an agent. Resolving a
  thread is GitHub's separate mutation: done after the review, each tracked, so a partial failure
  retries only what failed and never posts a comment twice. Refused if the PR's head moved since
  the anchors were taken; a comment posts only on lines that map to a row of the PR's diff at its
  head (refused on a dirty buffer, or a file that differs from the head). CLAUDE.md's shell row widened in that PR: `gh` writes,
  fixed argv, user-started only.
- **Needs you**: one item per PR with threads awaiting the user, never one per comment.

## Stack (its flag, `editor`, retired; each PR shippable, core tests + e2e + pictures)

| # | PR | Evidence |
|---|---|---|
| 1 | `feat(core)`: `Buffer`, changes, undo log; property test (boundaries hold, undo/redo round trip, untouched save byte-identical) | `cargo test` |
| 2 | `feat(viewer)`: cursor and selection, read-only: click, drag, shift-arrows, ⌘C, ⌘A | state `cursor`/`selection`; shot |
| 3 | `feat(editor)`: type, IME, paste, undo, ⌘S, dirty dot, close/quit question, conflict foot, safe write; gutter `+` so file comments (`diff_comments`) keep working | file edited and read back; dirty + external write writes nothing; save through a symlink; shot |
| 4 | `feat(editor)`: syntax on edit; a test-only `viewers[n].styled` and a `scripts/bench` editor-typing mode (today's are terminal only) | `styled` after edits; bench typing in 2 MB |
| 5 | `feat(editor)`: glide, smooth scroll, sideways follow (flashes move to 7, with the operators that make them) | recording; `editor_frames` at rest and Reduce Motion |
| 6 | `feat(editor)`: vim Normal/Visual, motions, search, counts; the caret's shape by mode (owner): Normal a block, Insert a bar, operator-pending an underline, the change of shape animated | keys `as: user`; mode in state; shot. Done; the underline comes with 7's operators |
| 7 | `feat(editor)`: vim operators, text objects, `.` | table tests vs vim; recording |
| 7b | `feat(editor)`: comments drawn in insets (`insets.rs`: rows on show and the file's), a bracket in the gutter | core tests; e2e click under an inset; shot |
| 8 | `feat(review)`: comments shifted by edits; comment and next chords; one stop list | e2e edit above a comment; shot |
| 9 | `feat(review)`: PR threads inline, read; CLAUDE.md gh read rule | `OTTOSPACE_GH` fixture; shot |
| 10 | `feat(review)`: threads in needs-you; hand a thread to the agent | e2e fixture PR |
| 11 | `feat(review)`: post replies and comments as one pending review; then resolve, on its own | stand-in `gh` records argv; nothing posted in tests |

1–3 alone are a usable editor. 3 is the point of no return: the viewer starts writing files.

## Not building

Plugins, full vim (macros, registers, ex ranges), autosave, auto-merge, a
Neovim backend, a separate review inbox. (LSP was here; since 2026-12-28 it is
[planned](../language-support/plan.md).)

## Unmeasured

Glide feel: PR 5 chose one damped spring (the owner's ask): caret and view ω 50, trail ω 26 rad/s,
ζ 0.72 (under 4% overshoot), a new target changing only the target; tunable (`developer.editor_*`). Per-key cost through `Model::update`, `String`/line-array cost on
large files. PRs 3–5 measure them.
