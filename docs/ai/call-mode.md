# Call mode

The owner (2026-12-28): "when i'm in a zoom call - sometimes running tasks will be taking 100% cpu
which will impact my audio and video"; "a 'call mode' that can be manually or auto toggled".

## What it does

While on, every process under an agent (`claude`, `codex`; its builds, tests, MCP servers) is put in
macOS's background (`setpriority(PRIO_DARWIN_PROCESS, pid, PRIO_DARWIN_BG)`, as `taskpolicy -b -p`):
efficiency cores, throttled disk. What such a process starts follows it, so `cargo`'s `rustc`s need
no wrapper. Off, each is put back. Never slowed: the agent itself, what the user runs in a terminal. An agent that an agent starts
(`codex exec` from Claude Code) is its command: slowed.

The phone in the status bar says it, and picks Off, Auto (default: another app uses a microphone, as
`meeting::call` says) or On (not kept over a restart).

## Why this and not

Measured on the owner's Mac (10 performance and 4 efficiency cores, its usual load), six made-up
30 fps loads beside 28 spinning processes; frames later than 33 ms:

| The 28 | Late frames, each run | Their own work |
|---|---|---|
| as they are | 2.4%, 0.2%, 16.2%, 24.6%, 11.9% | 21,000 |
| in the background | 0%, 0%, 0%, 0%, 4.6% | 1,100 to 1,700 |
| throughput and latency tier 5 (`taskpolicy -t 5 -l 5`) | 0.4%, 22.7% | 19,000 to 27,500 |

- **`nice`**: only root can undo it.
- **Fewer tasks at once**: one build alone takes every core, and a paused agent loses its turn's stream.
- **`rustc` alone**: `duped`, tests and `node` load the Mac as much.

Outside a call, and pushing one task over it: `full-speed.md`.

## Limits

- Slowed work is many times slower: a test with a tight timeout may fail in a call.
- Swept every 2 seconds: a command's first 2 seconds run at full speed; a call's start and end take up to 4.
- A process under an agent that the user put in the background by hand (`taskpolicy -b -p`) comes back with
  the rest; one started with `taskpolicy -b` stays.
- Any app using a microphone counts as a call (a recorder too); ottospace's own dictation does not.
- The tests of this skip when an agent runs them in a call: all they start is slowed.
- A daemon that left its agent's tree before a sweep, or ottospace quitting in a call, stays slowed until it ends.
