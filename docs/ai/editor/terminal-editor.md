# The editor for programs in terminals (`terminal_editor`)

A program in a terminal pane that opens `$EDITOR` opens the file in ottospace's editor beside it, and waits.
Owner's ask, 2026-12-24.

## Decided

- **The owner, 2026-12-25:** done is ⌘↵ or the pane closed. ⌘S only saves. Cancel is exit 1.
- Closing over unsaved text asks, as any close; a yes is a cancel: the program never goes on with less than
  the user saw.
- Only the user's close of that pane alone is done. A client may not close it; a tab closed with its terminal, or
  another file shown there, is a cancel.
- The flag turned off leaves a wait already taken its Done and Cancel.
- **Who asks** is what the system says (`LOCAL_PEERPID`), never the request: its process group must be the one
  in front of that terminal. A background job, or a command an agent runs in a session of its own, is not. So it
  is the user's own act, though it comes over the socket.
- **Keyboard:** the editor takes it only from that terminal. Else the file opens in place, unfocused, and a toast
  says so.
- **In place:** the save writes the same file. `crontab -e` refuses one swapped in ("temp file must be edited
  in place").
  A crash inside that write may cut the file short, as for a hard-linked one; the text is kept in
  `~/.ottospace/unsaved` once typed two seconds ago.
- **Never round:** the user's own editor runs with `OTTOSPACE_EDIT_FALLBACK` set; the command, met again, runs `vi`.
- **tmux:** the socket and `OTTOSPACE_PANE` both reach into it, but the pane may be another's: `$TMUX` means the
  user's own editor.
- The program goes away (⌃C): its file stays open, as any.

## Set for the user (`shell_setup.rs`)

A profile's `export EDITOR` wins over the environment, so it is set after the profile, at the first prompt:

- **zsh:** `ZDOTDIR` is ours; its `.zshenv` puts the user's back, reads theirs, and hooks the first `precmd`. Not
  set before zsh starts: a "vi" anywhere in it (`/Users/olivia/…`) turns on vi keys.
- **bash:** `PROMPT_COMMAND` in the environment, the user's own after it: run once, `$?` kept, then taken out.
  One the profile exports itself is no longer exported.
- **fish:** a `vendor_conf.d` file through `XDG_DATA_DIRS` (put back at once), and the first `fish_prompt`.
- The files are in `~/.ottospace/shell`, written when a terminal opens; none of the user's is changed.
- An editor set by hand to `… edit --wait` stays.
- An ottospace started from its own terminal inherits this command. It still ends at the user's editor: asked, it
  answers "own".

Not covered: another shell (`sh`, `ksh`, nushell), or no `$SHELL`; a shell inside that one whose profile exports
`EDITOR` again; bash whose profile replaces `PROMPT_COMMAND`; zsh whose `.zshrc` replaces `precmd_functions`, or
whose `/etc/zshenv` sets `ZDOTDIR`; an agent ottospace starts itself (no prompt). `GIT_EDITOR` and `core.editor`
win over `EDITOR`.

Keys that follow `EDITOR`: tmux started in such a terminal no longer takes vi keys from `EDITOR=vim` (set
`mode-keys` and `status-keys`), and a zsh started inside it takes vi keys only if "vi" is in this command's path
(set `bindkey -v` or `-e`).
