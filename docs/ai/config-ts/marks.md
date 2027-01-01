# Marks: the API it would need, and taking it out

2026-12-30. A design note: Marks is taken out, the API is not built. What Marks was: [marks.md](../marks.md).

Bryan: "i think `marks` would be a good customization too, shouldn't need to be baked in - would be interesting to see what api changes
we'd need to 'un-bake' it". Then, on the first version of this note: "i haven't used marks much - it's more of an exercise. I'd actually
consider moving out the API pieces we sketched (so future work can use it) and then removing the baked in version of marks, and
revisiting when we have a need".

## The answer

1. **The API is sketched, not built**: [taloplex-api.md](../taloplex-api.md), "Sketched". Each piece is built when something needs it.
2. **Marks goes from Rust**, with nothing in its place ("Taking it out", below).
3. **If it is missed**, it comes back in `config.ts` on that API. This note says what it takes.

This sets aside the task's "nothing in Rust is removed until the new version is as good": there is no new version.

## What Marks does, and the call for it

*Exists*: on `main`. *Planned*: in [plan.md](plan.md) or a filed task. *New*: nowhere yet.

| Marks did | The call | State | A second use |
|---|---|---|---|
| Mark Pane, Mark Tab in the palette | `command` | Exists | yes |
| Keeps names, letters, order | `store` | Exists; see "If it comes back" | yes |
| Knows the focused pane or tab, by an identity that lasts | `place.keep("pane" \| "tab")` | New | none yet |
| Which are open, which cannot open and why | `place.list()` | New | none yet |
| Goes to one, or opens it again | `place.go(id)`, and `go` on a row | New | Past conversations, for `go` on a row: a row that opens a task |
| Stands for its pane or tab after a restart | in `place`: the layout file keeps its id | New | none yet |
| Section: rows, folding, ↵, `j` `k` | `section` | exists (#1964) | Skills |
| Rename, remove, reorder, letter: buttons and `x` `r` `m` ⇧J ⇧K `u` | `actions` on a row, each with a list-mode key | New | Task UI ("items in its menu"), an idea |
| Types a name in the row | `input` on an action | New | none yet |
| The list is right at once after a change | the open section read again when a command or action ends | New | any section with actions |
| "Mark removed · Undo", six seconds | `notice(text, { undo })` | New | commands that delete; none filed |
| ⌘⌥1 to 9, ⌘' and a letter | a key bound to a place, held by the core | New | none yet |
| `^mark` in the new-task box | `reference(name, { find, read })` | Planned: task 981 | tickets, notes |
| ◆ and the letter on a pane's header and tab | none proposed | New | none |
| `marks`, `mark_add`, `mark_go`, `mark_rename`, `mark_remove` on the socket | none proposed: `config.ts` adds no requests | New | none |

The last two were not in the task. Un-baked with neither, a marked pane shows nothing, and scripts that use `ottospace ctl` lose marks. (Agents' own
tools have no mark call today.)

## The new calls

Their types and rules: [taloplex-api.md](../taloplex-api.md), "Sketched". `^mark` needs none of its own: task 981's `find` gives `place.list()` with the
stored names, and its `read` a mark's kind and folder.

## Speed

A command that does nothing, by the app's bun 1.4.5, 39 runs after the first: **53 ms** at the median, 83 at the 90th percentile, 104 at most, on this Mac
at a load of 37. Today going to an open mark starts no process.

| | By bun | As data |
|---|---|---|
| A row's click or ↵ | 53 ms and up | `go`: none |
| ⌘⌥1 to 9, ⌘' and a letter | 53 ms and up at each jump | a key bound to a place: none |
| Mark, rename, remove, reorder | a run, then a run for `rows`: about 100 ms | not possible |
| Open or not, in the list | up to 10 s late | `open` filled in by Taloplex, as for `go` |

Going must be data. But then the core holds each mark's id, record, order and letter, which is most of Marks again. ⇧J pressed five times would be ten runs.

## Trust

| Call | Who |
|---|---|
| `place.keep`, `place.forget` | A command or action the user ran |
| `place.go`, a row's `go`, a bound key | The user's own press alone. Not in `rows`, a timer or an event |
| `place.list` | Also `rows`. It has folder names, so never in the state or a bug report |

- **Tighter than today**: a client may send `mark_go` now, which moves focus (not to a closed tab with a web page). `config.ts` commands refuse clients.
- A client may open a section, which runs `rows` (#1964). So `rows` must not be able to `go`, as it cannot `open.file`.
- Several people's agents: a member is not shown another's mark today. `place` has no socket call, so nothing to hide.
- Still no command typed into a shell: `place` has no field for one.

## Taking it out

**Goes**: Mark Pane, Mark Tab and Go to Mark… (palette, menus); ⌘' and ⌘⌥1 to 9; the Marks section; ◆ on headers and tabs; `^` offering marks; the socket's
`marks` and `mark_*` and their state fields; `marks.json` read and written; their tests and docs (`docs/reference.md`, `docs/cheat-sheet.md`, `site/docs.html`, the
socket's guide).

**Stays**, as others use it: the pane and tab records, building a tab again, hosting a recorded window, the panes that say why they are empty
(the layout file, workspaces); the one-line field (`MarkInput`: a dozen other names and comments are typed in it). So about a third of the code goes: 770 of
2,290 lines without tests, at most.

**What is on disk:**

| | |
|---|---|
| `marks.json` | Left where it is, neither read nor deleted: an older build, or a later Marks, still finds it |
| `layout.json` | Its links to marks are skipped. **An open `marks` section must be read as none** (`known_section`, as `workbook` is), or the whole file does not read and the layout is lost |
| A task's file that points at a mark | Must still read: `RefKind::Mark` stays, for reading alone. None of Bryan's tasks has one |

**Two pull requests:**

1. Marks goes. Its shared parts stay in `marks.rs` under their names, so the diff is deletions. Tests: a layout with Marks open and a task with a mark, written before, still load; `marks.json`
   is byte for byte the same after a run.
2. What is left gets names of its own: `records.rs`, `inline_input.rs` (`InlineInput`) and the shell's `host_window.rs`. No change in what it does; on
   the socket it stays `state.mark_input` and `"mode":"mark"`.

Marks is on for everyone, so the first one's title says so (`feat(marks)!: …`).

**Lost, with no other way:** a letter for a place. ⌘P finds open tasks and workspaces, and a workspace is kept over a restart; neither reopens one closed pane.

**How much it was used:** Bryan's `marks.json` has 2 marks, neither with a letter, last written 3 December. `keys.json` has one ⌘', on 1 December, and no ⌘⌥1 to 9.
(It counts keys alone, not clicks or the palette, and a reset clears it.) Whether others use it is not known.

## If it comes back

- **Going must be data the core holds**, or each jump waits for bun ("Speed").
- **A copy of a built-in command loses its data**: a built-in's `store` is `config-builtins-data`, the user's `config-data`. `store` needs a way across first.
- **Two Taloplexes on one folder**: today's lists are merged mark by mark. One `store` key for the list means the last to write wins.
- **Two bugs not to bring back**, each shown by a throwaway core test on b5bf4fe41. A mark of a file whose pane is closed opens nothing and gives no reason
  (`mark_go`). Mark Tab records only the tab on show of a pane that has several (`mark_target`).
