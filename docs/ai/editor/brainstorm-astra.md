# From file viewer to lightweight editor

**Make the file pane editable. Keep review a first-class activity. Make Vim an optional input language.**

The target is an editor good enough to finish the last 10% of an agent's work without leaving ottospace. Read a change, fix a condition, rename a variable, comment on a questionable implementation, jump to the next review thread, save, and hand the remaining work back to the agent.

The distinguishing feature should be how easily someone moves between reading, editing, reviewing, and delegating.

## 1. What already exists

The repository is further along than [file-viewer.md](docs/ai/file-viewer.md) suggests, particularly on comments.

| Existing capability | Reuse |
|---|---|
| [`viewer.rs`](crates/ottospace-core/src/viewer.rs), [`model/viewer.rs`](crates/ottospace-core/src/model/viewer.rs) | File panes, scroll position, marked lines, pane reuse, file opening and navigation |
| [`vim.rs`](crates/ottospace-core/src/vim.rs) | Count accumulation, pending keys, line motions, `gg`, `G`, cancellation |
| [`edit.rs`](crates/ottospace-core/src/edit.rs) | Grapheme-safe movement, selections, marked text, UTF-16 conversion, undo grouping |
| [Shell viewer](crates/ottospace/src/viewer.rs), [`syntax.rs`](crates/ottospace/src/syntax.rs), [`highlight.rs`](crates/ottospace/src/highlight.rs) | Background reads, external change detection, virtualized lines, tree-sitter, fallback lexer |
| [`review.rs`](crates/ottospace-core/src/review.rs), [`changes.rs`](crates/ottospace-core/src/changes.rs) | Patch rows with old/new line numbers, hunks, review ordering, checkout changes |
| [`model/diff_comments.rs`](crates/ottospace-core/src/model/diff_comments.rs) | Line selection, anchored comments, outdated detection, comment navigation, batched agent handoff |
| [`prs.rs`](crates/ottospace/src/prs.rs) | Background `gh` reads, repository scoping, fixture-based testing |

Behind `diff_comments`, `V` already selects lines, `c` comments, `]n` and `[n` navigate comments, and ⌘↵ sends the batch to the agent. Diffs already support `]c`/`[c` for hunks and `]f`/`[f` for files.

There are even [E2E tests](crates/ottospace/tests/e2e.rs#L24020) covering the comment workflow.

Keep all of that. The substantial new work is mutable documents, precise text geometry, motion feedback, and GitHub thread integration.

## 2. Architecture

### One document, multiple views

Keep `Kind::File`. Introduce a document store in the core, alongside the existing per-pane `Viewer` state.

```text
Model
  documents
    DocumentId → Document
      text, line starts, revision
      saved version, disk identity
      undo, redo, external change
  viewers
    PaneId → Viewer
      document, viewport
      cursor, selection, preferred column
      input mode, pending command, search
```

Two panes showing the same file share edits and undo history. Each keeps its own cursor, selection, and viewport. The shell resolves file identities. The core decides how views attach and how edits transform their positions.

Keep rendered Markdown, pictures, and patches on their existing read-only paths. Markdown gets a **Source** toggle. A diff gets **Edit file**, opening the working file at the corresponding new-side line. Never make a historical patch look writable.

### Start with a `String`

[CLAUDE.md](CLAUDE.md) restricts the core to std, serde, and unicode-segmentation. Ropey would require changing that rule. Building a custom rope would consume too much of the first release.

Start with:

- A UTF-8 `String` and `Vec<usize>` of line-start byte offsets.
- Byte positions constrained to grapheme boundaries.
- One primitive, `replace(range, text)`, updating affected line starts and shifting later offsets.
- A conservative initial editing limit of **1 MiB**, retaining the viewer's existing 5 MB read limit.

Insertions near the beginning cost linear time. Measure that on large files, long lines, and sustained typing. If it misses the typing budget, bring measured evidence to a narrow dependency exception for Ropey.

Borrow the boundary and composition logic from `edit.rs`. That module already supports multiline fields despite its header, but its undo snapshots clone the entire text. A source document needs its own history.

Preserve tabs, line endings, trailing whitespace, and final-newline state. Opening and saving an untouched file must be byte-identical.

### Actions and effects

Suggested surface, with names illustrative:

| Action | Core decision or effect |
|---|---|
| `DocumentLoaded` | Attach document, establish saved version |
| `EditorInput` | Interpret keys, committed text, composition, mouse selections |
| `EditorCommand` | Resolve movement, replacement, undo, search, clipboard operations |
| `DocumentSave` | Validate origin and state, emit `WriteDocument` |
| `DocumentSaved` | Advance the saved version or expose failure |
| `DocumentChangedOnDisk` | Reload clean content or retain conflicting versions |
| `ResolveDocumentConflict` | Apply the user's explicit choice |

All mutations go through `Workspace::dispatch`. Keep the GPUI text-input adapter, clipboard, filesystem, syntax cache, and animation clock in the shell.

Follow the existing origin rules. A socket client must never gain file-writing authority by synthesizing ⌘S or clicking a control. Keep source text and comment bodies out of control-socket state.

### Undo and save

Record reversible replacements containing removed text, inserted text, and before/after selections. Group contiguous typing, IME commits, paste, and complete Vim operators into meaningful undo units. Bound history by bytes.

Track a saved history position independently of the current revision. Undoing back to the saved content clears the dirty indicator. Saving while typing marks only the submitted version clean.

Reuse the viewer's external-change watcher. Add explicit conflict handling:

| Situation | Behavior |
|---|---|
| Clean document changes externally | Reload quietly, preserve position where possible |
| Dirty document changes externally | Keep local edits, show a persistent conflict control |
| File deleted or replaced | Preserve the buffer and offer comparison or Save As |
| Save fails | Keep dirty state and show the actionable error |

Before saving, compare disk content with the expected saved version. Write through a temporary sibling and replace atomically where safe, preserving permissions and relevant metadata. Treat symlinks, hard links and concurrent replacement carefully. Atomic replacement alone does not prevent another writer racing the save.

For agent conflicts, offer **Compare**, **Reload disk**, and **Keep mine**. Require explicit confirmation before overwriting a newer disk version. Avoid automatic merging in v1.

Dirty documents also need protection from viewer reuse, tab closure, workspace teardown, and quitting. Pin a dirty preview automatically. Batch unsaved files into one close decision.

### Syntax highlighting

Keep the existing tree-sitter infrastructure and its time budgets.

On edit, draw the new text immediately. Invalidate affected highlighting, schedule background parsing against a revision-tagged snapshot, and discard stale results. Start with coalesced full parses for small files. Add tree-sitter incremental edits if measurements justify them.

Never wait for syntax colours before displaying a keystroke.

## 3. Modes and keyboard behavior

Expose one setting.

```json
{
  "editor": {
    "vim": false
  }
}
```

With Vim disabled, opening editable source puts the caret in ordinary text-entry mode. No mode badge, intercepted printable letters, pending counts, or Escape trap.

Support the expected macOS interactions first. Typing, arrows, Option-word movement, Shift-selection, mouse drag, double-click word selection, ⌘A/C/X/V/Z, ⇧⌘Z, ⌘F, and ⌘S.

With Vim enabled, source opens in Normal mode. Show a small `NORMAL`, `INSERT`, `VISUAL`, or `V-LINE` label in the existing pane footer. Keep macOS shortcuts available throughout.

### First Vim subset

| Area | Commands |
|---|---|
| Movement | `h j k l`, `w b e`, `0 ^ $`, `gg G`, counts, ⌃D/U |
| Entry | `i a I A o O`, Escape |
| Selection | `v V`, motion extension |
| Editing | `x`, `d c y` + motion, `dd cc yy`, `p P`, `u`, ⌃R |
| Search | `/`, `?`, `n N`, `*` |
| Review | `]c [c`, `]n [n`, `]f [f` |

Extend `vim.rs` cautiously. Keep the existing viewer/explorer parser stable. Add an editor-specific command parser and pure motion resolver.

The important abstraction is **a motion resolves to a destination and a range**. Movement, selection, operators, and visual feedback all consume that result. Test inclusive and exclusive endpoints, linewise operations, counts, empty lines, and Unicode independently.

Resolve the `c` collision by context. In editable source, `c` means change. In a read-only diff selection, it retains its existing comment meaning. Give both a visible **Comment** action and a shared shortcut such as ⇧⌘M, subject to the existing shortcut audit.

Keep ⌃G as the escape hatch to the external editor. A dirty document should offer Save and Open first.

## 4. Motion and animation UX

This is where the editor can feel distinctive without becoming distracting.

### One coordinated visual transition

The core applies a motion immediately, including its final viewport. The shell interpolates from the previously painted caret and scroll offset to the new geometry.

| Interaction | Proposed behavior |
|---|---|
| `j`, `k`, arrows | 55–80 ms caret glide |
| Word and line motions | 80–110 ms glide |
| Search, `G`, hunk jumps | 120–160 ms coordinated viewport and caret transition |
| Typing | Immediate caret placement |
| Trackpad scrolling | Follow native input directly |
| Repeated motions | Retarget from the current painted position |

For a thousand-line jump, avoid racing through a thousand lines. Animate a bounded departure and arrival, with a brief destination-line emphasis.

Compute caret geometry from shaped text, accounting for tabs, combining characters, wide glyphs, and horizontal scrolling. Reuse the viewer's virtualized rows and [scrollbar](crates/ottospace/src/scrollbar.rs) treatment. Keep editable source unwrapped initially.

### Make ranges unmistakable

- **Visual mode** uses a strong translucent selection with distinct anchor and active endpoints.
- **Linewise selection** fills the whole row and gutter.
- **Operator pending** previews the resolved range whenever available.
- **Yank** flashes the copied span for roughly 180 ms.
- **Delete/change** briefly marks the resulting insertion point or affected line, without delaying deletion.
- **Search** distinguishes the active match from other visible matches.

Use existing [theme and UI tokens](docs/ai/ui.md). The visuals must remain readable over syntax colours and diff backgrounds.

Under Reduce Motion, snap to the destination. Keep static selections and search highlights. Suppress glides, pulses, and animated flashes. Request no animation frames at rest.

## 5. Inline comments and GitHub reviews

### Improve the existing local workflow

Build on [diff_comments.rs](crates/ottospace-core/src/model/diff_comments.rs) and the [comments mockup](docs/ai/review/diff-comments-mockup.html).

Allow dragging across gutter line numbers, Shift-clicking a second line, or using `V` and motions. A small gutter affordance opens the existing comment composer anchored to that range.

```text
  41     let result = load(path)?;
  42 +   if result.is_empty() {          ┐
  43 +       return Ok(None);            ┘  💬 2
  44 +   }

         Bryan · Draft
         Should an empty file be an error here?
         [Edit]  [Discard]
```

Keep indicators in a reserved gutter. Expand a thread only when the user asks. Preserve the reading position when expanding or collapsing.

The current quote-based reanchoring is a useful foundation. Strengthen it with checkout identity, path, revision, old/new side, line range, and surrounding context. Ambiguous matches should become outdated instead of silently attaching to the wrong occurrence.

Keep workspace-local comments and the existing single-message agent handoff. Show the destination agent and selected notes before sending.

### GitHub threads

Introduce a separate `pr_threads` flag. Extend the existing read-only `gh` allowance in `CLAUDE.md` explicitly.

Use a fixed `gh api graphql` query for a selected PR's review threads, with pagination and bounded responses. Retrieve thread identity, resolution and outdated status, original and current positions, side, revision, author, body, and URL.

The shell owns fetching. The core owns thread normalization, matching, ordering, selection, and refresh generations.

Match threads against the actual reviewed revision using [`review::Row`](crates/ottospace-core/src/review.rs), which already knows old and new line numbers. A checkout using a PR's base does not necessarily match its head. Never attach a remote thread solely because a local file has the same path and line number.

Give unmatched and outdated threads a place in the existing Review list. Keep remote text untrusted and separate from local drafts.

### Navigation and attention

| Key | Destination |
|---|---|
| `]n` / `[n` | Next/previous local note or visible GitHub thread |
| `]c` / `[c` | Next/previous change hunk |
| `]f` / `[f` | Next/previous changed file |

Follow Review's existing file order, crossing files at boundaries. Offer equivalent controls for non-Vim users. Show a compact position such as `Thread 3 of 8`.

A review explicitly awaiting the user's response can join **Needs you** and ⌘J as one item per PR. Background thread updates should update counts quietly. Never create an interruption per comment.

**Keep GitHub writes in the browser for v1.** Offer Open thread, Copy reply, and Include in agent feedback. This follows the existing [review plan](docs/ai/review/plan.md). Native posting deserves a separate decision about draft reviews, authentication, stale revisions, duplicate submissions, and explicit confirmation.

## 6. Incremental PR path

Use a disabled-by-default `file_editor` flag. Retain `diff_comments` independently. Gate remote threads behind `pr_threads`.

Each stack entry should work when merged independently, with new actions covered by property-test makers and flag-off regression tests.

| PR | Shippable result | Core tests and E2E evidence |
|---|---|---|
| 1 | Source caret, click placement, selection, copy | Grapheme and range properties. Screenshot Unicode, tabs, reversed selection |
| 2 | Editable documents, typing, paste, undo, safe save and dirty-close protection | Replacement round trips, history, save races, origin refusal. Edit/save/reopen fixture |
| 3 | Shared views and external-change comparison | Two-pane position transforms, stale reads, conflicts. Simulated agent rewrite |
| 4 | Live syntax colours and search | Search wrapping, revision rejection. Large-file typing measurements and search screenshots |
| 5 | Optional Normal, Insert and Visual modes | Parser sequences, counts, movement invariants. Same keys under both settings |
| 6 | Vim operators and range feedback | Operator endpoint matrix, undo equivalence. Record `dw`, `ci`-style behavior only where supported, `yy`, paste |
| 7 | Smooth cursor and scrolling | Destination invariants, interruption, Reduce Motion. Short recording and idle-frame assertions |
| 8 | Mouse-selected diff comments and inline local threads | Side/range anchors, ambiguous quotes, stale drafts. Select, comment, navigate, send |
| 9 | Read-only GitHub threads and unified navigation | Fixture pagination, revision mismatch, outdated and resolved threads. Fake `OTTOSPACE_GH`, cross-file navigation |

For every UI PR, follow the repository's `scripts/shot --compare` evidence rule and smoke E2E workflow. Motion changes need recordings. Track typing latency against the pre-editor viewer and existing terminal measurements.

## 7. Owner decisions and risks

| Decision | Recommendation |
|---|---|
| Should every file open editable? | Yes for eligible source with the feature enabled. Keep patches, previews, and unsupported files explicitly read-only. |
| Should edits autosave? | No. Agents, formatters, and watchers make explicit save valuable. |
| Should dirty buffers survive crashes? | Yes, before general availability. Add private, bounded recovery drafts and explicit recovery after restart. |
| Should Vim be global? | One editor preference initially. Preserve existing navigation in read-only surfaces. |
| Should local comments survive restart? | Yes, with private storage, checkout identity and stale-anchor handling. Today's in-memory behavior is acceptable during preview. |
| Should GitHub threads be editable? | Read first. Reconsider native replies after observing the review workflow. |
| When should we introduce a rope? | When measured replacement, indexing or snapshot costs exceed the typing budget. |

The highest risks are silent data loss, incorrect Unicode geometry, and attaching feedback to the wrong revision. Prioritize these ahead of animation polish.

## 8. What not to build

- **LSP and indexing.** Agents and external editors already cover semantic navigation and large refactors.
- **Full Vim compatibility.** Defer Ex commands, macros, registers, mappings, plugins, and complex text objects.
- **Multi-cursor editing.** Multiplies selection, composition, undo, and animation complexity.
- **A plugin ecosystem.** Adds execution, security, compatibility, and maintenance obligations.
- **A terminal-hosted Neovim backend.** Splits ownership of text, selections, rendering, and review anchors.
- **Automatic conflict merging.** A visible comparison is safer for concurrent human and agent edits.
- **A separate review inbox.** Changes, Review, the comment tray, and Needs you already provide the necessary structure.

---

**The first milestone I'd ship:** open a source file from an agent's change, make a small correction with ordinary macOS editing, save safely, select a neighboring diff range, and send one consolidated note back to the agent.

Once that loop works reliably, Vim and motion polish make it faster and more enjoyable.

*Repository inspection only. No files modified, builds run, or external requests made.*
