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

## Next: set for the user

`EDITOR` in the terminal's environment does nothing where a profile exports it. Tried in scratch homes:

- **zsh:** a `ZDOTDIR` of ours whose `.zshenv` puts the user's back, reads theirs, and sets `EDITOR` and `VISUAL` at
  the first prompt. Works. Set before zsh starts instead, a "vi" anywhere in it (`/Users/olivia/…`) turns on vi keys.
- **bash:** `PROMPT_COMMAND` in the environment. Works in 3.2 and 5.3, not where the profile sets its own.
- **fish:** `fish_prompt` event from a vendor `conf.d`. Not tried.
- `PROBE` and `Terminal::edit` must keep reading the user's own.
