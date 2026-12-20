# Editor: from the file viewer to a lightweight editor

Merged from three brainstorms (`brainstorm-fable.md`, `brainstorm-opus.md`, `brainstorm-astra.md`).
Owner's ask, 2026-12-20: grow the read-only viewer into a lightweight editor; vim-inspired but
insert by default, vim (Normal by default) opt-in; Onivim-style smooth scroll and cursor glide;
selections and motions very visible; changes selectable and commented; GitHub PR comments inline,
read and posted, with back-and-forth navigation.

## Decided

- **The owner, 2026-12-20:** reverses `review/plan.md`'s "Nothing posted to GitHub" (2026-11-25).
  PR review threads are read inline, and in time posted from ottospace.

## Proposed (owner to confirm)

1. Review keys (`j k V c ]c ]n`) stay in read-only diff views. An editable file, insert mode, uses
   the gutter `+`, ⇧⌘M (comment) and F8 / ⇧F8 (next / previous comment or hunk).
2. With the flag on, every eligible source or text file opens editable. Patches, rendered
   markdown and pictures stay read-only (markdown gets a Source toggle; a diff row's "Edit file"
   opens the working file at its line).
3. Crash recovery of unsaved edits: not while behind the flag; required before it leaves Preview.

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
  operators and flashes all read it.
- **Save and agents' writes.** Clean buffer: reloads silently, keeps position. Dirty: never
  reloads or overwrites; save carries the last read's stamp, a mismatch shows a foot: Keep mine /
  Take theirs / Show diff. Atomic write via a sibling temp file. No autosave, no auto-merge. Saving
  is the user's alone (`Origin::User`); the socket never writes a file.
- **Syntax on edit**: draw the keystroke at once; tree-sitter `Tree::edit` + budgeted reparse
  tagged by revision, stale results dropped; lexer meanwhile.
- **Animation is the shell's**, over a model that already moved: cursor glides on motions, snaps
  on typing; scroll eases; retargets from where it is painted; long jumps cover a page, not the
  distance. Core emits flash effects (yank, delete seam, landing line), as `clip_lights` does.
  Reduce Motion: at once; `counts.editor_frames` zero at rest.
- **Visible ranges**: strong visual-mode fill with anchor and head marked; linewise fills the
  gutter; operator-pending previews its range; yank flashes ~180 ms; active search match distinct.

## Comments and GitHub

- Builds on `model/diff_comments.rs` (`V`, `c`, `]n`, the tray, ⌘↵ to the agent). Adds: gutter
  drag / shift-click to select, comments shift with edits, one list of local notes and PR threads
  for `]n` / F8, crossing files in Review's order.
- **Read** (`pr_threads` flag): a fixed `gh api graphql` query of a PR's review threads, paged,
  bounded. Placed by `review::Row`'s old/new lines at the reviewed revision, never by path and
  line alone; ambiguous or moved: outdated, listed in Review. Bodies untrusted, never in the state.
- **Post** (`pr_post` flag, last): reply to a thread, a new comment on a selected range, resolve.
  Local drafts batch into one pending review submitted by one explicit act (the user's, with a
  confirm naming the PR and count), never one write per keystroke or by an agent. Refused if the
  PR's head moved since the anchors were taken. CLAUDE.md's shell row widened in that PR: `gh` writes,
  fixed argv, user-started only.
- **Needs you**: one item per PR with threads awaiting the user, never one per comment.

## Stack (flag `editor`, each PR shippable, core tests + e2e + pictures)

| # | PR | Evidence |
|---|---|---|
| 1 | `feat(core)`: `Buffer`, changes, undo log; property test (boundaries hold, undo/redo round trip, untouched save byte-identical) | `cargo test` |
| 2 | `feat(viewer)`: cursor and selection, read-only: click, drag, shift-arrows, ⌘C, ⌘A | state `cursor`/`selection`; shot |
| 3 | `feat(editor)`: type, IME, paste, undo, ⌘S, dirty dot, close/quit question, conflict foot | file edited and read back; dirty + external write writes nothing; shot |
| 4 | `feat(editor)`: syntax on edit | `styled` after edits; `scripts/bench` typing in 2 MB |
| 5 | `feat(editor)`: glide, smooth scroll, flashes | recording; `editor_frames` at rest and Reduce Motion |
| 6 | `feat(editor)`: vim Normal/Visual, motions, search, counts | keys `as: user`; mode in state; shot |
| 7 | `feat(editor)`: vim operators, text objects, `.` | table tests vs vim; recording |
| 8 | `feat(review)`: comments in the file view, shifted by edits; gutter `+`, ⇧⌘M, F8 | e2e edit above a comment; shot |
| 9 | `feat(review)`: PR threads inline, read; CLAUDE.md gh read rule | `OTTOSPACE_GH` fixture; shot |
| 10 | `feat(review)`: threads in needs-you; hand a thread to the agent | e2e fixture PR |
| 11 | `feat(review)`: post replies, comments, resolve as one pending review | stand-in `gh` records argv; nothing posted in tests |

1–3 alone are a usable editor. 3 is the point of no return: the viewer starts writing files.

## Not building

LSP, plugins, full vim (macros, registers, ex ranges), multi-cursor, autosave, auto-merge, a
Neovim backend, a separate review inbox.

## Unmeasured

Glide timings (55–160 ms), per-key cost through `Model::update`, `String`/line-array cost on
large files. PRs 3–5 measure them.
