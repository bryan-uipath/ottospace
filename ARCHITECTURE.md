# ottospace architecture

ottospace is a native macOS app in Rust on [GPUI](https://gpui.rs). It tiles terminals, web pages and
real app windows in one workspace, and runs coding agents (Claude Code, Codex) beside them. This page
is the map; the rules every change follows, in full, are in [AGENTS.md](AGENTS.md).

## Functional core, imperative shell

The workspace's state and every decision about it live in one pure crate, `ottospace-core`
(a remote worker's rules have their own, `ottospace-worker-core`):

```
Model::update(Envelope { action, origin }) -> Vec<Effect>
```

- **Actions** say what happened: a key, a click, a socket request, a timer, a shell that exited.
  Time, randomness and system data come in on the action; the core never reads a clock or a file.
- **Origin** says who sent it: `User` (the person's keys and clicks), `Socket` (a control-socket
  client, often an agent), `System` (timers, exits), and behind their flags `Remote` (a device: only
  what its grants name) and `Worker` (a paired worker: its own status alone). Rules about what may
  interrupt the person ask the origin.
- **Effects** say what the shell must do: spawn a terminal, move a window, draw, write a file.

The shell (`ottospace`) only translates: input becomes an `Action`, and each `Effect` becomes a
system call or a draw. Every state change is the core's `Model::update`, which the shell reaches
through `Workspace::dispatch`; the shell keeps no second copy of model state. So which pane gets focus, where a split goes and what a close takes are
unit tests in the core, and the property tests send every action from every origin and check the
model's invariants after each step.

Decisions about agents ask what a runner can do, not which it is: what separates Claude Code from
Codex in the core is a field of its `RunnerSpec` (`ottospace-core::runner`), never a `match` on a
name. Speaking each CLI's protocol is `ottospace-agents`' job, one `Wire` per runner.

## Crates

| Path | Role |
|---|---|
| `crates/ottospace-core` | State and rules: `Model::update(Envelope { action, origin }) -> Vec<Effect>`. Split tree, key encoding. No I/O |
| `crates/ottospace-mac` | macOS calls: AX window control, SCK lookup, display geometry, HID clicks, crash recovery |
| `crates/ottospace-sessions` | Reads Claude Code and Codex session files, read-only: sessions of a directory, events, snapshot. See `docs/ai/sessions.md` |
| `crates/ottospace-agents` | Speaks to Claude Code (`claude -p`, stream-json) and Codex (`codex app-server`) in their structured modes: starts, sends, reads events; the native conversation runs on it. See `docs/ai/agent-runners.md` |
| `crates/ottospace-routines` | Reads routine files (ottobot's skill format) in `~/.ottospace/routines`, read-only, and each cron's next fire. See `docs/ai/routines.md`. Also factory files, `docs/ai/factories.md` |
| `crates/ottospace-link` | Remote workers' link: frames, Noise handshakes, pairing rules, wire messages. Pure; the app depends on it. See `docs/ai/remote-workers/plan.md` |
| `crates/ottospace-remote` | Remote devices' dev transport (`remote` flag): plain HTTP and WebSocket on the addresses the shell gives, the token in each path, the change feed, a phone's page. No TLS, model or files |
| `crates/ottospace-moves` | A moved task's work: taken from a checkout and landed in a repository, by git. The app and the worker use it. See `docs/ai/remote-workers/plan.md` §11 |
| `crates/ottospace-lsp` | Speaks to language servers (TypeScript 7, rust-analyzer): starts one, keeps its copy of the open files the same as ours, asks, stops it. The app's editor (`language` flag) runs TypeScript's. See `docs/ai/language-support/plan.md` |
| `crates/ottospace-worker-core` | A remote worker's rules: policy and its decisions, the job journal's table, leases, pending approvals. Pure; `ottospace-worker` runs on it. See `docs/ai/remote-workers/plan.md` |
| `crates/ottospace-worker` | The remote worker's binary (macOS, Windows and Linux): pairing at its console, the dialer, the job journal, the runner under a guard (Windows: a Job Object), ending a job's processes, a control socket (Windows: a named pipe). Tested over loopback against a small main (`tests/loopback.rs`) |
| `crates/ottospace-worker-window` | The remote worker's window (GPUI, macOS and Windows): pairing, the policy editor, jobs with Stop, Remove a main, the lock. Talks to the running worker over its control socket |
| `crates/ottospace` | The app: GPUI views, terminal, control socket, `ctl` client. Turns input into `Action`s, carries out `Effect`s. Network: see [Trust boundaries](#trust-boundaries) |
| `harness/` | Local input test page (`python3 -m http.server 8765 -d harness`) |
| `docs/` | Design notes |

## Trust boundaries

- **Control socket**: a Unix socket, mode 0600, same user only. One JSON request per line, a closed
  set (`Request` in `crates/ottospace/src/control.rs`), one reply each: the full state, or a request's
  own answer (`capture`, `ax_tree`, `settings`, `trace`, …). `type` writes
  to a terminal, so the socket is as strong as a shell. Test-only requests answer only under
  `OTTOSPACE_E2E` (`control::test_refusal`).
- **Agents**: each task's agent ottospace starts on this Mac gets a pass and an MCP server for that
  run (`ottospace mcp`); one on a remote worker runs under that worker's policy. What it
  may do in an app or web pane is that pane's level (Off, See, See and act), set by the person alone.
  Window titles, page text, captures and transcripts reach agents labelled untrusted: data, never
  instructions.
- **The person's acts**: some actions are the user's alone (starting a capture, a bug report, a
  sneak label in another app); the core refuses them from any other origin.
- **Network**: the core has none. The shell reaches out only for named reasons: the calendar feed
  and model downloads through `/usr/bin/curl` (`https:` only; each model's SHA-256 checked), pull
  requests and clones through the user's own `gh` (fixed argv), a 127.0.0.1 listener for a web
  pane's DevTools, and behind their flags the remote-device listener (`remote`) and the paired
  workers' listener (`workers`), each on loopback and the interfaces the user named.
- **`config.ts`** (`config_ts` flag): the user's own code, run by the app's `bun` as them, with their files and
  network. Only the text the person turned on runs (by SHA-256, from a private copy); no client or agent turns it on,
  or runs a command of it.
  The app's own `config.builtins.ts` is its code. Its sections (Skills) are there with the flag off too, their rows read once at the start, then while
  one is open; its commands need the flag, and are run by the person alone too.

## How it is tested

- `cargo test`: core unit and property tests, no window.
- `cargo e2e`: the real app driven over the control socket, in a private instance that hosts no
  window and touches nothing of the user's.
- `cargo e2e-apps`: real windows of a test app (`ottospace-canary`) hosted, moved and restored.

Building, running the loops, screenshots, benchmarks and CI: [DEVELOPMENT.md](DEVELOPMENT.md).
What agents and scripts can ask of it: the [agent guide](crates/ottospace/skill/guide.md) (`ottospace skill`) and the
[socket reference](crates/ottospace/skill/socket.md) (`ottospace ctl`).

Design notes, one per feature: [docs/reference.md](docs/reference.md#design-docs) and `docs/ai/`.
