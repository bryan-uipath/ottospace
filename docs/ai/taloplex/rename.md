# Renaming ottospace to Taloplex

Status: 2026-12-28, on this branch, not pushed. This repository is public: a push shows the name.

**Scope:** an internal tool, so only the names people see change. Folders, variables and identifiers
stay, so nothing migrates. Registering the name is on hold.

## Changed

- The app's words: menus, window title, notices, settings help, the agent guide's prose.
- The icon (`docs/ai/taloplex-logo/`).
- The command `taloplex`, installed by `osi` 10 beside `ottospace`. `taloplex install`, `update`,
  `rollback` and `uninstall` go to `osi`, which stays as an alias.
- `README.md`, `site-src/`, `site/`, `docs/reference.md`, `docs/cheat-sheet.md`.

`words.py` renames the app's text and can run again after a merge from `main`.

## Kept, and why

| Thing | Why |
|---|---|
| `~/.ottospace`, `<repo>/.ottospace/` | Holds live git worktrees: git and Claude Code store their absolute paths |
| `OTTOSPACE_*`, `ottospace.sock` | Scripts and running agents have them |
| `ottospace.app`, asset names | An installed `osi` 9 looks for them |
| Bundle id, Keychain service, LaunchAgent | macOS permissions and a paired worker's key hang on them |
| The link's Noise prologue and hash labels | Protocol bytes: a change breaks every pairing |
| `mcp__ottospace_task__*` | Past transcripts name them |
| Crates `ottospace-*` | Nobody sees them; a rename conflicts with every open branch |

## Left

1. Rename the GitHub repository. The README's and site's install line needs it. GitHub redirects the old
   address until a new repository takes that name; the old Pages address stops.
2. The guide's and docs' commands from `ottospace` to `taloplex`, once `osi` 10 is installed everywhere.
3. The site's city, `share.jpg` and `shots/` still say ottospace.
4. Before the name is used outside: register it, and check the name and helmet for trademarks.
