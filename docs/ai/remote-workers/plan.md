# Remote workers: other machines run ottospace's tasks (design note, 2026-12-17)

Status: proposed. Nothing of it is built. Chosen from three agent proposals (Opus, Fable, GPT
astra), each reviewed by the other two, revised and voted on: Fable's won (4 points to 3 and 2),
and takes the amendments the votes required (marked *amended*). Slice 1 is
`crates/ottospace-link`.

Scope: work machines, managed, on both ends (the owner, 2026-12-18: "I'm using ottospace on my
work machine, and this would connect to another work machine"). Unlike
[remote-devices](../remote-devices/plan.md) (personal devices only, until the phone's pairing is
revisited), the organisation's rules decide what may listen and
which carrier is allowed. Precedent (the owner, 2026-12-18): IT allows Orca, herdr and T3 Code,
which reach other machines over SSH, and T3 also by a listener on a LAN or tailnet address with
pairing. So the carrier is direct TCP on a LAN or tailnet, else an SSH port forward the worker
opens (§2, "SSH carrier"), Noise inside either way; no third-party relay. The precedent covers the
carrier only: whether IT's application control (WDAC, AppLocker, EDR) lets a self-built worker
spawn shells is open decision 8.

**The worker runs as you** (the owner, 2026-12-19: "Install the worker on the Windows laptop and
open it. It runs as you. It shows a pairing code. Type it on the Mac and compare the 6 digits."
The dedicated account was more setup than Orca or herdr; "we can always add more complexity
later"). Two steps: install and open, then pair. No admin prompt, second account, ACL or setup
script. The agent reaches what the user's account reaches: the reach of Orca, herdr and T3, which
IT allows. A dedicated account is deferred (Later).

**Recommended: run the worker in a sandboxed environment** (the owner, 2026-12-19): a VM or a
machine kept for agent work, signed in to accounts made for it. Windows Sandbox is ephemeral: its
key, pins, sign-in and start at login go when it closes, so it pairs again each session. The worker
confines nothing at the OS level yet (§5), so the environment is the boundary: an approved shell
command has the account's reach, the worker's own policy and keys included.

The owner, 2026-12-17: "I have several machines I'd like to interact with ottospace. For example,
I have a windows laptop - and it'd be ideal if i could kick off tasks here that run on that
machine." "Something that can work without a central server but can be secure even on untrusted
networks." The worker shows "a little robot profile / assistant box"; "when the worker is doing
something, we should see a cursor come out from the profile". It "should be setup with a list of
folders and permissions (can it run apps? what folders does it have access to?)". On the main
app: "a pane that shows a list of registered 'workers' and their status (running task, cpu,
memory, etc)", "the ability to choose a worker (maybe making smart decisions, ie, ideally
delegating a clearly windows task to a windows runner)", and to "offload or delegate routines to
other machines". The end goal: "delegate work to a separate Mac Mini, or a separate Windows or
Linux machine."

## Rules

1. **The agent runs on the worker.** Its shells, files, apps and toolchains are there. The main
   sees a `RemoteProcess: impl Process`: tasks, the drawer and cards stay as they are.
2. **Closed requests, never argv or paths.** The main names a runner, a model and a folder
   *alias*; the worker resolves the alias in its own list and builds the argv itself.
3. **The worker dials; the main listens on a port of its own.** The worker opens no port. The
   main's worker listener is never the dev transport's.
4. **A worker is its key; the main is its key.** Paired once, pinned on both sides. No server, no
   CA, no bearer token. Trust never rests on the network.
5. **Policy is a ceiling only the worker's local user changes.** Nothing from the main raises it.
   Each capability says what enforces it on each OS; what nothing enforces is refused or asked
   on the main, and the worker says which. Without an OS sandbox (Windows now; macOS until slice
   7) nothing confines a granted shell to the folders: §5 says so plainly.
6. **A worker's events are `Origin::Worker(id)`,** never `User`, `Socket` or `System`: status, and
   events of the jobs assigned to it, nothing else. Pairing, removal and assignment are the
   user's acts alone.
7. **Nothing moves by itself.** A task runs on this Mac unless the user picks a worker; a
   suggestion is a chip the user sees before ↵. A started task is never re-routed.
8. **Frames stay on the worker.** Screenshots and image blocks are stripped before sending.
9. **Codex is refused on workers** (the owner, 2026-12-19): only a runner the worker can confine
   (`RunnerSpec::confined`, Claude Code) runs there.

## Options

| Option | Verdict |
|---|---|
| SSH to each worker (`remote-devices` plan's earlier line) | Rejected. A key is a whole shell where a closed set is wanted; it bypasses the worker's policy; a Windows SSH session has no desktop, so no overlay and no app control; no event push, no place for local consent. As a carrier only (a forward-only key the worker uses, Noise inside), allowed: §2. |
| The main drives tools on the worker (remote MCP) | Rejected. A round trip per call, and it bypasses the CLIs' own sandboxes. |
| Reuse the dev transport (`ottospace-remote`) | Rejected. Plain HTTP and a token in the path; behind it sits `control`. |
| Reuse the devices' listener (`remote-devices` §1) | Rejected. Unbuilt, Wi-Fi only, refuses VPNs: workers must reach the main over a tailnet. Its grants (`start`, `control`) are a device's, not a worker's. |
| iroh / QUIC hole-punching | Deferred. Third-party relays; the link takes no async runtime. |
| A relay of our own | Rejected: the owner asked for no central server. |
| **Noise over TCP, any carrier (LAN, a tailnet, a typed address)** | Proposed. Pinned keys both ways, forward secrecy, no certificate. |

## 1. Architecture

**Main.** `conversation.rs` holds a concrete `Driver` and calls `reaped()`, which `Process`
(`ottospace-agents/src/lib.rs`) lacks. So `reaped` joins the trait, `Native` holds a
`Box<dyn Process>`, and each process carries its provenance (local, or a worker's id).

**Core.** `ottospace-core::workers` (pure): `Worker`, `Task::machine`, `route`.
`Origin::Worker(WorkerId)` beside `Remote(Grants)`, under the property test: every action from it
that is not its own job's status or event changes nothing.

**Wire types.** `Event` and `Input` derive no serde. `ottospace-link::msg` has its own, converted
by a `match` with no wildcard, so a new `Event` variant fails to compile until it is carried.

**Jobs** (*amended*: astra's full set). The worker journals acceptance before launch, keyed
`(main key, job)`; the main persists an assignment before sending it. The same job again returns
its status; the same id with other content is refused; a finished job leaves a tombstone. A
session UUID is bound to its job, runner and alias: `Resume{job}` names the job, never a session.

| Main → worker | Worker → main |
|---|---|
| `Start{job, runner, model, alias, mode, prompt, policy_rev}` | `Hello{pairing, pin, os, arch, version, runners, aliases, apps, policy_rev}` |
| `Resume{job}`, `Send{job, op, text}` | `Accepted{job}`, `Rejected{job, reason}` |
| `Answer{job, ticket, digest, policy_rev, answer}` | `Ev{job, seq, event}`, `Pending{job, tickets}` |
| `Interrupt{job}`, `Stop{job}` | `Gap{job, from, to}`, `Snapshot{job, …}` |
| `Ack{job, seq}`, `Renew{jobs}` | `Exited{job, code, signal}`, `Vitals{cpu, memory, disk, power, locked, jobs}` |
| `Welcome{paired}`, `Revoke` | `Artifacts{job, verdict, report, notes}` |

An answer is bound to its job, its ticket, the request's digest (with the worker's per-run
nonce) and the policy revision: one that no longer matches is refused. No expiry: the two machines'
clocks are not compared. `Start` names the policy revision the main chose under; another
one is `Rejected{stale}`, the alias resolved and bound to the job at that moment. `Send` carries
an `op` the worker journals: a retry after a reconnect is applied once.

**Reconnect.** A per-job event ring with `seq`. Pending approvals live outside it and are always
resent. A gap too old gets `Snapshot`, and the drawer marks the gap.

**Leases.** `Renew` keeps each job. Disconnected, a job runs on until `offline_limit` (policy;
1 h by default), then is interrupted and killed. The worker row shows the lease
left (*amended*). A waiting approval is never answered by time.

**State.** Main: tasks, cards, routing, the worker list, its own key and the pins. Worker:
checkouts, session files, the user's CLI logins (reused, never forwarded: §2), policy, pins, journal, audit log. Work
comes back as a branch or a pull request.

**Crates.**

| Crate | Role |
|---|---|
| `ottospace-link` (pure) | std, serde, serde_json, `snow`. Frames and their limits, both handshakes, the pairing rules, the pairing code, `msg`. Time and randomness passed in |
| `ottospace-worker-core` (pure) | `Policy::decide(request, origin) -> Allow / AskLocal / AskMain / Deny`; origins `Local`, `Main(key)`; the job table, leases |
| `ottospace-worker` (bin) | Per-user agent in the logged-in session: dialer, journal, `Driver`, tray, overlay |

The overlay's toolkit: a spike of the pinned GPUI fork on Windows and Linux first (*amended*);
thin native windows if transparency or click-through fails. No egui: a second UI stack.

**Stopping reaches every descendant.** Stop, lease expiry and *Remove* end the job's whole tree:
a Job Object on Windows, a cgroup on Linux. macOS has neither: the worker marks every process of a
job (an inherited descriptor) and ends each it finds; one that shed the mark survives, so the worker
lists survivors and says so, never "stopped". A worker that crashed sweeps its jobs at its next
start.

**Porting debt.** Not `cfg`-gated: `std::os::unix` is imported unconditionally
(`driver.rs:6`, `ottospace-sessions/src/lib.rs:23,431`). `driver.rs` (`setsid`, `killpg`,
`waitid`, PTYs, `/bin/kill` → Job Objects); `ottospace-sessions` (unix `MetadataExt`: Windows file
identity instead); `codex.rs` accepts only `/`-rooted paths (`:98`, `:148`); `ottospace-routines`
links `libc`. The fakes (`ottospace-agents/tests/fakes`) are `#!/bin/sh`: Windows needs native fake
executables.

## 2. The link

- `Noise_*_25519_ChaChaPoly_BLAKE2s`, through `snow`. The prologue binds the version and the roles:
  `ottospace-worker/1;initiator=worker;responder=main` (*amended*).
- **Frames:** a 2-byte length, then one Noise message: at most 65,535 bytes, its 16-byte tag
  included; empty is malformed. A message longer than one frame goes as parts, each its own
  Noise message, put together after each has passed its check; over 4 MB whole is refused before
  more is read. A repeated, reordered or altered frame ends the connection.
- **Limits before a handshake passes** (*amended*): at most 8 connections pending, 2 from one
  source; 10 seconds and 4 kB each, the first byte within 1 second; a source whose handshake fails
  is not heard again for 2 s, doubling to 60 s; the back-off table is bounded. These bound the
  work, not availability: many addresses on the same network can still keep a worker from
  connecting while they last (§8). No queue, job or approval exists for a peer without a key.
- **The listener** is turned on by the user only, bound to named interfaces (`workers.interfaces`:
  Wi-Fi, a tailnet's `utun*`, or loopback alone in SSH mode), and closed while no worker is
  paired and no pairing is open.
- **SSH carrier** (where only SSH is allowed). The worker opens it, so the worker still opens no
  port and the main's shell spawns no `ssh`: `ssh -N -L 127.0.0.1:<p>:127.0.0.1:<q> <fwd>@<main>`.
  On the main: Remote Login, a forward-only account, its `authorized_keys` line
  `restrict,port-forwarding,permitopen="127.0.0.1:<q>"` (no shell, no subsystem, one destination).
  `port-forwarding` turns every forward back on and `permitopen` limits only `-L`, so `sshd_config`
  has, in `Match User <fwd>`: `AllowTcpForwarding local`, `PermitListen none` (no `-R`),
  `AllowStreamLocalForwarding no`, `ForceCommand /usr/bin/false`, `PermitTTY no`. The worker pins the
  main's host key. The listener binds loopback only; discovery and direct addresses are off. A
  compromised worker reaches the listener's port, nothing else. Main→worker (`sshd` on the worker)
  is rejected: rule 3. Every tunnelled peer is 127.0.0.1, so §2's per-source limits become one
  bucket; the global ones hold. Noise pairing and revocation are unchanged.
- **Finding the main.** Addresses learned at pairing and refreshed in the channel: the tailnet
  name, `<host>.local`, the last addresses, one typed. Retry with back-off. Away from the LAN:
  Tailscale or WireGuard, untrusted, Noise inside.
- **Keys.** macOS Keychain (`WhenUnlockedThisDeviceOnly`), Windows DPAPI (user scope), Linux Secret
  Service, or on a headless box `systemd-creds` sealed to its TPM. No secure store: the worker
  stays offline and says why (*amended*: no 0600 file).
- **Starts at login,** in the user's session, per user, no admin: a LaunchAgent on macOS, an
  `HKCU\…\Run` value on Windows. A checkbox on first run, on by default; removable in the window.
- **Logins.** A job's CLI keeps a config folder of the worker's, so the user's allow rules, hooks,
  skills and MCP servers never pass the policy. Signed in there on its own (`ottospace-worker login
  claude`) first; else the user's own sign-in, seeded with only what the CLI needs: Claude Code's
  OAuth access token, read at each start from where `claude` keeps it (macOS: the Keychain item
  `Claude Code-credentials`, through `/usr/bin/security`; Windows and Linux: `.credentials.json` in
  its config folder) and written to `.credentials.json` in a second folder of the worker's, which
  the CLI reads itself. Never in a job's environment (a tool's process would inherit it), never the
  refresh token (a copy that refreshes would sign the user out), nor the store's other entries
  (MCP servers' tokens). None fresh (8 h after `claude` last ran there): no job, and the worker
  says why. `git` and `gh` run as the user, their credential helpers as they are.

## 3. Pairing

The code is shown on the worker and typed on the main, out of reach of agents on the main (they
can read its screen). The code is the pre-shared key of `XXpsk3`. A pairing window is open for
two minutes.

1. **Worker:** the user presses *Pair* at the worker's own screen (a headless worker shows `S` on its
   local console only: read over SSH from the main, agents there could read it). The worker makes `S` (100 bits) and shows it as 21
   characters, a check character last (a sum of the 20 weighted by odd numbers, mod 32: every
   single wrong character is caught): `K7QF29M-XTA4HJ8-CWD3RNY`. Crockford's alphabet: no `I`,
   `L`, `O`, `U`; `i`, `l` read as `1`, `o` as `0`; case, spaces and dashes ignored. A typo fails
   the check on the main before any handshake.
2. **Main:** the user presses *Add worker* and types `S` into a masked field. **The secret is
   collected before the listener accepts a pairing handshake** (*amended*). The window opens
   with `psk = BLAKE2s("ottospace-pair-v1" ‖ S)` and advertises `_ottospace-pair._tcp` (no
   secret) while open.
3. **Worker:** the user picks the main, or types its address.
4. Worker → main: `XXpsk3` message 1 (`e`).
5. Main → worker: message 2 (`e, ee, s, es`).
6. Worker → main: message 3 (`s, se, psk`). A peer without `S` fails here: it uses no try and
   closes no window (the source backs off). The first peer whose message 3 passes is **held**:
   `S` is now spent, and a second peer with the right `S` is refused (*amended*: astra). Every
   handshake payload is empty and ignored.
7. Worker → main: `Request{name, os, arch, policy}`. Main → worker: `Hello{name, commit}`, where
   `commit = BLAKE2s("ottospace-pair-commit" ‖ n_m)` for a random `n_m`. Worker → main: `Nonce{n_w}`. Main → worker:
   `Reveal{n_m}`; the worker checks it against `commit`. Any message from the main proves it
   holds `S`.
8. Both screens show the peer's name and **6 digits** of
   `BLAKE2s("ottospace-pair-digits" ‖ hash ‖ n_m ‖ n_w)`, `hash` the handshake's. The commitment stops a middleman who knows `S` from grinding its ephemeral key
   until one side's digits match the other's: each side's digits are fixed before it sees the
   other's nonce. The worker shows what it will allow (folders and apps start at none; the main
   approving shell commands is on unless unticked there). At *Allow* the policy must still be what
   it showed, or narrower.
9. **Two-phase commit** (*amended*). The user presses *Allow* on the worker: `Confirm{hash}`. Only
   then is *Pair* on the main enabled: `Confirm{hash}`. A side that has sent and received one
   writes its pin, *pending*, and sends `Paired`; on the peer's `Paired`, `S` is erased and that
   side's pin is *active*: the peer's `Paired` proves its pin is written. Only a side that never
   saw it keeps a pending pin, reconciled at the first reconnection. Anything else, a wrong hash
   included, discards both. A static key that is a low-order point is refused on both sides.
10. **A rejected candidate burns the code** (*amended*). *Reject* on either screen, or the window
    running out, ends the pairing: `S` is spent and a new one is needed.

**An interrupted commit** (*amended*). A pin still pending authorizes nothing but its
reconciliation. At the next connection the worker's `Hello` carries the pairing's hash and its pin
state; the main compares them with its own pin. The same hash: both mark the pin active. Another
hash: both discard, and the user pairs again. When only one side wrote its pin, the other never
completes a handshake with it (the main ends `IK` from a key it has not pinned; a worker without
a pin never dials), and a refusal looks like a network fault. So a pending pin lapses on its own
10 minutes after it was written: discarded, and the screen says to pair again.

**What each part covers.** The 100-bit psk stops every network attacker, online and offline: six
digits as the psk would be brute-forced from one transcript. The 6-digit compare, committed,
covers a leaked `S` and a program on the main that races the user: it would show digits the
worker does not, but for a one-in-a-million chance.

## 4. After pairing

- The worker dials with `IK` and the main's pinned key. The main ends a handshake from a key it
  has not pinned and acts on nothing in message 1 (replayable). Commands flow only inside a
  session the worker's fresh ephemeral made: none can be replayed to it.
- **Revocation.** On the worker (*Remove*, or `ottospace-worker forget` over any remote login):
  deletes the pin, kills that main's jobs, voids pending approvals. On the main: `Revoke` if
  connected; offline, the main keeps the revocation and sends it at the worker's next connection,
refusing all else. The lease ends the jobs meanwhile. A main whose key was copied is revoked
only on the worker: the copy holds the same key.
- A stolen main has the policy's reach until *Remove* on the worker: its open sessions outlive a
  screen lock, and the Keychain releases its key when unlocked. No "unseen for N days" re-confirm: a thief's main is seen.

## 5. Permissions

Sealed on the worker, edited only in its window; `Policy::decide` refuses every policy action from
`Main`, and each change bumps `policy_rev`. Folders and apps start at none; the shell is asked of
the main unless the worker's user unticks it at pairing.

| Setting | Default |
|---|---|
| `folders [{alias, path, write}]` | none |
| `shell`: off / ask / allowed | ask |
| `main_approves_shell`: the main approves each command (else asked here: Later, so refused) | on, shown at pairing: "Let the Mac approve shell commands. They run as you, with your account's access." *Allow* is the grant |
| `apps`: an allowlist (never password managers or system settings) | none |
| `network` for the agent's children | on |
| `bypass` (honour `bypassPermissions`), per folder | off |
| `offline_limit` | 1 h |

Folders are the user's picks. **Windows confines nothing to them:** the agent runs as the user,
and no OS limit holds a folder. What holds is the policy's path checks on each file request
(inside the job's folder, never the worker's own files), the CLI's confinement (its tools listed,
no settings, hooks, skills or MCP of the user's), and the main's approvals: each command, each
write. A command the main's user allows reaches what the account reaches, the worker's own files
included (the path checks keep only file tools out of them): so the main approves commands only
while the worker's user leaves `main_approves_shell` on (rule 5).

| Capability | macOS | Linux | Windows |
|---|---|---|---|
| Folders | Seatbelt (slice 7); until then path checks | Landlock or bubblewrap | Path checks only, *account-wide*. Read and write: `write: false` not offered |
| Read-only folder | Path checks, with the shell off; Seatbelt later | The sandbox | Not offered (a policy file's holds by path checks, with the shell off) |
| Shell `ask` | Each command on the main (`main_approves_shell`); inside Seatbelt from slice 7 | Inside the sandbox | Each command on the main (`main_approves_shell`), *account-wide* |
| Shell `allowed` (unasked) | Inside Seatbelt | Inside the sandbox | Refused |
| `bypass` | Inside Seatbelt | Inside the sandbox | Refused |
| Network off | Seatbelt | A network namespace (bubblewrap `--unshare-net`): Landlock before ABI v10 leaves UDP open | Refused (*amended*: not offered unenforced) |
| App control | The allowed app, whole | Same | Same |

- A restriction the OS cannot enforce is refused, not shown as on (*amended*).
- The worker checks the runner's effective configuration (project MCP servers and plugins really
  off) before it advertises a restricted capability (*amended*).
- Approvals: `Deny` is answered on the worker; `AskMain` is the drawer's card. `AskLocal` (the
  robot asks) is Later: until then nothing is asked locally.
- With no OS sandbox, the recommended boundary is the environment (Scope): a VM or a machine kept
  for agent work.

## 6. The worker's overlay

**One way to show an agent acting, on every machine** (the owner, 2026-12-18: "a common UI paradigm
for the _worker_ interacting with the machine and _ottospace_ interacting with the machine … if you
direct ottospace to 'act' on its own browser window or on the same machine - we should have that
same UI experience of showing a cursor going to do the action"):

- **The robot is where the cursor comes from.** On the Mac: the robot in the acted-on pane's
  header (`agent-mode.md`, "Drawn"). On a worker: the robot at the screen's edge.
- **The ghost cursor** carries the task's badge, glides from the robot to the act's target, then
  marks it: a ring for a press, a caret for typing, a sweep for a scroll, a key cap for a key, the
  header's address for a navigation; a cross if the act failed. It rests back at the robot when
  the turn ends.
- **It is a replay.** The act is sent first and lands in milliseconds; the cursor follows (about
  300 ms) to the rectangle taken at dispatch. A target that moved or vanished: it ends at the
  pane's header with the act's words. Acts faster than it coalesce: it goes to the latest.
- **The target is optional**, as the acts give it (`crates/ottospace/src/agent_mode.rs:676-773`):

  | Act | Target |
  |---|---|
  | `web_click` | The hit-tested quad (`DOM.getContentQuads`) |
  | `web_type` | The verified focused node's box, fetched at dispatch; else the pane |
  | `web_key` | The focused node's box when there is one; else the pane |
  | `web_scroll` | The viewport's middle |
  | `web_go` | No rectangle: the pane's header |
  | an app press (later, agent-mode.md) | The AX element's frame |

- **Same rules everywhere.** It never moves the real pointer or takes the keyboard, never delays the
  act, and under Reduce Motion it is an outline at once. Not uninvited: it marks only an act the
  user delegated, in the pane acted on, while it runs; never in a pane the user is in (act is
  refused while a pane is live, agent-mode.md:438). This replaces agent-mode.md's unbuilt "the
  control about to be pressed is outlined".
- **Core decides, the shell draws.** `ottospace-core::act` (a module, not a crate): the shell
  dispatches `ActStarted { pane, kind, target: Option<Rect>, at }` when the act is actually sent
  (not at `AppUsed`, which precedes it), and `ActEnded { ok, at }`; the core keeps one act per pane,
  and the cursor's position and mark are a pure function of it and the time. The shell converts
  coordinates and paints. Behind a `ghost_cursor` flag.
- **Drawn by GPUI on the Mac, no overlay window.** A web pane is a GPUI surface (CEF offscreen,
  `web.rs`): CSS pixels × the page's scale → the pane. An app pane shows its parked window's
  stream (`main.rs:4`): AX screen coordinates → the parked position, less the title-bar crop,
  × the pane's scale.
- **On a worker:** a click-through, non-activating overlay window (Windows: layered,
  `WS_EX_TRANSPARENT | WS_EX_NOACTIVATE`, per-monitor DPI; UIA coordinates), separate from the
  interactive robot. Until app control exists there (slice 7), the cursor is the shell strip's
  caret. Rectangles stay on the worker: the main's row shows the act's words from `Ev`, never a
  cursor, so nothing is added to the wire.

Built first on the Mac, on a web pane's acts, before any worker exists (slice 2b).

- **The robot** at a screen edge: grey idle, coloured working, a badge when it needs the local
  user. A click opens a box: task, sender, alias, current step, any local card, *Stop*. A tray
  icon always.
- **Shell:** a strip beside it, the command at `ToolStart` and the tail of its output at `ToolEnd`
  (no live output in v1); the ghost cursor rests as its caret.
- **Apps:** an MCP server for the worker's CLI (`look`, `read`, `press`, `type`), accessibility
  actions first (AX press, UIA Invoke). The ghost cursor glides from the robot to the element and
  rings, as above. Synthetic input (it moves the real pointer) is outside that guarantee: an
  exceptional capability of its own, off by default, and the box says so while it runs.
- **Take over:** real input pauses app control until *Resume*. A hotkey and the robot's menu:
  Pause, Stop, Stop all and disconnect. Paused while locked.
- **Privacy:** captures of allowed apps only, during a call, an eye on the robot; nothing stored,
  nothing sent.

| Linux desktop | Overlay | App control |
|---|---|---|
| X11 | Full | Yes (AT-SPI) |
| KDE, wlroots (layer-shell) | Full | No |
| GNOME Wayland | A tray and a companion window with the strip | No |

## 7. The main app

- **The Workers tool** beside Devices (`workers` flag). A row: name, OS, state (`online`, `busy`,
  `reconnecting`, `offline · 12m`), task, CPU, memory, power, the lease left while disconnected,
  "as of" when stale. Detail: aliases, runners, the policy summary and its revision, jobs, *Remove*.
  The status bar: `2 workers · 1 busy`; a worker going offline interrupts nobody unless a run
  waits on it.
- **Choosing.** The default is this Mac (*amended*). A `%mini` tag (`~` completes home paths).
  `route` filters first on hard facts: online, runner installed, alias present, grants. Then
  ranks: the tag; the only worker with that repository; the repository's or routine's declared
  `os:`; the machine last chosen for that repository; OS words (PowerShell, `.exe`) only ever
  suggest. The chip shows the choice and the reason before ↵ (`→ atlas · mentions PowerShell`);
  the user confirms the destination (*amended*).
- **Routines.** Frontmatter `machine:`; a fire while the worker is offline is skipped and recorded
  as missed (no automatic failover; *Run here* is the user's). The main keeps cron, overlap
  and missed fires, and sends the routine's snapshot per fire. `Arm` gains the worker's key, the
  alias and the policy revision: a change means arming again. The worker returns bounded
  `Artifacts`; the main validates them before writing them where `routine_run` expects them
  (*amended*). A remote run never takes the local `RoutineVerdictRead`: its turn settles on the
  job's validated `Artifacts` (none: unassessed), and its verdict settles that run alone, never
  an incident another machine's run opened. `bypassPermissions` reaches the worker only as the
  routine asks; the worker's policy for that folder decides.
- **Offline.** "Waiting for mini", with *Run here*. No automatic failover. *Reconnecting* (same
  job) is shown apart from *Resume* (a new process, the same session).

## 8. Threats

| Threat | Outcome |
|---|---|
| A middleman at pairing, no `S` | No message 3 passes; the window stays open |
| `S` leaked and raced | One held candidate; mismatched digits; no pin without both confirms; a rejection burns `S` |
| A program on the main reads the screen | `S` is never on the main's screen; the field is masked |
| A middleman later | Needs a pinned private key |
| Replay | Nonces end the connection; nothing acted on in `IK` message 1; jobs are idempotent |
| A scan of a café LAN | The worker: no port. The main: a handshake, within the limits of §2 |
| Flooding the main's listener | Bounded work; pairing and reconnecting can be denied while it lasts |
| Interrupted pairing | Pending pins reconcile against the same hash, or both are discarded |
| A compromised main, or an injected agent | The policy's ceiling, as §5 enforces it. With `main_approves_shell` on (the worker's user's grant), a command the main approves, or an injected one its user is tricked into approving: the user's account's reach, the worker's own files included (no sandbox yet; none on Windows). Off: no command runs |
| An agent reads the worker's sign-in | Not inherited. An approved command runs as the user: it reads what the account reads, the user's own sign-in store included (Windows and Linux: `.credentials.json`, the refresh token and MCP servers' tokens in it), the user's `gh` and `git` credentials, and the worker's key and pins (DPAPI user scope hides nothing from the account) |
| A copied worker key | Is that worker to the main until *Remove* on the main; the worker then pairs again with a new key |
| A compromised worker | Lies about its own jobs; sees their prompts. Over the SSH carrier: a local forward to the main's listener port, no shell, no remote or socket forward |
| A stolen SSH forwarding key | A local forward to the listener's port on loopback; no `-R` (`PermitListen none`); still needs a pinned Noise key |

## Tests

- **`ottospace-link`** (`cargo test`, fixed keys and ephemerals): pairing's happy path; a wrong
  code (window unspent); a replayed handshake message and transport frame; two workers, one code
  (the second refused); a rejected candidate burns the code; an interrupted commit reconciles or
  forces re-pairing; malformed, oversized and over-budget frames; `IK` with a pinned key and an
  unknown one.
- **Core:** `Origin::Worker` under the property test; `route` eligibility and ranking.
- **Loopback:** a headless worker and the fake CLI (`ottospace-agents/tests/fakes`; native fakes on
  Windows), pairing and a job end to end, keys in `OTTOSPACE_HOME`, never the Keychain. Stop,
  lease expiry and a worker crash each end every descendant.
- **Ghost cursor:** the core's act lifecycle under the property test (a `MAKERS` maker); e2e state
  gives each pane's act rectangles and a frame count, none under Reduce Motion; a `scripts/shot`
  scenario.

## Slices

Isolation and stop come before remote execution; routines after local approvals. Windows is the
first worker (the owner, 2026-12-18): no Mac Mini yet.

From slice 1, Linux `check` also runs clippy with `--target x86_64-pc-windows-msvc` (no link), as
it does for darwin: core, remote and link; sessions, agents and routines join when slice 3 ports
them. Pull requests take no Windows runner; main's run does, from slice 3.

1. **`ottospace-link`:** frames and limits, both handshakes, the held candidate, the code, the
   two-phase confirm, `msg`, the Windows clippy step. No sockets, no app change. (#1117)
2. **Core:** `workers`, `Origin::Worker` and its property test, `Task::machine`, `route`, the `%`
   tag. Lands before anything uses the link (*amended*).
2b. **The ghost cursor on the Mac** (after 2, for the act's machine): `ottospace-core::act`, the
   `ghost_cursor` flag, GPUI drawing over a web pane for all five `MCP_ACTS` (`agents.rs:733`).
   Useful alone; app panes when their presses exist; the worker's overlay reuses it.
3. **Adapter and Windows groundwork:** `Process::reaped`, `Box<dyn Process>`, provenance; `driver.rs`
   and `ottospace-sessions` ported (unguarded `std::os::unix` today), `codex.rs`'s paths, native
   fakes. Local behaviour unchanged. A Windows job on main (explicit packages: the pure crates,
   `ottospace-agents`, `ottospace-sessions`). **The GPUI spike on Windows** (transparency,
   click-through, non-activation, mixed DPI): it decides 2b's reuse and slice 6's toolkit.
4a. **Worker over loopback** (macOS): policy, journal, leases, `stop` and `forget`; a minimal local
   window: pairing screen, grants shown, policy editor, Stop, revocation, lock handling. Stop,
   lease expiry and a worker crash proven to end every marked descendant before any job runs; one
   that shed its mark is listed as a survivor, never "stopped".
4b. **Windows port of the worker, running as you:** Job Objects, Windows paths, DPAPI, start at
   login, the user's Claude sign-in, the same window.
5. **Main:** listener (and the SSH carrier), pairing, the Workers tool. A first task on the Windows
   laptop, its approvals on the main.
6. **The worker's overlay** (Windows first): robot, strip, kill switch, the ghost cursor's worker
   drawer. Then routines: `machine:`, arming, artifacts.
7. **macOS and Linux workers:** Seatbelt, Landlock or bubblewrap, their overlays. Then app
   control per OS.

## Open decisions

1. ~~Is the Windows laptop company-managed?~~ Decided 2026-12-18: yes, work machines on both
   ends; carrier by precedent (see Scope).
2. ~~A dedicated Windows user or VM for unattended runs?~~ Superseded 2026-12-19: the worker
   runs as you; a dedicated user is Later.
3. **Schedules held by the worker,** so routines fire with the main asleep. Recommended: later,
   on the Mac Mini, by an explicit transfer.
4. ~~A dedicated worker after a reboot.~~ Superseded 2026-12-19: the worker starts at the user's
   login, in their session (§2); auto-login is Later, with the dedicated user.
5. **Diffs in the review pane.** Recommended: branches and pull requests only, at first.
6. **One link crate for devices too?** `remote-devices` §3 plans the same Noise framing in
   `ottospace-remote`. Recommended: devices reuse `ottospace-link`'s frames when they are built.
7. ~~The worker's state under a second principal.~~ Later, with the dedicated user.
8. **IT's application control.** Whether WDAC, AppLocker or the EDR lets an unsigned, self-built
   `ottospace-worker.exe` spawn shells. Recommended: ask
   before slice 4b; code signing if required.

## Later

- **A dedicated account** (hardened mode): the agent as a local non-admin user whose NTFS ACLs,
  set from an admin account, hold read-only folders; auto-login; the worker's state under a second
  principal; an 8 h offline limit. Its code is on #1176's branch (`remote-workers-worker-acl`).
- **Local approvals** (`AskLocal`): the robot asks on the worker.
