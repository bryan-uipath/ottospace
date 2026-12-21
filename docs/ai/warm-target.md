# Warm target

With many agents at work, each worktree's Cargo `target/` is the disk's largest user, and much of it
is the same dependencies built again. With `warm_target` on, a worktree ottospace makes starts with a
clone of its checkout's `target/`.

- **A clone, not a shared folder.** APFS `clonefile`: both share blocks until one is written, and
  then only that file takes space. Each worktree has its own `target/` and its own Cargo lock, so
  builds do not wait for each other, as they would with one `CARGO_TARGET_DIR`.
- **Source.** The `target/` of the checkout the worktree is made from. Nothing builds or refreshes
  it: it is as warm as that checkout's last build.
- **Never during a build.** Cargo's locks in each profile's folder are taken without waiting; one
  held means a build runs, and the worktree starts cold, as before. A Cargo command started in the
  checkout meanwhile waits until the clone is made.
- **Locks before the checkout.** Cargo decides by time whether the workspace's own crates are fresh.
  Taken first, no build can end after the worktree's files are written, so every source is newer
  than the clone and is built again. Dependencies are matched by version, features and flags.
- **Left cold:** no `Cargo.toml` at the root, `target/` not ignored by git, a `target` there already,
  or a `worktrees_dir` on another volume. Nothing is said: the build only takes longer.

`du` counts shared blocks in every clone, so it overstates what a worktree takes, and what removing
one frees.
