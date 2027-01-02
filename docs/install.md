# Install and update

If `osi install` output looks different from this page, run `osi self-update` once.

Short version: [README](../README.md#get-started).

Apple Silicon, macOS 15 or later (`osi` refuses to install on an older macOS):

```sh
curl -fsSL https://raw.githubusercontent.com/bryan-uipath/taloplex/main/install.sh | sh
```

This installs, with no `sudo`:

- `osi`, the ottospace installer, in `~/.local/bin`.
- The latest build of `main`, with web panes (Chromium and bun inside, ~550 MB): `ottospace.app` in
  `~/Applications`, and the command `ottospace` in `~/.local/bin`, which runs the app's binary in
  place (Chromium must sit beside it). There is no tagged release yet.

Then run `ottospace` from a terminal. It uses that terminal's permissions: grant the terminal
Accessibility and Screen Recording once (see [Permissions](reference.md#requirements-and-permissions)), and updates never ask again.

`osi` installs other builds and switches between them:

```sh
osi install main      # the latest build of main
osi install pr 30     # the build of a pull request. Needs gh, signed in. Without a build it
                      # adds the label pr-build-web, which asks for one. Waits for a build that is requested, queued or running
                      # (--no-wait: say its state and stop)
osi list              # builds you can install: main, and each open pull request with its state
osi install stable    # the latest release; osi install v0.1.0 for one release
osi current           # what is installed: channel, version, commit, date; osi's version
osi --version         # osi's version, and the build it installed
osi update            # install the channel's newer build, if there is one (waits like install)
osi update --check    # only say whether there is one
osi rollback          # put the previous build back; again to undo
osi worker            # make this Mac a worker another Mac's Taloplex runs tasks on (below)
osi uninstall         # remove ottospace and osi; settings and tasks are kept
osi self-update       # replace osi with the one on main
```

- Every download is checked against the SHA-256 published in the same release. A failed check
  changes nothing. The check catches a damaged or half-published download. It does not catch a
  compromised release: whoever can replace the build can replace its checksum.
- `install.sh` and `osi self-update` fetch `osi` from `main` over HTTPS with no checksum at all.
  You trust this repository and GitHub, as with any `curl | sh`.
- The new app replaces the old one by rename. A running ottospace keeps the build it started
  with: quit it (`ottospace ctl '{"cmd":"quit"}'` puts hosted windows back; terminal panes and
  what runs in them close) and start it again. osi says so when the app is running: the app
  records its pid and program in `~/.ottospace/running`. `ottospace ctl` and other subcommands
  do not count.
- After installing `main`, osi lists the commits that are new since the `main` build installed
  before, oldest first: the short commit and the subject, at most 30, then
  `… and N more: <compare page>`. A first install of `main` (or after another channel) says
  `first install of main`, the same build `no new commits`, a failed lookup
  `could not list new commits`; the install succeeds either way.
- After installing `main`, osi says when `main` has a newer commit than the build: its build is
  not published yet, or it changed only docs (which publish none).
- Undo an install: `osi rollback`. It puts the previous ottospace back, not the previous osi.
- Each build carries its own `osi`. When it is newer than yours, an install or update replaces
  yours with it and says `Updated osi too.`; the next `osi` command uses it. A pull request
  build never does: run that pull request's `scripts/osi` to try it.
- **A pull request build runs that pull request's code with your terminal's permissions.** `osi`
  shows the author and the head commit first. It refuses a pull request from a fork unless you
  pass `--allow-fork` and type the commit. Read the diff before you do.
- `ottospace --version` prints the version, the commit and the commit's date.
- `osi` keeps its records in `~/.ottospace/install`.

Opened from Finder or Spotlight instead, `ottospace.app` has a Dock icon and its own identity, so
macOS asks for both permissions for ottospace itself. Builds of `main` and releases are signed
with one self-signed certificate, not a Developer ID, and not notarized: grant both once, and later
builds keep them. A pull request build is signed ad hoc, a new identity each time. The command, run
from a terminal, uses the terminal's grants instead. A zip downloaded in a browser gets a quarantine flag and
Gatekeeper refuses to open the app; `osi` uses `curl`, which sets no such flag. `osi` will not
replace an `ottospace.app` it did not install (one you built, say) without
`--force`.

## Another Mac as a worker

With Taloplex on both Macs, one can run tasks the other sends it (experimental):

1. On the Mac that sends them: turn on the `workers` flag; in Machines, check the network both share, Copy the
   address under it, then Pair a worker….
2. On the other: `taloplex-worker` (or `osi worker`) opens its window. Type that address, Pair, and type the code it shows on the first Mac.
   When both show the same six digits: Allow there, then Pair here.
3. Add folder… in the window grants a folder tasks may work in. The worker starts at each login from then on.

While it runs and the Mac is plugged in, the Mac does not sleep, so tasks can reach it; the screen still turns off and
locks. Turn that off in the window, or with `osi worker keep-awake off`. On battery, it sleeps as usual.

With Taloplex running on that Mac too, its Curtain shows what the worker runs: list the granted folder in its Repos, and
its city comes up as tasks work in it.

The worker is inside the app, so `osi update` brings a new one; a running one moves to it with `osi worker restart`
(refused while tasks run on it; `--force` ends them). Over SSH, with no window: `osi worker pair <address>`, and
`ottospace-worker`'s other commands the same way (`osi worker status`). `osi uninstall` stops it and its start at login;
its key stays in your login Keychain (`ottospace-worker`), and its pairings in `~/.ottospace/worker`.

## By hand

Download [the DMG](https://github.com/bryan-uipath/taloplex/releases/download/main-latest/ottospace-aarch64-apple-darwin-web.dmg) (`main-latest`), open it and drag
ottospace to Applications. Its window says the rest: macOS blocks the first open; choose
System Settings › Privacy & Security › Open Anyway.

### From a build without web panes

Builds without Chromium (`--lite`, and every build before osi 5) are no longer made. `osi update`
moves such an install to `ottospace.app`, and `osi rollback` undoes it. With an osi older than 9
(`osi --version`), run `osi self-update` first. It also removes the `ottospace Web.app` and `ottospace-web` that osi 4
installed beside it.

How this works and why: [docs/ai/install-and-update.md](ai/install-and-update.md).
