# Developing ottospace

Front page: [README](../README.md). What the app does: [reference.md](reference.md).
Architecture rules and the test loops in full: [AGENTS.md](../AGENTS.md).

## Build from source

Requirements:

- macOS 15 or later.
- Rust 1.100 or later: `rust-version` checks rustc; Cargo before 1.100 ignores the dependency cooldown.
- The two permissions in [the reference](reference.md#requirements-and-permissions).
- Xcode 26 (Swift 6.2) for Parakeet: its first build fetches FluidAudio (pinned in
  `crates/ottospace-mac/swift/listen/Package.resolved`) and a 94 MB binary it never links. An older
  Swift builds without Parakeet.

Build and run:

```sh
git clone https://github.com/bryan-uipath/ottospace
cd ottospace
cargo run -p ottospace
```

A window opens. Press ⌘D to open a terminal pane. With another ottospace running, it is brought
to the front instead: run this one with its own folder, `OTTOSPACE_HOME=/tmp/dev cargo run -p ottospace`.

## The `ottospace` command

```sh
cargo install --path crates/ottospace --bin ottospace
ottospace
```

This puts `ottospace` on your `PATH`. It shows its icon in the Dock without an app bundle,
and uses the permissions of the terminal you run it from.

## Build the app

```sh
scripts/bundle.sh
open target/release/bundle/ottospace.app
```

This builds a release binary and wraps it as `ottospace.app` with the icon, so it has a Dock icon
and its own identity.

- Permissions attach to the app, not the terminal: macOS asks for Accessibility and Screen
  Recording for ottospace itself.
- The signature is ad hoc, so each rebuild is a new identity to macOS and you may have to grant
  both again. A stable identity needs a signing certificate, which the script does not set up.
- Opened from Finder or the Dock, terminal panes start in `/`, not your home directory.

### With web panes

```sh
brew install cmake ninja
scripts/web-bundle      # first run downloads CEF 158 (~135 MB) into ~/.cache/ottospace/cef-158
open target/web/ottospace.app
```

`CEF_PATH` names another folder of CEF 158's binaries (an Intel Mac needs one: the download is
Apple silicon's); one whose `include/cef_version.h` names no or another version is refused. Quit an
installed ottospace first, or give this one its own `OTTOSPACE_SOCKET`.

A dev build with `--features web`: Chromium (CEF) draws web panes. Its framework
and five helper apps sit inside the bundle (`target/web/ottospace.app`, ~500 MB); a bare binary
cannot load them, so `cargo run` and `cargo e2e` build no browser. Chromium starts with the app
when the flag is on, its profile in `~/.ottospace/web`. Its helpers run in Chromium's sandbox.
`build-web.yml` builds it in release (`scripts/package.sh --web`) on main and on a pull request
with `pr-build-web`: the run's artifact `ottospace-aarch64-apple-darwin-web`, kept 5 days. A build
of main is also added to the `main-latest` prerelease (`BUILD-web`, `SHA256SUMS-web`).
`osi install main` installs it (`docs/install.md`).

`scripts/icon.sh` regenerates the icon from `crates/ottospace/assets/icon.svg`, and from
`icon-small.svg` (heavier lines) for the 16 and 32 pixel sizes. It needs Google Chrome.

## Tests

```sh
cargo test   # core unit tests. No window.
cargo e2e    # launches the app and drives it over the socket.
cargo e2e-apps   # hosts real windows of the canary test app; needs both permissions.
```

The property tests run seeded random sequences of actions. The long run is
`cargo test -p ottospace-core --release -- --ignored random_actions`. `OTTOSPACE_PROP_SEED=<n>`
runs one sequence again, and `OTTOSPACE_PROP_WORKERS=<n>` caps each property test's threads (every
core by default; `nice -n 15` and 4 workers leave the machine usable).

Terminal panes run your login shell. Set `OTTOSPACE_SHELL` to run another program instead (the
tests use `/bin/sh`). `cargo install` also installs the test app; use `--bin ottospace` to skip it.

`cargo e2e` is an alias in `.cargo/config.toml`. Each test opens a window on a private socket. It
sets `OTTOSPACE_E2E`, which turns window hosting off, so tests never touch your real windows.

### When an e2e test fails or is flaky

Design: [docs/ai/e2e-reliability.md](ai/e2e-reliability.md).

- In a test run, a reply that carries the state waits until a frame has drawn what the request
  did, so its `bounds` are never of the layout before. `frame` in the state has the numbers.
- A failed test writes a folder under `$OTTOSPACE_E2E_OUT` (default `$TMPDIR/ottospace-e2e`),
  `failures/<test>-<pid>/`, and its panic message names it: `summary.txt`, `state.json`,
  `timeline.jsonl` (every request, its time and frame numbers), `trace.jsonl` (the app's own
  events), on a timeout `sample.txt` (where every thread of the app was), and `screenshot.png`
  when the window server allows it. `results.jsonl` beside it holds each test's times and waits.
- `scripts/e2e-for [<base>]` (default `origin/main`) lists the e2e tests your change can affect,
  each with why it was picked; `--run` runs them one at a time under nextest, `--ci-size` at CI's
  window (`OTTOSPACE_E2E_WINDOW=1024x674`; CI's screen is 1024 wide). A path its table
  (`scripts/e2e-for.areas`) does not know gives the full-suite command instead, and `--run` runs
  the full suite; a change no test reads (docs alone) picks none, and its summary says so. `--run`
  builds first, then holds the machine's one e2e slot (a lock in `~/.cache/ottospace/e2e-for`,
  shared by every checkout) for the tests; it exits 2 on a taken slot, a locked screen or an e2e
  run started without it. `--wait` waits in line instead (smallest selection first; after 20
  minutes waiting, by arrival), one line saying for what. A pull request merges on the smoke set,
  `scripts/e2e-for --smoke --run --wait --ci-size`, its summary pasted: main's run and the nightly
  one catch the rest. For a risky change, drop `--smoke`.
- `OTTOSPACE_E2E_WINDOW=<w>x<h> cargo e2e -- <test>` runs one test at another window size.
- `scripts/e2e-repeat 5 [filter]` runs the suite 5 times and tallies each test's failures,
  the slowest tests and the slowest waits (`--apps` for `cargo e2e-apps`, which takes the
  keyboard: prefer the Reliability workflow). `scripts/e2e-report <folder>` tallies again.
- `ottospace ctl '{"cmd":"trace"}'` reads the trace of any running app. `OTTOSPACE_TRACE=1` also
  writes it to `~/.ottospace/trace.jsonl` on a panic or on `kill -USR1`.

### A quiet code city

`ottospace city-replay <session.jsonl> [--dir <checkout>]` replays a Claude Code session's file
through the live chat's path (`Wire::read`, the model's `city_at`, the plan's placing) and prints,
for each call, where the agent's icon floats, what is lit, the reads and searches glimpsed, and
why a call gave the city nothing. Read-only. See `docs/ai/code-city/agents-live.md`.

## Screenshots and recordings

Every pull request shows evidence (AGENTS.md, "Pull requests"). `scripts/shot` takes the pictures:

```sh
scripts/shot tasks chat                 # .shots/<scenario>/<shot>.png
scripts/shot terminal-copy --record     # also .shots/terminal-copy.gif and .mp4 (needs ffmpeg)
scripts/shot --compare origin/main calendar   # .shots/before, after, compare; prints a snippet
scripts/shot --list
```

It builds this tree (or takes `--bin`), starts a private instance (`OTTOSPACE_E2E`, its home and
socket in a fresh temp folder, the agents crate's stand-ins as `claude`/`codex`, no apps, no
repositories of yours), runs the scenario, takes its window by window id with `screencapture
-l` (never a screen region), and removes the folder. `.shots/` is ignored by git: upload the
pictures with the `pr-image-upload` skill, never commit them.

- **The window's whole picture.** A test window sits at a free corner with a sliver on screen.
  `screencapture -l` still takes all of it: the window server keeps the window's own picture.
  The sliver is what keeps GPUI drawing (a window nothing of which shows is not drawn). A
  locked screen draws nothing: the script stops and says so, and refuses a picture of one
  colour or with most of it see-through.
- **Size.** The window is 1400x900 points where the screen has room: 2800x1800 pixels on a
  Retina screen. A hosted runner's screen is 1024x768, so there it is 1024x674. Both sides of a
  compare run on one machine, so their pictures always match.
- **When.** A state reply waits for the frame that draws its request; each shot waits for that,
  then 150 ms for the window server.
- **Recordings.** `--record` films the window with ScreenCaptureKit through the test-only
  `record_start`/`record_stop` requests (AGENTS.md, "Tests"): a frame per change, timed by the
  app, resampled to a steady 30 fps MP4 and a 15 fps GIF. A debug build draws motion at about
  20 frames a second. While it records, `screencapture -l` sees only the sliver, so a shot then
  comes from the recording's last frame, at one pixel a point. A `measure` step adds each frame's
  brightness in a rect and its change from the frame before (`<scenario>.frames.tsv`), and says the
  jumps and one-frame flashes: `scripts/shot city-first --record` measures a city's first show.
- **Compare.** `--compare <ref>` builds the ref in a temporary worktree with its own target
  folder (a clone of this one's), runs the same scenarios with the same fixtures on both, and
  writes one labelled side-by-side per shot. A scenario that fails on the base (its view did not
  exist) gives an "after only" picture. `--bin-before`/`--bin-after` skip the builds.
- **Flags.** Shots are taken with your active feature flags (the names set true under `features`
  in `~/.ottospace/settings.json`, or `$OTTOSPACE_HOME`'s; nothing else of it is read) plus those
  the scenario turns on; the body names them (each scenario's `flags:` line). `OTTOSPACE_FEATURES`
  replaces yours, `--no-my-flags` drops them, and a flag the build lacks (a compare's base) is left out.
- **Local only.** No CI takes a pull request's before/after pictures: run `--compare` against the base on your machine, screen
  unlocked, and upload them with the `pr-image-upload` skill.
- **Its test.** `scripts/test-shot.sh [binary]`: one scenario, a compare of a build with itself,
  and nothing left in `$TMPDIR`. It needs a screen that draws: run it locally.

### Adding a scenario

`scripts/shots/<name>.jsonl`: control-socket requests, one a line, and the script's own steps.
A folder `scripts/shots/<name>/` is copied into the instance's folder first (`home/settings.json`,
`repos/`, `fixtures/` for the stand-in `claude`); `_git` there becomes `.git`. `{ROOT}` (that
folder), `{REPO}` (the checkout), `{NOW+3600}` (an ICS time from now) and `{TODAY+34200}`
(09:30 today, local: what must fall on today whatever the hour) are filled in.

| Step | Does |
|---|---|
| `{"cmd":..}` | a request; it must answer `ok` |
| `{"shot":"name"}` | waits for the frame, takes `name.png` |
| `{"click":"task:1"}`, `{"hover":"task:1"}` | the user's pointer on a named control (`"at":[0.3,0.5]`), or on a rect of the state: `{"hover":{"rect":"calendar.band.blocks.2.rect"}}` |
| `{"drag":{"rect":"drawer.body"},"at":[0,0.5],"by":[150,0]}` | the user's drag from a control or a rect of the state, by points (here: the drawer's edge, 150 narrower) |
| `{"until":"drawer.native.chats.1.transcript.cards","len":1}` | waits on the state (`"is"`, `"len"`, or there at all) |
| `{"settle":500}`, `{"sleep_ms":700}` | waits |
| `{"record":"start"}`, `{"record":"stop"}` | what `--record` covers (default: all of it) |
| `{"measure":"city.bounds"}` | with `--record`: each frame's brightness in that rect of the state, its jumps and flashes |
| `{"write":"home/settings.json","text":"{}"}` | a file in the instance's own folder, as an editor saves it |
| `{"env":{..}}` | first line only: more environment for the instance |
| `{"controls":true}`, `{"print":"repos_bar"}` | prints the named controls, or a part of the state, while writing one |

Name controls and read the state; never pixel positions, which move with every layout change.
Requests a client is refused (keys and clicks that are the user's) take `"as":"user"`, which
answers in a test run only. Made-up content only.

## Benchmarks

`scripts/bench` measures startup, memory and CPU on private test instances (`scripts/shot`'s:
`OTTOSPACE_E2E`, home and socket in a fresh temp folder, `/bin/sh` terminals, made-up content):

```sh
scripts/bench                        # this tree: .bench/bench.json and bench.md
scripts/bench --compare origin/main  # the base and this tree, alternating; prints the deltas
scripts/bench --release --runs 20    # release builds, more launches
scripts/bench --panes --release      # the side panes alone (about 40 s with --bin)
```

It builds the dev profile by default, as CI does: CI's Rust cache holds the dev build's
dependencies (`shared-key: e2e`), so a pull request rebuilds only the workspace's crates, twice.
A release build of GPUI from nothing takes too long for every pull request. Dev numbers are slower
than a user's; compare them with each other, not with a release build.

| Number | What it is |
|---|---|
| startup, warm | process start until the socket answers and a frame is drawn (`frame.number` > 0). Median and p90 of `--runs` (10) launches, after one unmeasured |
| startup, cold | the same, the first launch of a fresh `cp -c` copy of the binary at a new path: none of its pages cached, no launch closure for it. The system's own libraries stay cached (dropping those needs root `purge`), so this is "first launch after a build", not after a reboot. `--cold-runs` (5) |
| startup, 50 sessions | the same, with a home of 50 made-up Claude Code and Codex sessions in 5 repositories, 12 tasks and a saved layout of 3 tabs and 6 terminals |
| then the sessions listed | with that home, until the Tasks section, opened on Elsewhere, lists them |
| RSS, footprint, idle | resident size and `phys_footprint` (what Activity Monitor shows as Memory), 5 s after start |
| RSS, footprint, 8 terminals | after 8 terminals each printed 5000 lines of scrollback |
| CPU, idle | the app's CPU over 30 s with nothing moving, 100 = one core; with its wakeups a second, frames drawn ( 0 at rest), and the tick's runs (`counts.ticks`: each frame for a second after the first request, then about one a second) |
| CPU, streaming | over 10 s while one terminal prints about 2500 lines a second: a fixed load |

| side panes | a frame (render to paint, on the main thread) with each side pane open, over 114 checkouts, 307 tasks and 50 sessions, p50 and p95, by stage. A release build's p95 stays under 10 ms |

The hot spots, and what times each:

| Hot spot | Command |
|---|---|
| the side panes | `scripts/bench --panes` |
| the code city | `scripts/bench` (its picture, motion and spin) |
| a terminal's typing, the editor's | `scripts/bench` |
| the task's conversation (web) | `scripts/chat-latency --bin <web bundle>` |
| the new-task box (web) | `scripts/typing-latency` |

Memory and CPU come from `proc_pid_rusage` of the app's own pid, never its terminals' shells.

Thresholds (`THRESHOLDS` in the script), past which `--compare` exits 1 and CI's job is red: a
startup median +20% and +50 ms, RSS +25% and +10 MB, idle CPU above 2% of a core and a point more
than the base, a side pane's frame p50 +25% and +2 ms (in release, its p95 above 10 ms). A startup past its threshold runs a second round of launches and fails only if it
is past it in each round. Exit 2: the bench itself failed (a build, a timeout), not a regression.

Noise. Both sides run on one machine, alternating, so drift falls on both. On an M-series Mac, two
runs of `main` against itself differed by at most 4% on startup medians, 7% (13 MB) on RSS with 8
terminals and 0.2 points of idle CPU. A hosted runner is far noisier: one launch takes 345 to 1090
ms, and a run of identical code once came out +20% on warm startup. So CI launches 20 (cold: 10)
times a round. A red bench is not a required check: whoever merges says in the pull request
whether the regression is real and accepted.

### Typing latency

Use a release web build on the same Mac and display for both revisions. Record refresh
rate, window size, power mode and competing builds. Alternate which revision runs first.
The benchmark types synthetic keys into a private terminal and New Task.

```sh
scripts/web-bundle --release
scripts/typing-latency --loaded --keys 24 --no-record
scripts/typing-latency --loaded --keys 24
scripts/typing-latency --lattice --keys 24 --no-record
scripts/typing-latency --repos 200 --keys 24 --no-record
```

The loaded workspace includes Tasks, a city and a web conversation. The lattice run
removes the city GPU work. Compare 12 and 200 rows with the same sidebar flag to
isolate list costs. Also try `--changes`, `--tasks`, `--agents` and `--skills`.

* Start without recording. Compare dispatch, time waiting for a render, and frame
  work. Add layout and prepaint to the comparison when deferring row construction.
  Build subtotals overlap. The socket round trip includes test overhead.
* Record to check visible echoes. This needs Screen Recording and several GB free.
  `dispatch to shown` ends at the first matching captured frame, sampled at most
  60 times per second. Hardware key delivery and display scanout are outside it.
  Report matched keys, median, p95, maximum, dropped presents and stalls. If capture
  falls behind or misses echoes, repeat under lighter load before comparing tails.
* A fast render can still arrive late. For web fields check DOM to animation callback,
  callback to Chromium paint, then the wait for GPUI. A page acknowledgement alone
  cannot identify the displayed pixels. See the [investigation](ai/typing-latency.md).
* If captured echoes lag despite fast renders, run the [paired Metal probe](ai/typing-latency.md#comparing-display-sync)
  in both orders. It isolates presentation with a simple color change. Compare it
  against its own baseline, separately from the [loaded app results](ai/typing-latency.md#display-sync-under-load).

For a regression in everyday use, compare [log batches](reference.md#the-log) across
builds. Group `typing_frames` by surface and check sample counts and missing timestamps
alongside p95. The next frame can contain unrelated animation. Use `workspace_frames`
by sidebar to see if layout or another stage grew on the slowest frame. The stage
breakdown there uses microseconds. Confirm a suspected regression with the same
fixture before attributing it to a key or sidebar.

```sh
jq -c 'select(.ev == "typing_frames" or .ev == "workspace_frames")' "${OTTOSPACE_HOME:-$HOME/.ottospace}/log"
```

## Crates

| Path | Role |
|---|---|
| `crates/ottospace-core` | State and rules: `Model::update(Envelope { action, origin }) -> Vec<Effect>`. Split tree, key encoding. No I/O |
| `crates/ottospace-mac` | macOS calls: AX window control, SCK lookup, display geometry, HID clicks, crash recovery |
| `crates/ottospace-sessions` | Reads Claude Code and Codex session files, read-only: sessions of a directory, events, snapshot. See `docs/ai/sessions.md` |
| `crates/ottospace-agents` | Speaks to Claude Code (`claude -p`, stream-json) and Codex (`codex app-server`) in their structured modes: starts, sends, reads events. Not wired into the app yet. See `docs/ai/agent-runners.md` |
| `crates/ottospace-routines` | Reads routine files (ottobot's skill format) in `~/.ottospace/routines`, read-only, and each cron's next fire. See `docs/ai/routines.md` |
| `crates/ottospace-link` | Remote workers' link: frames, Noise handshakes, pairing rules, wire messages. Pure; not wired into the app yet. See `docs/ai/remote-workers/plan.md` |
| `crates/ottospace-worker-core` | A remote worker's rules: policy and its decisions, the job journal's table, leases, pending approvals. Pure; `ottospace-worker` runs on it. See `docs/ai/remote-workers/plan.md` |
| `crates/ottospace-worker` | The remote worker's binary (macOS and Windows): pairing at its console, the dialer, the job journal, the runner under a guard (Windows: a Job Object), ending a job's processes, a control socket (Windows: a named pipe). Tested over loopback against a small main (`tests/loopback.rs`) |
| `crates/ottospace-worker-window` | The remote worker's window (GPUI, macOS and Windows): pairing, the policy editor, jobs with Stop, Remove a main, the lock. Talks to the running worker over its control socket |
| `crates/ottospace` | The app: GPUI views, terminal, control socket, `ctl` client. Turns input into `Action`s, carries out `Effect`s. The network only to read the calendar feed (`calendar_ics`), through `/usr/bin/curl`, `https:` only, and the open and closed pull requests of listed GitHub repositories, through the user's `gh` (`repos_prs`; `prs.rs`), read-only, a fixed argv; and, started only by the user, listing the user's repositories and cloning one the user chose, through the user's `gh` (`clone.rs`), each a fixed argv |
| `sdk/` | TypeScript client for the control socket: [`sdk/README.md`](../sdk/README.md). Tests: `npm test` in `sdk/`, after `cargo build -p ottospace` |
| `harness/` | Local input test page (`python3 -m http.server 8765 -d harness`) |
| `docs/` | Design notes |

## CI

- `.github/workflows/ci.yml`'s `check`, on pull requests, the merge queue and pushes to `main`, on
  Linux: `cargo fmt --check` on the formatted crates; on the four pure crates `cargo clippy -- -D
  unused -D unreachable_pub`, for Linux, `aarch64-apple-darwin` and `x86_64-pc-windows-msvc`
  (checked, not linked), and `cargo test`; `cargo machete`; the SDK's type check and the tests that need no app. A pull
  request takes no macOS runner unless labelled (an installer change still runs `scripts.yml` on one). `check` does not compile `ottospace-mac` or the
  app: their build scripts need Apple's SDK (Swift bridges, `cc`, `bindgen`), which is not put on
  a Linux runner.
- `.github/workflows/macos.yml`, the one macOS job: clippy over the workspace, `cargo test
  --workspace`, the remote worker's tests (worker-core, its unit and loopback tests) as their own
  step, `cargo e2e` under cargo-nextest (a failed test is tried twice more, and one that
  then passes is listed as flaky in the summary, with the slowest tests and waits; failure folders
  are an artifact), the SDK's tests against a private instance, then `cargo e2e-apps`. One build;
  each suite runs though an earlier one failed, and the summary names the failed tests. On every
  push to `main` (`ci.yml` calls it; a newer push cancels the run). While main's or `check` fails, the issue
  "main is red" lists the failed tests and the commits since the last green run; it closes itself.
- `.github/workflows/e2e.yml`, on pull requests with the label `pr-e2e`: `macos.yml` with the e2e
  tests `scripts/e2e-for` selects from the diff (all of them when the diff reaches every test), no app-window
  suite; `pr-e2e-apps` adds it. Otherwise a pull request's e2e evidence is a local `scripts/e2e-for`
  run's summary in its body.
- `.github/workflows/e2e-web.yml`, on pull requests with the label `pr-e2e-web`: builds the web bundle
  and runs the e2e tests that need it, `OTTOSPACE_E2E_WEB_BIN` naming its binary (the conversation's
  page; a web pane's file, `in_chromium`). `cargo e2e` is the lite build: there they skip. Locally:
  `scripts/web-bundle`, then `OTTOSPACE_E2E_WEB_BIN=$PWD/target/web/ottospace.app/Contents/MacOS/ottospace
  scripts/e2e-for --run --wait` on a change that reaches the page (`e2e-for` selects from the diff;
  on a clean checkout it selects none: add the label instead).
- `.github/workflows/windows.yml`, on pushes to `main` and by hand (`gh workflow run windows.yml
  --ref <branch>`): `cargo test` of the pure crates and the worker's (loopback included) on
  `windows-latest`, the worker's clippy, its window launched and pictured, then both in release,
  zipped (the artifact `ottospace-worker-windows`); main's replaces the `worker-windows-latest`
  prerelease's assets. Pull requests take none.
- `.github/workflows/app-windows.yml`, by hand: `cargo e2e-apps`, or one test repeated.
- `.github/workflows/reliability.yml`, nightly and by hand (`repeat`, `test`): `cargo e2e` and
  `cargo e2e-apps` five times each, tallied: each `cargo e2e` run on a runner of its own, then
  tallied together; `cargo e2e-apps`' runs on one. The nightly run keeps the issue "Flaky tests", one it
  opened (never one a person opened); a run by hand writes its body to the summary only.
- `.github/workflows/build.yml`, on pushes to `main` and on pull requests with the label
  `pr-build`: tests the installer and packages a build. On `main` it publishes the `main-latest`
  prerelease. `osi install pr <n>` adds the label.
- `.github/workflows/scripts.yml`, on pull requests that change `install.sh`, `scripts/osi`,
  `scripts/test-osi.sh` or `scripts/package.sh`: tests the installer.
- `.github/workflows/pr-title.yml`, on every pull request, docs-only ones too: fails a title that
  is not `type(area): summary` (`feat`, `fix`, `perf`, `refactor`, `test`, `docs`, `ci`, `build`,
  `chore`; see `AGENTS.md`). Not a required check.
- `.github/workflows/duped.yml`, on pull requests (not docs-only ones) and `merge_group`, on Linux:
  `duped check --base origin/<base>` (a merge group: its `base_sha`) fails when the change adds a helper identical to one
  already there, or an identical file of 10 lines or more. A deliberate copy is acknowledged in
  `duped.json`, with a `reason` saying why the two stay separate. The
  release binary is pinned by version and checksum. Run it locally with
  `duped check --base origin/main`.
- The Rust build cache: `macos.yml` saves one, on `main` only; its `pr-e2e` runs, `app-windows.yml`,
  `bench.yml` and `reliability.yml` read it (`shared-key: e2e`) and save none. `check`
  (Linux) and `build` keep their own.
- `.github/workflows/bench.yml`, on pull requests with the label `pr-bench` that change a crate, `Cargo.lock`,
  `scripts/bench`, `scripts/shot` or the shots fixtures it copies: `scripts/bench --compare` against the base branch's tip (the pull request merged into it after), the table
  in the job summary, the JSON as an artifact (see "Benchmarks"). Nightly and by hand on `main`:
  this tree alone, the JSON kept 90 days for trends.
- `.github/workflows/deps.yml`, on pull requests that change `Cargo.lock`, a `Cargo.toml`,
  `deny.toml` or the workflow, and weekly on `main`, on Linux: `cargo audit` and `cargo deny --locked check`
  (`deny.toml`: advisories, licences, bans, sources, for the macOS graph). Both run locally as
  they are.
- Dependencies: `.cargo/config.toml` resolves only versions published at least 7 days ago (Cargo
  1.100), CI builds with `--locked`, and Dependabot (`.github/dependabot.yml`) opens weekly,
  grouped updates with the same cooldown. Exception: serde_json 1.0.157, taken 2026-12-07 (its
  publish day) for RUSTSEC-2026-0649 and RUSTSEC-2026-0650 (a stack overflow parsing `Value`,
  reachable from agent output and web pages), by `CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow
  cargo update -p serde_json --precise 1.0.157`.
- `.github/workflows/release.yml`, on a `v*` tag: the GitHub Release.
- `.github/workflows/pages.yml`, on pushes to `main` that change `site/`: deploys `site/` to
  GitHub Pages. Pages must be on for the repository, with GitHub Actions as its source.

What each job runs, and what is not in CI: [AGENTS.md](../AGENTS.md).

## The worker on Windows

A remote worker (`docs/ai/remote-workers/plan.md`) on a Windows PC, without Rust:

1. Download [`ottospace-worker-windows-x86_64.zip`](https://github.com/bryan-uipath/ottospace/releases/download/worker-windows-latest/ottospace-worker-windows-x86_64.zip)
   (main's latest build; `SHA256SUMS-worker-windows` beside it) and unzip it to a folder of its own,
   e.g. `%LOCALAPPDATA%\Programs\ottospace-worker`. Keep the two `.exe` files together.
2. Run `ottospace-worker-window.exe`. It is unsigned: SmartScreen asks first (More info, Run
   anyway), and a company's application control may refuse it (plan, open decision 8).
3. It opens to *Pair with your Mac*. On the Mac (`workers` flag): Machines, Trusted networks, check
   the network the PC shares with it (Wi-Fi, or a tailnet), Copy the address under it, then Pair a
   worker…. On the PC: type the address, Pair. Type the code the PC shows on the Mac, ↵; when both
   show the same six digits, Allow on the PC, then Pair on the Mac
   ([the reference](reference.md#machines)).
4. Once paired the worker starts, and starts at each login (the window's box). Add folder… grants a
   folder the Mac's tasks may work in.

A branch's build: `gh workflow run windows.yml --ref <branch>`, then its run's
`ottospace-worker-windows` artifact.

## Releasing

1. Bump `version` in the workspace `Cargo.toml` and merge it to `main`.
2. Tag that commit and push the tag: `git tag v0.2.0 && git push origin v0.2.0`.

The release workflow runs `scripts/package.sh` and attaches four files to a GitHub Release:
`ottospace-aarch64-apple-darwin.tar.gz` (the command), `ottospace-aarch64-apple-darwin.app.zip`
(the app), `BUILD` (version, commit, date) and `SHA256SUMS`. It fails if the tag does not match
the crate version. `osi install stable` then installs it.

Every push to `main` that changes more than docs publishes the same four files to the `main-latest` prerelease, whose tag
moves to the new commit (`git fetch --tags` then reports a clobbered tag: use `--force`). Every
pull request gets them as a workflow artifact, kept 14 days.

## The site

`site/` is the static site at <https://bryan-uipath.github.io/ottospace/>: `index.html` (the
landing page), `docs.html` (quickstart and reference) and `shots/` (screenshots of a test
instance with made-up data). Plain HTML, no build step. README is the same pitch in Markdown:
when a claim changes in one, change the other.
