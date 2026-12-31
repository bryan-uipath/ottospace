# Reviewing a stack (design)

Bryan, 2026-12-27: "jump between PRs in a stack, and control which other PR or base we're comparing with"; "an option to
combine the entire stack into one change"; a comment there goes to "the most recent PR in the stack that changed that line".

Mockup: [stacks-mockup.html](stacks-mockup.html). Built, all five steps. Builds on [plan.md](plan.md), the Changes section's menus
(`changes::stack`, `changes::choices`) and `pr_post`.

## Decided (Bryan, 2026-12-27)

1. **One pick per checkout** drives Changes, the second display, Review lists and the city. This replaces the base picker's
   "the Changes section's own".
2. **ottospace may fetch a stack**, when the user presses Fetch stack.
3. **Switching is one key**, both ways, and keeps your place. No setting: a checkout starts on its own pull request, and
   stays as you left it while its branch is checked out.

## What the user sees

- **Strip**, over the files: `main › #683 › #684 › #685`, then **One | Whole**. The pull request shown is lit; in
  Whole stack all are.
- **A long stack** stays on one row (`changes::fold`): the one shown, its neighbours, the ends while there is room, a `…`
  for each run left out, its menu them by number and title; then where it is, `8/14`.
- **Jump:** a click on a chip, or `]s` / `[s` up and down the stack.
- **Switch:** the toggle, or `ga` (all). Back from the whole stack returns to the pull request you came from.
- **Your place is kept** on both: the same file, at the same line (carried through the layers below), else its nearest
  change. A file the other view does not change: the first one not ticked. (Between two pull requests, as built: the line at
  the top is found again by its text.)
- **Base:** the `vs … ▾` menu as today, now on the second display and in Review.
- **Whole stack** runs from the stack's root to its top, whichever pull request is checked out. Each change has its
  pull request's number in the gutter.
- **Ticks** are of a file's change (`File::seen`): one read in #684 is read in the whole stack only where no other changes it.

A stack that forks (two pull requests on one) follows the branch of the pull request checked out; at a fork above it,
the menu lists each top, and Whole stack waits for a pick.

## Where a comment goes

A layer is one pull request's own diff: `merge-base(parent head, head)..head`. From the top layer down:

| Line | Goes to |
|---|---|
| Added or edited | The first layer that adds it, at its line there |
| Removed | The layer that removes it, on the old side |
| Unchanged | The topmost layer with it in a hunk |
| Several lines | The topmost owner among them, trimmed to its hunk, and to one side (added or removed) |
| None of these | No pull request: it stays for the agent, or a note |

A line a layer leaves alone is carried to its number in the layer below; a rename is followed (`Patch::from`). Pure, in
the core, on `review::Patch`. It gives a `pr_post::Spot`, which already names its pull request, commit, path and lines.

The box says where before a word is typed (`→ #684`). `⇥` goes round everyone who may hear it, as today: Agent, Note, then
each pull request with that line in a hunk: those that changed it, then those that only show it, the topmost first
(Bryan, 2026-12-27). Kept, the comment shows who it is for, `→ PR #684`: a click, or `⇥`, changes it until it is posted
(Bryan, 2026-12-28). It starts where it does today: the
pull request on another's stack, the agent on your own. A pull request that only re-indents a line owns it, so the pick
matters.

**Not `git blame`:** it names a commit, so the pull request and its line are still to find.

Tried on this repository's open stacks (2026-12-27, a throwaway script):

| Stack | Added lines, combined | With an owner | Text differs there |
|---|---|---|---|
| #1717, #1732, #1735 (in step) | 2,955 | 2,949 | 0 |
| #1711 to #1714 (#1712 lacks #1711's head) | 3,486 | 2,659 | 0 |

The first stack's 6 are lines no pull request changed: a `}` and an empty line git pairs otherwise in the whole diff than
in the layer's. They go by the unchanged line's rule. Blame disagreed on 3 of its lines.

## A stack out of step

Each head must contain its parent's. If not, the combined diff also shows what is in no layer. It says
`#1712 is behind #1711`, still reads, and posts nothing to GitHub; the agent and notes still work. One PR is unaffected.

## Threads

- Every layer's threads show in the whole stack, each with its number, carried up by the same steps in reverse.
- One whose line a later pull request changed is on the line now in its place: `changed since in #685`; one whose line the
  whole does not show, on the nearest: `line not shown`. Never dropped. Not shown: one of a file the whole does not change.
- `r` and `R` act on the thread's own pull request.

## Submit

Built (`Model::review_drafts`, `submissions`, `posting`).

- One question: `6 comments to 3 pull requests`, each listed under its own.
- One review each, bottom first, each all or nothing as today. One that fails keeps its comments, says so, and the
  rest still go.
- Each review checks its pull request's head just before, as today.
- Comments only: ottospace does not approve today, and this does not add it.

## Fetch stack

Built (`model/stack_fetch.rs`, the shell's `stack_fetch.rs`). Offered where a pull request's commit, as GitHub lists it, is not on this Mac. Pressed by the user alone (`Origin::User`);
never a timer, an agent or a client.

- `git fetch origin`, a fixed argv: each pull request's commit into
  `refs/ottospace/stack/<commit>/<branch>/tip`, the root branch into `refs/ottospace/stack/root/<branch>/tip`
  and, by the commit it is at, `refs/ottospace/stack/<commit>/<branch>/tip`: a base's name changes when its commit does.
- **Never `origin/*`.** Moving those under the user would let their bare `git push --force-with-lease` overwrite work
  they have not seen. Naming our refs is not enough: git also updates tracking refs by the remote's own refspec, so
  `--refmap=` is passed empty.
- Also `--no-tags --no-write-fetch-head --no-recurse-submodules --no-auto-maintenance`, hooks off (in files and in the config), no bundle, no
  remote helper but ssh and https, no prompt, a time limit. What failed is said in words of ours: git's may name a path.
- The next fetch removes the refs of commits no open pull request is at, so git can drop their objects.
- It uses the user's git sign-in.

**↻** in the Code view, after the pull request and its checks (`Action::PrsRefresh`, the user's alone; not in the strip: there
it would fold one more of the stack away) reads the repository's open pull requests now, not at
the next 5 minutes. One read at a time. Failed, it says why and the strip stays as it was.

**Up to date** (`model/stack_watch.rs`, the shell's `prs_watch.rs`): a line under the strip always says how it stands with
GitHub: `✓ Up to date with GitHub`, `Checking GitHub…`, or what is newer. No press is needed: every 20 seconds one small
request (1 of GitHub's 5000 points an hour) asks where the pull requests on show are. One that moved, closed or changed base has the
list read again, up to three times for one answer (the list may lag), with no toast if that fails. It is called up to
date only while GitHub's last answer is what is known; two missed in a row are said, and what was known stays on show.
Only stacks on show are asked for: not a hidden tab's. A small read that finds nothing new changes nothing on screen: ↻'s tip says when it was.

A diff's base is then ours while it is here, before `origin/<branch>`, so it is GitHub's; the root's only until the
user's own fetch passes it.

## Update

Built (`model/stack_update.rs`, the shell's `stack_fetch.rs`). A checkout behind its own pull request says so over
its files; Fetch stack alone would bring the commits while the diff still shows the checkout's older ones.

- The user's press alone, and only where nothing could be lost: tracked files clean, the checkout under GitHub's commit,
  no agent at work there. Otherwise the line says what is in the way, with no button.
- Checked again just before: the branch, its files, what each side has. Then `git merge --ff-only --no-overwrite-ignore`,
  hooks off. Git writes files before it moves the branch: stopped between (LFS could not download, a lock), the line
  says files changed and to see `git status`. Nothing is put back: that could lose what was written there since.
- Not where the repository's own config names a program (a filter, LFS's own, a signature's verifier, an upload-pack): `git pull` in a terminal runs those, not
  ottospace. The user's own (LFS) do run. Nor for a fork's pull request.
- `origin/<branch>` moves forward with it: the user's branch has those commits, so their `--force-with-lease` stays
  honest, and `git status` does not call it ahead.
- Rebased, amended or dropped here since it was pushed (the branch's reflog has GitHub's commit): nothing new there, so no line.
- Two lines: what is so, and under it, muted, what it means or what to do. Failed, the second opens git's own words in
  place. They may hold a path: drawn alone, never in the state.
- It never rebases or merges a pull request on another.

## Pull requests, each shippable

1. **One pick, everywhere.** Built (`model/stack.rs`). `changes::stack` walks all the way up; the pick is the
   checkout's; the strip, `]s` `[s` and the base menu on the second display and in Review.
2. **Fetch stack.** Built.
3. **Whole stack, read only.** Built (`Model::stack_line`, `layers.rs`, the shell's `stack_owners.rs`). The toggle and `ga`, the numbers in the gutter, out of step. New comments go to the agent
   or a note.
4. **Comments to their pull request.** Built (`layers::places`, `Model::seen_by`); submitted to several at once (`Model::submissions`).
5. **Threads** of every layer. Built (`layers::place`, `Model::viewer_pr_threads`).

Core tests: a line edited in two layers, removed, renamed, re-indented, unchanged beside a change, a range over two
owners, a merge commit in a layer, a stack out of step, a fork. A property test: each owned line's text at its target
is the text on show. E2E: a three-layer fixture repository with a stand-in `gh`.
