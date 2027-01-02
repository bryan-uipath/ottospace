# File viewer

A pane that shows a file; code and text are typed into in place. Owner-approved plan: A the viewer, B a markdown fixture
(built); C a markdown pass (built); D an explorer, E comments (later).

## Built (A, B)

- **A pane kind**, `Kind::File { path }`. Its view is the model's `viewers` by pane
  (`viewer::Viewer`): `shows` (by the name: `markdown`, `code`, `text`, `image`), `read` (what
  the shell found: `shown` with its lines, `missing`, `too_large`, `not_file`, `binary`,
  `unreadable`), `top` (the first line on show), `most`, `page`, `pending` (a count typed) and
  `opener`. Never the text. `settle_viewers` keeps one view for each viewer pane after every step.
- **Opened from** ⌘E's File… (`PickItem::File` → `Effect::ChooseFile` → the open panel →
  `OpenFile` as the user's; the open panel, not a path field: no completion to build and
  macOS's own recent places and search), ⌘-click on a path in a terminal (`viewer::path_at`,
  `viewer::absolute`, then the shell resolves links and checks it is a regular file) or on a file
  link in the conversation or in a viewed file, and `open_file` on the socket.
- **Reuse** (`OpenFile { reuse }`, for the explorer): the viewer a pane opened with `reuse`, in
  that pane's tab, shows its next file; the keyboard stays on the opener. Without one, or once
  it moved to another tab, a new viewer opens beside it. A terminal's ⌘-clicks use it.
- **Reads** on a thread: opened with `O_NONBLOCK` (a pipe never blocks), then judged by `fstat`
  of what was opened, so only a regular file of at most 5 MB is read. A NUL in the first 8 KB, or
  text that is not UTF-8, is `binary`; a picture is known by its first bytes.
- **Reloads**: the file's mtime, size and inode looked at twice a second; a change read once it
  has held still for 0.2 s (an editor's save may write twice). The core keeps `top`, so the view
  stays at its line.
- **Keys** (`vim::Keys`, reusable by the explorer): a count before a motion (`10j`, `3G`, `12gg`),
  `0` alone no count, capped at 99,999, Esc takes it back, any other key drops it. `vim::moved`
  says where a motion goes. Markdown opens as its source (`Viewer::new`). ⌃G: drawn in its place with
  Preview (`viewer_preview_shown`, `viewer_turn`), and back with Edit, its text and undo kept (`Viewer::file`); a diff's after in a viewer
  beside, to type into; not drawn where the viewer is typed into in place (`viewer_edit_shown`), nor on a picture, by its
  name (`viewer_editable`). A file no viewer takes: `Effect::EditFile`, the user's editor in a terminal
  beside, run as Open Settings runs it (`Terminal::edit`).
- **Draws**: markdown by the conversation's renderer, shared (`conversation::Links` says whose
  links: a chat's, judged in its repository; a viewer's, in its file's folder), with larger caps
  (`markdown::FILE`); code and text as a virtual list of lines with numbers; a picture.
- **At lines** (`OpenFile { at }`, `viewer::Lines`, for evidence): from 1, both ends in; line 0
  is none, a range written backwards the same lines. `Viewer::mark` puts the first `CONTEXT` (3)
  lines below the top and keeps `marked`; once read it is cut to the file (past the end: the last
  line; an empty file or a picture: none). A viewer of the file in `from`'s tab moves and
  re-marks instead of a new one (`viewer_of`); drawn markdown switches to its source (`shows:
  code`) and is read again, since a rendered row is no file line. The mark goes with another
  file, other lines, the pane, or Esc with nothing typed. Typed: `viewer::split_lines`
  (`a.rs:12`, `:12:3`, `:12-14`), for a terminal's ⌘-click; a chat link drops it (left). The
  shell tints the rows and draws a bar in `theme::MARK`; a test run's `marked_rect` says where
  the first is drawn. Not kept in `layout.json`.
- **Syntax** (`syntax.rs`): a code file whose extension or name has a grammar (one table in the
  core, `viewer::GRAMMARS`, also for a fence's info string: `lang_of`, `lang_named`) is parsed by tree-sitter on the read
  thread, at most 2 MB (`MAX_PARSE`) and 0.5 s (`BUDGET`, a progress callback that stops it);
  else `highlight`'s lexer, as before. The tree is kept with the view; the lines drawn are
  coloured 128 at a time (`CHUNK`, a query cursor over their bytes), each chunk once. A capture's
  name gives its token (`syntax::token`: keyword, string, comment, number, type, function,
  punctuation, key), its colour `highlight::colour`. Of two captures of one node the query's
  first wins, an inner node over an outer; code inside a string (`${name}`) is plain. A line is
  coloured as far as it is drawn (2000 characters): a minified file's one line costs no more.
  The state's drawn `syntax` names the grammar. A 2 MB file of any of them parses in 0.12 to
  0.22 s (release, M-series; `syntax::tests::timings`); one that does not parse as its language
  can take over a second, and gets the lexer at 0.5 s.
  Markdown stays the renderer's; its fenced blocks (and a chat's) are coloured by the grammar
  their info string names (`syntax::fence`, same caps), else the lexer. Markdown's
  source: the markdown grammar, with its paragraphs (the inline grammar), fences,
  front matter and HTML's `<script>`/`<style>` each parsed as a layer over its ranges (the
  grammar's injections query; 3 deep at most). The file's own parse is the one budgeted up
  front; a language inside is parsed when its first line is drawn (each within the budget, else
  plain): a 2 MB markdown file has some 27,000 paragraphs, 2.3 s parsed all at once. A fence
  never closed stays plain. Queries made for Neovim (`Here::later`) let a node's later pattern win.
  The grammars are one table (`syntax::HERE`): a language without its row is the lexer's, so a
  grammar is removed by its row and its dependency. A fence's colours are kept by language and
  text (`syntax::fence`): a reply drawn again or streamed past a fence parses it no more. On the
  main thread a language's query is built aside, the lexer's colours until it is ready
  (`syntax::take_built` draws again; a reply's blocks are made again, `syntax::built`).
  **One deadline per unit of work**, not per parse (an agent's reply is untrusted: 200 fences at
  0.5 s each would hold the window 100 s): a reply drawn on the main thread has `MAIN_TOTAL`
  (15 ms) for all its fences, a chunk of a viewed file 15 ms and at most `MAX_INNER` (32)
  languages inside; a viewed markdown file's fences, on its read thread, `BUDGET` in all. What is
  left when it runs out is the lexer's (or plain) and is not kept: the window draws again and the
  next draw goes on. A parse that had at least half the time and still ran out is too slow for
  the main thread: kept as the lexer's (or plain).
- **Title menu** (`MenuOf::Title`): a viewer's or an agent's page's (`Page::File`) header title is
  a button, its full path (`~/…`) in a tooltip; the user's click (only theirs: `TITLE_USERS`) opens
  Copy path, Reveal in Finder and, for a page or a picture, Open in browser (`Effect::OpenFileInBrowser`; a test
  run counts `counts.browser_opens`, opens none). A press that moves drags the pane, as before.
- **Kept** in `layout.json` (and marks, workspaces) as `RecordKind::File { path, top }`.
- **B, the fixture**: `crates/ottospace/tests/fixtures/markdown/fixture.md` and `checker.png`.
  Beside the tests, not in `docs/`: the renderer's unit test includes it, the e2e tests copy it,
  `scripts/shots/viewer-markdown.jsonl` opens it at six places; and a change only under `docs/`
  runs no CI, so a change to the fixture would show no pictures.

- **Caret** (`docs/ai/editor/plan.md`, row 2): a code or text viewer (not a diff)
  holds a `Buffer` of the read text in the core (`Model::buffers`, never serialized) and a
  `caret::Caret` (anchor, head, on grapheme boundaries). The shell sends the text
  (`Action::ViewerText`) after `ViewerRead`, and pointer events as `ViewerPoint { line, column }`
  (a byte column from the shaped line). Keys: arrows (⌥ ⌘ ⇧) move the caret and the view follows
  (`Effect::ViewerScroll`). ⌘C is the user's (`clip::Verb::Copied`).
- **Motion** (row 5): the model moves at once; the shell eases what is drawn
  (`viewer::Motion`, `glide`, one damped spring in closed form, ζ 0.72: a retarget keeps its place
  and speed, a move lands past its place by under 4% of it, never drawn past the file's ends): the caret glides from where
  it is painted (an edit or a drag snaps),
  `ViewerScroll` eases the list's offset (an edit's follow snaps; the wheel takes over mid-way),
  and the text scrolls sideways to keep the caret `glide::MARGIN` from either edge. The core is
  told where an eased scroll ends, never where it is on the way. Reduce Motion: at
  once. `counts.editor_frames`: none at rest.
  State: `cursor` (head) and `selection` (`[anchor, head]`, only when not empty), byte offsets.
- **Editing** (row 3): `model/editing.rs` keeps a `Doc` per file, by its real path
  (`ViewerText`'s `file`, the shell's `canonicalize`: a link and its target are one), shared by
  every viewer pane on it (buffer, undo, the run being typed, the disk stamps, the conflict). Each
  pane keeps its own caret, selection and view; an edit in one shifts the others' carets
  (`Buffer::take_splices`, `Caret::shifted`). Text in: `ViewerInput` (typed, marked by an input method,
  pasted); keys: `caret::edit_key` (⌫ ⌦ by char, word or line, ↵ with the file's ending and the
  line's indent, ⇥ the file's indent, ⌘X, ⌘Z, ⇧⌘Z, ⌘S). All the user's alone (`USERS_ALONE`):
  agents never type into a person's unsaved buffer.
  - Undo steps: typing at the caret within `PAUSE_MS` (1 s) of the last letter joins one step, as
    do deletes in a row; a move, a click, a newline, a paste or a cut seals one.
  - Save: `Effect::SaveFile { file, path, text, revision, expect }`. The shell (`editing::write_safely`)
    resolves the link, compares the file's stamp (mtime, length, inode) with `expect`, writes a
    temp file beside it with its mode, then `renamex_np(RENAME_SWAP)`: if the bytes it displaced
    are not the ones expected, they come back as `Saved::Displaced` (nothing of theirs is lost). A
    file with hard links is written in place. `ViewerSaved` (the shell's alone) marks the revision
    saved only when written.
  - Disk changed (`ViewerText` with a new stamp): clean, the text is taken, the caret kept;
    unsaved, never: `conflict` (`changed`, or `displaced` after a save that raced) and the foot.
    Keep mine saves against the new stamp; Take theirs replaces the text as one undo step; Show
    diff opens the diff view (file against `HEAD`), not a three-way merge.
  - Unsaved (dirty, or a displaced write not yet answered): closing its last pane, quitting, Done
    and a workspace's × ask (one row a file; closing one of two panes on it asks nothing); a tab's close keeps it, focuses it and says why; a
    client's close of it is refused (`CLOSES_ALONE`).
  - A displaced write that is not text (binary, too large) is swapped back and comes back as
    `Changed`; a save's stamp is the written file's own (`fstat`), so a write after it is read.
  - Deferred: a three-way merge.
  - Colours while typing (row 4, `recolour.rs`): the frame after a key moves the last colours
    with the edit (`recolour::shift`: runs before stay, runs after move, a run the edit is inside
    or continues stretches), so nothing is drawn plain; then the text is coloured again off the
    main thread (its grammar: `Tree::edit` and a parse from the old tree, the lines near the edit
    coloured there; else the lexer) and swapped in. Edits made meanwhile are moved into it. A
    reparse past `BUDGET` keeps the moved colours. A test run's `styled`: the runs on show.
  - Letters type; the gutter's speech bubble (`ViewerComment`) comments on the caret's
    lines through the same composer.

## What the renderer gets wrong in the fixture (input for C)

See the pull request that built this: headings all one size, checkboxes as `[x]` text, table
alignment ignored and a wide table squeezed, no syntax colours, callouts and footnotes as text,
bare addresses not links, a picture drawn twice (its link and the thumbnail), raw HTML leaves
blank lines.

## Next

- **C, markdown pass** (built): the list above fixed in `markdown.rs` (structure: heading levels
  and slugs, task boxes, table alignment and widths, callouts, footnotes, bare addresses, Slack
  mentions, `#anchor` links); `highlight.rs` colours fences by label and code files by extension;
  `picture.rs` sizes thumbnails. Left: GPUI wraps a long address before any `/`.
- **D, explorer** (built: `Kind::Explorer`, `crate::explorer`, `explorer_pane.rs`): a checkout's
  tree; `vim::Keys` (`j` `k` `gg` `G`, counts; no pages: the core knows no rows on show), `h` `l`,
  `o`, and `/` to a name (letters used to go to names); ↵ sends a file to
  `OpenFile { beside: explorer, reuse: true }`. `Model::explorer_selection` is the pane's fact a
  city behind it may follow (not built).
  It makes, renames, trashes and takes in files (`explorer::Change`, `Effect::ExplorerChange`): the user's alone, through
  the same link-refusing folders as a listing, never over one that is there.
- **E, comments**: `V` in the viewer starts a line selection (a `Keys` motion extends it); a
  comment is kept by path and line range, never in the file.
