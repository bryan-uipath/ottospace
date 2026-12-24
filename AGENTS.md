# ottospace

macOS agent multiplexer: terminals and real app windows tiled in one workspace. Rust + GPUI.

## Architecture: functional core, imperative shell

| Crate | Role | May use |
|---|---|---|
| `ottospace-core` | State and rules. `Model::update(Envelope { action, origin }) -> Vec<Effect>` | std, serde, unicode-segmentation. No I/O, UI, clock, threads |
| `ottospace-mac` | macOS calls: AX, ScreenCaptureKit, displays, input; Parakeet's recogniser | system APIs; FluidAudio (Swift, pinned by `Package.resolved`), its local loader only: never its downloader |
| `ottospace-sessions` | Reads Claude Code and Codex session files: sessions of a directory, events, snapshot. A `SessionReader` per `RunnerId` | std, serde, read-only files, `ottospace-core` (pure: for `runner::RunnerId`, `activity::Station`, `sessions::WaitsFor`), windows-sys on Windows (a file's identity). No network, clock, writes |
| `ottospace-agents` | Speaks to agent CLIs in their structured modes: starts, sends, reads events. A `Wire` per `RunnerId` | std, serde_json, the two crates above, libc (unix) or windows-sys (Windows: a Job Object); spawns child processes. No network of its own, clock decisions, or reading other apps |
| `ottospace-routines` | Reads routine files (ottobot's skill format) and their cron triggers: the fires either side of a time it is given, and each file's hash. Reads skills (`skills`): each runner's `SKILL.md` folders and installed plugins'. Reads saved agents (`agents`): each `~/.ottospace/agents/<name>.md`'s runner, model and instructions | std, serde, serde_norway, croner, jiff, libc on unix (to open a file plain), sha2 (the hash arming records), read-only files, `ottospace-core` (pure: for `routines::Routine`). No network, writes, child processes; the clock only as the caller passes it, the time zone the system's |
| `ottospace-remote` | Remote devices' dev transport (`remote` flag): plain HTTP/1.1 and WebSocket on the addresses the shell gives, its routes (the token in the path), the change feed, a phone's page (static, built in), and a CLI client. Every request is a `Call` the shell answers from the model | std (TCP, threads), serde_json. No TLS, async runtime, model or files |
| `ottospace-link` | Remote workers' link (`docs/ai/remote-workers/plan.md`): frames and their limits, the Noise handshakes (`XXpsk3` to pair, `IK` after), the pairing rules and code, the wire messages. Not wired into the app yet | std, serde, serde_json, snow (no getrandom). No sockets, clock or randomness of its own: the time and every random byte are passed in |
| `ottospace-moves` | A moved task's work (`docs/ai/remote-workers/plan.md` §11), the same git on both sides: a checkout taken as one commit and a pack of what the other side lacks, read only (`take`; also evidence's tree), and landed as a branch and worktree of its own (`land`). The user's checkout is read by their own git, their filters kept; an ended job's by a repository of ours over its files (`give`): nothing its config, index or hooks say counts | std, base64, `ottospace-core` and `ottospace-link` (pure), libc (unix) or windows-sys (Windows: the disk's free space); spawns `git`, a fixed argv. No network of its own (a partial clone of the user's may fetch), no app or worker state |
| `ottospace-worker-core` | A remote worker's rules (`docs/ai/remote-workers/plan.md` §1, §5): its policy and `Policy::decide` (origins `Local`, `Main(key)`; every policy change from a main refused), the job table its journal replays, leases, pending approvals, its control socket's messages (`control`: what its window asks and is shown). `ottospace-worker` runs on it | std, serde, `ottospace-link` (pure: its `Key`, `JobId`, `Ticket`), `ottospace-core` (pure: `paths::inside`, shared with Codex's reader). No I/O, clock or randomness of its own: the time is passed in |
| `ottospace-worker` | The remote worker (bin, macOS, Windows and Linux): pairs at its own console, dials paired mains with `IK` (it opens no port), journals and runs their jobs through `ottospace-agents`' `Driver` under a guard (`guard.rs`; Windows: the driver's Job Object), ends a job's every process it can find (`tree.rs`; on Linux the guard is the job's subreaper), a control socket in its home for `status`, `stop`, `forget`, `policy` (Windows: a named pipe, `pipe.rs`; `client.rs`, shared with the window); `join` and `carry` (`join.rs`), a main's over SSH as its user: the pin with no code, the user's repositories shared, the forward's port; `clone` (`clone.rs`), a repository its user named there, by that machine's `gh` or `git` (a fixed argv, no hook), then shared; `access full` or `ask` (`join.rs`: whether its agents do anything unasked); a moved task's work (`moves.rs`: a git pack over the link, `ottospace-moves`', into a branch and worktree of its own in the shared folder, no hook or filter run); `variables` (`variables.rs`): what its user gives every job in its environment, sealed as its key is, never in a message, log or argument; `start-at-login` (a LaunchAgent in `~/Library/LaunchAgents`; Linux: a systemd user unit; Windows: an `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value; a test run's in its home); the screen's lock (`screen.rs`, `CGSessionCopyCurrentDictionary`; Windows `screen_windows.rs`; Linux: always locked, `screen_linux.rs`). Its rules are `ottospace-worker-core`'s | std (TCP to the mains it paired with, a Unix socket in its 0700 home), serde, serde_json, libc, core-foundation (the lock), security-framework (its key in the Keychain; files only in a test run: `OTTOSPACE_E2E` and its own `OTTOSPACE_HOME`); on Linux its key sealed by `systemd-creds --user` (spawned, a fixed argv, the key by pipes; systemd 256 or later); on Windows windows-sys (its key sealed by DPAPI, user scope; its home `%LOCALAPPDATA%\ottospace\worker` under a protected DACL; the pipe, this user only, no remote clients), the link, `ottospace-moves`, worker-core, `ottospace-agents`, `ottospace-core`. Spawns the runner CLIs, each with a config folder of its own: signed in there on its own (`login`), else given the user's stored access token alone in a file there (`signin.rs`; read on macOS through a fixed `/usr/bin/security` argv, on Windows and Linux from `.credentials.json` in the user's Claude folder; a test run only `OTTOSPACE_SIGN_IN`'s made-up store), never in a job's environment; no listener, no other network |
| `ottospace-worker-window` | The remote worker's window on its own screen (bin, macOS and Windows; elsewhere it says so and exits): pairing (the code, the six digits, Allow or Reject, what it allows), the policy editor (the local user is the only one who changes policy; the pairing screen's box for the main approving commands), start at login (a box, checked on first run), jobs with Stop and Stop all, Remove a main, the lock. Holds nothing: it asks the running worker over its control socket (the worker's `client.rs`, compiled in) | gpui (the workspace's fork), worker-core (its `control` and `policy` types), `ottospace-link` (the code's `WINDOW_MS`), serde_json. Spawns `ottospace-worker pair`, `run`, `policy` and `start-at-login`; no network, no files beyond the worker's control socket, `worker.log`, the last Mac address (`worker-window-last-mac`) and a policy file it hands `policy` and removes |
| `ottospace` | Shell: GPUI views, control socket. Turns input into `Action`s, carries out `Effect`s | everything; the network only to read the calendar feed (`calendar_ics`), through `/usr/bin/curl`, `https:` only, and the open and closed pull requests of listed GitHub repositories, and the review threads and description of one whose diff or review list is open (`pr_threads`), through the user's `gh` (`repos_prs`; `prs.rs`), read-only, a fixed argv; and, started only by the user, posting the review they wrote on a pull request's diff and resolving or reopening a thread of it (`pr_post`; `review_post.rs`), through the user's `gh`, a fixed argv, the request on stdin, never an agent's or a client's act; and, started only by the user, listing the user's repositories and cloning one the user chose, through the user's `gh` (`clone.rs`), each a fixed argv; and, started only by the user (a transcript's or dictation's start), downloading a Whisper model of a fixed list, or Parakeet's pinned files, from Hugging Face, through `/usr/bin/curl`, `https:` only, each SHA-256 checked (`model_files.rs`; Whisper's with the `whisper` flag); and a listener on 127.0.0.1 only, for a web pane's DevTools the user opened, one secret path each (`devtools_bridge.rs`); and, started only by the user (the `workers` flag), listing a machine provider's machines, making or deleting one, and setting one up as a worker, through the commands the user's own settings name (`workers.providers`), then keeping that worker's SSH forward up (`workers/hosts.rs`), each an argv run by no shell; and, with the `remote` flag on, `ottospace-remote`'s listener on 127.0.0.1 and the interfaces the user named, the token in each path (`remote.rs`) |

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

Design rules for every feature. Each change answers to all four.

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
  (the full suite there), `--smoke` the smoke set alone, `--ci-size` at CI's window. It builds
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
  The sliver floats above other windows on every Space and lets clicks through. It is there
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
- `OTTOSPACE_APPS_DIRS` (folders, `:` between them) replaces the folders scanned for installed apps.
  An E2E run that names none lists none, and never starts an app.
- `OTTOSPACE_RECENT_APPS` (paths of made-up apps, `:` between them, the last used first) is the side rail
  grid's Recent, read only under `OTTOSPACE_E2E`; a test run that names none has none, never the user's.
- `OTTOSPACE_SYSTEM_USAGE` (made-up JSON: `cpu`, `gpu`, `memory` in percent, `cores` each core's, `ram` `[used, total]`
  and `disk` `[free, total]` in bytes) is the Mac's load the status bar says, read only under `OTTOSPACE_E2E`; a
  test run that names none says none, and never samples the real Mac. The state's `status_bar.usage`
  (its `text`, `rect` and `cores`, each dot in a word: `idle`, `working`, `busy`, `pegged`; null left out) is null while
  none shows.
- `OTTOSPACE_INTERFACES` (made-up JSON: `[{"name":"en0","ip":"192.0.2.10","kind":"Wi-Fi"}]`) are the
  network interfaces the Machines pane lists and workers' listener binds, read only under
  `OTTOSPACE_E2E`; a test run that names none has none (loopback alone), and never reads the Mac's.
- `OTTOSPACE_PAIRING` (`waiting`, `compare`, `allowed` or `failed`) plays a made-up worker (`atlas`,
  digits `482913`) through the Machines pairing dialog once it opens, for screenshots; read only
  under `OTTOSPACE_E2E`. No worker or socket is involved.
- `OTTOSPACE_POWER` (`{"source":"battery","level":15}`, else the adapter; `level`, the battery's charge in
  percent, optional) is what powers the Mac for Stay awake and the Curtain's battery floor,
  read only under `OTTOSPACE_E2E`; a test run never reads the real power source and holds no power
  assertion: `counts.awake_holds` counts the holds asked for.
- `OTTOSPACE_SKILLS_HOME` (a made-up home) stands for the user's home whose skills folders the Skills
  section and `$skill` read, read only under `OTTOSPACE_E2E`; a test run that names none reads none, never the user's.
- `OTTOSPACE_THEMES_DIRS` (made-up folders of VS Code extensions, `:` between them) are those Color Theme…
  lists and an installed theme is read from, read only under `OTTOSPACE_E2E`; a test run that names none
  finds none, never the user's.
- `OTTOSPACE_CHROME_HOME` (a made-up Chrome folder: `Local State` and a profile's cookie file) and
  `OTTOSPACE_CHROME_KEY` (its made-up Safe Storage password) stand for the user's Chrome and its
  Keychain item in a cookie import (a web pane's ⋯), read only under `OTTOSPACE_E2E`; a test
  run that names none lists no profile and gets no key, never the user's Chrome or Keychain.
- `OTTOSPACE_KEY_WAIT` (a file) stands for a Keychain prompt over this Mac's worker key: the load waits
  until that file is there, read only under `OTTOSPACE_E2E`; a test run keeps the key in a file, never the Keychain.
  Every Keychain call of the app goes through `keychain::call`, off the main thread, which logs it (`keychain`).
- `OTTOSPACE_CLIPBOARD_IMAGE` (a made-up image file) is what the test run's stand-in clipboard
  holds as an image (⌘V attaches it), read only under `OTTOSPACE_E2E`; a test run never reads the
  user's clipboard. Pasted images are kept in `<home>/images` (a test names `OTTOSPACE_HOME`).
- `OTTOSPACE_LISTEN_APPS` (a JSON file of made-up apps) stands for the apps the transcript's picker
  lists, read only under `OTTOSPACE_E2E`; a test run that names none lists none, never the user's.
- A machine provider in a test run is a stand-in its `settings.json` names by a full path (`workers.providers`):
  one named by a word alone is never found, so none is the user's. `OTTOSPACE_WORKER_LINUX` stands for the Linux
  worker it installs, read only under `OTTOSPACE_E2E`. The state's `machines.hosts` (`providers`: each `name`, its
  `list` (each `name`, `ready`, its `worker`, `signed_in`: Claude there, `github`: its `gh`, each null not known; no `gh`: null), `reading`, `making`, `unmade`, `why`; `asked`: `connect`, `create`, `delete`, `access` or `remove`; `connecting`, `cloning`, `deleting`, `failed`) is null outside a
  test run: a machine's name is the user's data. No provider's name or commands are in the code: they are settings.
- `OTTOSPACE_GH` (a program) stands for `gh` in a test run: a stand-in script with fixture JSON. A test run
  that names none runs no gh, and never the user's. The state's `counts.pr_opens` (test runs only) counts
  the pull requests the user's click opened; a test run opens none. `counts.link_opens` (test runs only) counts the
  terminal links the user's ⌘-click opened (`Effect::OpenWeb`); a test run opens none, and no URL is in the state.
  `counts.report_opens` (test runs only) counts the HTML reports the user's ▤ opened (`Effect::OpenReport`); a test run opens none.
  `counts.web_file_picks` (test runs only) counts the file pickers web pages would have opened; a test run shows none.
  `counts.web_menus` (test runs only) counts the browser's menus the user's right-clicks would have opened; a test run shows none.
  `counts.browser_opens` (test runs only) counts the pages the user's title menu opened in the browser
  (`Effect::OpenFileInBrowser`); a test run opens none.
- Feature flags (`ottospace-core/src/features.rs`) are off in an E2E run, a preview one too, unless its
  `settings.json` turns one on. A test
  of a feature behind one names it: `OTTOSPACE_FEATURES=whisper,remote` (read only under
  `OTTOSPACE_E2E`; it wins over `settings.json`), `SKILLS` in `e2e.rs`. In
  the core's unit tests every flag is on (`Model::default`); a test of one off sends
  `SetFeatures`. A new action names its feature in `Action::feature`.
- Requests and fields that answer only under `OTTOSPACE_E2E`, by one gate (`control::test_refusal`).
  They are documented here and on `Request` in `control.rs`, never in `skill/guide.md` or `skill/socket.md`: an agent
  must not learn them.
  - `mouse` (`down`, `move`, `up`, `wheel`, `exit`, `enter`) and `drag` hand events to the window's
    own AppKit handlers, never posted. `wheel` takes `dx`, `dy`: lines, or with `precise` points,
    both rounded to whole numbers. `"button":"right"` makes a `down` or `up` the right button's
    (a right click: a Repos worktree row's menu), never a drag. `"button":"middle"` makes a `down` or
    `up` the middle button's (a mouse's wheel, pressed), and every `move` between them its drag (the
    code city's pan).
  - `"as":"user"` on `key`, `mouse`, `drag` and `section`: the event is `Origin::User`, for what a socket
    client is refused (sneak mode, a mark's wait, the quit question, opening
    the sidebar overlay).
    Every key and pointer event a client sends is otherwise the client's. Zoom-out
    is the user's alone: a test zooms with `cmd-|` and clicks a tile (`zoom_tiles`) this way.
    Outside a test run a client that passed for the user could quit over running programs, end the
    mode the user is typing in, or write their settings. A test run hosts no window and is the test's own
    instance, on its own socket.
  - `repo_add` (`"path"`): the folder the user's picker would give the Repos section's +, as the
    user's own act. Outside a test run only the user adds a directory to their settings, and a
    test run that names no `OTTOSPACE_HOME` writes none.
  - `capture_start`: the user's capture key, pressed by the test (`"pane"` optional). Outside a
    test run only the user starts a capture; the core also refuses a `CaptureStart` of any other
    origin, so a client's key, click or sneak label starts none in a test run either.
  - `bug_start`: the user's bug key, pressed by the test, while `developer.ottospace_repo` is a
    checkout. Outside a test run only the user starts a bug report (it pictures the window); the
    core refuses a `BugStart` of any other origin. The state's `bug.controls` (where the overlay's
    controls are drawn, by id, while a report is open) is null outside a test run.
  - `ask_bar` (`"text"`, `"confirm"`): Ask as the user's: `text` opens its panel and asks
    it, `confirm` is ↵ on the dispatcher's proposal (a test run's dispatcher is `OTTOSPACE_SAY`'s
    stand-in, its kept router `OTTOSPACE_SAY_WARM`'s). The state's `ask_bar` (`said`, `waiting`, `proposal`, `step`: the card's
    `name`, `listening`, `asking` with its `secs`, `proposal`, `outcome` with `here`, a local match's; `keys`: the Esc and ↵ its
    panel takes now, and `send`, ⌘↵ from another app, armed 500 ms after a proposal shows) and `ask_rects` (`panel`: where its card is drawn, `close` its pill's × while it asks; `slip`: the web
    build's page drawing it, `shown`, the `step` painted, and its `box`, lines and controls by name,
    never words; a test run draws it in the window, never a float panel) are null outside a test run. Outside a test run only the user asks.
  - `city_spin`: the Developer command "Spin the City and Time Its Frames", as the user's: the city
    on show turns once round (`CameraStep::Spin`, a step a frame), its camera then back; the numbers
    in the state's `city.spin` (`scripts/bench`'s spin). Outside a test run only the user moves the
    city's camera; the core refuses a `CityCamera` of any other origin.
  - `auth_answer` (`"ok"`): macOS's answer to the Curtain's ask for Touch ID or the password,
    as the system's: yes lifts it. A test run never asks macOS: the state's
    `counts.auth_asks` counts the asks. Outside a test run only macOS answers. The user draws it
    with the palette's Draw the Curtain (`"as":"user"` keys). It opens no window of its own over
    the screens: the state's `curtain_covers` (null outside a test run) lists the ones it would,
    one per display in screen order (`frame`, `prompt`, `blur`; `displays_set` changes them).
    `OTTOSPACE_REDUCE_TRANSPARENCY` (read only under `OTTOSPACE_E2E`) stands for the system's
    Reduce Transparency: no blur, opaque. A test run sets no presentation options: the state's
    `curtain_guard` (null outside a test run and while it is down) says what it would, `options`
    (`NSApplicationPresentationOptions` bits), the covers' `level` and `all_spaces` (the main window
    joins every Space) (under modals once macOS's
    sheet, never found in a test run, is a second late).
  - State field `curtain_drawn`: what the Curtain draws besides the counts and prompt while it is up:
    its first-use `note` (once ever, `curtain_noted` in the settings), the `low_battery` line (on
    battery below 20% its hold is let go) and its words' `drift` from the middle (points; a jump each
    minute, none under `OTTOSPACE_REDUCE_MOTION`). Null outside a test run and while it is down.
  - State field `rail_review`: the change read on the side rail's display, while its code backdrop is over a checkout: `page` (`city`,
    `map`: the city small over the files, `files`: hidden), `tree`, `lines` (rows of the files), `read` (how many files), `open` (the
    diff's file), `diff` (its read, as a viewer's), `drawn`. Controls: `side-rail:file-<n>` and
    `side-rail:done-<n>` by row, `side-rail:tree`, `list`, `city-hide`, `city-expand`, `city-show`, `diff-done`. Null outside a test run: a path is the user's data.
  - State field `curtain_face`: the Curtain's face while it is up or its lift plays: its `phase`
    (`hidden`, `peek`, `prompt` (squinting), `out`, `wink`, `look`: the user's pointer moved, a
    `mouse` `move` with `"as":"user"`), how much of it shows (`alpha`) and of the curtain (`veil`,
    fading in), where it looks (`gaze`, `[x, y]`, -1 left or up to 1 right or down) and how open each
    eye is (`lids`, left and right, 0 to 1). The first peek comes 1.5 s after it is drawn. Null outside a
    test run and once lifted. `counts.curtain_frames` counts the frames its fades, peeks and wink
    asked for (none at rest, none under `OTTOSPACE_REDUCE_MOTION`).
  - `side_rail` (`"at"` with `"now"`, or `"drop"`): the pointer at a global point at `now` ms, or the side
    rail dropped at one, over `displays_set`'s displays (`side_rail` flag). A test run opens no
    panel: its window draws the rail at its side (controls `side-rail:comment`, `side-rail:new-task`,
    `side-rail:pin`), and `counts.main_moves` counts the times a drop would have moved ottospace's
    window, `counts.surges` the saved layouts whose windows lit up. The state's `side_rail` (`display`, `side`, `out`, `pinned`, `boxed`: the new-task box is on its display, `grid`: its grid of every app is open, `menu`: a pinned app's menu is, `code`: its code backdrop is, `code_front`: over the apps there, `frame`) is null outside a
    test run and with no rail. Outside a test run only the user's own hand calls or moves it.
  - `app_activated`: another app came to the front, as the shell would see it: under the Curtain
    ottospace is brought back, but not while macOS asks; a test run brings nothing forward, the
    state's `counts.curtain_fronts` counts it. Outside a test run only macOS says which app is in front.
  - `typing_time` (`"full"`, `"busy"`, both optional): the Developer command "Time Typing in This
    Terminal", as the user's: made-up keys into a throwaway `cat` in a new pane (`full`: the made-up
    full-screen `ottospace typing-echo`; `busy`: a pane printing without end beside it), each timed
    from its key (written to that terminal as its key handler writes one) to the frame that paints
    its echo, by stage; the panes then closed. The
    numbers in the state's `typing` (`running`, `result`: `keys`, `missed`, and per stage `n`,
    `p50`, `p95`, `p99`, `max` in ms: `key_write`, `write_echo`, `echo_taken`, `taken_painted`,
    `app` (the app's own share), `total`; `hz` the display's refresh). Null outside a test run.
    `scripts/bench`'s typing. Outside a test run only the user's command types into the window.
  - `city_under` (`"pane"`, `"opacity"`): that terminal pane's folder's city
    drawn on its live layer under it, the pane's background at `opacity` over it (the
    `city-under` shot: text over the city); `"pane": null` ends it. Outside a test run the city
    behind panes is not built.
  - `comment_fixture` (`"windows"`: each `id`, `frame`, `app`, `title`, `tree`, frontmost first): the
    windows on screen comment mode finds, as if listed and read (a test run reads
    none), and `comment_input` (`"input"`: `{"at": [x, y]}`, `{"key": "up"}`, `{"click": "left"}`,
    `{"press": [x, y]}`, `{"release": [x, y]}`) the user's pointer, keys, clicks and drags over its
    overlay (a test run opens none). Outside a test run only the user points at a window.
  - `sneak_app_tree`: a fixture tree as if read from the focused pane's window while sneak mode
    is on (a test run hosts no window), so its elements get labels. The state's `app_presses`
    (null outside a test run) lists each press a label asked for.
  - State field `goto_rows`: go-to's rows (⌘P) while it lists places or files, each place's
    `place` (`workspace`, `checkout`, `task`), `name` (its lit chars: `hits`), `detail` and `why` (`label` and `text`:
    the words it was found by that the row does not show), or each `file` (a path in the
    place's folder) with its `hits` (the chars the query lit), `kind` (its swatch's, `city_kinds`) and
    `heading` (`recent`, `files`: drawn over it with nothing typed); `palette_rows` is null meanwhile, and outside a test run while Color Theme… lists. Null outside a test run: a file's path is in
    no other state.
  - `compose_drop` with `"pane"`: files dropped on that pane as the user's own drop (`Action::PaneDrop`:
    a terminal types the quoted paths; a web pane's page gets them as a drop, `web::Pages::drop_files`). Outside a test run only the user drops files; `type` is a
    client's way to type.
  - State field `clip_lights`: what a copy or paste lights while its notice shows (the pulse is its first
    600 ms): the copied `cells` (row, first column, last column) or the pane's border (`ring`). `counts.clip_frames` counts the frames its pulse asked for. Null outside a test run.
  - State field `status_bar.notices`: the bell (`rect`) and how many past notices it lists (`count`), and
    `row_menu` while it lists them (`notices`), never their words. Null outside a test run: they are the user's.
  - State field `status_bar.limits`: the usage limits drawn (`text`, `machine`: the worker's name drawn first, `bars`: their bars too, `stale`: dimmed, `rect`).
    Null outside a test run: how much of the user's plan is used is theirs.
  - State field `overflow`: each scroll area laid out (not a terminal), also one that fits, and which of its edges
    fade (`top`/`bottom`, the tab row's `left`/`right`). Null outside a test run.
  - State field `terminals[n].styled`: each span on show drawn with a style (`row`, `text`, `fg` with
    dim already in it, `bg`, `bold`, `italic`, `strike`, `underline` `{curly, color}`). Null outside a test run.
  - State field `viewers[n].styled`: each coloured run of a viewer's lines on show (`row`, bytes
    `from` and `to` in it, never its text; `token`: `keyword`, `string`, `function` and the rest).
    Null outside a test run.
  - State field `counts.cell_art`: terminal cells drawn as shapes (box drawing, blocks), each frame's
    added up. Null outside a test run, as all of `counts`.
  - State field `counts.task_saves`: tasks whose files are behind the state (`task_store.rs`: written on a thread).
    A test waits for it before it reads a task's file (`Otto::tasks_on_disk`).
  - State field `clone`: the clone dialog (From GitHub… of the Repos section's +) while open, its `rows`
    (`owner/name`), `selected`, `destination` (in full) and `said`; and the clone on its way (`repo`,
    `dest`, gh's last `line`, `cancelled`). `counts.folder_picks` counts Local folder…'s folder pickers
    (a test run shows none). Null outside a test run: a repository's name is the user's data (the
    dialog's line is a hidden field, `field_hidden`; a clone's toasts name no repository). Tests
    drive the dialog with the user's keys and clicks, `clone_dir` from their own `OTTOSPACE_HOME`,
    `OTTOSPACE_GH` a stand-in that makes a local repository; no request clones.
  - State field `profile_rules`: Agent Permissions… (a web pane's ⋯, its profile chip) while open: its
    picks (`agents`, `devtools`, `reach`), never the profile's name. Its controls: `rules:<row>:<option>`,
    `rules:save`, `rules:close`. Null outside a test run.
  - State field `cookie_import`: Import Sign-in from Chrome's dialog (a web pane's ⋯)
    while open, in counts: `stage` (`listing`, `picking`, `reading`, `writing`), `sources`,
    `source`, `sites`, `shown` (those its filter shows), `ticked`, `said`. Null outside a test run: a site or a Chrome profile's name is
    the user's data, never in a reply. Its controls (`cookie:source:<n>`, `cookie:site:<n>`,
    `cookie:tick-shown`, `cookie:import`, `cookie:cancel`) are by place, never by name.
  - State field `local_access`: web pages asking to load from this Mac or the local network (`asks`: `pane`,
    `site`, `target` `this_mac` or `network`) and the panes whose site has an answer kept (`kept`). Null outside a
    test run: a site is the user's data. Controls: `local-allow:<pane>`, `local-block:<pane>`, `local-later:<pane>` (its ×).
  - State field `drawer.page.card_drawn`: whether the page painted the shown conversation's waiting card, so a key
    may answer it. Null outside a test run.
  - State fields `drawer.native.chats[k].transcript.entries[n].images` and `images_read`: how many
    images a user's message (or an `app_look`'s row) carries, and of them how many are read (drawn as thumbnails,
    `chat-image:<key>:<id>:<n>`); never their names or bytes. Absent outside a test run.
  - State field `drawer.native.chats[k].transcript.entries[n].memory`: an `agent_memory` call's row once
    done, `remembered` or `forgot`; never its note, key or section. Absent outside a test run.
  - State field `drawer.native.chats[k].transcript.entries[n].proof`: a `task_evidence` call's piece
    (`n`), where it is on the brief (`place`, null before a check) and its item's id (`row`, its
    control `chat-proof:<key>:<row>`); never the agent's words. Absent outside a test run.
  - State field `drawer.native.chats[k].transcript.cards[0].proof`: a `task_decision`'s pieces on its
    card, each tile's `n`, its pair's `before`, `old` (verified on older code) and `gone` (its copy
    gone); controls `talk:card-proof:<n>`. Never the agent's words. Absent outside a test run.
  - State field `theme`: the theme in use (`theme` setting, `themes` flag), its `name` (a file's as the settings
    write it) and the `background` everything is drawn on. Null outside a test run.
  - State field `reviews[n].rows[m].path`: a review list's file row's path from its checkout's top.
    Null outside a test run.
  - State field `repos_bar[n].name_cut`: a repository's name as drawn in its heading (`cut_text`), its box
    (`room`) and its shaped width (`drawn`). Null outside a test run.
  - State field `compose_rects`: where the open new-task box's controls were drawn, by id
    (`compose-attach`, `compose-sheet`, `compose-edge` its bottom row, `compose-tags` the row of pickers under it, `compose-start`, `picker:#`,
    `picker:>`, `picker:@`, `picker:!`, `picker:?`, `picker:~`, `picker-list` the open picker's list; `picker:%` machine, `&` its "+N", `…` those with no room, `compose-comment` and `attached-off:<n>` (an attachments' list row's ×). Sneak mode over the box
    labels only its own controls (`sneak::in_compose`).
    Null outside a test run and while the box is closed.
  - State field `offer_rects`: where an offer chip's words (`words:<pane>`) and their tooltip (`tip`,
    while it shows) were drawn; never the words. Null outside a test run.
  - State field `viewers[n].marked_rect` (drawn): where a viewer's first marked line is drawn, while
    its pane shows. Null outside a test run.
  - State field `viewers["4294967295"]` (`model::editor::DRAFT`): the editor on a message or the new-task line
    (⌃G), as a viewer's, drawn or not; in `state.viewers`, its `insets` are its wrapped lines' next rows (`id` and
    `after` the line). Absent outside a test run: only `editor` says one is open.
  - State field `viewers[n].numbers`: each of a viewer's lines on show, from 0, and the number drawn beside it. Null outside a test run.
  - State fields `viewers[n].caret_rect` and `lines_rect` (drawn): where a viewer's
    caret bar lands (its glide's end, the view at rest) and where its lines are drawn;
    `caret_glow_rect`, the glow at the edge past which the caret was scrolled (null while it shows);
    `drawn_caret_rect`, where the caret is drawn this frame (on its way it rides over the view,
    within the lines), and `trail_rect`, its trail's span (null with none: at rest, under Reduce
    Motion). Null outside a test run.
  - State fields `viewers[n].plus_rect` (the gutter's + on the caret's
    line) and `conflict_rects` (`mine`, `theirs`, `diff`: the conflict foot's buttons, while it asks)
    (drawn). Null outside a test run.
  - State field `viewers[n].threads`: where the controls of the comment thread in focus were drawn in
    the focused viewer (`reply`, `collapse`, `close`, `write_up`; `agent`, `note` while it is typed in), and each
    folded one's chip by its id (`chips`); never its words. Null outside a test run.
  - State field `city`: the code city of the first empty place on show that draws one:
    `on` (`"tab"`, `{"pane": id}` or `"rail"`, the side rail's code backdrop), `pictures` (kept, one per folder, lit files and
    size), `small` (the places too small for a city, drawing their lattice), `places`, `groups`,
    `picture` (its size in pixels), `bounds` and `scale` (where it was painted), `lit` (each lit
    building's rect), `lit_tops` (the middle of each one's top), `labels`, `failed` (why there is
    no picture), `reads`, `renders`, `paints`, `render_us`, `hovered` (the beam of the box under
    the user's pointer: `file`, `lit`, a file's `beam` its foot and dot `[x0, y0, x1, y1]`, a folder's `outline`
    (its top face's four corners), `beacon` its label's rect, `kind` a capped file's kind (`city_kinds`); null with none), `names` (each name drawn: its
    `tier`, `wall`, `folder` or `file`, and its `rect`; never the name; every one is the renderer's, `plinth`: a top folder's on its plinth, others on
    labels over their boxes, its `rect` (a plinth's em box, a label's pill) and `hidden`, a standing box in
    front of what it names: a plinth's name is hidden by a solid one, dimmed by glass; a label is drawn on top, dimmed), `spots` (a point
    over an outer district's own ground, `folder`, and over a building, `file`, for a test's pointer), `lit_beams` (each lit building's beam drawn, as `beam`), `glass` (its buildings see-through:
    `developer.city_opaque` off), `lower` (how far below the picture's middle the fitted city's is,
    a share of its height: `developer.city_frame`), `folder_colors` (how many `city_folder_colors` the
    picture's colours had), `kinds` (how many buildings drawn each kind's roof cap, `code`,
    `test`, `docs`, `config`, `data`; never a path), `changes` (the changes layer: `listed`
    and `lit`, the change's files and the buildings lit, each by `added`, `modified`, `renamed`,
    `removed`; `glows`, closed boxes glowing for a change (`change_dots` off); `dots`, with it on, a dot for each
    changed file too small to see or in a closed folder, at its own place, close ones merged (`kind`,
    `at`, `files`); `pins`, with it on, how many changed files' names stand on beams from their places (no
    other file is named), `read` how many of those the user ticked and `comments` how many comments they say; `spots`, a kind and a point over each lit
    building's top; `cursor`, the review list's cursor's beam; never a path), `first_ms` (the place laid out to its first picture painted),
    `read_us` (the last file list's read), `agents` (each agent's icon drawn: `task` (null: a session no
    task has), `rect`, `cone` (it is over a building or a searched folder, lit in the picture), `rests` (at no file: over the one it was last at, its light low), `over` (its turn is over and it needs nothing: dimmed, no light), `elsewhere` (it works in another worktree of the repository), `trail` (how many faint lines run to files it touched), `fan` `[k, n]`, `hovered`, `pulsing` (a call of it runs), `subagents` (the sub-agents it runs), `station` (its call's station, `shell`; its icon drawn at its corner where it fits), `caption` (where its call's line was drawn; never the words), `followed` (a terminal session's, followed by its file while its city shows, caught up), `effect` (what its running call draws round it: `beam`, a shell line's, falling to its building or the ground; `antenna`, a network or MCP call's, rising over it), `context` (the share of its context window used, two places, its arc drawn round it) and `context_level` (`calm`, `amber`, `red`, as the dial colours it), `mood` (what it does between calls: `thinking`, dots over it; `talking`, its reply streaming, a bubble beside it; `sent`, a message just sent to it, a ring drawing in once), `subs` (each sub-agent's icon drawn, tied to it: `rect`, `cone` (over its call's building; else in a row under its agent), `station`, `tool`, `rows`), `tool` (its call's icon: `read`, `edit`, `search`, `file` (a file call, what it does not known), `shell`, `web`.., null where it does not fit), `rows` (the green and red rows of code on its file's roof, `[added, removed]`, a read's `[0, 0]`; null with none drawn), `needs` (it needs you: its task under Needs you, or a session's card; over the file it was last at, its radar pinging)), `glimmer` (the reads' flashes, searches' sweeps and
    found files' lights playing now: `flash`, `sweep`, `found`, counts), `behind` (drawn behind its
    tab's panes: each pane that lets it show, `pane` and `opacity`; null in front), `roof` (the open roof's `parts`, how many, and
    how much they show at its size, `shown`, 0 to 1; never a name), `goto` (⌘P's
    matches lit: how many boxes, `lit` (a closed folder stands for its files), each lit building's
    beam, `beams`, and the highlighted one's, `selected`; null with none lit), `spin` (`running`, and the last
    spin's `result`: `steps`, `done`, `frames`, each frame's time from the one before as `mean`, `p50`,
    `p95`, `p99`, `max`, `over_16`, `over_33` (ms), `repeats` (frames with no new picture since the
    frame before: no new image painted, or no present on the live layer), a
    new picture from made to painted `wait_p50`, `wait_p95`, `wait_max` (0 on the live layer), a step's
    picture from its place asking to it shown (painted, or presented) `shown_p50`, `shown_p95`,
    `shown_p99`, each picture's render `render_p50`, `render_p95`, `live`, the pictures made for its place `made`, its place's paints `paints`, the new
    pictures seen there (painted, or presented) `new`, `boxes`). `counts.city_reads`: the reads, a city on show or not;
    `counts.city_beam_frames`: the frames the hovered beam's fade asked for (none under Reduce Motion);
    `counts.city_fade_frames`: the frames a place's first picture's fade-in (its grid's, else its city's) asked for, and
    `counts.city_rise_frames` those its rise painted (none at rest, none under Reduce Motion), `counts.city_rises` the rises started
    (one a folder a place shows);
    `counts.city_glides`: the glides of a new task's city pane in from where its city stood across
    the workspace (`Effect::CityGlide`; none under Reduce Motion), their frames in `city_frames`;
    `counts.city_agent_frames`: the frames an icon gliding to another file asked for (none at rest
    or under Reduce Motion); `counts.city_motions`: the marks Core Animation moves over the cities on show (a busy
    agent's ring, a call's beam or waves, a mood, a radar, a read's rows: no frame of the app's; none at rest, none under
    Reduce Motion); `counts.city_glimmer_frames` those the reads' and
    searches' effects asked for (none once they end, none under Reduce Motion). `view` (its camera: `yaw`, `pitch`, `zoom`, `pan`), `grabbed` (a drag of a
    city's camera is in flight); `counts.city_frames`: frames a camera's reset or glide asked for while easing
    back (none at rest, none under Reduce Motion). Never a path or a name; a task's title is drawn, never in the state.
    `ranges` (the commits behind it: the front row's `bars`, their `commits`, how many of those touched the change on show, `related`, how much they show at this zoom, `shown`, and the
    bar under the user's pointer, `hovered`, `lines` (the front row's) or `commits` (the back's) and its number; null with none read, or off).
    Null outside a test run and while none is on show. `OTTOSPACE_CITY_NO_GPU` (read only under
    `OTTOSPACE_E2E`) stands for a machine with no GPU: every picture fails, the lattice stays. A
    number above 1 fails only the first that many opens (`=2`), logged as `city_gpu_failed` (a streak's 1st, 2nd, 4th..);
    a `display_change` opens it again at the next picture, not after its backoff.
  - State fields `keys_known` (the ids of the key bindings the user knows) and `key_reference`
    (while ⌘/ shows: its groups' row ids, the known ids, whether Known is open, its header's
    rect). Null outside a test run: what the user's keys are used for is never on the socket.
  - `window_fixture` (`"pane"`, `"size"`, optional `"title"`, `"subrole"`, `"modal"`): a new window of
    that app pane's app, as if just seen (a test run hosts none), judged, logged and offered as a real
    one (to a slot that selects it first); its id (800001 on) is in `offers`. Put in a pane on it opens a pane with no window.
    `window_fixture_close` (`"window"`): it closed (also an `app_fixture` pane's own, as its app runs on). Outside a test run only ottospace sees an app's windows.
    `window_fixture` also takes `"identifier"` (its `AXIdentifier`).
  - `slot_windows` (`"look"`: an app's windows as a slot's look reads them) and `slot_make` (`"pane"`,
    `"slot"`: the slot dialog's Keep, as the user's act), for slots in a test run, which
    hosts no window. A slot's Bring it here then fills with a pane of no window.
  - `record_start` (`"dir"`) and `record_stop`: ScreenCaptureKit films ottospace's own window
    into `dir`, a raw BGRA file a change and `frames.jsonl` (`record.rs`), for
    `scripts/shot --record`. Outside a test run no client films the window.
  - `audio_probe_start` and `audio_probe_stop`: ScreenCaptureKit hears the app
    `OTTOSPACE_HOST_ONLY` names (the canary), with no recogniser; the stop's reply lists each
    buffer's `pts_ms`, `samples` and `rms`, to see whether silence comes as buffers. Outside a test
    run no client hears an app.
  - `pinch` (`"x"`, `"y"`, `"magnification"`, `"as"`): a trackpad pinch as the native hook
    (`ottospace_mac::magnify`) hands it over: the zoomed-out canvas or a code city zooms about it.
    Outside a test run only the user's trackpad pinches; a real pinch needs a trackpad.
  - `zoom_press`: the window's green button, pressed as the
    user would (`performZoom:`). The zoom fills the window's display instead
    (`ottospace_mac::window::zoom_asks`); refused if that hook is not in, so it never zooms the
    test's window. Outside a test run only the user's hand fills the display.
  - `modifier_flags` (`"changes": [{"at", "cmd", "others", "input_at"}]`): modifier changes as ⌘⌘'s
    listener would hear them in another app (`double_cmd`; a test run listens to no keyboard); a
    double tap says anything (Ask, `SayToggle`), without bringing the window forward. The state's
    `counts.double_cmds` counts them. Outside a test run only the user's own ⌘⌘ opens Ask.
  - `option_key` (`"down"`): Right Option alone, down or up, as the user's: dictation's key.
    Outside a test run only the user opens their microphone; a test run never
    opens one (`OTTOSPACE_DICTATE_FIXTURE`).
  - `input_method` (`"mark"`, `"selected"`, or `"commit"`): the input method's words in the field or editor with the
    keyboard, as the user's, as macOS hands them to its handler; the reply is the candidate window's
    rect (`candidate`; null in an editor), not the state. The page composer's `drawer.page.foot.marked` counts the
    marked UTF-16 units. Outside a test run only the user's input method types.
  - `display_change`: the displays changed, as macOS's reconfiguration callback says (a test
    cannot unplug one). The shell then kicks GPUI to draw again, as after a real change
    (`stall.rs`, `ottospace_mac::window::redraw`); the state's `counts.redraws` counts the kicks.
    Outside a test run only macOS says the displays changed.
  - `ui_gallery` (`"on"`, `"page"`): every component of `ui/` in every state over the window
    (`docs/ai/ui.md`), for `scripts/shot ui-gallery`; `"page":"dialogs"` or `"examples"`: the
    dialogs' parts, or a question and a form whole (`ui-dialogs`). Outside a test run no client covers the
    user's workspace.
  - `displays_set` (`"displays": [{"uid", "frame": [x, y, w, h], "scale", "visible"}]`, `visible` optional: below a made-up menu bar and Dock, `"main"`: a uid, default
    the first): made-up displays in place of the real ones from then on, sent to the core as the
    display watcher would (`Action::SetDisplays`). Leaving one out unplugs it, putting it back
    plugs it in again (`model/displays.rs`). Outside a test run only ottospace reads the displays.
  - `"repeat":true` on `key`: each key as one still held down. A key that types is a real repeat
    to `keyDown:`: `enter`, `tab`, `space`, or a character the layout types with no modifier on
    key codes 0 to 50 (`a`, `7`, `/`; not `A`). A `cmd-` shortcut, by the flag alone, is pressed as
    without `repeat` while `key_repeating()` says held. `escape`, `backspace` and arrows answer
    "no key to hold down".
- `OTTOSPACE_DICTATE_FIXTURE=<file.jsonl>` (read only under `OTTOSPACE_E2E`) is what dictation's
  mic hears: timed lines (`{"after_ms":50,"settled":"made-up words","volatile":"guess"}`) replayed
  while it is open, the rest at its close. With none, a start fails with "no microphone in a test
  run": never the mic. The state's `dictation` (target, press, start) never carries the words.
  `dictate_rects` (null outside a test run): where its `mic`, `strip`, `cancel`, `keep`, `ring`,
  the status bar's `status` and the command `card` were drawn; never the words. `dictate_card` (pane,
  stage: `ask`, `translating`, the command's risk `read`/`change`/`delete`, `confirm`, `failed`)
  never carries the words or the command. `option_key` takes `"shift": true` (⇧: as said).
- `OTTOSPACE_VOICE_FIXTURE=<file>` (read only under `OTTOSPACE_E2E`) is what every clip a remote
  device sends (`POST voice`) says: the file's text. With none, a clip fails with "no recogniser in
  a test run": never Apple's recogniser — unless `OTTOSPACE_VOICE_REAL=1` asks for it (a private instance
  a person talks to from a headset).
- `OTTOSPACE_TRANSLATE=<program>` (read only under `OTTOSPACE_E2E`) stands for dictation's translator:
  given `<words>…</words>`, the folder and the shell on its stdin, it prints one JSON line
  (`{"command","why","risk"}`). A test run that names none translates nothing: never the user's
  `claude`.
- `OTTOSPACE_MODELS=<program>` (read only under `OTTOSPACE_E2E`) stands for each runner's CLI asked
  which models it offers, with their effort levels (`models_read.rs`): given that CLI's arguments (Codex's start `app-server`)
  and its request lines on stdin, it prints the CLI's answer line. A test run that names none asks
  none: never the user's `claude` or `codex`, and the built-in lists stay.
- `OTTOSPACE_SUMMARIZE=<program>` (read only under `OTTOSPACE_E2E`) stands for the summarizer that
  names tasks (`summarize.task_names`): given `<title>…</title>` on its stdin, it prints the name; given
  `<reply>…</reply>` (a needs line), what the agent needs. A test run that names none names nothing:
  never the user's `claude`. A row's `needs` says a line shows; its words are never in the state.
- `OTTOSPACE_TASK_SUMMARY=<program>` (read only under `OTTOSPACE_E2E`) stands for the summarizer that
  briefs a task (`summarize.task_summaries`): given `<task>…</task>` on its stdin, it prints the brief's one
  line of JSON. A test run that names none briefs nothing: never the user's `claude`.
- `OTTOSPACE_SAY=<program>` (read only under `OTTOSPACE_E2E`) stands for the router of a remote
  device's `POST say`: given the fenced words, context and candidates on its stdin
  (`Model::remote_say_input`), it prints one decision's line of JSON. A test run that names none
  routes nothing: never the user's `claude`. `OTTOSPACE_SAY_WARM=<program>` stands for the router
  kept between says: each line it reads (a say, as JSON) it answers with a
  `{"type":"result","result":"<the decision>"}` line; `OTTOSPACE_BRIEFER_MODEL` names the dispatcher's model. With none, a test run keeps no router.
- `OTTOSPACE_LISTEN_FIXTURE=<file.jsonl>` (read only under `OTTOSPACE_E2E`) is a transcript's sound:
  timed lines (`{"after_ms":300,"from":"them","text":"made-up words","final":true}`) replayed as
  what was heard, and a terminal pane may then be a source (a test run hosts no app);
  `{"after_ms":100,"mic_lost":"denied"}` the mic lost as the shell would say it (`ListenMicLost`). With none, a
  test run's start fails with "no audio source in a test run": never SCK, the mic or real audio.
  `listen_end` (`"why"`: `app_quit`, `stream_failed`) ends the one on as the shell would; the state's
  `listen_lines` (the drawer's rows) and `listen_rects` (where its controls are drawn) are null
  outside a test run. See `docs/ai/transcripts.md`.
- Transcripts in a test run: the sound is `OTTOSPACE_LISTEN_FIXTURE` (made-up lines and levels;
  read only under `OTTOSPACE_E2E`), never SCK or the mic. The one exception is
  `OTTOSPACE_HOST_ONLY=<pid>`: then only that app (the canary, `{"cmd":"play"}` on its socket) is
  heard by SCK and the real recogniser. A test run never downloads the speech model and shows no
  menu-bar dot. The meter and its label are draw-only: never in the state.
- `app_fixture` (`"name"`, `"user"`): an app pane with no window (a test run hosts none), as the
  user's pick (`user`) or a client's `open_app`, for agent mode's robot and its grants. A read of it,
  once granted, finds no window. In an app-window run (`OTTOSPACE_HOST_ONLY`, no user to grant a
  level) `ax_tree` reads the canary's pane as before. See `docs/ai/agent-mode.md`.
- `ax_mode_fixture` (`"pane"`, `"already"`, `"filled"`): an `app_fixture` pane as an Electron app's,
  of a made-up process, for the extended accessibility mode: its mode on already or
  not, its tree filling after a write or not; nothing is written to any app. The state's
  `counts.ax_mode_ons` and `counts.ax_mode_offs` count the writes asked for, and `ax_mode_rects`
  (null outside a test run) where each pane's accessibility icon was drawn. In an app-window run
  `OTTOSPACE_E2E_ELECTRON` makes the canary an Electron app's, and the canary with
  `CANARY_AX_MANUAL` (`on`/`off`) answers `AXManualAccessibility` and counts writes (`manual` in its
  state). See `docs/ai/pick-and-app-profiles.md`.
- `OTTOSPACE_E2E_WEB` (read only under `OTTOSPACE_E2E`): a test run
  starts Chromium, its profile in the folder
  `OTTOSPACE_HOME` names (none named: no browser). `cargo e2e` sets it for every test that names a home:
  Chromium draws conversations and the new-task box. Without it a test run starts none, and a web pane
  says so. `fails` stands for a Chromium that did not start: a conversation says so, and offers Relaunch
  (`chromium-relaunch`; a test run only quits).
- `OTTOSPACE_E2E_WEB_SPACES` (`127.0.0.1:38931=public`, read only under `OTTOSPACE_E2E`): that server's pages
  are the internet's to Chromium, so their requests to this Mac ask first (Local Network Access).
- `OTTOSPACE_E2E_SLOW_PAGE` (read by the e2e tests, set by `macos.yml` and `reliability.yml` alone): the runner cannot
  draw the page at 60 Hz, so its two timing tests measure against a short transcript's scroll there
  (`slow_page`). Unset, 60 Hz's limits hold.
- `OTTOSPACE_E2E_NO_PRESENT` (read by the e2e tests, set by `macos.yml` and `reliability.yml` alone): the
  runner's VM Metal gives every frame a presented time of 0 (none shown, all dropped), so the city's
  frame tests count frames handed there and take no saved freeze (judged by frames shown) as one (`says_shown`). Unset, frames shown count.
- `OTTOSPACE_E2E_WEBRTC_STAYS` (read only under `OTTOSPACE_E2E`, by the web helper): a page of ours'
  renderer skips taking WebRTC out, as an eval that runs nothing would. Unconfirmed, it quits before
  the page's first script with status 77 (`WEBRTC_EXIT`), and the page says it stopped for safety
  (`bin/web_helper.rs`). It also proves the mark (`web_scheme::OURS`) still reaches the renderer: an
  unmarked page would draw. The state's `page_stops` lists each page of ours whose renderer ended
  (`pane`, null the drawer's; `stop`: `webrtc`, `crashed` or `silent`; `reload`; `end`), never its address.
- `OTTOSPACE_E2E_PAGE_HOLD` (a file, read only under `OTTOSPACE_E2E`): the conversation's page is not opened while
  it exists, for what stands in its place: `drawer.page.loading` after 1 s, a `silent` stop after 10 s.
- `OTTOSPACE_E2E_FRAMES_LOST` (`once` or `always`, read only under `OTTOSPACE_E2E`): a conversation's page paints no
  more once laid out, as when Chromium stops painting it; `once`: but one opened again. Such a page opens
  again by itself after 2 s, once (`counts.page_reopens`, test runs only; the event log's `page_lost`), then stops as `silent`.
- `scripts/typing-latency --loaded --no-record` measures New Task script delivery, DOM updates,
  animation callback and Chromium paint.
- `scripts/chat-latency --bin <web bundle>` times the conversation page
  (clicks, keys, first show, reopen, frames at rest): `OTTOSPACE_CHAT_TRACE=<file>` makes the app and
  the page append each stage there, and `OTTOSPACE_INJECT_NO_DRAW` draws no frame around a `mouse`
  request's events, as real input. See `docs/ai/web-conversation.md`.
- `OTTOSPACE_REDUCE_MOTION` (read only under `OTTOSPACE_E2E`) stands for the system's Reduce Motion
  in Done's seal. `counts.seal_frames` and `counts.seal_confetti_frames` count the frames of Done's
  seal and of its confetti (`seal.rs`), and `counts.repo_pulse_frames` for a Repos
  dot's commit pulse; `counts.repo_pulses` counts the pulses (none under Reduce Motion);
  `counts.overlay_frames` for a side overlay's slide out of its rail and back (`overlays.rs`);
  `counts.zoom_frames` for zoom-out's zoom both ways (`zoom.rs`);
  `counts.editor_frames` for the editor's caret glide and eased scrolls (`viewer.rs`, `glide`);
  `counts.shimmer_frames` for a working line's sweep (`ui::shimmer`): none at rest;
  `counts.space_pulse_frames` for a working space's mark breathing on the top row (none while none
  works); `counts.breath_frames` for a waiting task's dot breathing (a background task runs, its turn over;
  not the page's: none once none waits); `counts.ghost_frames` for the ghost cursor's glides (`ghost.rs`, `ghost_cursor`: none at
  rest). The state's `act_rects` (null outside a test run) gives each pane's ghost cursor drawn:
  its tip (`cursor`), its act's `target` (null: the header), where it is bound (`to`) and its `mark`.
- A feature is done when both loops cover it. Extend `Request` and the state snapshot when a test
  needs to drive or read something new.

## CI

- A pull request takes no macOS runner by default (an installer change still runs `scripts.yml` on
  one): they are scarce. `.github/workflows/ci.yml`'s
  `check`, on pull requests, `merge_group` and pushes to `main`, on `ubuntu-latest`: `cargo fmt -p
  ottospace -p ottospace-core -p ottospace-sessions -p ottospace-agents -p ottospace-routines -p ottospace-remote -p ottospace-link -p ottospace-moves -p ottospace-worker-core -p ottospace-worker -p ottospace-worker-window --check`, `cargo clippy --
  -D unused -D unreachable_pub` on the seven pure crates and `ottospace-moves`, for Linux (there `ottospace-worker` too) and again with `--target
  aarch64-apple-darwin` (no link, no Apple SDK; there `ottospace-worker` too), and for `x86_64-pc-windows-msvc` (no link; there `ottospace-worker` too, not its window, whose GPUI build needs Windows' tools) (errors and unused code fail, other warnings do not;
  locally unused code only warns; a `pub` the crate root cannot reach: make it `pub(crate)`),
  `cargo machete --with-metadata` (an unused dependency fails), `cargo test` of the pure crates and
  `ottospace-worker` (its loopback tests too), and a static link of the worker (`x86_64-unknown-linux-musl`).
- What `check` does not prove: that `ottospace-mac` and the shell compile (their build scripts run
  `swift build` against Apple's frameworks; GPUI's run `cc` and `bindgen` over the SDK), their
  clippy and unit tests, `cargo e2e`, `cargo e2e-apps`. Those run in
  `.github/workflows/macos.yml`, the one macOS job, on every push to `main` and on a pull request
  that asks.
- `macos.yml`, one build: the app the e2e tests run (`.github/actions/web-bundle`), clippy `-D unused` over the workspace and `-D unreachable_pub` on
  `ottospace-mac`, `cargo test --workspace`, the remote worker's tests as their own step (worker-core,
  its unit tests and `tests/loopback.rs`; Linux's run in `check`), `cargo e2e` under cargo-nextest (`.config/nextest.toml`:
  up to three tries, a test that passes on a retry is listed as flaky), then `cargo e2e-apps` (after e2e, never beside it: it takes the keyboard). Each
  suite is a step that does not stop the next; the last step fails the job if any failed, and the
  summary lists each suite's outcome and the failed tests.
- On `main`, `ci.yml` calls it on every push (a newer push cancels the older run, so a burst of
  merges tests the newest tip). While it or `check` fails, `main-red` keeps one issue of its own (never one a person opened), "main is red":
  the failed tests and `git log <last green>..HEAD`; it closes when both pass again and opens again at the next red (a re-run of an
  older push leaves it alone) (`issues: write` and
  `actions: read` on that job only). A red main is fixed before more lands.
- On a pull request, `.github/workflows/e2e.yml`, by label: `pr-e2e` runs `macos.yml` with the e2e
  tests `scripts/e2e-for` selects from the diff (all of them when the diff reaches every test), no
  app-window suite; `pr-e2e-apps` adds `cargo e2e-apps`. One job either way. Another label tests
  nothing. Not a required check.
- Unused code is deleted, or its `cfg`/visibility fixed. A library's `pub` item that no crate uses
  is not caught: make `pub(crate)` what only its own crate uses. `#[allow(dead_code)]` only with a one-line
  reason; a machete false positive goes in `[package.metadata.cargo-machete] ignored`, with one.
- `.github/workflows/reliability.yml`, nightly and by hand: `cargo e2e` and `cargo e2e-apps` five
  times each, tallied; each `cargo e2e` run a job on its own runner (a VM loses its GPU about 2 h
  in), their folders tallied together; `cargo e2e-apps`' runs on one. The nightly run keeps the issue "Flaky tests", one of its own (never one a
  person opened; `issues: write` on that job only); a run by hand writes its body to the summary
  only. Never on pull requests.
- A change that touches only `docs/`, `site/`, `README.md`, `AGENTS.md`, `DEVELOPMENT.md`, `ARCHITECTURE.md` or `LICENSE` runs no
  workflow on the pull request but `pr-title.yml`. Such a pull request has no other checks to wait
  for (the merge queue still runs `ci.yml` and `duped.yml`), and after such a push `main-latest`
  trails `main` by docs commits.
- `ci.yml` and `duped.yml` also run on `merge_group` (the merge queue), with no path filter: the
  queue tests every pull request, on Linux only (`check`). Its ref (`gh-readonly-queue/...`) is its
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
- `.github/workflows/duped.yml`, on pull requests (not docs-only ones), on `ubuntu-latest`:
  `duped check --base origin/<base>` (a merge group: its `base_sha`; the release binary, pinned by version and checksum) fails on an
  added helper identical to one already there, or an identical file of 10 lines or more. A deliberate
  copy goes in `duped.json` (never also a `duped.toml`: duped refuses both), with a `reason` that
  says why the two must stay separate. A new release: change `DUPED_VERSION` and `DUPED_SHA256` together.
- `.github/workflows/deps.yml`, on pull requests that change `Cargo.lock`, a `Cargo.toml`, `deny.toml`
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
  2. Its evidence (before and after pictures, or the command's output) is in the body.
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
- `scripts/dmg/build <app> <out.dmg>` packs the web app into the DMG `package.sh` publishes
  (dmgbuild, pinned by hash). Its window's picture is generated: change `scripts/dmg/background.svg`
  and run `scripts/dmg/background.sh`.
- `crates/ottospace/assets/ottospace.icns` is generated: change `assets/icon.svg` (and `icon-small.svg`, the 16 and 32 pixel sizes) and run `scripts/icon.sh`, do not edit it.

## Docs

- `README.md` is the front page: the pitch, install, setup and links. Keep it short. Detail lives in
  `docs/reference.md` (status tables and roadmap, keys, panes, settings, `ottospace ctl`, hosting, the list
  of design docs), `docs/install.md` (`osi`, other builds, the app bundle), `DEVELOPMENT.md`
  (building, tests, CI, releasing) and `ARCHITECTURE.md` (core and shell, crates, trust boundaries). A new key, setting or capability goes in `docs/reference.md`.
- `site/` is the static site (`index.html`, `docs.html`, `shots/`), deployed to GitHub Pages by
  `.github/workflows/pages.yml`. Keep it in step with README's claims: when one changes, change the
  other, and `site/docs.html` in step with `docs/reference.md`. Neither presents a roadmap item as
  available.
- `docs/cheat-sheet.md` — one page for daily use. Update it when a key, a section or a setting changes.
- `docs/ideas/<n>-<name>.md` — Bryan's own notes. **Never edit, move or reformat.** Read-only input.
- `docs/ai/<n>-<name>/` — AI-derived output for that note: plans, refinements, research.
  e.g. `docs/ideas/1-initial-brainstorm.md` → `docs/ai/1-initial-brainstorm/plan.md`.
  Plan changes go here, never back into `docs/ideas/`.

## Style

- Format with `cargo fmt` (`rustfmt.toml`: 120 columns).
