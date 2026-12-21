# From viewer to lightweight editor: a path (Fable)

Read: `docs/ai/file-viewer.md`, `docs/ai/review/plan.md`, `docs/ai/comment-anywhere.md`, core `viewer.rs`, `vim.rs`,
`edit.rs`, `review.rs`, `selection.rs`, `model/viewer.rs`, `model/diff_comments.rs`, `features.rs`, `prs.rs`; shell
`viewer.rs`, `syntax.rs`, `editor.rs`, `prs.rs`. Nothing was built or run; claims about behaviour are from reading.

## 1. What exists and is reusable

| Piece | Where | Reuse |
|---|---|---|
| Viewer pane, reads, reload | core `viewer.rs` (`Viewer`: `top`, `most`, `page`, `pending`, `marked`, `select`), shell `viewer.rs` (`FileView`, 5 MB cap, stat twice a second, 0.2 s settle) | The pane, the read thread, the stamp (mtime, size, inode) all stay. The stamp becomes the save's conflict check. |
| Count + motion parser | core `vim.rs` (`Keys::press -> Press`, `moved`) | The seed of the vim layer. Today it moves the view (`top`), not a cursor: 8 scroll motions only. |
| Text field | core `edit.rs` (`Field`: grapheme-safe byte offsets, anchor/head, IME `Mark`/`Replace`, UTF-16 maps, `key()` for macOS and Emacs keys, undo) with its own property test | The insert-mode key table and the IME contract carry over as is. The storage does not: one `String`, whole-text undo snapshots (`Snap`), tabs turned into spaces (`cleaned`). |
| Diff rows, hunk steps | core `review.rs` (`Patch`, `Row`, `step`), `Read::Diff`, `]c`/`[c`, `]f`/`[f` | Hunk navigation is done. |
| Comments on rows | core `model/diff_comments.rs` (flag `diff_comments`, Preview): `V`, `c`, `]n`/`[n`, `dc`, a tray that sends them to the workspace's agent as one message, `anchor()` finds a comment's rows again by its quote after a reread | "Select change lines and comment" is already built for vim keys. What is missing: non-vim keys, mouse, PR comments. |
| PR facts | core `prs.rs` (`Pr`: `review_decision`, `head_ref_oid`, `base_ref_name`), shell `prs.rs` (`gh pr list`, fixed argv) | Which checkout has which PR, and whether changes were requested. No review threads yet. |
| Syntax | shell `syntax.rs` (`Colours`: a tree-sitter `Tree`, its text, colours per 128-line chunk, 15 ms main-thread budget, lexer fallback) | The tree is kept, so `Tree::edit` + incremental reparse fits. Chunk cache needs invalidation by line. |
| Copy pulse | `clip_lights` (cells lit for 600 ms, `counts.clip_frames`) | The pattern, and maybe the code, for yank and operator flashes. |
| ⌃G | `Effect::EditFile`, shell `editor.rs` | Stays as the way out to a real editor. |

Two facts shape everything:

- **The model holds no file text today** ("Never its text", `viewer.rs` header). The shell's `FileView.body` has the lines.
- **The viewer's plain letters are already keys** (`j`, `k`, `V`, `c`, `]`, `d`; `model/viewer.rs::viewer_takes`). Insert-by-default collides with every one of them.

## 2. Architecture

### Buffer: hand-rolled lines, in the core, no rope

`ottospace_core::buffer::Buffer { lines: Vec<String>, eol: Eol, final_newline: bool, bom: bool }`.

- The viewer caps a file at 5 MB. At that size a `Vec<String>` is enough: a typed character is one short `String` insert;
  a new line moves at most ~100k 24-byte handles. No rope is needed until the cap goes, and the cap should not go.
- `ropey` would be a new dependency in a crate whose table says "std, serde, unicode-segmentation". Not worth it. Keep
  `Buffer`'s fields private and its API in (line, byte) positions so a rope can replace it later without touching callers.
- Positions: `Pos { line: u32, byte: u32 }`, always on a grapheme boundary (`edit.rs`'s rule). Reuse
  `unicode-segmentation` for word and grapheme steps.
- Round trip is exact: line endings, final newline, BOM and tabs are kept. A file with mixed endings, or one over
  2000 characters on a line (`MAX_DRAWN`), opens read-only with a reason. `Field::cleaned`'s tab-to-spaces must not be reused.

### Who owns it: the model

Decisions about text (what `dw` deletes, whether a pane may close) are decisions, so the buffer lives in `Model`
(`buffers`, `#[serde(skip)]`), not in `FileView`. The shell draws from `model.buffer(pane).lines(range)` and drops its own
copy of the lines for an editable view ("no second copy of model state"). The state gains only: `mode`, `cursor`
(line, column), `selection` extent, `dirty`, `pending`, `conflict`. Never text.

Alternative considered: the shell keeps a pure core `Buffer` as view state, as it keeps `selection::Selection`. Rejected:
`dirty` must gate close and quit, comments must shift with edits, and the property test must see it.

One buffer per path; a second viewer of the same file is a second view (own cursor, own `top`) of that buffer.

### Layers (all core, each unit-tested alone)

1. `buffer.rs`: `apply(Change { range, text }) -> Applied { inverse, shift }`. Nothing else mutates text.
2. `editor.rs`: `Command` (the one vocabulary): `Move { to: Target, select }`, `Insert`, `Delete(Span)`, `Yank(Span)`,
   `Change(Span)`, `Indent`, `Undo`, `Redo`, `Save`, `SetMode`. `Editor::run(Command) -> Vec<Outcome>` moves the cursor
   and edits.
3. Two keymaps, both `fn(key, mods, state) -> Option<Command>`:
   - `insert_keys`: `edit::key`'s table plus ↑ ↓ PageUp PageDown ⌘↑ ⌘↓ Tab ↵ ⌘S ⌘/.
   - `vim.rs` grown: count, operator, motion, text object. It emits the same `Command`s and knows nothing of the buffer.
4. `model/editor.rs`: `Action` → keymap → `Editor::run` → `Effect`s.

### Action / Effect surface

Actions: `EditorKey { pane, key, mods }`, `EditorText { pane, edit }` (typed text and IME, `edit::Edit`'s `Insert`,
`Replace`, `Mark`, `Unmark`), `EditorPointer { pane, at: Pos, clicks, shift, drag }`, `EditorPaste { pane, text }`,
`BufferRead { path, text, stamp }` (replaces the count-only `ViewerRead` for an editable file), `BufferWritten { path,
result, stamp }`, `BufferChangedOnDisk { path, stamp }`, `EditorResolve { pane, keep: Mine | Theirs }`.

Effects: `WriteFile { path, text, expect: Stamp }`, `Copy { text }`, `EditorChanged { pane, change }` (byte and point
deltas for tree-sitter), `EditorFlash { pane, span, kind }`, `EditorReveal { pane, line }`.

Every edit, save and paste is `Origin::User` only; a socket client is refused (it has `type` and its own file tools).
`EditorKey` gets a maker in `MAKERS`; `check` gains: cursor on a grapheme boundary inside the buffer, `dirty` false
right after `BufferWritten`, undo then redo restores text and cursor.

### Undo

A log of inverse `Change`s with the cursor before and after, not `Field`'s whole-text snapshots (100 × 5 MB). Typing
joins one step until a move, a pause the shell reports, or a line break. A vim command (`3dw`, `ciw` + typed text + Esc)
is one step, which also gives `.` later for free. The log is dropped when the buffer is reloaded from disk.

### Save and external writers

This is the hard part, and in ottospace it is the normal case: an agent is writing the same files.

- **Clean buffer, file changed**: reload as today, the cursor kept by line. Silent.
- **Dirty buffer, file changed**: never reload, never overwrite. The pane's foot (no layout shift, no modal, no focus
  change) says "Changed on disk" with `Keep mine`, `Take theirs`, `Show diff` (the buffer against disk, in the existing
  diff view). ⌘S while it shows asks the same question; it does not write.
- **Save**: `WriteFile` carries the stamp of the last read. The shell re-stats; a mismatch becomes
  `BufferChangedOnDisk`, not a write. Otherwise: temp file in the same folder, same mode, `fsync`, rename. A symlink is
  written through to its target. The shell answers with the new stamp so its own write does not trigger a reload.
- **No autosave** in v1. A dirty dot in the pane header and the tab. Closing a dirty pane or quitting asks (the quit
  question exists).
- Later, not first: merge when my lines and theirs do not overlap (a 3-way line merge in the core, base = last read).
  It needs a line differ the core does not have (`diff.rs` only reads git's output).

### Syntax on edit

`EditorChanged` → the shell calls `Tree::edit`, drops colour chunks from the edited line down, and reparses
incrementally: on the main thread inside the existing 15 ms budget, else on the read thread with the lexer's colours
meanwhile (`syntax.rs` already has both paths). Parse from the buffer's lines through tree-sitter's chunk callback, so
`Colours` stops keeping its own `String`.

## 3. Modes

`Mode { Insert, Normal, Visual(Char | Line), Pending }`. Setting `editor.vim` (default off).

- **Off**: there is no Normal mode. The mode never changes, Esc clears the selection or the mark as today, no mode word
  is drawn, and `vim.rs` is never called. A non-vim user cannot get stuck because the state does not exist for them.
- **On**: a file opens in Normal. `i a o O I A` enter Insert, Esc leaves. The status bar shows the mode and the pending
  keys (`viewer_pending` already does the keys).

**The collision, and my answer.** With vim off, `j` types a `j`, so today's letter keys cannot stay in a file view:

- A **diff view stays read-only** (its rows are not a file) and keeps every key it has: `j k gg G V c ]c ]n dc`.
  `e` or ↵ on a row opens the file at that line, editable.
- A **file view** with vim off uses arrows, PageUp/Down, ⌘↑/⌘↓, shift-select and the mouse. Comment and navigation get
  non-letter keys and visible buttons (section 5). With vim on, nothing changes for today's users.
- Rendered markdown stays a reader; editing is on its source (`shows: code`), which `Viewer::at` already switches to.

No hidden "read mode until you click": that is a third mode with no obvious way out.

**First vim subset** (one PR each for motions and operators): `h j k l w b e 0 ^ $ gg G { }`, counts, `f t ; ,`,
`/ n N *`, `i a o O I A`, `x`, `d c y` with motions and `iw aw i" i( ip`, `dd cc yy`, `p P`, `u ⌃R`, `v V`, `.`,
`>> <<`, `%`. No registers but the unnamed one and the clipboard, no macros, no ex line, no marks.

## 4. Motion and animation

**Rule: the model has moved; the shell catches up.** The core sets the cursor and `top` at once. The shell keeps a
drawn cursor rect and a drawn scroll offset that ease toward the model's, in `FileView`. A key during a glide is applied
at once and retargets the glide from where it is drawn. Nothing waits on a frame.

- **Cursor**: one overlay quad painted over the list (not a child of a row), so it can cross rows. X comes from GPUI's
  shaped line (`x_for_index`), not from a 7-point cell guess: tabs and wide characters. About 80 ms, ease-out. It
  **snaps** for typing and single-cell steps and glides for anything longer (`w`, `G`, `/`, `]c`, a click): a glide on
  every typed letter reads as latency.
- **Scroll**: the list's offset eased per frame, about 120 ms, ending on a whole line. A wheel or trackpad scroll is
  never animated (it is already the user's motion).
- **Reduce Motion** (`dial::calm()`): both at once. Frames counted in `counts.editor_frames`: none at rest, none under
  `OTTOSPACE_REDUCE_MOTION`, as every other animation here.
- **Cursor shape**: bar in Insert, block in Normal, half block while an operator is pending. With vim off: always a bar.

**Visible ranges** (all from the core, as `Effect::EditorFlash { span, kind }` or the selection in the state):

- Selection: a stronger tint than a text field's; Visual-line is a full-width band including the gutter.
- Yank: the span lit, then fading over ~200 ms (`clip_lights`' pattern).
- Delete and change: the text is gone, so light the seam where it was, plus the line's gutter. No ghost text kept.
- Pending operator: after `d` or `c`, the cursor's shape and the pending keys in the status bar. Not a preview of every
  possible span.
- A far jump (`G`, search, `]c`, next comment): the landing line glows once. This is the "where did I go" cue.
- Search: every match on show tinted, the current one strong.

## 5. Comments

**Selecting and commenting** exists (`diff_comments`). Add:

- Non-vim paths to the same actions: a `+` in the gutter on hover or on a selection (GitHub's), and a key. ⌘⌥↑/↓ are
  taken (`FocusUp`/`FocusDown`); I suggest F8 / ⇧F8 for next and previous stop, and the tray's own ‹ › buttons.
- **One stop list**: hunks, my comments, PR threads, in file order. `]c`/`]n` filter it; F8 walks all of it and crosses
  files in a review (`Review::step` already does for `]f`).
- **Comments move with edits.** A buffer change shifts comment rows exactly (the `shift` from `Buffer::apply`).
  `anchor()` by quote stays for rereads from disk only.

**PR review comments inline.**

- Read: `gh api graphql` with one fixed query (review threads: path, line, side, `isResolved`, `isOutdated`, author,
  body, url), per checkout with a PR, on the cadence `prs.rs` has. This is a **new line in CLAUDE.md's network rule**
  (today: `gh pr list` only; review/plan.md decision 3 said nothing GitHub). Read-only, fixed argv, `OTTOSPACE_GH` stand-in
  for tests.
- Place: a thread's `line` + `side` maps to a diff row when `head_ref_oid` is the checkout's HEAD; otherwise, and for
  `isOutdated`, by its `diffHunk` through `anchor()`, else listed as outdated in the tray, not drawn on a line.
- Draw: the same row-note chrome as my comments, a different edge colour and the author. Collapsed to one line; ↵ opens.
- Trust: a comment's body is another person's text. Never in the state (id, rows, resolved, count only), and in any
  agent message it is quoted and labelled untrusted, as a filed decision's words are.
- Act: `Hand to agent` on a thread puts it in the existing tray; ⌘↵ sends the batch. This is the feature: a reviewer's
  comment becomes the agent's next instruction in two keys. `Reply in browser` opens the thread's URL.
- **Posting: not in this stack.** It is a write to GitHub from an app whose rule is read-only, and the owner already
  decided "local, handed to the agent". If wanted later: one batched review, user's ⌘↵ only, with a confirm that shows
  exactly what is sent.

**Needs you, not a new place.** A PR with unresolved threads or `CHANGES_REQUESTED` on the user's own branch is one row
in `needs you` (review/plan.md slice 6), and ⌘J opens the review at the first unresolved thread. No badge of its own,
no ping per comment: the count is on that one row.

## 6. PR path (flag `editor`, Experimental; each stacked, each shippable)

| # | PR | Core tests | e2e / evidence |
|---|---|---|---|
| 1 | `buffer.rs` + `editor.rs`: `Buffer`, `Change`, cursor, `Command`, undo log. No shell. | Unit + a property test (random commands: boundaries hold, undo/redo round trip, save text == applied text) | `cargo test` output |
| 2 | Cursor in the viewer, still read-only: buffer in the model for code/text, click places, arrows and shift select, ⌘C. Snap, no glide. | `EditorKey`/`EditorPointer`, a `MAKERS` entry, `check` rules | State `viewers[n].cursor`, `selection`; shot `editor-cursor` |
| 3 | Insert editing + save: typing, IME, paste, undo, ⌘S, dirty dot, close/quit question, conflict foot. | Save/stamp/conflict state machine; user-only origin | Fixture file edited and read back from disk; an external write while dirty shows the foot and writes nothing; shot |
| 4 | Syntax on edit: `Tree::edit`, chunk invalidation, lexer meanwhile. | none (shell) | `syntax.rs` unit timings; e2e `styled` spans after an edit; `scripts/bench` typing in a 2 MB file |
| 5 | Glide and smooth scroll, flashes, landing glow. | Flash spans from commands | `counts.editor_frames` (zero at rest and under Reduce Motion); a short recording |
| 6 | Vim, motions: `editor.vim`, Normal/Visual, cursor shapes, the motion set, search. | `vim.rs` table tests: keys → `Command`; counts | Keys driven over the socket `as: user`; mode in the state; shot |
| 7 | Vim, operators: `d c y p`, text objects, `.`, indent. | Table tests against real vim's results for each | Recording of operator flashes |
| 8 | Comments for everyone: gutter `+`, F8 stop list, comments shift with edits; `e` from a diff row. | Shift math; stop order | e2e: edit above a comment, its rows follow; shot |
| 9 | PR threads, read-only: the gh query, placing, outdated, `Hand to agent`. CLAUDE.md network rule changed in the same PR. | Parse fixture JSON; placement; untrusted quoting in the message | `OTTOSPACE_GH` fixture; state has counts and rows, never bodies; shot |
| 10 | Needs you: unresolved threads join the queue; ⌘J opens at the first. | Queue rule | e2e with fixture PR |

PRs 1 to 3 are the editor. Stop there and it is already useful.

## 7. Risks and open questions

1. **Text in the model.** It breaks a stated habit. Recommend: yes, `serde(skip)`, with a test that no reply or event
   log line contains buffer text (the log's rule is "never file contents").
2. **Letters stop scrolling a file for non-vim users.** Recommend: accept; diff views keep them; say so in the
   cheat sheet. The owner, a vim user, sets `editor.vim`.
3. **Editable by default vs. accidental edits** (a viewer an agent's evidence opened). Recommend: editable, because
   nothing reaches disk without ⌘S and the dirty dot shows. A viewer opened with `reuse` (keyboard stays on the opener)
   never takes keys anyway.
4. **Agent overwrites the user's unsaved edit, or the reverse.** Recommend: never silently either way (section 2);
   merge later. Open: should a dirty buffer tell the agent "the user is editing X"? I would not yet.
5. **gh widening** (PR 9). Recommend: read-only GraphQL, fixed query. The owner must agree; it reverses a decision of
   2026-11-25.
6. **Per-key cost through `Model::update`** and `settle_viewers` after every step. Unmeasured. PR 3 should add the
   editor to `typing_time` and hold it to the terminal's numbers.
7. **Glide feel.** 80/120 ms are guesses from Onivim's feel, not measured. Put both in `developer.*` settings while tuning.
8. **F8 and the gutter `+`** are proposals; the key map needs the owner's pick.
9. **Tabs, wide characters, ligatures**: the viewer's gutter assumes 7-point cells. PR 2 must use shaped positions or
   cursors drift on CJK and tabs.

## 8. What not to build

- **LSP, completion, diagnostics**: a second process model, and agents do this work. ⌃G opens a real editor.
- **Plugins, vimscript, ex commands, macros, named registers, marks, folds, splits inside a pane**: full vim is a
  decade. The subset above covers review-time edits.
- **Multi-cursor**: it changes `Editor` from one selection to many everywhere. Not for "lightweight".
- **A rope, files over 5 MB, non-UTF-8, mixed line endings**: read-only with a reason.
- **Editing inside the diff view or rendered markdown**: mapping edits through hunks or rendered blocks is its own
  project. `e` opens the file.
- **Format on save, auto-indent beyond copying the line's indent, bracket pairing**: each is a language rule table.
- **Autosave, posting to GitHub, auto-merge with agents' writes**: each is a trust decision; later, alone.
- **Soft wrap**: the list is uniform-height rows (`uniform_list`); wrap breaks cursor math and virtualisation. Scroll
  sideways.
- **Animated typing cursor, cursor trails, particles**: decoration on the fast path.
