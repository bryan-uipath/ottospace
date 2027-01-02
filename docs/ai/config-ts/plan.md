# `config.ts`: commands and rules of your own, in TypeScript

2026-12-28; reordered 2026-12-29, commands first. Slices 1 to 8 and `section` are built, behind `config_ts`. Takes over from [scripting.md](../1-initial-brainstorm/scripting.md) (2026-11-11, not agreed) on how a
script runs and what it may do; the action deck's design stays there.

Bryan: "i'd like to avoid 'baking' zoom in and making the configuration customizable"; "i'm wondering if our settings should actually
support typescript or js ?"

## The goal

Bryan, 2026-12-31: "i want taloplex to have a core native scaffolding and provide a foundation for an agentically customizable
environment - we'll have native primitives (agents, routines, tasks, panes, etc) - but a dynamic/non-compilable logic around it, so that
it could be fully customized and fit to a user".

| Layer | Holds | Changed by |
|---|---|---|
| Native (Rust) | the primitives, what may do what, drawing, typing speed, reading the Mac | a build |
| `config.builtins.ts` | what comes with Taloplex, on the same calls you have | copying it into yours, live |
| A project's `config.ts` | what its team shares | its repository, once you trust it |
| `~/.ottospace/config.ts` | what is yours; wins over both | you, or an agent you ask, live |

So a call or a process is judged by what can be built on it next, not by its first use alone. The steps: [foundation.md](foundation.md).

## The answer

Two files:

| File | Holds | Written by |
|---|---|---|
| `~/.ottospace/settings.json` | Values: fonts, flags, pinned apps, saved layouts | You and ottospace |
| `~/.ottospace/config.ts` (optional) | Commands you run, and rules: when this, then that | You, or an agent you ask; you alone turn it on |

`settings.json` stays JSON because ottospace writes it (Save layout, a pin, a flag), and it cannot safely rewrite code. No value is set in
both. With no `config.ts` nothing runs, and everything works.

An app is known in one place: your file. ottospace gives windows, layouts and actions; "in a Zoom meeting" is a function you write or copy.

## What it looks like

A command (slices 1 and 2), Bryan's first: "register a command in typescript that runs a shell like taloplex.shell.cmd(...)".

```ts
import { command, shell } from "taloplex";

command("Toggle Dock", async () => {
  const hidden = (await shell.cmd("defaults read com.apple.dock autohide", { ok: [0, 1] })).out.trim() === "1";
  await shell.cmd(hidden
    ? "defaults delete com.apple.dock autohide; defaults delete com.apple.dock autohide-delay; killall Dock"
    : "defaults write com.apple.dock autohide -bool true; defaults write com.apple.dock autohide-delay -float 1000; killall Dock");
});
```

It goes with `hide_dock`: a quit still puts the user's own Dock settings back. Rules, later:

```ts
import { open, when, windows } from "taloplex";

const zoom = "us.zoom.xos";
const meeting = async () => (await windows.list()).some((w) => w.app === zoom && w.identifier === "zm.meeting.window.main");

// Later: something offered only while it is true.
when(meeting, { action: { title: "Spin", icon: "dice", run: () => open("https://example.com/wheel") } });
```

Rules are functions of what is open now, called again when that changes. No timers, no order to get right.

## What a rule may do

The product's rules hold for a script too: nothing moves, takes the keyboard or covers your work unless you asked.

| A rule may | It may not |
|---|---|
| Offer an action (a tile, a palette row) you press | Move a window by itself; press or type in another app |
| Read open windows: `windows.list`, as [apps do](../taloplex-api.md) | Read window contents, the calendar, tasks or transcripts |

Moving windows as they open ("someone shares: go to the sharing layout") is the obvious next wish. It breaks "nothing rearranges itself",
so it is not in the first slices: see question 2.

## How it runs

**Commands: bun, started once to read the file and once for each press, then gone** (2026-12-29). About 20 ms each, warm: nothing to
keep alive, restart or stop at rest. So the file's top level only registers: it runs again at each press, and keeps nothing between them.
`host.ts` runs the file and says what it registered in `said.json` beside it; over 5 s (a command: 60 s), or when ottospace quits, it is
killed with all it started. A press gives it the command's title.

**Rules, if they come, may need the child below**: a click cannot wait for a cold start, and `when()` hears of changes. Measure first.

A child process, bun, talking JSON lines over its own stdin and stdout:

- *A child*: a loop or a crash in your file cannot stall or take down ottospace. It is killed when a reply is over 1 s late, and the click
  goes on as if there were no rule.
- *bun*: runs TypeScript as it is, no build step. Bryan chose it, bundled, on 2026-11-11. Measured here (1.3.10): 20 ms to start and answer
  once warm, 28 MB resident, no CPU at rest. The bundled one (1.4.5) is 89 MB.
- *Its own pipes, not the control socket* (a change from scripting.md): any program of yours can connect to the socket, and there is no way
  to tell it from your file. A pipe has one end, so what arrives on it is your file's. It also sees titles, which the socket withholds.

For rules, a new `Origin::Script` in the core, refused everything but the table above. The core asks and holds the answers (`Effect::ScriptAsk`,
`Action::ScriptSaid`); the shell owns the process. A late or stale answer is dropped by its number.

**Facts.** ottospace already reads the desktop's windows on a timer, and tells the core only when they changed. The same change is sent to
the script: no new polling. A rule can lag by one read (2 s); a click reads afresh.

**Types.** ottospace puts `taloplex.ts` itself in `~/.ottospace/node_modules/taloplex`, where an editor looks for what the file imports, and beside it
`api.ts`, the types it shares with apps ([taloplex-api.md](../taloplex-api.md)): no second copy to keep in step, and nothing runs from there. bun does not check types: a type
error shows in the editor, not in ottospace.

## Trust

The file runs as you, with your files and network. Your agents can write to your home folder, so a changed file must not run by itself unless you said so.

As routines do: **a file runs only once you turn it on, and its SHA-256 is recorded**. Changed since, it is let go (its copy is
removed, so the old text put back does not bring it on), a notice says so once, and Turn config.ts On or Off (the palette) asks again. What runs is a private copy of the text turned on (`~/.ottospace/config-on/config.ts`),
never the file as it is now.

**Or reloaded on save**, the user's choice in the same question (Bryan, 2026-12-30: changing the file must be light, so that the person and
their agents can iterate on it). Each save is run once by itself and, if it registers without an error, becomes the text on; one that fails
leaves the version before on. A card names the commands that came or went, with an Undo that puts the file back. The price, said in the question: whoever can
write the file runs code as the user. An agent with a shell gains little by that; one held to editing files, or in a sandbox, gains a way out.
So it is a choice, kept as `config-on/reload`, and ends as config.ts is turned off.

It runs in a folder of its own, so it is one file: `./other` and npm packages are not found;
bun's and Node's own modules work. An import by full path does work, and a change to that file is not noticed: the hash vouches for
`config.ts` alone.

Only the user's ⌘↵ (reload on save) or ⌘⇧↵ (this version only), or their click, turns it on; no client's key, request or agent's.

This guards against a silent change, not against a program already running as you: that one can edit ottospace's own records.

## When it goes wrong

The state's `config_ts` says off, on, changed or failed, and a card why it failed, a command's failure too. The state, which
every client reads, has `config.ts failed` alone: an error may quote the file. A command that worked says nothing. A failed file is not tried again
until it changes or is turned on again. `ottospace config check [file]` runs the file by hand and prints what it registers.

## Slices

Each ships alone, behind a `config_ts` flag. Commands first (Bryan, 2026-12-29): they need no facts about windows, so they prove the
runner and the trust with the least.

1. **`command()` read.** The runner, turning on by hash, `ottospace config check`, the state's `config_ts`. Built.
2. **Commands run.** Palette rows of your own (`Command` is a fixed enum today: a second kind of row), run by the user alone; `shell.cmd`
   (its output, exit code and a timeout; it adds no power, as the file runs as you); types for the editor. **Agents are told**: one line in
   the agents' guide and the dispatcher's prompt, only while the flag is on: "To add a command for the user, edit
   `~/.ottospace/config.ts`, run `ottospace config check`, and ask them to turn it on." The guide is one text for all, so its line
   names the flag; the dispatcher's is there only while it is on. Built.
3. **bun bundled** (Bryan, 2026-12-29: commands that ship need it). `Contents/Helpers/bun`, pinned by version and SHA-256, signed with
   the app. It needs no entitlement under our signing (no hardened runtime): its JIT runs. 1.4.5, not 1.5.0: 89 MB against 139, starts in
   20 ms against 40 to 70, and no published advisory is open on it. Notarizing would need the hardened runtime: check its entitlements then. Built.
4. **Commands that ship: `config.builtins.ts`**, in the app, Toggle Dock the first. Reviewed as the rest of the app, so nobody turns it on.
   Read apart from the user's file, so neither's error stops the other. A command of the user's with the same title wins. Toggle Dock
   keeps the user's Dock settings in `hide_dock`'s own record (`dock.rs`), so either puts back what the other hid. Built.
5. **A command asks**: `windows.list` and `store`, the apps' own calls ([taloplex-api.md](../taloplex-api.md)), by a pipe of bun's own.
   Only while a command the user chose runs: never at the file's top level, which `ottospace config check` runs for a client too. Built.
6. **Keys**: `command(title, run, { key: "cmd-ctrl-y" })`. ⌘⌃ and a letter alone: no such key types text or is an editor's, and few are Taloplex's.
   One that is, or is macOS's (⌘⌃D, ⌘⌃Q), stays so, and the command is kept without it, so an update that takes a key breaks no file. A key of the user's
   wins over a built-in command's. Only while Taloplex has the keyboard: a system-wide key would take it from every app. Built.
7. **Reload on save**, a second answer in the question (Trust, above). In place of a diff in the question: each save would have asked. Built.
8. **What Taloplex already knows, asked** (Bryan, 2026-12-30: so "extensions wouldn't have to dup that"): `runners.list`, each with its models and
   their effort levels, and `skills.list`. Built.
9. **`section(title, { icon, rows })`**: a button in the rail and a tree in the sidebar. The file gives rows; Taloplex draws them, so keys, search and
   theme are its own. **`open.file`** opens one in the viewer. Both built, with `workspace.current`: [section.md](section.md). Its test is **Skills, rebuilt on it** in `config.builtins.ts`, the flag on or off: the Rust section is
   gone. `$skill` keeps the one reader, by `skills.list`.
10. **`open.html`**: a page in an app's own box. Then past conversations' list and a viewer of one, read only. The live conversation stays built in: it
    streams, takes answers and approvals, and must be fast.
11. **`windows.place`**: a command positions windows, as you ran it. With a button in a rail (`rail: { icon }`) it takes the place of `layout()`, which
    is dropped: a click is the ask, so nothing rearranges itself.
12. **`when()`**, and hearing of events (an app in front), only once something needs it that a click cannot do: the file would have to stay running.
13. **`status(title, { every, item })`**: an item in the status bar, read again on a timer. Proposed: [status.md](status.md).
14. **A process that stays**, for what is live, and a project's own `config.ts`, turned on in Repos. Proposed: [live.md](live.md).
15. **`cityLayer(title, { pins | heat | road })`**: a layer of the code city. `pins`, `heat`, `actions` and `forRepo` (one repository's alone) are built, the rest proposed, and with it a repository's own
    `.ottospace/config.ts`: [code-city/layers/plan.md](../code-city/layers/plan.md).
14. **`tags(title, { mark, list, context })`**, who gives the names of `#` and `^`; and Projects as an extension on it, its notes and to-dos out of Rust. Proposed:
    [projects.md](projects.md).

## Other ways

| Way | Why not |
|---|---|
| `settings.ts` in place of `settings.json` | ottospace could no longer write its own settings |
| More JSON (`"if": {"title": …}`) | Fine for one condition; "and", "or" and "not" make it a poor language. |
| JavaScriptCore, which macOS has | No files or network by default, and nothing to bundle: safer. But it runs no TypeScript, so we would ship a compiler step. The best second choice |
| CEF, already in the app | A browser page alive for a few rules, and a build step too |

## Questions for Bryan

1. **Is `layout()` worth building?** No (Bryan, 2026-12-30): a command that positions windows, from a button you click (slice 11), does more.
2. **May a rule move windows without a click?** Recommended: no; it offers, you press. If yes, only per rule (`auto: true`), and never the
   window you are in.
3. **bun or JavaScriptCore?** Recommended: bun, as chosen. JavaScriptCore if you want a config that cannot touch files or the network.
4. **npm packages?** Recommended: no, until something needs one: the hash cannot vouch for them.
