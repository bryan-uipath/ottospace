# ottospace

<img src="crates/ottospace/assets/icon.svg" width="96" alt="ottospace icon">

**The command center for your software factory**

**[See it live: the site and its demos](https://bryan-uipath.github.io/ottospace/)** · [Docs](https://bryan-uipath.github.io/ottospace/docs.html) · [Install](#install)

ottospace puts your terminals and your Mac apps in one tiled workspace. Your agents work in the
same workspace and tell you when they need you.

Human attention is the scarcest resource. ottospace interrupts only for what needs the person,
brings the context with the question, batches the rest, and never makes the person hunt for
what's next.

ottospace stays out of your way. Nothing moves, covers what you are working in, or takes the
keyboard unless you asked for it; every mode has an obvious way out; and nothing decorative ever
makes the fast path slower.

![The ottospace window: a Tasks inbox grouped Needs you, Running, Captured and On hold, beside three terminal panes. The status bar reads 2 tasks need you.](site/shots/tasks.png)

## All your apps, not just the terminal

Keep a shell next to the browser it serves and the chat where the bug was reported. ottospace
tiles terminals and your real Mac app windows side by side, in tabs and splits. Click an app and
use it as you always do.

## Stay organized and on top of your tasks

The inbox puts what needs you first, then what is running and what you saved for later. Press ⌘N
and say a task in one line; pickers set its project, repository and agent (or type `#project`, `>repo`, `@agent`): ↵ starts its agent in a
drawer beside your workspace, and you see it work at once. Your repositories and their worktrees
are one click away.

![The new-task box over the workspace, as it looked before tags changed: the typed line names its repository with an @ (it is > now, and @ names an agent). The Repos list is open on the left.](site/shots/newtask.png)

## Agents are always ready to help

Your agents work in the workspace you see. An agent can open a pane, run a command and check its
own result, and flag a task when it needs you. It can read an app or web pane, press an app's
controls and set its text fields, or click and type in a web page, as far as that pane's level
allows (Off, See, See and act; the robot in its header).

Agents do this with the built-in `ottospace ctl` command:

```sh
ottospace ctl '{"cmd":"split","axis":"down"}'
ottospace ctl '{"cmd":"task_set_state","id":1,"state":"needs_you"}'
```

## Install

macOS 15 or later, on Apple silicon:

```sh
curl -fsSL https://raw.githubusercontent.com/bryan-uipath/ottospace/main/install.sh | sh
```

This installs two commands into `~/.local/bin`, with no `sudo`: `ottospace` (the latest build of
`main`; there is no tagged release yet) and `osi`, its installer.

```sh
osi update      # install the newer build, if there is one
osi rollback    # put the previous build back
osi uninstall   # remove ottospace and osi; settings and tasks are kept
```

Before you run it, know this:

- You trust this repository and GitHub, as with any `curl | sh`. Downloads are checked against a
  SHA-256, which catches a damaged download, not a compromised release.
- Builds are signed with a self-signed certificate (pull request builds ad hoc) and are not notarized.

Other builds, the app bundle, and what the checksum does and does not cover:
[docs/install.md](docs/install.md).

## Setup

Run `ottospace` from a terminal. It uses that terminal's permissions, so grant the terminal two,
once, in System Settings > Privacy & Security:

- **Accessibility**, to move app windows. ottospace exits at start without it.
- **Screen & System Audio Recording**, to show app windows in panes. macOS asks for it at launch.

A window opens on your repositories. Press ⌘D to split with a new terminal, and ⌘/ to see every key.

Click an app pane and the app has the keyboard. Click ottospace itself, or press F18, to give it
back: [the return key](docs/reference.md#the-return-key). Tap ⌘ twice to say anything (Ask).

## Learn more

- [The site](https://bryan-uipath.github.io/ottospace/): the tour, and a quickstart.
- [Cheat sheet](docs/cheat-sheet.md): one page for daily use.
- [Reference](docs/reference.md): every key, terminals and app panes, settings, `ottospace ctl`,
  how app windows are hosted, the roadmap.
- [Install and update](docs/install.md): `osi`, other builds, the app bundle.
- [Architecture](ARCHITECTURE.md): the functional core, the crates, the trust boundaries.
- [Development](DEVELOPMENT.md): build from source, tests, screenshots, benchmarks, CI, releasing.
- [Agent guide](crates/ottospace/skill/guide.md): what `ottospace skill` prints for coding
  agents. [Socket reference](crates/ottospace/skill/socket.md): every `ottospace ctl` request. [AGENTS.md](AGENTS.md) holds the rules for working on this repository.
- [Design notes](docs/reference.md#design-docs): the plan and the research behind it.

## Status

Early software, macOS only, built in the open. What works today and what is designed but not
built: [the status tables and roadmap](docs/reference.md#roadmap-designed-not-built).

## License

[MIT](LICENSE).
