# `config.ts`: rules of your own, in TypeScript

2026-12-28. Proposed, nothing built. Takes over from [scripting.md](../1-initial-brainstorm/scripting.md) (2026-11-11, not agreed) on how a
script runs and what it may do; the action deck's design stays there.

Bryan: "i'd like to avoid 'baking' zoom in and making the configuration customizable"; "i'm wondering if our settings should actually
support typescript or js ?"

## The answer

Two files:

| File | Holds | Written by |
|---|---|---|
| `~/.ottospace/settings.json` | Values: fonts, flags, pinned apps, saved layouts | You and ottospace |
| `~/.ottospace/config.ts` (optional) | Rules: when this, then that | You alone |

`settings.json` stays JSON because ottospace writes it (Save layout, a pin, a flag), and it cannot safely rewrite code. No value is set in
both. With no `config.ts` nothing runs, and everything works.

An app is known in one place: your file. ottospace gives windows, layouts and actions; "in a Zoom meeting" is a function you write or copy.

## What it looks like

```ts
import { layout, when, windows } from "ottospace";

const zoom = "us.zoom.xos";
const meeting = () => windows(zoom).some((w) => w.id === "zm.meeting.window.main");
const chat = () => windows(zoom).some((w) => w.title === "Zoom Workplace");

// Which saved layout a click on Zoom's icon uses.
layout(zoom, () => (chat() ? "with chat" : "no chat"));

// Later: something offered only while it is true.
when(meeting, { action: { title: "Spin", icon: "dice", open: "https://example.com/wheel" } });
```

Rules are functions of what is open now, called again when that changes. No timers, no order to get right.

## What a rule may do

The product's rules hold for a script too: nothing moves, takes the keyboard or covers your work unless you asked.

| A rule may | It may not |
|---|---|
| Choose which saved layout your click uses | Move a window by itself |
| Offer an action (a tile, a palette row) you press | Press or type in another app |
| Read open windows: app, id, title, kind, place | Read window contents, the calendar, tasks or transcripts |

Moving windows as they open ("someone shares: go to the sharing layout") is the obvious next wish. It breaks "nothing rearranges itself",
so it is not in the first slices: see question 2.

## How it runs

**A child process, bun, talking JSON lines over its own stdin and stdout.**

- *A child*: a loop or a crash in your file cannot stall or take down ottospace. It is killed when a reply is over 1 s late, and the click
  goes on as if there were no rule.
- *bun*: runs TypeScript as it is, no build step. Bryan chose it, bundled, on 2026-11-11. Measured here (1.3.10): 20 ms to start and answer
  once warm, 28 MB resident, no CPU at rest. The binary is 58 MB; the app is 456 MB today.
- *Its own pipes, not the control socket* (a change from scripting.md): any program of yours can connect to the socket, and there is no way
  to tell it from your file. A pipe has one end, so what arrives on it is your file's. It also sees titles, which the socket withholds.

A new `Origin::Script` in the core, refused everything but the table above. The core asks and holds the answers (`Effect::ScriptAsk`,
`Action::ScriptSaid`); the shell owns the process. A late or stale answer is dropped by its number.

**Facts.** ottospace already reads the desktop's windows on a timer, and tells the core only when they changed. The same change is sent to
the script: no new polling. A rule can lag by one read (2 s); a click reads afresh.

**Types.** `ottospace` writes `~/.ottospace/ottospace.d.ts`, so an editor completes and checks the file. bun does not check types: a type
error shows in the editor, not in ottospace.

## Trust

The file runs as you, with your files and network. Your agents can write to your home folder, so a changed file must not run by itself.

As routines do: **a file runs only once you turn it on, and its SHA-256 is recorded**. Changed since, it stops, a notice says so once, and
the row offers the diff and Turn on. The hash covers what the file imports from its folder; an import from anywhere else is refused in
slice 1 (no npm packages).

This guards against a silent change, not against a program already running as you: that one can edit ottospace's own records.

## When it goes wrong

One place, a row in Settings: off, on, changed, or failed with the first line of the error and its line number. One notice per failure, not
one per event. Three failures in a minute: stopped until you turn it on again. `ottospace config check` runs the file against the windows
open now and prints what each rule says.

## Slices

Each ships alone, behind a `config_ts` flag.

1. **Names for saved layouts.** Save asks for none; the panel's title is a field. In `settings.json`, a layout gains `name`. Of use with no
   script: the panel says which layout a click uses. → core tests; the panel's e2e.
2. **`layout()`.** The runner, `Origin::Script`, turning on by hash, the Settings row, `config check`. bun from `PATH`, so nothing is bundled
   until it has proved worth it. → e2e with a made-up file: the rule picks; a loop, a crash, a changed file and no bun each leave the click
   working as today.
3. **bun bundled.** Pinned by version and SHA-256, signed with the app. → an install with no bun on `PATH` runs the file. First to check:
   whether it needs the `allow-jit` entitlement under our signing.
4. **`when()` with actions.** Tiles and palette rows that come and go, then the action deck.

Stop after 2 if the nearest saved layout, which needs no script, already picks right every time.

## Other ways

| Way | Why not |
|---|---|
| `settings.ts` in place of `settings.json` | ottospace could no longer write its own settings |
| More JSON (`"if": {"title": …}`) | Fine for one condition; "and", "or" and "not" make it a poor language. It is the fallback if slice 2 does not earn its keep |
| JavaScriptCore, which macOS has | No files or network by default, and nothing to bundle: safer. But it runs no TypeScript, so we would ship a compiler step. The best second choice |
| CEF, already in the app | A browser page alive for a few rules, and a build step too |

## Questions for Bryan

1. **Is slice 2 worth building now?** Saved layouts already pick by the windows open. Recommended: build slice 1, use it for a week of
   meetings, then decide.
2. **May a rule move windows without a click?** Recommended: no; it offers, you press. If yes, only per rule (`auto: true`), and never the
   window you are in.
3. **bun or JavaScriptCore?** Recommended: bun, as chosen. JavaScriptCore if you want a config that cannot touch files or the network.
4. **npm packages?** Recommended: no, until something needs one: the hash cannot vouch for them.
