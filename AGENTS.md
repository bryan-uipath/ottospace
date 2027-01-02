# ottospace

macOS agent multiplexer: terminals and real app windows tiled in one workspace. Rust + GPUI.

## Architecture: functional core, imperative shell

| Crate | Role | May use |
|---|---|---|
| `ottospace-core` | State and rules. `Model::update(Envelope { action, origin }) -> Vec<Effect>` | std, serde, unicode-segmentation. No I/O, UI, clock, threads |
| `ottospace-mac` | macOS calls: AX, ScreenCaptureKit, displays, input; Parakeet's recogniser | system APIs; FluidAudio (Swift, pinned by `Package.resolved`), its local loader only: never its downloader |
| `ottospace-sessions` | Reads Claude Code and Codex session files: sessions of a directory, events, snapshot. A `SessionReader` per `RunnerId` | std, serde, read-only files, `ottospace-core` (pure: for `runner::RunnerId`, `activity::Station`, `sessions::WaitsFor`), windows-sys on Windows (a file's identity). No network, clock, writes |
| `ottospace-agents` | Speaks to agent CLIs in their structured modes: starts, sends, reads events. A `Wire` per `RunnerId` | std, serde_json, the two crates above, libc (unix) or windows-sys (Windows: a Job Object); spawns child processes. No network of its own, clock decisions, or reading other apps |
| `ottospace-routines` | Reads routine files (ottobot's skill format) and their cron triggers: the fires either side of a time it is given, and each file's hash. Reads skills (`skills`): each runner's `SKILL.md` folders and installed plugins'. Reads saved agents (`agents`): each `~/.ottospace/agents/<name>.md`'s runner, model and instructions. Reads the user's apps (`applets`): each `~/.ottospace/apps/<id>`'s `app.json`, and a checkout's own in `.ottospace/apps`. Reads factory files (`factories`): each `.yml` of `~/.ottospace/factories` and of a repository's `.ottospace/factories`, with what is wrong with it | std, serde, serde_json, serde_norway, croner, jiff, libc on unix (to open a file plain), sha2 (the hash arming records), read-only files, `ottospace-core` (pure: for `routines::Routine`). No network, writes, child processes; the clock only as the caller passes it, the time zone the system's |
| `ottospace-remote` | Remote devices' dev transport (`remote` flag): plain HTTP/1.1 and WebSocket on the addresses the shell gives, its routes (the token in the path), the change feed, a phone's page (static, built in), and a CLI client. Every request is a `Call` the shell answers from the model | std (TCP, threads), serde_json. No TLS, async runtime, model or files |
| `ottospace-link` | Remote workers' link (`docs/ai/remote-workers/plan.md`): frames and their limits, the Noise handshakes (`XXpsk3` to pair, `IK` after), the pairing rules and code, the wire messages. Not wired into the app yet | std, serde, serde_json, snow (no getrandom). No sockets, clock or randomness of its own: the time and every random byte are passed in |
| `ottospace-moves` | A moved task's work (`docs/ai/remote-workers/plan.md` §11), the same git on both sides: a checkout taken as one commit and a pack of what the other side lacks, read only (`take`; also evidence's tree), and landed as a branch and worktree of its own (`land`). The user's checkout is read by their own git, their filters kept; an ended job's by a repository of ours over its files (`give`): nothing its config, index or hooks say counts | std, base64, `ottospace-core` and `ottospace-link` (pure), libc (unix) or windows-sys (Windows: the disk's free space); spawns `git`, a fixed argv. No network of its own (a partial clone of the user's may fetch), no app or worker state |
| `ottospace-lsp` | Speaks to language servers over stdio (`docs/ai/language-support/plan.md`): the protocol (`client`, pure), the process (`server`), and those it knows how to start (`known`: TypeScript 7, rust-analyzer). The app runs TypeScript's for its hover, definitions and completion (`language` flag, `language.rs`), only in a repository the user turned on | std, serde_json, `ottospace-agents` (its `driver::launch` and `Untrusted`); spawns the server the caller names. No network of its own, clock decisions, or file reads |
| `ottospace-worker-core` | A remote worker's rules (`docs/ai/remote-workers/plan.md` §1, §5): its policy and `Policy::decide` (origins `Local`, `Main(key)`; every policy change from a main refused), the job table its journal replays, leases, pending approvals, its control socket's messages (`control`: what its window asks and is shown). `ottospace-worker` runs on it | std, serde, `ottospace-link` (pure: its `Key`, `JobId`, `Ticket`), `ottospace-core` (pure: `paths::inside`, shared with Codex's reader). No I/O, clock or randomness of its own: the time is passed in |
| `ottospace-worker` | The remote worker (bin, macOS, Windows and Linux): pairs at its own console, dials paired mains with `IK` (it opens no port), journals and runs their jobs through `ottospace-agents`' `Driver` under a guard (`guard.rs`; Windows: the driver's Job Object), ends a job's every process it can find (`tree.rs`; on Linux the guard is the job's subreaper), a control socket in its home for `status`, `stop`, `forget`, `policy` (Windows: a named pipe, `pipe.rs`; `client.rs`, shared with the window); `join` and `carry` (`join.rs`), a main's over SSH as its user: the pin with no code, the user's repositories shared, the forward's port; `clone` (`clone.rs`), a repository its user named there, by that machine's `gh` or `git` (a fixed argv, no hook), then shared; `access ask|auto|full [<runner>]` (`join.rs`: what a runner does unasked); a moved task's work (`moves.rs`: a git pack over the link, `ottospace-moves`', into a branch and worktree of its own in the shared folder, no hook or filter run); `variables` (`variables.rs`): what its user gives every job in its environment, sealed as its key is, never in a message, log or argument; `start-at-login` (a LaunchAgent in `~/Library/LaunchAgents`; Linux: a systemd user unit; Windows: an `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value; a test run's in its home); the screen's lock (`screen.rs`, `CGSessionCopyCurrentDictionary`; Windows `screen_windows.rs`; Linux: always locked, `screen_linux.rs`). Its rules are `ottospace-worker-core`'s | std (TCP to the mains it paired with, a Unix socket in its 0700 home), serde, serde_json, libc, core-foundation (the lock), security-framework (its key in the login Keychain; files only in a test run: `OTTOSPACE_E2E` and its own `OTTOSPACE_HOME`); on Linux its key sealed by `systemd-creds --user` (spawned, a fixed argv, the key by pipes; systemd 256 or later); on Windows windows-sys (its key sealed by DPAPI, user scope, or the machine's where SSH signed in with a key; its home `%LOCALAPPDATA%\ottospace\worker` under a protected DACL; the pipe, this user only, no remote clients), the link, `ottospace-moves`, worker-core, `ottospace-agents`, `ottospace-core`. Spawns the runner CLIs, each with a config folder of its own: signed in there on its own (`login`), else given the user's stored access token alone in a file there (`signin.rs`; read on macOS through a fixed `/usr/bin/security` argv, on Windows and Linux from `.credentials.json` in the user's Claude folder; a test run only `OTTOSPACE_SIGN_IN`'s made-up store), never in a job's environment; no listener, no other network |
| `ottospace-worker-window` | The remote worker's window on its own screen (bin, macOS and Windows; elsewhere it says so and exits): pairing (the code, the six digits, Allow or Reject, what it allows), the policy editor (the local user is the only one who changes policy; each agent's level, Ask first, Auto or Full access; the pairing screen's box for the main approving commands), start at login (a box, checked on first run), jobs with Stop and Stop all, Remove a main, the lock. Holds nothing: it asks the running worker over its control socket (the worker's `client.rs`, compiled in) | gpui (the workspace's fork), worker-core (its `control` and `policy` types), `ottospace-core` (pure: the runners and their levels), `ottospace-link` (the code's `WINDOW_MS`), serde_json. Spawns `ottospace-worker pair`, `run`, `policy` and `start-at-login`; no network, no files beyond the worker's control socket, `worker.log`, the last Mac address (`worker-window-last-mac`) and a policy file it hands `policy` and removes |
| `ottospace` | Shell: GPUI views, control socket. Turns input into `Action`s, carries out `Effect`s | everything; the network only to read the calendar feed (`calendar_ics`), through `/usr/bin/curl`, `https:` only, and what an app's page asks of a host the user allowed it (`applets/network.rs`), through it too, no redirect followed and no address of this Mac's network, or GitHub's API as the user, through their `gh`, a fixed argv, the request on stdin, and the open and closed pull requests of listed GitHub repositories (their files and authors too while a repository's own city is on show), and the review threads and description of one whose diff or review list is open (`pr_threads`), through the user's `gh` (`repos_prs`; `prs.rs`; where those on show are now, every 20 seconds, `prs_watch.rs`), read-only, a fixed argv; and, started only by the user, posting the review they wrote on a pull request's diff and resolving or reopening a thread of it (`pr_post`; `review_post.rs`), through the user's `gh`, a fixed argv, the request on stdin, never an agent's or a client's act; and, for a factory the user turned on (the `factories` flag), reading the pull requests at its gate and, on the user's Land or its file's `release: auto`, making the user's own ready and labelling it `ready-to-land`, or taking both back (`factory_land.rs`), the same way, never merging; and, started only by the user, fetching a stack's commits that are not on this Mac (`stack_fetch.rs`), through their `git`, a fixed argv, into `refs/ottospace/stack/` alone, never `origin/*`, or moving a checkout behind its own pull request forward to it (Update: `git merge --ff-only`, `origin/<branch>` with it, only where nothing of the user's could be lost; `docs/ai/review/stacks.md`); and, started only by the user, listing the user's repositories and cloning one the user chose, through the user's `gh` (`clone.rs`), each a fixed argv; and, started only by the user (a transcript's or dictation's start), downloading a Whisper model of a fixed list, or Parakeet's pinned files, from Hugging Face, through `/usr/bin/curl`, `https:` only, each SHA-256 checked (`model_files.rs`; Whisper's with the `whisper` flag); and a listener on 127.0.0.1 only, for a web pane's DevTools the user opened, one secret path each (`devtools_bridge.rs`); and another there, for a machine's desktop the user opened, its secret path too, to that machine alone over its provider's SSH (`workers/desktop.rs`); and, started only by the user (the `workers` flag), listing a machine provider's machines, making or deleting one, and setting one up as a worker, through the commands the user's own settings name (`workers.providers`), then keeping that worker's SSH forward up (`workers/hosts.rs`), each an argv run by no shell; and, with the `remote` flag on, `ottospace-remote`'s listener on 127.0.0.1 and the interfaces the user named, the token in each path (`remote.rs`) |

Rules:

- **A runner is its spec.** What differs between Claude Code and Codex is a field of its
  `RunnerSpec` (`ottospace-core::runner`), asked by capability; never a `match` on its name.
- **Decisions go in the core.** If code chooses what happens next (which pane gets focus, where a
  split goes, what closes), it belongs in `ottospace-core` with a unit test.
- **The shell only translates.** Input → `Action`; `Effect` → system call or draw. All state
  changes go through `Workspace::dispatch`. No second copy of model state in the shell.
- **New behaviour starts as a core test.** Add the `Action`/`Effect`, test it, then wire the shell.
- **Core stays pure.** If the core needs time, randomness or system data, pass it in the `Action`.
- **A new animation plays on the shared clock** (`motion::Clock` in the shell, its name in
  `ottospace_core::motion::Anim`): no frames at rest, over at once under Reduce Motion, its start, end,
  restart and cut in the bug report's brief. A unit test counts who asks for frames otherwise; the
  count only goes down. See `docs/ai/motion.md`.
- **The Keychain only through `keychain::call`**, off the main thread, which logs it.
- **No machine provider's name or commands in the code**: they are the user's settings.
- **Every action says who sent it.** `Workspace::dispatch(action, origin, ..)`: `Origin::User` (the
  person's keys, clicks and menu items: pass `self.input`), `Socket` (a control-socket request, also
  a key or click it injects) or `System` (timers, a shell that exited, lists read again). A rule
  about what may interrupt the user asks the origin, not the action.

## Principles

Goals, which the rules below serve:

- **A command center for your agents.** You are the captain: ottospace makes it easy to see what
  the agents are doing and to digest the decisions that are yours.
- **Flow and joy.** The loop is now delegate, wait, decide, verify: ottospace gives quick wins,
  shows progress, and makes the right things satisfying to do. Small wins keep the person in flow,
  almost as a video game does: a dopamine hit each time an outcome of theirs lands, a moment of
  delight now and then in how the app looks and moves.
- **An environment fitted to its person.** A native core gives the primitives (agents, tasks, routines, panes, windows,
  the bar) and guards trust, speed and drawing. The aim: the logic around them is code the person and their agents
  can read, change and see take effect without a compile, until ottospace fits them alone. Today that is commands and
  sections (`config.ts`); the rest is still Rust. Steps: `docs/ai/config-ts/foundation.md`.

Design rules for every feature. Each change answers to all seven.

### Human attention

> Human attention is the scarcest resource. ottospace interrupts only for what needs the person,
> brings the context with the question, batches the rest, and never makes the person hunt for
> what's next.

- A new interruption (notice, notification, badge, sound, focus change) says why it needs the
  person now. If it can wait, it does not interrupt.
- A question to the person carries its context and a recommendation: the answer must not need a
  hunt through the task.
- What can wait is batched: one digest, one queue, never one ping each.
- The person never searches for what needs them: one key and one place say what's next (⌘J,
  the status bar's `needs you`). A new kind of waiting joins them, never a place of its own.

### Out of the way (wording proposed)

> ottospace stays out of your way. Nothing moves, covers what you are working in, or takes the
> keyboard unless you asked for it; every mode has an obvious way out; and nothing decorative ever
> makes the fast path slower.

- Layout never shifts for a message: the notice bar moved every pane, so notices become a toast
  over them (#299, open).
- Nothing rearranges itself: a new app window never splits a pane by itself; its pane offers it
  (#266).
- Explicit over magical: the person says where a window goes (slots: only the user makes, fills
  or clears one; putting a window in a pane is the user's act, and that pane stays, a slot, when
  the window closes, `docs/ai/slots.md`).
- Animation never delays input: the next thing is usable while it plays (Done's seal
  plays over a model that has already moved on, #278); under Reduce Motion it is at once.
- A test run or an agent never takes the person's keyboard or front window (see Tests).

### Joy follows the user (wording proposed)

> Delight attaches only to something you just did or asked to see. It never interrupts, never
> delays the next key, and never decorates the fast path.

- What ottospace presents is a pleasure to take in: never a wall of text with decisions buried
  in it. Each decision is one clear thing to act on, and acting on it leaves the person feeling
  in control, in command, and that things are getting done.
- A reward marks an outcome (a decision made, a stack landed, main green), never activity.
- It plays over a model that has already moved on; under Reduce Motion it is at once.
- Nothing celebrates by itself: no animation, sound or badge arrives uninvited.
- No points, badges or daily streaks: they reward being busy.

Design note, hits and delights apart, how to add one and which are next: `docs/ai/small-wins/plan.md`.

### Wherever the conversation happens (wording proposed)

> No matter where the conversation happens, ottospace can help.

- A conversation started anywhere (a `claude` or `codex` in a terminal of the person's own) gets
  the same help as one started in ottospace: its transcript, its place in the city, its
  decisions, its turn in needs-you. Read-only where it must be, and saying so.
- Correct detection, live updates and counts come before any switching feature.
- One writer at a time: the switch between a terminal and ottospace is offered only when the
  other side is idle or ended; ottospace never kills or signals the person's process.

Design note: `docs/ai/sessions-seamless.md`.

### One comment experience (wording proposed)

> There is one way to comment in ottospace: point at anything, say it, send it. What you point at
> decides where your words go; you never choose between comment buttons.

- One comment mode (`model/comment.rs`), started by the top bar's Comment: the same pointer, outline,
  ↑ ↓, drag and Esc over any window, a file, a terminal or an app of yours.
- What is pointed at picks who hears it: an app's builder for an app of yours, else a new task. A 💬
  inside something being written (a message, the new-task box, Design's line) starts the same mode,
  its take added there.
- A new thing to comment on joins the mode: it gives its parts and where its words go
  (`comment::own_tree`, `Model::comment_take`). Never a picker, or a second comment button, of its own.
- Who hears it is told what it is: the file, the part and how to change it, not a picture alone.

Design note: `docs/ai/comment-anywhere.md`.

### Consistent UX (wording proposed)

> Two things that do the same job look, read and work the same.

- Before new UX, find the nearest one there is and reuse its component, words, keys and order. The rules, and
  which to start from: `docs/ai/ui.md`.
- A difference that should be the rule changes `docs/ai/ui.md` in the same pull request.

### Scaffolding, not features (wording proposed)

> ottospace is scaffolding: features are built on it, not into it, so the person and their agents shape the
> environment themselves.

- Before a feature goes in Rust, try what is there: a command in `config.ts` (behind `config_ts`), an app, a
  routine, a skill, a saved agent. e.g. Toggle Dock is a command in `config.builtins.ts`, not a `Command`.
- If one almost can, add the piece it lacks (a call, an event, a place to show), shaped for the use at hand and a second
  you can name, then build the feature on it.
- Rust is for what these cannot do or must not: trust, drawing and typing speed, system APIs. A pull request
  that builds a feature in says why.
- **Ours is made as theirs is.** What comes with ottospace uses the same calls, in `config.builtins.ts`, so it can be read,
  copied and replaced without a compile. A feature already in Rust moves there only when asked, in its own pull request,
  shown side by side, once it is as good.
- **What can be tried in the ottospace that runs needs no restart.** Of two ways to build a thing, take the one that can be
  called, changed and looked at live: a call of `taloplex`, a `config.ts` command, a `ctl` request. A new capability is given
  as a call (`docs/ai/taloplex-api.md` has its row) to those who may make it, every refusal by origin kept: what only the user
  may do stays theirs, and a test of it uses a test run's request. One that cannot be a call says why in the pull request.
- A call is a read, an offer or an act. A read tells no more than its caller may know; an offer waits for the person; an act
  runs only in what the person pressed. Code that runs by itself shows or offers.
- What everyone should have lands in the repository: the missing piece, or a command in `config.builtins.ts`
  (`crates/ottospace/assets/config-ts/`). One that changes the Mac or keeps something of the person's has a unit test with
  stand-ins, its steps made to fail (`dock.rs`). The person's own `~/.ottospace` files change only when they ask.
- **One API, `taloplex`, for apps and `config.ts`.** A call both have is the same in both: name, arguments, answer,
  errors. Each call has a row in `docs/ai/taloplex-api.md`, which says who may use it and whether it is built.
- A new way to customise is a plain file an agent can write, told of in the guide, with a command that checks
  it (today `config.ts` alone: `ottospace config check`, which runs its top level).
- More to customise is never more trust: the person's own code that runs as them runs in ottospace only once they
  turn it on (`config.ts`: this version, or each save too, as they choose), and is not contained then (`config.builtins.ts`, reviewed here, needs no yes); an app stays in its
  box. No call ottospace gives either acts where a client is refused.

Design notes: `docs/ai/taloplex-api.md`, `docs/ai/config-ts/plan.md`, `docs/ai/apps/`, `docs/ai/language-support/plan.md` (extensions, not built).

When they conflict (wording proposed): ottospace offers and waits. It may show that something
needs you; it never acts on your screen, focus or keyboard to make you look.

Design note: `docs/ai/attention/plan.md`.

## Tests

- **Inner loop:** `cargo test`. Core unit tests. Fast, no window. In a new checkout run `scripts/web-bundle --cef` first: the shell links CEF.
- **Property tests**, part of `cargo test`: seeded random sequences, with what must hold after every
  step. The model's (`crates/ottospace-core/src/model/tests/prop.rs`) sends every `Action` from every
  `Origin`; `layout.rs`, `compose.rs` and `edit.rs` have their own. A new `Action` needs a maker in
  `MAKERS` (a test fails until it has one), and a new rule about the model belongs in `check`. A
  failure prints its seed and the least steps that still fail, as a test: paste it under
  "Regressions" and fix the bug. Running one seed again, the thread count and the long run:
  `DEVELOPMENT.md`.
- **Growth test**, part of `cargo test` (`crates/ottospace-core/tests/growth.rs`): one key and one draw of
  the new-task box, with each of the user's lists (workspaces, tasks, worktrees, skills, tabs) four times as long:
  a cost that grows as its square fails, workspaces and tasks together too. A new list of the user's that a key or every step walks joins `lists`.
- **Outer loop:** `scripts/web-bundle && cargo e2e`. Launches the web bundle's app (one older than the
  build fails the test) and drives it over the control socket
  (`crates/ottospace/tests/e2e.rs`). Use it for anything the core cannot prove: drawing, layout
  bounds, key bindings, socket protocol.
- In an E2E run a reply with the state waits for the frame that draws its request: read bounds
  from it, no poll needed. A failed test writes a folder that explains it (its panic names it),
  and `scripts/e2e-repeat N [filter]` tallies flaky tests. See `docs/ai/e2e-reliability.md`.
- `OTTOSPACE_E2E_WINDOW=1024x674` (read only under `OTTOSPACE_E2E`) sizes a test run's window:
  CI's screen is 1024 wide, so there the default 1400x900 is 1024x674. macOS keeps it no larger
  than the screen.
- `scripts/e2e-for [<base>]` lists the e2e tests a change can affect, each with why: tests it
  changes in `e2e.rs` (and those using a helper it changes), the areas of its paths
  (`scripts/e2e-for.areas`), a smoke set; a change no test reads (docs alone) none, its summary says
  so. A path the table does not know prints the full suite instead. `--run` runs them under nextest
  (the full suite there), `--smoke` the smoke set alone, `--main` what a push to `main` runs (the table's `main:`, smoke and broad sets; with a `<base>`, what the change since can affect too, to about 20 min), `--ci-size` at CI's window. It builds
  first, then takes the machine's one e2e slot (a lock in `~/.cache/ottospace/e2e-for`, every checkout's) for the tests alone. It refuses
  a locked screen, a taken slot, or an e2e run started without it; `--wait` waits instead, in line,
  smallest selection first (over 20 minutes waiting: by arrival). Agents use `--wait`, never a loop
  of their own. It never runs `cargo e2e-apps`. `scripts/test-e2e-for.sh` tests it;
  `scripts/e2e-for --check` fails on a source file the table does not know.
- A pull request merges on the smoke set alone, `scripts/e2e-for --smoke --run --wait --ci-size`
  (five tests; docs alone run none): main's run and the nightly one catch the rest (see "CI"), and
  a red main is fixed before more lands.
- A test leaves nothing in `$TMPDIR`, pass or fail. An e2e test makes its paths with
  `support::temp`, removed when it ends; a unit test holds a guard that removes its folder on
  drop. `a_test_leaves_nothing_in_the_temp_dir` checks it.
- An E2E run reads no `settings.json` and keeps no tasks on disk, unless the test names its own
  folder with `OTTOSPACE_HOME`. Tests must never read or write the user's `~/.ottospace`.
  The event log (`event_log.rs`, `<home>/log`) follows the same rule, and a test run writes none
  of it to the unified log.
- E2E runs set `OTTOSPACE_E2E`, which turns window hosting off. Tests must never move the
  user's real windows.
- A `cargo e2e` run stays out of the user's way: the app is a background app (no Dock icon,
  it does not come to the front or take the keyboard by itself), and its window sits at a free
  corner of the screens with a sliver showing (about 12 points wide, as tall as the title bar).
  The sliver floats above other windows, the user's Curtain too, on every Space and lets clicks through. It is there
  because GPUI does not draw a window that nobody can see, and a test waiting for layout would
  time out. A layout timeout prints the last state. To look at the window, set
  `OTTOSPACE_E2E_SHOW`: it opens in the middle of the screen and takes clicks, still without
  taking the keyboard by itself.
- **App-window loop:** `cargo e2e-apps`. Hosts real windows of `ottospace-canary`, a test app
  built from this package (`src/bin`). `OTTOSPACE_HOST_ONLY=<pid>` limits hosting (and `ottospace rescue`) to that process. A test
  run keeps the record of hosted windows (`hosted.json`) only in a folder it names with
  `OTTOSPACE_HOME`, and starts the guardian only with `OTTOSPACE_GUARD` set.
  `OTTOSPACE_E2E_FINDER` lets a test host a Finder window it opens (CI only: there Finder has no
  windows of anyone's); without it, and while Finder has any window open, the test hosts none.
  The run takes keyboard focus while it lasts. Needs
  Accessibility and Screen Recording for the terminal. Use it for anything that moves, parks,
  adopts or restores a real window.
- Feature flags (`ottospace-core/src/features.rs`) are off in an E2E run, a preview one too, unless its
  `settings.json` turns one on. A test
  of a feature behind one names it: `OTTOSPACE_FEATURES=whisper,remote` (read only under
  `OTTOSPACE_E2E`; it wins over `settings.json`), `SKILLS` in `e2e.rs`. In
  the core's unit tests every flag is on (`Model::default`); a test of one off sends
  `SetFeatures`. A new action names its feature in `Action::feature`.
- What only a test run has is in `docs/test-runs.md`: the `OTTOSPACE_*` switches that stand for the user's things
  (`gh`, `claude`, the clipboard, Chrome, displays, the microphone), and the requests and state fields for tests
  alone. Search it by name before you write or change an e2e test, a `scripts/shot` scenario or a benchmark, and
  add yours there and on `Request` in `control.rs`, never in `skill/guide.md` or `skill/socket.md`: an agent must
  not learn them.
- A test run never uses what is the user's: a switch it does not name gives it none (no `gh`, no `claude`, no
  microphone, no Keychain). A new read of the user's things gets such a switch. A state field added for tests is
  null or absent outside a test run. A test's way to do what only the user may is a request with its arm in
  `control::test_refusal`, or `"as":"user"` on one that has it (`key`, `mouse`, `drag`, `section`, `pinch`).
- A feature is done when both loops cover it. Extend `Request` and the state snapshot when a test
  needs to drive or read something new.

## CI

- A pull request takes no macOS runner by default (an installer change still runs `scripts.yml` on
  one): they are scarce. `.github/workflows/ci.yml`'s
  `check`, on pull requests, `merge_group` and pushes to `main`, on `ubuntu-latest`: `cargo fmt -p
  ottospace -p ottospace-core -p ottospace-sessions -p ottospace-agents -p ottospace-routines -p ottospace-remote -p ottospace-link -p ottospace-moves -p ottospace-lsp -p ottospace-worker-core -p ottospace-worker -p ottospace-worker-window --check`, `cargo clippy --
  -D unused -D unreachable_pub` on the seven pure crates, `ottospace-moves` and `ottospace-lsp`, for Linux (there `ottospace-worker` too) and again with `--target
  aarch64-apple-darwin` (no link, no Apple SDK; there `ottospace-worker` too), and for `x86_64-pc-windows-msvc` (no link; there `ottospace-worker` too, not its window, whose GPUI build needs Windows' tools) (errors and unused code fail, other warnings do not;
  locally unused code only warns; a `pub` the crate root cannot reach: make it `pub(crate)`),
  `cargo machete --with-metadata` (an unused dependency fails), `cargo test` of the pure crates and
  `ottospace-worker` (its loopback tests too), a static link of the worker (`x86_64-unknown-linux-musl`), and the Windows worker the app carries (`scripts/worker-windows`).
- What `check` does not prove: that `ottospace-mac` and the shell compile (their build scripts run
  `swift build` against Apple's frameworks; GPUI's run `cc` and `bindgen` over the SDK), their
  clippy and unit tests, `cargo e2e`, `cargo e2e-apps`. Those run in
  `.github/workflows/macos.yml`, the one macOS workflow for tests, on every push to `main`, nightly and on a pull request
  that asks.
- `macos.yml`: the app the e2e tests run (`.github/actions/web-bundle`), clippy `-D unused` over the workspace and `-D unreachable_pub` on
  `ottospace-mac`, `cargo test --workspace`, the remote worker's tests as their own step (worker-core,
  its unit tests and `tests/loopback.rs`; Linux's run in `check`), `cargo e2e` under cargo-nextest (`.config/nextest.toml`:
  up to three tries, a test that passes on a retry is listed as flaky), then `cargo e2e-apps` (after e2e, never beside it: it takes the keyboard). Each
  suite is a step that does not stop the next; the last step fails the job if any failed, and the
  summary lists each suite's outcome and the failed tests. A full run takes two runners (`part`: 1 has clippy, the unit
  tests and half of `cargo e2e`, 2 the other half and `cargo e2e-apps`), main's set and a pull request's subset one.
- On `main`, `ci.yml` calls it on every push, `cargo e2e` by main's set, the tests that failed every try in the last 30 days (main's or nightly), and those affected since main's last green commit
  (`scripts/e2e-for --main <base> --history <dir>`: about 80 tests, at most 20 min in all; what is left out, and an affected test that flaked lately, runs nightly; what
  belongs in it: `scripts/e2e-for.areas`) (a newer push cancels the older run, so a burst of
  merges tests the newest tip). While it or `check` fails, `main-red` keeps one issue of its own (never one a person opened), "main is red":
  the failed tests and `git log <last green>..HEAD`; it closes when both pass again and opens again at the next red (a re-run of an
  older push leaves it alone) (`issues: write` and
  `actions: read` on that job only). A red main is fixed before more lands.
- `.github/workflows/nightly.yml`, nightly and by hand (`gh workflow run nightly.yml`): `macos.yml` with every e2e test, on two
  runners. A test outside main's set fails here first; not in "main is red".
- On a pull request, `.github/workflows/e2e.yml`, by label: `pr-e2e` runs `macos.yml` with the e2e
  tests `scripts/e2e-for` selects from the diff (all of them when the diff reaches every test), no
  app-window suite; `pr-e2e-apps` adds `cargo e2e-apps`. One job either way. Another label tests
  nothing. Not a required check.
- Unused code is deleted, or its `cfg`/visibility fixed. A library's `pub` item that no crate uses
  is not caught: make `pub(crate)` what only its own crate uses. `#[allow(dead_code)]` only with a one-line
  reason; a machete false positive goes in `[package.metadata.cargo-machete] ignored`, with one.
- `.github/workflows/reliability.yml`, by hand: `cargo e2e` and `cargo e2e-apps` five
  times each, tallied; each `cargo e2e` run a job on its own runner (a VM loses its GPU about 2 h
  in), their folders tallied together; `cargo e2e-apps`' runs on one. macOS runners are scarce: use it to
  repeat one suspect test (`test`). The nightly run lists `cargo e2e`'s flaky tests (main's those of its set); each runs `cargo e2e-apps` once, with no retry. Never on pull requests.
- A change that touches only `docs/`, `site/`, `site-src/`, `.ottospace/`, `README.md`, `AGENTS.md`, `DEVELOPMENT.md`, `ARCHITECTURE.md` or `LICENSE` runs only
  `ci.yml`'s `check`, `duped.yml` and `pr-title.yml` on the pull request (`site-src/city-wasm/`: `site-city.yml` too), and after such a push `main-latest`
  trails `main` by docs commits.
- `check` and `duped` are required on `main`: `ci.yml` and `duped.yml` run on every pull request and on
  `merge_group` (the merge queue, Linux only), never behind a path filter (a skipped workflow blocks the
  merge for good), and no other workflow's job takes their names. A merge group's ref (`gh-readonly-queue/...`) is its
  own concurrency group; it saves no cache. A label-gated workflow (`build-web`, `bench`, `e2e`, `hero`)
  skips its jobs without the label, before a runner is taken; a skipped job is not a failure.
- `.github/workflows/windows.yml`, on pushes to `main` and by hand, on `windows-latest`: `cargo test`
  of the seven pure crates and `ottospace-moves`, those a Windows worker runs (`ottospace-agents`' fakes there:
  `tests/fakes/fake.rs`, a native program), and of the worker (its unit and loopback tests; its
  fake `claude` is `ottospace-worker-fake`) and its window, their clippy (`-D unused`); then the
  window, beside a live worker, launched and pictured (the artifact `worker-window`), and each
  pairing screen from a made-up pairing (`OTTOSPACE_WORKER_WINDOW_PAIRING`, in a test run); then both in
  release, zipped (`ottospace-worker-windows`), which a run on `main` publishes as the
  `worker-windows-latest` prerelease's assets (its `publish` job, the only one with a write token).
  Never on pull requests; not in "main is red" yet.
- `.github/workflows/site-city.yml`, on pull requests and pushes to `main` that change `ottospace-core`,
  `boxes_gpu.rs`, `city_gpu.rs`, `city_text.rs`, `site-src/city-wasm/` or the root `Cargo.toml`, on `ubuntu-latest`: `cargo check` of the
  home page's code city for wasm. A source `build.rs` starts to copy is added to its `paths`. Not a required check.
- `.github/workflows/app-windows.yml`, by hand only: `cargo e2e-apps` once, or one test repeated
  (`repeat`, `test`), on a hosted runner, whose image grants bash Accessibility and Screen Recording.
  Prefer it, or `pr-e2e-apps`, to a local run, which takes the keyboard.
- `.github/workflows/hero.yml`, by hand or on a pull request labelled `pr-hero`: a probe of hero-demo
  recording on a hosted runner (a throwaway VM, nothing of anyone's on its screen): the display's
  modes, a whole-display recording, the code city's frame rate. Its files are an artifact.
- Not in CI: rustfmt on
  `ottospace-mac` (not formatted yet), clippy `-D warnings` (main has warnings).
- `.github/workflows/build-web.yml`, on pushes to `main` and on pull requests that carry the label
  `pr-build-web` (`osi install pr <n>` adds it; without it the jobs are skipped): `scripts/package.sh`
  (the app in release, signed ad hoc; on `main`, signed again after it with the release certificate,
  `scripts/ci-sign`, its secrets the `release-signing` environment's (`main` and `v*` tags only): its
  zip, its DMG, `osi`, `BUILD`, `SHA256SUMS`), the artifact `ottospace-aarch64-apple-darwin-web` (the DMG
  apart, in `-web-dmg`: `osi install pr` downloads the first whole), kept 5 days. On `main` also
  `scripts/test-osi.sh`, and then the only job with a write token replaces the web files of the
  `main-latest` prerelease (`BUILD-web`, `SHA256SUMS-web`) and moves its tag. Not a required check.
  CEF's binaries are cached by the archive's SHA-1 in `scripts/web-bundle`, saved on `main` only.
- `.github/workflows/scripts.yml`, on pull requests that change what `scripts/test-osi.sh` reads
  (`install.sh`, `scripts/osi`, `scripts/test-osi.sh`, `scripts/package.sh`): `scripts/test-osi.sh`;
  and on changes to `scripts/e2e-for`, its table or its test: `scripts/test-e2e-for.sh`.
  A file the test starts to read is added to its `paths`.
- One Rust cache for the macOS dev build: `macos.yml` saves it, on `main` only, red or green
  (`shared-key: e2e`); `e2e.yml`'s run of it, `app-windows.yml`, `bench.yml`, `hero.yml` and
  `reliability.yml` restore it and save none (`save-if: false`). A job that builds the same
  dependencies joins it; one that saves from a pull request does not. Linux's `check` keeps its own.
- `.github/workflows/bench.yml`, on pull requests that carry the label `pr-bench` and change `crates/**`, `Cargo.lock`, `scripts/bench`,
  `scripts/shot`, the fixtures it copies or `bench.yml`: `scripts/bench --compare` against the base branch's tip, the pull request merged into it after (dev build, both sides on one
  runner), the table in the job summary, the JSON as an artifact. Red past the thresholds in
  `scripts/bench`; not a required check: whoever merges a red run says in the pull request whether
  the regression is real and accepted. Nightly and by hand on `main`: the JSON alone, for trends.
  With the label `pr-bench-large` as well, it also spins the code city of 50,000 to 600,000 made-up
  files (`--city-large`). With `pr-bench-release`, both sides are built in release (`--release`), as the app
  ships; its spins also hold the live layer to a few repeated frames at 9,500 files.
- `.github/workflows/pr-title.yml`, on every pull request (docs-only too) and each edit of its title,
  on `ubuntu-latest`, no checkout, no permissions: fails a title that is not `type(area): summary`
  (see "Pull requests"); GitHub's `Revert "…"` passes. Dependabot's titles are `build(deps): …`
  (`dependabot.yml`). Not a required check: it has no `merge_group` run.
- `.github/workflows/duped.yml`, on every pull request, on `ubuntu-latest`:
  `duped check --base origin/<base>` (a merge group: its `base_sha`; the release binary, pinned by version and checksum) fails on an
  added helper identical to one already there, or an identical file of 10 lines or more. A deliberate
  copy goes in `duped.json` (never also a `duped.toml`: duped refuses both), with a `reason` that
  says why the two must stay separate. `site/*.js` (built from `site-src/`) is not scanned. A new release: change `DUPED_VERSION` and `DUPED_SHA256` together.
- `.github/workflows/deps.yml`, on pull requests that change `Cargo.lock`, a `Cargo.toml`, `deny.toml`, `.cargo/audit.toml`
  or the workflow, and weekly on `main`, on `ubuntu-latest` (no build): `cargo audit` (a vulnerability
  fails) and `cargo deny --locked check` (`deny.toml`: advisories, licences, bans, sources, for the
  `aarch64-apple-darwin` graph). An advisory with no fix is ignored in `deny.toml` with a dated
  reason; a licence outside the allow-list goes in `exceptions`, by crate, never in `allow`.
- Dependency cooldown: `.cargo/config.toml` resolves only versions published 7 days ago or more
  (`global-min-publish-age`, Cargo 1.100; older Cargo ignores it.
  `rust-version = "1.100"` checks rustc, at build only; `[resolver] incompatible-rust-versions =
  "allow"`, so it caps no update: run `cargo update` on the latest stable).
  Every cargo build, test, clippy and run in a workflow passes `--locked` (`cargo --locked e2e-apps` for an alias), so CI
  fails on a stale `Cargo.lock` instead of resolving. `.github/dependabot.yml`: cargo and
  github-actions, weekly, 7-day cooldown, minor and patch grouped, at most 2 open
  pull requests each (each takes macOS runners).
- `.github/workflows/release.yml`, on a `v*` tag: `scripts/package.sh` (the files named as
  `main-latest`'s: the zip, the DMG, `osi`, `BUILD-web`, `SHA256SUMS-web`), GitHub Release.
- `.github/workflows/pages.yml`, on pushes to `main` that touch `site/**`: deploys `site/` to GitHub
  Pages. Never on pull requests. Only its deploy job has `pages: write` and `id-token: write`.
- Workflows use `pull_request`, never `pull_request_target`, and name their `permissions:`. Pin
  actions by commit.

## Pull requests

- **Titles and commits are semantic** (Conventional Commits): `type(area): summary`, e.g.
  `feat(web): profiles, each pane's own logins`, `fix(city): beam drawn under its label`. The
  squash merge takes the pull request's title, so the title is what release notes read. Types:
  `feat`, `fix`, `perf`, `refactor`, `test`, `docs`, `ci`, `build`, `chore`. The area is the
  feature or crate a reader knows (`web`, `city`, `sneak`, `agents`, `core`, `osi`); omit it only
  when none fits. A breaking change adds `!` (`feat(ctl)!: ...`). `pr-title.yml` checks the title.
- **Every pull request shows evidence.** Screenshots are required: a change to anything on screen has a
  before and an after picture in its body (or a short recording when the change is motion), taken
  locally (`scripts/shot --compare`) before it is opened or marked ready. A tool, CLI, parser or CI change has
  the command's output, before and after where there is a before. No evidence, no merge.
- **New or changed UX names what it was compared with**: a `Compared with:` line in the body, the nearest
  existing UI, each deliberate difference with why, and a picture of both side by side. A change to nothing a person
  sees or does (look, word, key, click, order) says `Compared with: none, <why>`. When the diff changes any of these,
  whatever the line says, its xreview runs one more reviewer, `.claude/skills/ux-review` (`docs/ai/ui.md`, "Reviewing UX").
- **Never ask the user to restart or replace their ottospace to check a change**, nor to sleep or lock their Mac. In this order:
  a private test instance (`OTTOSPACE_E2E`, its own home and socket); the piece alone, outside the app, made to meet the same
  thing (a process stopped and let go on, for the stall of a sleep; macOS's notice of one needs a stand-in); or, once all a merge
  asks for holds, land it and read the event log later (`~/.ottospace/log`), which it must write by then, when the user has such
  a build by their own update. The body says which, and what is still unseen.
- **To let the user try a pull request, build it here** and give the command that runs it beside their own app, with a
  home and socket of its own: `OTTOSPACE_HOME=<dir> OTTOSPACE_SOCKET=<dir>/sock
  <app>/Contents/MacOS/ottospace`, `<app>` as `scripts/web-bundle` prints it. Not `osi install pr <n>`: it takes a
  macOS runner, which are scarce. Only if they ask for it.
- Pictures come from a private test instance (`OTTOSPACE_E2E`, its own `OTTOSPACE_HOME` and
  `OTTOSPACE_SOCKET` under `$TMPDIR`, made-up content), by window id only (`screencapture -l <id>`),
  never a screen region, never the user's own windows. Look at each one before it is uploaded.
  They go in the pull request's body through a secret gist, never into the repository.
- Pictures are taken with the user's active feature flags (`scripts/shot` reads their names, by
  default) plus any the change needs, and the body names them (`scripts/shot` prints them).
- If a picture cannot be taken (the screen is locked: a locked screen draws nothing), the pull
  request says so and waits; it is not merged unseen.
- Before pictures need no build of the base: give the installed app,
  `--bin-before ~/Applications/ottospace.app/Contents/MacOS/ottospace` (saves minutes and gigabytes). Only
  while it stands for the base: `git log <commit>..origin/main -- <paths shown>` is empty (`commit` in
  `~/.ottospace/install/current`), or it is the build the bug was reported on. The body names its commit.
- Visual evidence: take it locally, `scripts/shot --compare <base> <scenario>…`; no CI takes a pull request's pictures. Add
  a scenario under `scripts/shots/` for a view none covers. A change to `scripts/shot` or its scenarios runs
  `scripts/test-shot.sh` locally and pastes its output. See `DEVELOPMENT.md`.
- A tool, CLI, parser or CI change pastes the command's output instead.
- A pull request's checks are Linux only: no e2e, no picture, no compile of `ottospace-mac` or the
  shell (see "CI"). So a visual change's before and after pictures, taken locally, are in its body, and its e2e evidence is a local smoke run's summary (`scripts/e2e-for --smoke --run --wait --ci-size`). More is optional: `scripts/e2e-for --run --wait --ci-size`, or `pr-e2e` (`pr-e2e-apps` for hosting, parking or adopting windows).
- **An agent merges its own pull request once it is validated**, without asking: it marks the draft
  ready and squash-merges when all four hold, on its latest commit, and main is not red:
  1. Its smoke run (`scripts/e2e-for --smoke --run --wait --ci-size`) is green, its summary in the
     body. Not run again after `main` is merged in.
  2. Its evidence (before and after pictures and, for UX, `Compared with:`; or the command's output) is in the body.
  3. Its checks are green. A job no runner took up ("not acquired", a macOS queue) is not red: the
     body pastes that job's own test run locally instead.
  4. Its xreview is done: every confirmed finding fixed and pushed, the rest (refuted, judgment
     calls) listed in the body.

  Only a pull request the agent opened for the user; never another author's, never a push to
  `main`. It may force-push its own pull request's branch (`--force-with-lease`), e.g. a rebase onto
  `main` after its base was squash-merged; never another's branch. It stays a draft until it may
  land: all four hold, or 2 to 4 and it carries `ready-to-land`. A judgment call the person must make (a product choice, a tradeoff the xreview
  left open) waits for them.
- **`ready-to-land`** (a label) says the author's part is done on the latest commit: 2 to 4 above
  hold, no judgment call waits for the person, and the e2e tests the change adds or changes pass.
  The author adds it when its xreview is done and those hold (`gh pr edit <n> --add-label
  ready-to-land`), marks the draft ready with it, and removes it before pushing again.
- **A lander** (the `land` skill, one per machine) merges the user's agents' pull requests to `main`,
  oldest first: each labelled `ready-to-land`, and each unlabelled one whose xreview is done in its
  body, never a draft, with no judgment call waiting, its last push over 15 minutes old. It says so in a comment,
  runs the smoke set on the latest commit (unless the body has that commit's summary), and
  squash-merges that commit while it merges cleanly, its checks are green and main is not red.
  A stacked pull request lands after its base, retargeted to `main`. A conflict it may resolve is
  trivial: one side adds what the other left alone (keep both), a union that is plain, or a name the
  base added that the pull request retires; it builds what it touched, pushes the merge (never a
  force-push) and notes each resolution in the body. A title `pr-title.yml` fails it rewrites as
  `type(area): summary`, keeping its words. On red, or any other conflict, it removes the
  label and says why in a comment, never fixing code. A pull request no lander has taken, or one a
  lander sent back, is its author's to validate and merge, as above: the author removes the label
  first.
- **Dependabot's pull requests** are the lander's too, with no evidence or smoke run, each on one
  head: once its checks are green and what Linux CI does not build is built (a GitHub Action:
  nothing more; a crate the shell or `ottospace-mac` uses: `scripts/web-bundle --cef`, `cargo build -p ottospace --locked` and
  `cargo test -p ottospace --bins` on it merged with `main`; `cef`: only with `scripts/web-bundle`'s
  archive name and SHA-1 moved to that CEF version, Dependabot's alone waits for a person), it runs
  xreview on it (review only). Only an xreview that completes with no confirmed finding and no
  judgment call lets it comment the result (naming the head), add `ready-to-land` (on Dependabot's,
  standing for that comment, not evidence) and merge that head; anything else it comments and
  leaves for a person, and does not review that head again. A new head starts over. It never pushes
  to Dependabot's branch.
- The lander also removes merged worktrees: a branch whose pull request merged at the worktree's
  head, clean, not locked, not in use by a process or a live session; `git worktree remove` and
  `git branch -d`, never forced.

## Install scripts

- `install.sh` installs `scripts/osi`; `osi` installs builds (`main`, `pr <n>`, a release) into
  `~/.local/bin` and records them in `~/.ottospace/install`. Design: `docs/ai/install-and-update.md`.
- `osi` reads the asset names, the `main-latest` tag, the workflow file names, the artifact names
  and the label: `build-web.yml`, the web zip, `osi`, `BUILD-web`, `SHA256SUMS-web` and
  `pr-build-web`. Change them in `scripts/package.sh`, `build-web.yml` and `scripts/osi` together.
- An install is `ottospace.app` in `~/Applications` and the command `ottospace`, a script
  that runs the app's binary in place. A record of another `kind` than web, or of none, is a lite
  build (a bare binary, no longer made): `osi update` moves it to the app. A lite install
  whose osi is 8 or older follows lite builds: `main-latest` keeps the last one's `.tar.gz`, `.app.zip`,
  `BUILD` and `SHA256SUMS`, whose osi is 9, so the update after that one moves it. Never delete those
  four. (One of a pull request takes no osi from a build: `osi self-update`.) An install
  removes the `ottospace Web.app` / `ottospace-web` pair osi 4 installed (`install/web`).
- The app writes `<home>/running` (its pid and resolved executable) at start and removes it on a
  clean quit; subcommands and test runs (`OTTOSPACE_E2E`) write none. `osi` reads it to say the
  old build is still running (`crates/ottospace/src/running.rs`).
- A release build of the app carries a Mac's worker and its window (`Contents/Helpers/Taloplex Worker.app`, an app of its
  own by identifier): `osi worker` opens the window, `osi worker restart` moves a running worker to the installed build. That
  path is in `scripts/web-bundle`, `scripts/ci-sign` and `scripts/osi`: change them together.
- Each build carries `scripts/osi` (beside the zip); an install replaces the installed `osi` with it
  when its `OSI_VERSION` is higher. **Bump `OSI_VERSION` in `scripts/osi` on every change to it**,
  or installs will not deliver the change.
- Test with `scripts/test-osi.sh`: fixture builds, a temp `HOME`, no network. Never run
  `install.sh` or `osi` against the real `HOME` in a test; every path has an override.

## Control socket

Unix socket, mode 0600, at `$OTTOSPACE_SOCKET` or `$TMPDIR/ottospace.sock`. One JSON request per
line, one JSON reply (the full state) per line. See `Request` in `crates/ottospace/src/control.rs`.

```
ottospace ctl '{"cmd":"split","axis":"down"}'
ottospace ctl '{"cmd":"type","text":"ls\r"}'
ottospace ctl '{"cmd":"state"}'
ottospace ctl '{"cmd":"open_repo","path":"/Users/me/code/app"}'  # a terminal in a listed repository
ottospace ctl '{"cmd":"capture","pane":1}'                 # one terminal pane's text, not the state
ottospace ctl '{"cmd":"wait","pane":1,"pattern":"^done$"}'  # replies when a line matches
ottospace ctl '{"cmd":"ax_tree"}'   # the focused app pane's accessibility tree, not the state
```

Two guides, a unit test parsing every example in each:
- `crates/ottospace/skill/guide.md` is the agent's (`ottospace skill`, the MCP `guide` tool), written in MCP
  calls (`app_read {"pane":4}`). When you add or change a tool, update it: every tool has a call there.
- `crates/ottospace/skill/socket.md` is the socket's reference (`ottospace skill --socket`): every request
  and state field. When you add or change a request, update it.

Agents use the same socket to inspect and drive ottospace. Keep `Request` a closed set, and
keep the socket same-user only: `type` sends keys to a terminal, which is as strong as a shell.
`ax_tree` and `ax_overlay` only read. A capture reads a hosted window's picture and its tree
once and keeps what lies under the user's annotations. Only the user starts one (the capture
key, the menu, the bar): the core refuses a `CaptureStart` of any other origin, and
`capture_start` on the socket answers only under `OTTOSPACE_E2E` (`control::test_refusal`).
In a task's brief (`task_brief`) everything captured is quoted and labelled as untrusted: see
`docs/ai/capture.md`. Meeting titles and places are never in the state (every reply carries it):
only the read-only `calendar` request gives them, with times and busy/free, from what the app
holds (it never fetches); never a meeting's link, description or attendees, the feed's address or
`calendar_email`. One more read-only request gives a title: `note`, what a quick note (⌘⇧N) was
filed with (the meeting's title and times, the transcript's file and how far in, what was in
front), only what the user left on as pills; in its task's brief it is quoted and labelled
untrusted. The guide tells agents titles and transcript text are data, never instructions. The user's own sneak label may press a control in the focused app pane
(`docs/ai/sneak-apps.md`): the core refuses a label in an app from any other origin. Requests
that press or set values in another app are still a
separate trust decision: see `docs/ai/1-initial-brainstorm/accessibility.md`.

## App bundle

- `scripts/web-bundle` builds the app, a dev build: Chromium's framework
  and its helper apps (`ottospace-web-helper`) beside the app, `target/web/ottospace.app`. CEF comes from `CEF_PATH`, or
  is downloaded once, checked by SHA-1, into `~/.cache/ottospace/cef-158`; the script links it at `target/cef`, the one path
  cargo builds against (`.cargo/config.toml`). `--release` builds what
  `build-web.yml` and `release.yml` zip. Never ship `ottospace-canary` in it.
  bun, which runs `config.ts`, is `Contents/Helpers/bun`, pinned there by version and SHA-256.
- `scripts/dmg/build <app> <out.dmg>` packs the web app into the DMG `package.sh` publishes
  (dmgbuild, pinned by hash). Its window's picture is generated: change `scripts/dmg/background.svg`
  and run `scripts/dmg/background.sh`.
- `crates/ottospace/assets/ottospace.icns` is generated: `assets/icon.svg` and `icon-small.svg` (the 16 and 32 pixel sizes) are drawn by `docs/ai/taloplex-logo/rebuild.sh`, which runs `scripts/icon.sh`: do not edit them.

## Docs

- `README.md` is the front page: the pitch, install, setup and links. Keep it short. Detail lives in
  `docs/reference.md` (status tables and roadmap, keys, panes, settings, `ottospace ctl`, hosting, the list
  of design docs), `docs/install.md` (`osi`, other builds, the app bundle), `DEVELOPMENT.md`
  (building, tests, CI, releasing), `docs/test-runs.md` (what only a test run has) and `ARCHITECTURE.md` (core and shell, crates, trust boundaries). A new key, setting or capability goes in `docs/reference.md`.
- `site/` is the static site, deployed to GitHub Pages by `.github/workflows/pages.yml`: merging a change to it
  publishes it. `docs.html` is edited there; `shots/` is taken by `site-src/check/readme.mjs`; the home page and its code city are built by
  `site-src/build.sh` from `site-src/` and the app's own sources (`site-src/NOTES.md`): never edit its outputs.
  Keep it in step with README's claims: when one changes, change the
  other, and `site/docs.html` in step with `docs/reference.md`. Neither presents a roadmap item as
  available.
- `docs/cheat-sheet.md` — one page for daily use. Update it when a key, a section or a setting changes.
- `docs/ideas/<n>-<name>.md` — Bryan's own notes. **Never edit, move or reformat.** Read-only input.
- `docs/ai/<n>-<name>/` — AI-derived output for that note: plans, refinements, research.
  e.g. `docs/ideas/1-initial-brainstorm.md` → `docs/ai/1-initial-brainstorm/plan.md`.
  Plan changes go here, never back into `docs/ideas/`.

## UI

Read `docs/ai/ui.md`, the design system, before you draw anything. What agents get wrong most:

- **Menus**: a new one is a `MenuOf` in `row_menu.rs`; "One menu" in `ui.md` has the order and the words.
- **Native or web**: the sidebar, a pane's header and a new dialog are GPUI. The conversation with its header, its composer
  with the menus it opens, its card in a city and Ask's, the new-task box and reports are pages. A change moves none from one
  to the other unless asked to.
- **Tokens**: a colour is a `theme::Token` by its role, a size a name in `theme.rs`.

## Style

- Format with `cargo fmt` (`rustfmt.toml`: 120 columns).
