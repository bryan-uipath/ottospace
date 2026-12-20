# From viewer to editor: a plan (Opus)

My opinion up front: the diff/review half of this is mostly built. What's missing is a **text
buffer the core owns**. Everything else (modes, motions, animation, comments that move with edits)
depends on that one thing. Build the buffer first and keep it boring. Make "insert default" mean
**modeless**, not "vim with a different starting mode". Keep the diff view a read-only reading
surface, where vim keys work for everyone.

## 1. What exists and is reusable

| Piece | Where | Reuse |
|---|---|---|
| Viewer pane, view state by pane (`top`, `most`, `page`, `marked`, `select`, `diff`) | `ottospace-core/src/viewer.rs:230`, `model/viewer.rs` | Becomes the editor pane's view. Add a cursor and a `buffer` id |
| Read, reload and settle (mtime, size and inode twice a second, 0.2 s settle, 5 MB cap, UTF-8 or binary) | `ottospace/src/viewer.rs` (`read_file`, `stamp`, `LOOK`, `SETTLE`) | The base for conflict detection: the stamp at read time becomes the save precondition |
| `vim::Keys`: counts, `gg`, `G`, ⌃D/⌃U, the pending text shown in the status bar | `ottospace-core/src/vim.rs` | Extend its "key in, `Press` out" shape for operators and text motions |
| Text field: grapheme-safe cursor, selection, word moves, macOS key map (`edit::key`), IME (`Mark`/`Unmark`/`Replace`), drag by word | `ottospace-core/src/edit.rs`, `ottospace/src/field.rs` (`EntityInputHandler for Workspace`) | The insert-mode key map and IME plumbing carry over almost verbatim. Its undo **snapshots the whole text** (`edit.rs:317`), which is fine for a field but not for a 5 MB file |
| Diff mode: `review::parse`, hunks, `]c`/`[c`, `]f`/`[f` through the review list, base diffs | `ottospace-core/src/review.rs`, `model/viewer.rs:312` | Unchanged. It stays the reading surface |
| Comments on rows: `V`, moves extend, `c`, `]n`/`[n`, `dc`; quoted rows re-anchored after a reload (`anchor`); one message to the agent (`message`); the tray; `USERS_ALONE` | `ottospace-core/src/model/diff_comments.rs` | The comment model already exists. Extend it, don't fork it |
| Tree-sitter with budgets (`MAX_PARSE`, `BUDGET`, `MAIN_TOTAL` 15 ms, chunked colouring) | `ottospace/src/syntax.rs`, `highlight.rs` | Add incremental `Tree::edit` plus a reparse. The budgets already exist |
| PRs via `gh pr list` (fixed argv, read-only) | `ottospace/src/prs.rs`, `ottospace-core/src/prs.rs` | Gives the PR number and head oid. Review comments need a **new** gh call (see section 5) |
| Shell-only animation over a model that has already moved, Reduce Motion, `counts.*_frames` | `zoom.rs` ("the model has moved before the zoom plays"), `overlays.rs`, `seal.rs` | The pattern for the cursor glide and smooth scroll |

## 2. Architecture

### Buffer: in the core, hand-rolled line array, no rope crate

- `ottospace-core/src/text.rs`: `Buffer { lines: Vec<String>, eol: Eol, final_newline: bool, version: u64, history: History }`.
  Positions are `(line, byte)` and always on a grapheme boundary, as in `edit.rs`.
- **Why not `ropey` or `crop`:** the core's dependency list is a rule in CLAUDE.md, and a rope only
  pays off well past the viewer's 5 MB cap. At 5 MB (about 100k lines), inserting a line moves
  2.4 MB of `String` headers, which takes about 0.1 ms. Typing inside a line costs O(line length).
  Tree-sitter needs byte offsets: keep a lazily rebuilt prefix-sum of line lengths, invalidated
  from the edited line down. Put it behind `Buffer`'s API so a rope can replace it later without
  touching callers.
- **One buffer per path, many views.** `Model.buffers: BTreeMap<String, Buffer>`. Each viewer pane
  keeps its own cursor, selection and `top`. Two panes on one file then share edits and undo, as
  in vim. Without this you get two diverging copies and a save race.
- **Never in the state.** Mark it `#[serde(skip)]` like `DiffComment.text`. The state carries
  `dirty`, `version`, `lines`, `cursor`, `selection`, `mode` and a `hash` (FNV of the text), so
  e2e can assert content changed without seeing it. The remote feed never carries it.
- **"No second copy in the shell":** for an editable file, the core's buffer replaces
  `FileView`'s loaded lines. The shell draws from `model.buffer(path)` by reference. The read
  thread still reads; it hands the text over in `Action::ViewerRead` (Origin::System, `SHELLS_ALONE`).

### Modes, motions and operators: core, pure, tested

- `ottospace-core/src/editor/`:
  - `keys.rs`: modeless map, an extension of `edit::key` to lines (↑↓ by line keeping a goal
    column, ⌘↑/⌘↓, PageUp/PageDown, ⌥⇧ word select, ⌘L select line, Tab/⇧Tab indent).
  - `vim.rs`: grows `vim::Keys` into a small grammar: `[count] operator [count] motion | textobj`,
    returning `Press::Command(Cmd)`.
  - `motion.rs`: `fn target(buf, pos, Motion, count) -> Range`. Pure and exhaustively unit-tested.
  - `ops.rs`: apply a `Cmd` to `Buffer` and return `Change`s.
- **Actions:**
  - `EditorKey { pane, key, mods }`, for typed keys.
  - `EditorText { pane, text }`, for IME or paste.
  - `EditorClick { pane, at, count, shift }` and `EditorDrag`.
  - `EditorSave { pane }`, Origin::User only.
  - `EditorRevert`.
  - `BufferRead { path, text, stamp }`, Origin::System.
  - `BufferWritten { path, result, stamp }`.
- **Effects:**
  - `BufferChanged { path, edits: Vec<TextEdit> }`: byte ranges, for tree-sitter's `InputEdit`
    and for anchors.
  - `WriteFile { path, text, expect: Stamp }`.
  - `EditorFlash { pane, range, kind }`.
  - `ViewerScroll` (exists).
  - `Clipboard { text }` / `ReadClipboard`. The shell owns the clipboard, as in `edit::Key::Copy`.
- **Undo** is operation-based: `History` holds groups of `(range, removed, inserted, cursor_before, cursor_after)`.
  A group is one insert session (vim) or a typing run broken by a pause or a move (modeless, as
  `Field.typing`). Cap it by bytes, not steps. ⌘Z and `u` share it. Property test, beside
  `edit.rs`'s: random edits, then undo everything, give the original text and cursor. Cursor
  always on a boundary. No motion leaves the buffer.

### Save, reload and conflicts with agents

This is the riskiest area. Agents write the same files constantly.

- **Clean buffer, file changed on disk:** reload silently, as today. Keep the cursor by line, and
  re-anchor comments by quote (`anchor`, exists).
- **Dirty buffer, file changed on disk:** never merge and never clobber. Show a bar in the pane
  (inside the pane, so no layout shift elsewhere): *"Changed on disk (agent `<task>` wrote it): Show
  diff · Take theirs · Keep mine"*. **Show diff** reuses the diff view, with disk on one side and
  the buffer on the other. The core decides. The shell only reports `BufferRead` with a new stamp.
- **Save is compare-and-swap.** `WriteFile { expect }`: the shell `fstat`s the path and refuses if
  the stamp moved since the read. It writes a temp file in the same folder, `fsync`s, keeps the
  mode, then `rename`s over the resolved target (symlinks followed). Keep the line endings and
  the final newline as read.
- **An agent is writing:** sessions already see Edit/Write tool calls (`diff::claude`,
  `codex_patch`). While a live agent in this workspace has touched the path in the last N seconds,
  the editor's title shows "agent editing". That's a fact the user can see, with no interruption
  (attention rule).
- **Quit or close with dirty buffers** joins the existing quit question, as one list. No autosave
  and no restore of unsaved text across restarts in v1.

### Syntax on edit

- Shell only: it's derived draw data, not state. On `BufferChanged`, call `tree.edit()` for each
  edit, then reparse incrementally on the main thread under the existing 15 ms budget (typically
  under 1 ms). If that runs out, edited lines fall back to the lexer (`highlight.rs`) until a
  reparse on the read thread lands with the matching `version`. Drop the `CHUNK` colour cache
  from the first edited line down.

## 3. Modes

- **Setting `editor.keys: "standard" | "vim"`, default `standard`.** Standard is **modeless**: Esc
  never enters another mode. An insert-default editor where Esc drops you into normal mode traps
  exactly the users it is meant for, and breaks "every mode has an obvious way out". Vim starts
  every buffer in normal mode; `i`, `a`, `o` enter insert and Esc leaves it. This is the owner's
  "normal by default" opt-in.
- **Vim must not leak into standard.** One key map is chosen per keystroke by the setting.
  Standard never consults `vim::Keys`. The status-bar pending text (`3d`, `g`) shows only under
  vim. A property test sends random keys under `standard` and asserts the mode never changes.
- **The diff view and rendered markdown stay read-only in both settings.** There the keys
  (`j`/`k`, `V`, `c`, `]c`, `]n`) work for everyone because nothing types. This keeps today's
  review flow intact. `e` or ↵ on a diff row opens the file at that line in edit view.
- **Behaviour change to flag:** today `j` scrolls a plain file view. Under standard, typing types.
  That's acceptable because nothing reaches disk without ⌘S and the dirty dot is visible. Pictures,
  binaries, too-large files, routines' memory tabs and anything opened `at` evidence stay
  read-only. Under vim, `j` still moves.
- **First vim subset (one PR):**
  - Motions: `h j k l w b e W B E 0 ^ $ gg G f t F T ; , % { }`, all with counts.
  - Entering insert: `i a I A o O`.
  - Edits: `x X dd yy cc D C p P J r ~ u ⌃R`.
  - Operators `d c y > <` with any motion above, plus text objects `iw aw i" a" i( a( i{ a{ ip`.
  - Visual: `v`, `V`, `o`.
  - Search: `/`, `?`, `n`, `N`, `*`.
  - Ex: `:w`, `:q`, `:<n>` only.
  - `.` repeat in the second vim PR. It's the one advanced feature people miss immediately.

## 4. Motion and animation UX

- **The animation lives in the shell only, and the model has already moved.** The core sets
  `cursor` and `top` at once. The shell keeps `drawn_cursor: (x, y)` and `drawn_scroll: f32` and
  eases them toward the model's values with a critically damped spring (Onivim's feel: about
  90 ms for the cursor, about 150 ms for the scroll). The next key acts on the model, never on
  the drawn position. A new target retargets from wherever the drawing is, so holding `j` glides
  continuously and never queues.
- **Long jumps** (`G`, a search hit 4,000 lines down, `]c`): snap to one page from the target,
  then glide the last page. You get the sense of direction without a 400 ms flight.
- **Trackpad scroll is already smooth.** Only keyboard and command scrolls animate.
- **Reduce Motion** (`OTTOSPACE_REDUCE_MOTION` in tests): everything is instant.
  `counts.editor_frames` counts the frames asked for, and is 0 at rest and under Reduce Motion,
  following the `zoom_frames` pattern.
- **Visible ranges**, all following "joy follows the user":
  - **Selections** (standard shift-select, vim `v`/`V`): a solid tint plus a 2 pt bar in the gutter
    across the selected lines. Line-wise `V` tints the full width, so it reads as lines rather than
    text.
  - **Operator flash** (`EditorFlash`, the core says what happened): a yank tints its range for
    200 ms then fades. A delete leaves a ghost of the removed text that fades over 150 ms where it
    was. An indent flashes the gutter. This is neovim's `on_yank` idea applied to every operator,
    and it confirms *what* `d3w` covered.
  - **Operator pending:** after `d`, the cursor becomes a half block and the status bar shows `d`.
    It's cheap and it's the right signal.
  - **Search:** every match is tinted, and the current one gets a ring that glides with `n`.
  - The cursor in insert mode is a 2 pt bar (`field.rs::caret_quad`). In normal mode it's a block.
    The blink pauses while moving.

## 5. Comments

**On changes (exists, extend):**

- Today `V` + `c` in a diff, with `]n`/`[n`. Add the same in the **file view** for both modes:
  - Standard: select lines with the mouse or shift-arrows, then ⌘⇧M (or a "+" in the gutter on
    hover, as GitHub does).
  - Vim: `V…` then `gc`. Plain `c` changes text in visual mode, so the existing `c` must not be
    reused there.
- **Comments move with edits precisely:** the core sees every `TextEdit`, so it shifts each
  comment's `lines` directly. Quote re-anchoring (`anchor`) stays for disk reloads. A comment
  whose lines were deleted becomes `outdated` (that field exists).

**Navigation in standard** (bare letters type), proposed keys:

- F7 / ⇧F7: next/previous change. VS Code uses this binding for changes.
- F8 / ⇧F8: next/previous comment.
- ⌥⌘↓ / ⌥⌘↑: next/previous file of the review list.

Vim keeps `]c`, `]n` and `]f`.

**PR review comments inline:**

- **Read:** one new gh call with a fixed argv:
  `gh api graphql -f query=<const> -F owner -F name -F number`. It gives `reviewThreads { isResolved,
  isOutdated, path, line, originalLine, diffSide, comments { author, body, createdAt, diffHunk } }`.
  GraphQL is needed because REST has no `isResolved`.
  - This widens CLAUDE.md's gh rule. The owner must approve it and the table row must change.
  - Read only while a review list or a diff of that PR's checkout is open. Re-read on the
    existing PR poll.
  - Bodies and authors are untrusted data and never in the state, as decision words aren't.
    The state carries counts and rows only.
- **Anchor:**
  - When local `HEAD == headRefOid`, use `line` and side directly.
  - Otherwise, quote-match the `diffHunk` tail with `anchor`.
  - If neither works, the thread is listed as outdated in the tray, not drawn on a line.
- **Draw:** a collapsed card under its line in the diff view and the file view, showing the
  author, the first line and the reply count. ↵ or a click expands it. Resolved threads are dimmed
  and hidden behind a toggle.
- **One list of notes:** `]n` and F8 step through local comments and PR threads together, in file
  and line order. `]f` goes to the next file *with* notes when the review list is filtered to
  "has comments". Review list rows show a comment count. **No new place.**
- **Needs you:** one item per PR, *"3 unresolved review threads on #1180"*, never one per comment.
  It joins ⌘J's queue. It opens the review list filtered to threads.
- **The loop that matters:** a PR thread can be **added to the tray** (`a` on it). The existing
  ⌘↵ "send to agent" then quotes reviewer comments alongside the user's own, labelled untrusted.
  "The reviewer said X, fix it" is the captain workflow; a GitHub clone isn't.
- **Posting:** v1 doesn't post. "Reply on GitHub" opens the thread in the browser (`OpenWeb`,
  counted in tests). v2, if the owner wants it, adds a reply or resolve via `gh api`, Origin::User
  only, `USERS_ALONE` for clients, behind a confirm.

## 6. Stacked PRs (flag `editor`, Preview; PR threads on flag `pr_threads`)

Each PR ships core tests, e2e, and pictures or a recording.

1. **`core: text::Buffer`**: line array, grapheme positions, `TextEdit`, op-based undo groups,
   EOL and final newline round-trip. Unit and property tests. No UI. *Evidence: `cargo test` output.*
2. **`feat(viewer): a cursor and selection in the file view`**: read-only, but caret, click, drag,
   shift-arrows, ⌘C, ⌘A. Already useful (copying lines from a viewed file today needs ⌃G).
   e2e: `viewers[n].cursor` and `selection` after keys and clicks. *Shot: selection.*
3. **`feat(editor): type, undo, save`** in standard mode:
   - Includes the IME via `field.rs`'s handler, the dirty dot, ⌘S compare-and-swap, the dirty
     close or quit question, and the "changed on disk" bar.
   - e2e: type, save, read the file. An external write while dirty shows the bar; while clean it
     reloads.
4. **`feat(editor): incremental syntax`**: `Tree::edit` plus a budgeted reparse, with the lexer as
   fallback. The test asserts the drawn `syntax` stays the grammar after edits. Benchmark it with
   a 2 MB file.
5. **`feat(editor): smooth scroll and cursor glide`**: springs, the long-jump snap, Reduce Motion,
   `counts.editor_frames`. *Evidence: a recording, plus a frames-at-rest assertion.*
6. **`feat(editor): vim normal mode`**: the `editor.keys` setting, motions, `i/a/o`, `x dd yy p`,
   visual `v/V`, operators with motions, flashes (`EditorFlash`, `counts.flash_frames`). A
   property test checks that standard never changes mode.
7. **`feat(editor): vim text objects, search, dot repeat, :w :q`**.
8. **`feat(review): comments in the file view, moved by edits`**: the standard keys (⌘⇧M, F7/F8),
   comments shifted by `TextEdit`, and one notes list for `]n`.
9. **`feat(review): PR review threads inline`** (`pr_threads`, CLAUDE.md gh rule updated):
   GraphQL read, anchoring, cards, counts in the review list, the needs-you item. `OTTOSPACE_GH`
   fixture JSON.
10. **`feat(review): send PR threads to the agent`**: threads in the tray, "Reply on GitHub" opens
    the browser.

1 and 2 are safe to land early. 3 is the point of no return, because the viewer starts writing
files.

## 7. Risks and open questions (my recommendation in bold)

1. **Does "insert default" mean Esc goes to normal?** **No. Standard is modeless; vim is a separate
   setting.** Otherwise a stray Esc puts non-vim users in a mode where letters run commands.
2. **`j` in the plain file view now types.** **Accept it; diffs and rendered markdown stay
   navigable read-only, and nothing reaches disk without ⌘S.** The alternative ("press `e` to
   edit") adds a mode to a modeless editor.
3. **Rope dependency in core?** **No. Use a hand-rolled line array behind `Buffer`'s API**, and
   revisit only if the 5 MB cap rises.
4. **An agent writes while the buffer is dirty.** **Never merge automatically. Show a bar in the
   pane with Show diff, Take theirs and Keep mine; save is compare-and-swap.** A silent three-way
   merge is where data gets lost.
5. **Unsaved text across a crash or restart.** **None in v1. The dirty list joins the quit
   question.** Add swap files later if people ask.
6. **Widen the gh rule for review threads?** **Yes, but read-only, with one fixed GraphQL query,
   and only while a review of that PR is open.** Posting is a separate, later decision.
7. **Editing inside the diff view?** **Not in v1.** ↵ jumps to the file at that line, and the diff
   updates on save. Editing the new side in place means mapping rows back to lines on every
   keystroke. Defer it.
8. **Lines over `MAX_DRAWN` (2,000 chars) or files over 5 MB.** **Read-only, saying why in the
   title.** Minified files aren't for this editor.
9. **Glyph positions for the cursor.** Code is monospaced, but tabs and wide graphemes aren't.
   **Shape each drawn line once (`shape_line`), cache it by `version`, and map x positions from
   the shaped runs**, as `field.rs` does.

## 8. What not to build

- **LSP, completion, diagnostics, go-to-definition.** That's a different product (an IDE). The
  agent does the semantic work, and ⌃G still opens the user's real editor.
- **Plugins, vimscript or init files, user key remapping.** Each one is a permanent API.
- **Full vim:** macros, named registers (only the unnamed register plus the system clipboard),
  marks, ex ranges and `:s`, `:g`, folds, windows and `⌃W`, `gq`. Stop at the subset in
  section 3. Every extra command is a test surface and a key that collides.
- **Multi-cursor.** Its interaction cost is high, and vim users won't use it.
- **Project-wide find/replace, a minimap, formatting on save, auto-pairs, snippets.**
- **Our own diff merge tool.** "Show diff" reuses the diff view. Resolving conflicts is the
  agent's job, or ⌃G's.
- **Posting approvals or requesting changes on GitHub.** That stays the user's act in the browser
  (`review/plan.md`'s "Approve in browser").
- **Persistent undo, swap files, or autosave.** None until real data loss is reported.

The editor's job in ottospace is narrow: fix the line the agent got wrong, leave a note on the
line you care about, and read reviewer comments where the code is. Everything above serves that,
and everything in section 8 would pull it toward being a worse VS Code.
