# Warm target

With many agents at work, each worktree's Cargo `target/` is the disk's largest user, and much of it
is the same dependencies built again. So a worktree ottospace makes starts with a clone of its
checkout's `target/`, unless the setting `warm_target` is `false`.

- **A clone, not a shared folder.** APFS `clonefile`: both share blocks until one is written, and
  then only that file takes space. Each worktree has its own `target/` and its own Cargo lock, so
  builds do not wait for each other, as they would with one `CARGO_TARGET_DIR`.
- **Source.** The `target/` of the checkout the worktree is made from. Nothing builds or refreshes
  it: it is as warm as that checkout's last build.
- **Never during a build.** Cargo's locks in each profile's folder are taken without waiting; one
  held means a build runs, and the worktree starts cold, as before. A Cargo command started in the
  checkout meanwhile waits for the clone, under a second.
- **Cloned before the checkout.** The clone is staged in `worktrees_dir`, the locks let go, then git
  runs, then the clone is moved in. Cargo decides by time whether the workspace's own crates are
  fresh: every source is newer than the clone, so they are built again. No lock is held while git
  runs a hook, which may run Cargo. Dependencies are matched by version, features and flags.
- **Built programs come too.** Until built again they are the other branch's: a script that runs
  `target/release/tool` without building runs old code. `warm_target: false` is the way out.
- **Left cold:** no `Cargo.toml` at the root, `target/` not ignored by git, a `target` there already,
  a hook that dates files back (`git restore-mtime`), or a `worktrees_dir` on another volume.
  Nothing is said: the build only takes longer.
- **Left behind:** ottospace quitting between the two leaves a `.warm-target-*` folder in
  `worktrees_dir`, safe to delete.

`du` counts shared blocks in every clone, so it overstates what a worktree takes, and what removing
one frees.

## Why not Cargo's own

As of Cargo 1.100:

- **A shared `CARGO_TARGET_DIR` or `build-dir`** stores dependencies once, but one lock covers it:
  builds in several worktrees queue.
- **`sccache`** saves time, not disk: each `target/` is still whole, and its cache is added.
- **`cargo-sweep`** removes old files after the fact.

`-Z fine-grain-locking` (unstable) locks parts of the build cache, not all of it. Once stable, a shared
`build-dir` may do most of this: look again then, and retire `warm_target` if it does.
