<img src="crates/ottospace/assets/icon.svg" width="80" alt="">

<h1><picture><source media="(prefers-color-scheme: dark)" srcset="docs/ai/taloplex-logo/word.svg"><img src="docs/ai/taloplex-logo/word-light.svg" width="300" alt="Taloplex"></picture></h1>

**The command center for your software factory**

Your coding agents, terminals, browser and Mac apps in one workspace. It shows you which agent needs
you next.

**[Try the live demos](https://bryan-uipath.github.io/taloplex/)** · [Install](#get-started) · [Docs](https://bryan-uipath.github.io/taloplex/docs.html)

[![A city of code where every building is a file. Agents float over the files they work on; one waits, and its question is open beside it: allow git push, or deny.](site/shots/hero.jpg)](https://bryan-uipath.github.io/taloplex/)

## Reproduce a bug side by side

The agent works in your terminal and your browser, in panes next to its conversation. The page
is live for both of you.

![A conversation beside a web page and a terminal. The agent fixed the bug, checked it in the page and ran the tests; it asks to push the branch.](site/shots/bug.jpg)

<sub>The agent's own cursor shows where it clicks and types.</sub>

## One key to the agent that needs you

Tasks sort themselves by who is waiting. **⌘J** opens the next question with everything you need to
answer it: **a** allows, a number picks an option. In the code city, click a waiting agent and answer
it there.

![The Tasks list: three need you, two run, one is for later, two are done today. The first one's question is open beside it.](site/shots/needs-you.jpg)

<sub>Experimental: run a task on another machine you paired, and move it back.</sub>

## Routines that report, not just run

Put Claude Code or Codex on a schedule. Each run ends in one line and a short report, or a full
page if you ask for one, and only the run that matters turns amber.

![The Routines list with each run's one-line result, and last night's report: what to do first, then its findings.](site/shots/routines.jpg)

## Give an agent a name and a job

A persona is a short file: what it runs on, and how it should think. Type `@ada` on a new task and she
works it.

![The Agents list, built in and yours, ada's answer to a design question, and the file that says who she is.](site/shots/agents.jpg)

### Put several agents on one question (experimental)

Tag two to four on a new task in one of your repositories. Each answers alone, in a worktree of its
own, and none sees another's. Then the agent you picked reads them all, makes the change and answers
you. Off until you turn on `calls`.

<img src="site/shots/several.jpg" width="640" alt="A call with ada and max: both have answered apart, and the worker is making the change.">

## Review the change where it lives

Ask for a tour and the agent takes you to the few places worth reading. The code city lights the
change beside it: every building is a file, taller the more often it changes.

![A review: the changed files, the diff at the tour's first stop with the agent's note, and the city with the changed files lit.](site/shots/review.jpg)

## Also in the box

| | |
|---|---|
| **Say it from any app** | Tap ⌘ twice, say what you want. A task for the repository you are in starts at once, in a worktree of its own. Needs macOS 26. |
| **The Curtain** | Cover the screen while agents work. A face peeks out, squints at a key press and winks when Touch ID lifts it. |
| **Circle the bug** | Freeze a window, draw on it, and the picture and its text become a task's brief. |
| **Real Mac windows** | Tile Slack, Xcode or Figma beside your terminals and web pages. |
| **Hand it over** | Move a task between Claude Code and Codex from where it stopped. |
| **A letter on every control** | Sneak mode labels each button on screen. Type the letters to press it. |
| **Start it tonight** | File a task for later. Stay awake keeps a plugged-in Mac up until the agents finish. |
| **Meetings, on this Mac** | Your Mac turns speech into text itself. The audio stays on it. Needs macOS 26. |

## Get started

For macOS 15 or later on Apple silicon. Bring your own Claude Code or Codex.

**1. Install**

```sh
curl -fsSL https://raw.githubusercontent.com/bryan-uipath/taloplex/main/install.sh | sh
```

No `sudo`: it goes into `~/Applications` and `~/.local/bin`. If your terminal then says `command not
found`, add the second to your `PATH`; the installer prints the line.

`osi update` gets the newest build, `osi rollback` goes back one. Builds are self-signed, not notarized:
[what that means, and other ways to install](docs/install.md).

**2. Run `taloplex` in a terminal**

macOS asks for two permissions, once, for that terminal (System Settings › Privacy & Security):
**Accessibility**, to move app windows, and **Screen & System Audio Recording**, to show them in
panes. Taloplex does not start without the first: grant it, then run it again.

**3. Give an agent something to do**

Add a repository with **+** in Repos, then click **→** at its name. Type a task in one line and press
**↵**: its agent starts beside your workspace. Claude Code is the default; for Codex, add `@codex` to
the line.

| Key | |
|---|---|
| **⌘N** | New task |
| **⌘J** | The next agent that needs you |
| **⌘D** | Split, with a new terminal |
| **F18** | Take the keyboard back from a Mac app's pane (or click Taloplex) |
| **⌘/** | Every key |

## Learn more

- **Use it:** [docs](https://bryan-uipath.github.io/taloplex/docs.html) · [cheat sheet](docs/cheat-sheet.md) · [full reference](docs/reference.md) · [what is built and what is planned](docs/reference.md#roadmap-designed-not-built)
- **Work on it:** [development](DEVELOPMENT.md) · [architecture](ARCHITECTURE.md)

Early software, built in the open. The pictures are the site's demos, with made-up data.

[MIT](LICENSE)
