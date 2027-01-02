# History in the Code view

Agreed with Bryan, 2027-01-01; slice 1 built. Mock: [history.html](history.html) (this repository's own commits; its city is a stand-in).

Bryan: with no pull request or changes, show the branch we are on and the commits behind it, "to look
through history, see what was merged".

## Shape

- **No change: the column is the history.** On top the branch and one line on where it stands: `No changes · 6 behind
  main`, or `Merged as #2055 11m ago`. Then one line of commits, by day.
- **You are here** splits it. Below: what led here. Above, folded, with its count: what main has that this checkout has not
  (Bryan: "folded or even not visible"; slice 1 has the count alone, in the line over the list).
- **Pointing at a commit lights its files in the city.** A click opens it as a file opens today: the city moves over the
  column, its files are listed, its message is in the diff's place; a file shows its diff. Esc: back, same scroll.
- **With a change, nothing moves.** History goes on under `Commits`, folded, as `Before this branch`.
- **Read only.** No pull, rebase or checkout here.

## Built on

`rail_commits` already lists a change's commits, picks one and shows its files and diffs; `[k` `]k` step through them.

- `rail_history`: what is asked, kept and listed while the change has no file (`Listing::Read` with none, or `NoBase`).
- New read: `git log --first-parent --diff-merges=first-parent`. Today's `--no-merges` would hide a merged pull request.
- 50 at a time, more on scroll: with their files 50 take 0.4 s here, 200 take 1.5 s.
- The commit being read is kept apart from the list: a page read again, or a change that has it too, does not close it.
- A first commit is read against the empty tree.
- Pull request numbers come from the subject (`(#123)`, `Merge pull request #123`): no network.
- "Behind" is as of the last fetch: its tooltip says so. The fetch's age is not known: each worktree has its own `FETCH_HEAD`.

## Slices

1. Built: the branch line and its history; a commit opens on its message.
2. Built: the branch and its pull request in one place, with a change and without (`Open as`, `Draft as`, `Merged as`). Next: newer on main, folded; a squash-merged branch has its history, not its change.
3. Built: the city lights the commit pointed at, by pointer or keyboard, in the history and under a change.
4. `Before this branch` under a change.

Later, if missed: one file's history from its building, search, only mine.
