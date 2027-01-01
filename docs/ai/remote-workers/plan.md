# Remote workers: other machines run ottospace's tasks (design note, 2026-12-17)

Status: slices 1 to 4b built; slice 5 in pull requests. Chosen from three agent proposals (Opus,
Fable, GPT astra) by review and vote.

Scope: managed work machines on both ends (the owner, 2026-12-18). The organisation's rules decide
what may listen and which carrier is allowed. Precedent: IT allows Orca, herdr and T3 Code, which
reach other machines over SSH or a LAN/tailnet listener with pairing. So the carrier is direct TCP
on a LAN or tailnet, else an SSH forward the worker opens; Noise inside either way; no relay.
[remote-devices](../remote-devices/plan.md) stays personal devices only.

**The worker runs as whichever account starts it** (the owner, 2026-12-19, 12-21): install and
open it, then pair. No admin prompt and no account of ours: the user picks the account. The agent
reaches what that account reaches.

**Recommended: run the worker in a sandboxed environment** (the owner, 2026-12-19): a VM or a
machine kept for agent work, signed in to accounts made for it. Nothing confines a granted shell at
the OS level yet (§5). Windows Sandbox is ephemeral: it pairs again each session.

The owner's asks (2026-12-17, 12-18): kick off tasks from the Mac that run on a Windows laptop,
with no central server, secure on untrusted networks; a worker set up with folders and
permissions; a Workers list with status and load; choosing a worker, smartly; routines delegated;
the same "cursor comes out of the robot" view of an agent acting, on the Mac and on a worker.
The owner, 2026-12-21: setup as easy as Orca's or herdr's (open the worker, type its code on the
Mac, compare six digits, Pair); one **Machines** pane for workers, remote UIs and trusted networks.

## Rules

1. **The agent runs on the worker.** The main sees a `RemoteProcess: impl Process`.
2. **Closed requests, never argv or paths.** The main names a runner, a model and a folder
   *alias*; the worker resolves the alias and builds the argv.
3. **The worker dials; the main listens on a port of its own,** never the dev transport's.
4. **A worker is its key; the main is its key.** Paired once, pinned on both sides.
5. **Policy is a ceiling only the worker's local user changes.** What nothing enforces is refused
   or asked on the main, and the worker says which.
6. **A worker's events are `Origin::Worker(id)`:** status, and its own jobs' events, nothing
   else; its jobs' agents may also file an unstarted task, as a local agent does (§14). Pairing, removal and assignment are the user's acts.
7. **Nothing moves by itself.** A task runs on this Mac unless the user picks a worker, or sends
   the dispatcher's proposal naming one; an agent's suggestion is a chip seen before ↵. A started
   task is never re-routed.
8. **Frames stay on the worker; evidence is sent.** Screenshots and image blocks are stripped before sending.
   Apart from a task's work brought back (§11) and a routine's `Artifacts` (§7: text), a file goes only when the
   job's agent attaches it by name, from its own worktree (§12). The other way, the user's images go with their
   message (`Image`, version 13), to the agent as bytes: no file is written there.
9. **Only a runner the worker can confine** (`RunnerSpec::confined`): Claude Code by its flags, Codex by its thread's
   own fields (refused until probed, 2026-12-29: §5).

Rejected: SSH to each worker (a whole shell, past the policy; allowed as a carrier only), remote
MCP, the dev transport, the devices' listener (Wi-Fi only), a relay of our own. iroh/QUIC
deferred. Chosen: Noise over TCP, any carrier.

## 1. Architecture

- **Main:** `Process` gains `reaped` and provenance; `Native` holds a `Box<dyn Process>`.
- **Core:** `ottospace-core::workers` (`Worker`, `Task::machine`, `route`), `Origin::Worker` under
  the property test.
- **Wire:** `ottospace-link::msg`, converted from `Event`/`Input` by a `match` with no wildcard.
- **Jobs:** journalled before launch, keyed `(main key, job)`. The same job again returns its
  status; the same id with other content is refused; a finished job leaves a tombstone.
  `Resume{job}` names the job, never a session.

| Main → worker | Worker → main |
|---|---|
| `Start{job, runner, model, alias, mode, prompt, policy_rev, effort, told}` | `Hello{pairing, pin, os, arch, version, runners, aliases, apps, policy_rev}` |
| `Resume{job}`, `Image{job, op, data, last}`, `Send{job, op, text}` | `Accepted{job}`, `Rejected{job, reason}` |
| `Answer{job, ticket, digest, policy_rev, answer}` | `Ev{job, seq, event}`, `Pending{job, tickets}` |
| `Interrupt{job}`, `Stop{job}` | `Gap{job, from, to}`, `Snapshot{job, …}` |
| `Ack{job, seq}`, `Renew{jobs}` | `Exited{job, code, signal}`, `Vitals{…}` |
| `Welcome{paired}`, `Revoke` | `Artifacts{job, verdict, report, notes}` |

- An answer is bound to its job, ticket, the request's digest (with the worker's per-run nonce)
  and the policy revision; no expiry (the clocks are not compared). `Start` under another revision
  is `Rejected{stale}`. `Send`'s `op` is applied once.
- **Reconnect:** a per-job event ring with `seq`; pending approvals resent; a gap too old gets
  `Snapshot`.
- **Silence:** the main drops a link it has read no byte from for 40 s (`Vitals` come every 5 s), lost since
  the last.
- **Leases:** `Renew` keeps a job; disconnected past `offline_limit` it is interrupted, then
  killed. A waiting approval is never answered by time.
- **Stop** ends the job's tree: a Job Object on Windows. macOS and Linux: every process
  carries the job's mark and each found is ended; one that shed it is listed as a survivor, never
  "stopped". On Linux the guard is the job's subreaper, so one that shed it is the guard's child and
  is found too (no cgroup to delegate). A crashed worker sweeps its jobs at its next start.

| Crate | Role |
|---|---|
| `ottospace-link` (pure) | Frames, limits, both handshakes, the pairing code and rules, `msg` |
| `ottospace-moves` | A moved task's work taken and landed (§11) |
| `ottospace-worker-core` (pure) | `Policy::decide`, the job table, leases, approvals |
| `ottospace-worker` (bin) | Per-user agent in the logged-in session: dialer, journal, driver |
| `ottospace-worker-window` (bin) | Its local window: pairing, policy, jobs |

## 2. The link

- `Noise_*_25519_ChaChaPoly_BLAKE2s` (`snow`), prologue
  `ottospace-worker/1;initiator=worker;responder=main`.
- **Frames:** as remote-devices §3 (one Noise message, at most 65,535 bytes, checked before it is
  decrypted), here behind a 2-byte length; a longer message goes as parts, 4 MB whole at most.
- **Limits before a handshake passes:** 8 pending, 2 a source; 10 s and 4 kB each, the first byte
  within 1 s; a failed source backs off 2 s doubling to 60 s.
- **The listener:** on only by the user, on named interfaces, closed while nothing is paired or
  pairing.
- **SSH carrier:** the worker runs `ssh -N -L 127.0.0.1:<p>:127.0.0.1:<q> <fwd>@<main>`. The
  forward-only account's key is `restrict,port-forwarding,permitopen="127.0.0.1:<q>"`, and
  `Match User <fwd>` sets `AllowTcpForwarding local`, `PermitListen none`,
  `AllowStreamLocalForwarding no`, `ForceCommand /usr/bin/false`, `PermitTTY no`. The listener
  binds loopback only.
- **Finding the main:** the address typed at pairing and those added since, one a network (home, work;
  the window's *Add address…*, `ottospace-worker address add`), the last that worked first, retried with back-off.
  Pairing again keeps them. Only the main's key passes, so another machine at one of them is no main. Not built:
  found by name (`<host>.local`), or one the main moved to.
- **Keys:** macOS login Keychain (not the data protection one: it refuses a binary no Apple team signed), Windows DPAPI (user scope; the machine's where SSH signed in with a key, as Windows then refuses the user's: the home's DACL keeps it), Linux `systemd-creds --user` (systemd 256 or later; a
  server has no Secret Service).
  No secure store: offline, and it says why.
- **Starts at login,** per user, no admin: a LaunchAgent, an `HKCU\…\Run` value, a systemd user
  unit (at boot where the user lingers).
- **Logins:** a job's CLI uses a config folder of the worker's (no user settings, hooks, skills or
  MCP). Signed in there (`ottospace-worker login claude`), else seeded with the user's Claude
  access token alone, read at each start (macOS Keychain; elsewhere `.credentials.json`): never in
  the job's environment, never the refresh token.

## 3. Pairing

The code is shown on the worker and typed on the main, out of reach of the main's agents. It is
`XXpsk3`'s pre-shared key. A window is open two minutes.

1. **Worker:** *Pair* makes `S` (100 bits), shown as 21 Crockford characters with a check
   character (`K7QF29M-XTA4HJ8-CWD3RNY`); a headless worker shows it on its local console only.
2. **Main:** *Add worker*, `S` typed into a masked field before any handshake is accepted;
   `psk = BLAKE2s("ottospace-pair-v1" ‖ S)`.
3. **Worker:** picks the main or types its address.
4. Messages 1 to 3 of `XXpsk3`. A peer without `S` fails at message 3 and spends nothing. The
   first whose message 3 passes is **held**: `S` is spent. Payloads are empty.
5. `Request{name, os, arch, policy}`; `Hello{name, commit}` with
   `commit = BLAKE2s("ottospace-pair-commit" ‖ n_m)`; `Nonce{n_w}`; `Reveal{n_m}`, checked.
6. Both screens show the peer's name and **6 digits** of
   `BLAKE2s("ottospace-pair-digits" ‖ hash ‖ n_m ‖ n_w)`. The worker shows what it will allow;
   at *Allow* the policy must still be that, or narrower.
7. **Two-phase commit.** *Allow* on the worker: `Confirm{hash}`; only then *Pair* on the main:
   `Confirm{hash}`. A side that sent and received one writes its pin, pending, and sends
   `Paired`; the peer's `Paired` makes its pin active and erases `S`. A low-order static key is
   refused.
8. *Reject* on either screen, or the window running out, burns the code.

An interrupted commit: a pending pin authorizes only reconciliation. The worker's `Hello` carries
the pairing's hash and its pin state: the same hash, both active; another, both discard. A pending
pin lapses 10 minutes after it was written.

## 4. After pairing

- The worker dials with `IK`. The main ends a handshake from an unpinned key and acts on nothing
  in message 1; it checks the pin again at `Hello`.
- **Revocation.** On the worker (*Remove*, or `ottospace-worker forget`): the pin deleted, that
  main's jobs killed, its approvals void. On the main: `Revoke`, kept until the worker connects
  (its pin kept for that alone, the listener open for it). A copied main key is revoked on the
  worker only.

## 5. Permissions

Sealed on the worker, edited only there; `Policy::decide` refuses every policy action from
`Main`; each change bumps `policy_rev`.

| Setting | Default |
|---|---|
| `folders [{alias, path, write}]` | none |
| `shell`: off / ask / allowed | ask |
| `main_approves_shell` (else asked here: Later, so refused) | on, shown at pairing: "Let the Mac approve shell commands. They run as you, with your account's access." |
| `apps` | none |
| `network` for the agent's children | on |
| `bypass`, per folder | off |
| `offline_limit` | 1 h |
| `access`, per runner: ask / auto / full; `full` is the home folder as `~`, there while a runner has full | ask; `access <level> [<runner>]` there, or the user's menu over SSH |

**Variables** (`ottospace-worker variables set | remove`, its user's alone): `.env` text on stdin, given to every job
in its environment, a resumed one too. Kept as the static key is (Keychain, `systemd-creds --user`, DPAPI), never in an argument,
the journal, a log or a message to a main; a listing says names alone. The agent can read them all, and could print one:
its conversation is on the Mac. Refused by name: what the worker or its runner is held by (`PATH`, `LD_*`, `CLAUDE_*`, a sign-in's).
Not readable: the job does not start and says why, never without them.

**A runner's level** (`Policy::level`) is its default for every job; the levels share one account, so one runner's full
access reaches another's sign-in. `Hello.access` says them. Lower than it was, that runner's jobs running there are stopped.
Neither auto nor full with the shell off.

- **Auto** starts the runner in its own auto mode (`Flags.auto`), without the rules that ask of each command. What it
  still asks is decided as ever; what it approves itself never reaches `Policy::decide`, so no path check holds it
  (probed 2026-12-29: `touch ../x` ran unasked). The user's words say so.
- **Codex** is pinned as its thread opens (`codex::Pins`), in the worker's `CODEX_HOME`, shed of settings, rules and skills: ask is
  `untrusted`, auto `on-request`, both in `workspace-write` with no network or temp folder; full is `never` with
  `danger-full-access`. The folder is named untrusted, or `workspace-write` trusts it by itself and loads its MCP servers and
  rules. A thread that opens as anything else runs no turn. Its sandbox reads any file, its sign-in too. Signed in by the
  worker's own `login codex` alone. Probed with codex-cli 0.179.0-alpha.3 and a made-up model; an older one is refused.
- **Full access** is for a machine that is itself the boundary (a VM kept for agents). Every file, command and address
  is allowed there and the runner still asks the user its questions. No file is kept from it, the worker's own neither, as
  a command reaches any: its key and journal are the agents' to read. `Hello.full` says it to an older Mac.

A main still cannot give either over the link: the Mac's menu runs `ottospace-worker access` over the provider's SSH, as its user.

**One task's level** (`Start.mode`: `ask`, `auto`, `full`; `msg::TASKS`) is less than its runner's always, more only from a main
in `Policy.raises`: `join` puts it there, as it runs over that user's own SSH, `access tasks off` is remembered, a pairing by
code clears it. It is the user's ↵ alone, kept in the job's record; the task's file never holds more than `ask`.

**Nothing confines a granted shell to the folders yet.** What holds: the path checks on each file
request (inside the job's folder, never the worker's own files or runner settings), the CLI's
confinement (its tools listed, no user settings), and the main's approval of each command and
write while `main_approves_shell` is on.

| Capability | macOS | Linux | Windows |
|---|---|---|---|
| Folders | Path checks; Seatbelt (slice 8) | Landlock or bubblewrap | Path checks |
| Read-only folder | Path checks, with the shell off | The sandbox | Not offered |
| Shell `ask` | Each command on the main | Each command on the main, in the sandbox | Each command on the main |
| Shell `allowed`, `bypass`, network off | Seatbelt | The sandbox | Refused |
| App control | The allowed app | Same | Same |

The sandboxes are slice 8: until then macOS and Linux have the path checks and the main's approval
of each command, and refuse what needs a sandbox.

A restriction the OS cannot enforce is refused, never shown as on. `AskMain` is the drawer's card;
`AskLocal` is Later, so refused. A request is decided by its station (a command is the shell's)
and by each path it names; the strictest stands. The main is shown the whole request it approves
(over 32 KB: denied). A policy change stops a job whose folder it no longer grants as bound.

## 6. The worker's overlay

One way to show an agent acting, on the Mac and on a worker (the owner, 2026-12-18):

- **The ghost cursor** glides from the robot (a pane's header on the Mac; a screen edge on a
  worker) to the act's target and marks it: a ring, a wash, a key cap, the page's outline, the header's
  address; a cross on failure. A replay: the act is sent first; a target gone ends at the header
  with the act's words.
- It never moves the real pointer or takes the keyboard, never delays the act; under Reduce
  Motion it is drawn at once. `ottospace-core::act` decides; the shell draws.
  On the Mac it now waits where it acted, tagged, on app panes too: [ghost-cursor.md](../ghost-cursor.md).
- **On a worker:** a click-through, non-activating overlay; the robot (a click shows the task and
  *Stop*), a strip with the running command, app control through accessibility actions, real
  input pausing it. Rectangles stay on the worker.

## 7. The main app

- **The Machines pane** (`workers` flag; the owner, 2026-12-20): a tool on the left rail, in
  place of a Workers tool and of remote-devices' Devices tool (its §8). Three sections:
  - **Workers**: a row each: name, OS, state (`online`, `busy`, `reconnecting`,
    `offline · 12m`), CPU (a dot a core), memory used of all and free disk, the lease left while disconnected; a click unfolds the
    tasks running there. *Pair a worker…* (the code field, then the digits and *Pair*), *Remove*.
  - **Remote UIs**: the phone and the Quest (remote-devices), their grants and *Remove*.
  - **Trusted networks**: where the listeners open; *Remove*.

  Every control is the user's alone, as §8 of remote-devices says of the Devices tool.
- **Choosing:** this Mac by default. A `%name` tag; `>name` also names a folder only a worker
  grants. `route` filters (online, runner, alias) then ranks: the tag, the only worker with the
  repository, a declared `os:`, the last choice, OS words. The chip shows the reason before ↵.
- **Routines:** `machine:` in frontmatter (§10); offline, a fire is skipped as missed; the worker
  returns bounded `Artifacts`, validated on the main.
- **Offline:** "Waiting for mini", with *Run here*; no automatic failover. *Run here* is offered
  only while the worker cannot have the job: no `Start` sent, or the worker answered it with
  `Rejected` (a lost `Accepted` must never mean two runs). A `Start` never answered is sent again
  at the next connection: the worker's journal makes the retry safe. The `Start` is kept, as sent,
  in the main's own `workers/jobs.json` (never the task's file, which may be shared) before it is
  written; a job the worker's list lacks is asked for again by its `Start`.

## 8. Threats

| Threat | Outcome |
|---|---|
| A network attacker, or a middleman at pairing | Needs `S` (100 bits) at pairing, a pinned private key after |
| `S` leaked and raced | One held candidate; committed digits differ; no pin without both confirms |
| A compromised main, or an injected agent | The policy's ceiling; with `main_approves_shell` on, an approved command has the account's reach |
| An approved command | Reads and changes what the account can: the user's own sign-in (Windows: `.credentials.json` with its refresh token), `gh`/`git` credentials, the worker's key, pins and policy. A copied worker key lasts until *Remove* on the main; a pin it adds, until *Remove* on the worker |
| A stolen SSH forwarding key | A local forward to the listener's port only; still needs a pinned Noise key |

## 9. Machine providers

A provider makes machines; it never sees a job (the owner, 2026-12-22: SSH over T3 Code's protocol).
Two seams, kept apart:

- **Machine provider:** `list`, `create`, `connect`, `delete`. It gives a machine and a byte stream to
  it; our worker runs there, the wire unchanged. The user's settings name its commands (below). Each act is the user's.
- **Remote runner:** a `Process` for a service that owns the agent's loop (Claude Managed Agents).
  Later. Claude Code's cloud sessions fit neither: no documented way to read events, answer
  approvals or stop, so at most a "send to cloud" that ends in a branch.

**A provider is settings, never code** (the owner, 2026-12-22): `workers.providers` in the user's `settings.json`
names the commands that list its machines and open SSH to one, and which JSON fields to read
(`docs/reference.md`). ottospace names none. Its key is kept with each worker it made. Nothing new is trusted: only
the user writes that file, each command is an argv run by no shell, and a listing gives it one checked word, an id.
`create` and `delete` are optional commands there too. What `create` prints is not read: the list is read again, and
Connect is the user's next act. A machine deleted takes its worker here with it.

**The agent runs on the machine, signed in there once** (the owner, 2026-12-22: once a machine is fine if guided, once a
task is not). Weighed against running it on the Mac with its commands sent over SSH: no runner documents that, each
file read would cost a round trip (0.2 s), and the Mac would have to stay awake. The worker says whether a job would
find a sign-in (`signed-in`); the user's Sign in to Claude… runs its `login` in a terminal, over the provider's `ssh`.
Sign in to Codex… is the same, where Codex is installed: signed out, no task of its is sent there (`worker_takes`), as its
sign-in is the worker's own and cannot come back unseen.
Sign in to GitHub… is the same for that machine's `gh`, offered after Claude's: optional, as only private repositories need it.

The provider's `ssh` gets `-R 127.0.0.1:<there>:127.0.0.1:7879`, so the worker dials its own loopback. `<there>` is a
new random port each session: an SSH server held a frozen session's port for the 58 s watched.
`ottospace-worker join` pins the main and shares the user's repositories; `carry`, alive as long as the session, says
the new port. SSH has authenticated both ends: the provider installs both pins over
it, with no code or digits; `IK` after, as ever. The main can then change the policy over SSH, so
there the VM is the boundary, not the policy (rule 5), and it holds the user's `gh` and cloud sign-ins.

Measured on a cloud Linux VM (NixOS, 2026-12-22; an echo server for the listener):

| | |
|---|---|
| Round trip | 225 ms |
| 8 MB there and back | 38 s by `-R`, 12 s by SSH's stdio (the fallback) |
| Again after the SSH client is killed | 4.5 s, the same port |

**What a job there gets of the user's** (raised by the owner, 2026-12-22):

- **Saved agents:** the runner, model, effort and instructions go in `Start` (`effort`, `told`). `told` is added to the
  runner's system prompt, not the task's words, and journalled: a `Resume` says it again. It adds no right: the policy
  decides as before. A worker of `Hello.version` 1 would drop both unsaid: it is sent neither, and the chat says so;
  a job already sent whole waits until the worker is updated.
- **Skills:** the runner there loads none (`--disable-slash-commands`), the repository's own neither. A `$skill` that is
  its `SKILL.md` alone goes as words in `told` (24 KB in all: one argument, and a Windows command line is short); its
  `allowed-tools` do not. One with more files, or that runs a command as it loads, stays, and the chat says which.
- **The machine's notes** (`~/.ottospace/machines/<name>.md`, on the main): its quirks, fenced as data in the first
  message, so kept in `Start.prompt` there. An agent's own notes stay on this Mac. A job's agent saves
  one on its machine as it files a task (§14).

Proposed, not built:

- **Skills of many files:** first those the repository commits; then those the user picks for a machine, their files
  alone, copied over SSH. Never hooks, settings or MCP servers. To probe: whether the CLI can allow some skills.
- **Ownership:** a machine is the Mac's that connected it: another may pair, not delete it or stop its tasks. A session
  is the Mac's that started it, until handed over. An idle machine is offered for deletion, never deleted by itself.
  Not shared with other people: it holds its user's sign-ins.

Open: a clone stopped from the Mac, and its branch checked out before `Start`; a longer `offline_limit`; on a VM kept
for agents.

## 10. Where a routine runs (proposed)

`machine:` in a routine's frontmatter (the owner, 2026-12-22), one or a list as `model:` is, the first that can take it:

| Value | Runs on |
|---|---|
| none, `local` | this Mac, as today |
| `atlas` | that worker |
| `linux`, `windows`, `macos` | any of that OS (`macos`: this Mac too) |
| `any` | any, this Mac included |

- **Can take it:** online, has the runner, shares the routine's repository, its policy allows the mode.
  Among several: the fewest jobs, then this Mac, then the list's order.
- **None can:** the fire is missed and its row says why. Never this Mac instead, unless the list says so:
  `machine: [linux, local]`.
- **Arming covers it:** it is in the file's hash, so a changed `machine:` asks again; the confirm names the
  machines it means now. A repository's own routine never picks a worker the user did not see there.
- **One matcher in the core**, for a task's `%` too (`%linux`, `%any`).
- **The Mac still keeps the time:** asleep, a fire is missed though a VM is up. Open decision 3 (schedules
  held by the worker) is what changes that, and a cloud VM is always on: the better first case than a Mac Mini.

## 11. Moving a running task to a machine

A task started here goes on on a worker, its work with it; *Bring back* (below) is the same the other way.

- **Who:** the user alone (rule 7): *Move to…* in the task's menu, or `%atlas` in its composer. Its agent may
  only propose it (`task_move`): a card in its conversation with the machine and why; *Move* on it is the user's.
- **One writer:** as a change of agent here (`handover_ask`): the agent saves a handoff (`task_handoff`), its turn
  ends, its process ends, and only then does the worker start. A step that fails, the worker's
  refusal of the `Start` too, leaves the task here with its session, and says why. Once the worker may have the `Start`, nothing here runs it again (§7).
- **What goes:** the checkout as it is, in one commit over `HEAD`: changes not committed and new files git does
  not ignore. Made through an index of its own: the user's index, branch and files stay as they are, and nothing
  is pushed anywhere. Ignored files (`.env`, builds), stashes, submodules' contents and LFS objects stay.
- **How:** a git pack over the link. `Offer` names commits this checkout has; the worker answers with those it
  has too (`Has`); the pack holds only what is past them. In parts of 1 MiB, 64 MiB at most, one at a time
  (`Took`). The `Start` names the commit, so a worker starts on whole work or not at all. None in common: refused.
- **There:** a branch and worktree of its own, `<folder>/.ottospace/worktrees/<name>`: inside the shared folder, so
  the policy's file check holds unchanged, and never over the user's checkout. The folder must allow writing. git
  runs by a fixed argv, no hooks and no filter the repository's config names (the moved files could pick one; a repository whose own config has an `includeIf` is refused),
  every object checked (`index-pack --strict`). A linked worktree, a sparse checkout, or files past 8 GB or half
  the free disk: refused. One move at a time from a main; a stop while it lands starts nothing. Changes not committed here are
  not committed there either.
- **Listed and removed** (link version 7): `ReadTrees` answers with each worktree in `<folder>/.ottospace/worktrees`, its job,
  files not committed and commits on no other branch. `DropTree` names one and that count of files: another count, an agent
  in it, or commits on no branch, and it stays. Its branch goes only with no such commit. The user's word alone, in Machines.
- **What the agent there knows:** the task's words and the handoff, labelled another agent's. Not the conversation:
  a session's file stays on the machine that ran it.
- **In the conversation:** a row where it moved, `Moved to atlas`: the commits and files that went, what stayed,
  and the branch there. What was said here stays above it, what is said there comes below.
- **An older worker** (`Hello.version` under 3): not offered; it says to set the machine up again.

**A task started there** has the same place (`Start.own`, a name from its title; `Hello.version` 6): the worker makes a
branch and worktree at the shared checkout's `HEAD`, then starts the job in it. Many at once, each by its job, unlike
moves; git runs for one at a time. A note among its events says the branch, so again after a lost connection. None could be
made (a read-only folder's too): the job works in the shared folder, as before version 6, and the note says why. What is
said to its agent meanwhile waits here for its `Accepted`; a Stop meanwhile is kept as its end. An older worker: the
name is taken out and the conversation says so. Not built: removing one once its task is done.

**Bring back** (built):

- **Who:** the user alone. The agent there is asked for a handoff as its last reply (it has none of our tools),
  then stopped: one writer at a time.
- **How:** `Fetch` names the job and commits this side has; the worker takes the job's checkout as it is, as
  above, and answers `Work` (the commit, `HEAD`, how many commits and files), then the pack in parts, each after
  the last is `Got`. Or `Kept` and why: its agent still runs, its folder is no longer shared or is read only,
  no commit in common, over 64 MB.
- **What a job may have changed:** its own `.git`: config, hooks (git 2.54 runs those a config names), index flags,
  refs. So the worker's git there only reads names; the files are read by a repository of ours in a temp folder,
  over the job's objects and a copy of its index, with none of its config, and gone after. Refused: a worktree
  that is a link or names another repository, objects borrowed from another (alternates, links), a submodule
  checked out there, a sparse checkout, a file marked so that git misses its changes, a changed file a filter there
  stores in another form (LFS, git-crypt: its plain content would go), a shallow history that ends short of ours.
  An agent begun in that folder, or a grant taken back, while git ran or its pack went: `Kept`.
- **One connection:** what was asked on a connection now gone is dropped, unless asked again on this one.
- **There:** nothing is removed or changed, whatever comes of it; a try that fails is asked again.
- **Here:** a new branch and worktree, never over the checkout it left; then an agent here goes on from the handoff.
  Not by itself where the changes reach what a runner loads unasked: its settings, hooks, MCP servers or
  instructions changed, or settings of theirs are there and anything changed (a script they run may be it). The user starts it then.
  Not followed: a file an unchanged `CLAUDE.md` imports (`@notes.md`), text its agent reads as any other there.
- **An older worker** (`Hello.version` under 5): not offered.

## 12. Evidence from a machine

Built for pictures, video, test logs and `html` pages (there `attach.rs`, version 10; here
`workers/proof.rs`). A job's agent attaches a file there; it is a piece on the task's shelf here, as
`task_evidence`'s are.

- **The agent's act, a file at a time:** a `task_evidence` tool of the worker's own, over the pipes it holds to
  the CLI (as `lookups.rs`; Codex: a dynamic tool, which a thread begun without it never has): `path`, `kind`, `summary`, `subject`, `role`. It attaches
  files alone: no snippet (its reply says those lines), no list.
- **There:** only a job with a worktree of its own (`Job.dir`): not one in the shared folder or the home folder,
  where the user's own files and other jobs' worktrees are. A regular file inside it, by no link out of it,
  git-ignored or not, at most `evidence::MAX_BYTES`. Opened once, checked and read by that handle; one with a
  second name (a hard link) is refused: it may be another job's.
- **The link:** the tool's fields, the file's name and its size, then parts, each after the last is taken, as a
  moved task's pack; one file a job at a time.
- **The call answers once the piece is kept here,** or why not, within a bound. No main connected that takes
  evidence, or the link lost on the way: it fails at once and the agent may attach again. Nothing waits for the
  Mac (a job held open would be killed at `offline_limit`) and nothing is sent again by itself. Attached again
  though the first was kept, its answer lost: the same piece, if it is still the newest of its subject: by its
  bytes, name, kind, subject and role. An older one's bytes again are a new piece.
- **Versions:** the main says it takes evidence on each connection, only to a worker whose `Hello.version` knows
  that message; the worker sends a file only to a main that said so. An unknown message ends the session.
- **Here:** untrusted, so all of it is checked again: `evidence::refusal` on the fields, a size over `MAX_BYTES`
  refused before a byte is written, no more bytes than it said, its name never a path. Written whole into the
  task's evidence folder or not at all, only for the task whose job that is. No tree: its status is unknown.
- **An `html` page is opened sealed** (`web::Page::Sealed`): its kept copy's name says so (`….sealed.html`,
  `web::sealed`), though its task or its record is gone, and such a page is never `file://`, nor in the browser. It
  is a page of ours, at `ottospace://sealed/…`, in a context of its own whose network is shut whole. Stricter than a
  routine's report, which loads public images and opens a clicked link in the browser: `web::local_allows` alone
  (itself and `data:`), an app's `APP_POLICY`, no other file, no logins, and a link opens nothing. Its scripts run.
  So it must be self-contained, as `Kind::Html` asks already. By whatever way it is opened: the shelf, an agent's
  `open_file`, a path in a chat; typed as an address, or linked to or framed by a page here, it is refused. No
  Chromium: its source.
- **A picture in a reply** is found by the path its agent attached, sent with it (`Evidence.there`) and matched exactly
  (`evidence::there`), and drawn from its kept copy; never a file of this Mac's. Each reply keeps
  where it was made and the newest piece there was then (`Item::there`): a path attached again is a later reply's, and
  a conversation moved is read right on both sides.

Slices: ~~the tool, the worker's checks and the link; the main and the shelf, for pictures, video and test logs;
`html`, sealed; a picture named in a reply drawn in the conversation, once attached; Codex's tool~~.

## 13. A machine's change in the code view

The code view of a task on a machine shows its worktree there, never this Mac's checkout. Built (a worker of
version 11).

- **How:** `Fetch` with `look`: the snapshot *Bring back* takes (§11), with its checks and limits, but while the
  agent still runs. It may catch a file half written: the next look has it whole.
- **There:** only a job with a worktree of its own, as evidence (§12): the shared folder holds the user's own files.
  A move stops a look, and a look waits for a move. The same files give the same commit.
- **Here:** the snapshot goes in a repository of ours, one a job (`looks/<job>` in our folder), that borrows from
  this Mac's: nothing is written in the user's, no ref, no object, no file. The last two are kept, and go with the
  job. The code view reads it from the base branch, as another pull request's commit, so what is not committed there
  shows with what is.
- **When:** as the task comes on show, at each turn's end, and while the code view is open. Until the first one is
  here it says so; offline, the last one stays and says it is old.
- **An older worker** (`Hello.version` under 11): the view says to set the machine up again.

## 14. A machine's agent files a task

A job's agent sees the workers and files a task, suggesting one, as an agent on this Mac does. Built (a worker of
version 12; there `query.rs`, here `workers/query.rs`).

- **The agent's act:** `machines` and `task_new` (`line`, `body`, `machine`), tools of the worker's own beside
  `task_evidence` (§12). Any job has them, in a worktree of its own or not.
- **The task is the user's to start** (rule 7): captured, unstarted, the machine a chip on it. Its agent is told
  whose words they are (`agents::filed_by`).
- **What goes there:** each worker's name, OS, state, folders, runners and load. Never a task's title, nor
  anything of this Mac. The reply to `task_new` is the task's id alone: its other fields would say which paths and
  names are here.
- **Here:** untrusted, so checked again: only for a task whose job that is, the socket's limits on the texts, and at
  most 20 of one task's not started (`files_there`).
- **A refusal says nothing of this Mac:** it is decided by the agent's words and the workers alone (`line_there`)
  before a name is looked up here: `>repo` one of the machine's folders, `@agent` one of its runners. What fails
  after that (`suggest_check`) is told in fixed words.
- **The call answers once the task is filed,** or why not, within a minute. No main connected, or the link lost: it
  fails and nothing is asked again by itself; the agent is told the task may be filed all the same.
- **Versions:** as evidence: the main says `TakesQueries` on each connection to a worker that knows it.

**A note on its machine** (`agent_memory`, `scope` `machine` alone; a worker of version 14, `TakesNotes`): asked and
answered the same way. Kept on the main in `machines/<name>.md`, by `agent_memory`'s rules, so the file's size is
bounded. Its words are untrusted, and reach only later tasks on that machine, as data.

- **That machine's alone** (`memory_there`): a job whose task has moved writes neither another machine's nor this Mac's.
- **No run nobody attends** saves one, as on this Mac.
- **A failed write** is told in fixed words, never this Mac's paths.

## 15. Apps on a worker

An agent testing a Windows app reads it where it runs. First slice (2026-12-31), Windows and Claude Code alone:

- **Tools:** `windows` (id, app, title) and `window_read` (a window's controls as an outline, or the part under a
  name), over the CLI's own pipes as evidence (§12): they only read. `window_press` and `window_set` act on one
  control by its own UI Automation pattern: no pointer or key is sent. They wait while the user works in that window.
- **`window_look`:** a picture of the window as it is drawn, though another covers it (`PrintWindow`), at most 1,568 pixels a
  side; with a query, the part where that control is. On a read's terms, and it shows all the window does. Not a menu or
  dialog that is a window of its own. The picture goes to the agent alone: the main shows its size.
- **Every act is asked on the main**, under `auto` and full access too. The request names the app and the control
  (`Button Run debug`; one with no name, `Group with Manual trigger`), and is done once, only where the control of that
  number is still called so. A password is never filled.
- **Who may:** `Policy::apps`, by the program's file name (`ottospace-worker apps allow uipath.studio.exe`), this
  machine's user alone. Password managers and system settings never. A read of an allowed app is not asked; another
  app's window is told as none. Never while locked; a read under way as it locks, or as the policy changes, is not given.
- **A job started with no app allowed has no such tools:** allow it, then start the task.
- **Seen:** UiPath Studio, its web flow canvas too (nodes, their names, buttons), 200 lines in about 2 s; a node searched for, added and undone there.
- **Not yet:** untitled pop-up windows, keys and drags (a wire between two nodes), leave for
  a whole test run at once, the apps in the worker's window, Codex.

## Tests

- **Link:** every pairing path, replay, malformed and oversized frames, `IK` pinned and unknown.
- **Core:** `Origin::Worker` under the property test; `route`.
- **Loopback:** a headless worker and the fake CLI, pairing and a job end to end, keys in
  `OTTOSPACE_HOME`; Stop, lease expiry and a crash end every marked descendant.
- **Ghost cursor:** the act's lifecycle in core, e2e rectangles and frame counts.

## Slices

Isolation and stop before remote execution. Windows is the first worker (the owner, 2026-12-18).
Linux `check` runs clippy for `x86_64-pc-windows-msvc` too; main's run has a Windows job.

1. **`ottospace-link`** (#1117).
2. **Core:** workers, `Origin::Worker`, `Task::machine`, `route`, the `%` tag (#1133).
2b. **The ghost cursor on the Mac** (#1149).
3. **Adapter and Windows groundwork:** `Process::reaped`, `Box<dyn Process>`, provenance (#1151);
   agents, sessions and routines on Windows (#1156); the GPUI spike on Windows (#1157).
4a. **Worker over loopback** (macOS): policy, journal, leases, stop, forget (#1160, #1164); a
   minimal window (#1167).
4b. **Windows port, running as you:** Job Objects, paths, DPAPI, start at login, the user's
   sign-in (#1172). Claude Code from its native installer (`claude.exe` on `PATH`); npm's
   `claude.cmd` is not found.
5. **Main:** listener, SSH carrier, pairing, the Machines pane; a first task on the Windows
   laptop. Cut: 5a this note and the pane over what exists; 5b the listener and pairing; 5c each
   worker's status in the pane; 5d tasks sent; 5d2 their approvals as cards, *Run here*, an
   unsent `Start` kept across a restart; 5e the SSH carrier.
6. **Install** (the owner, 2026-12-21): a packaged Windows download of the worker and its window,
   no Rust or cargo. It opens to the pairing code; folders are granted in its window (no
   `policy.json`); start at login is on. On the Mac, workers are turned on and the interface
   chosen in the Machines pane (no settings JSON). Signing: open decision 8.
6b. **Linux worker**, headless: a static binary, its key, unit and stop. No sandbox or overlay (8).
6c. **Machine providers** (§9): listed and connected as the settings say (`workers/hosts.rs`), then created and deleted, signed in and cloned to.
    Windows ones too (`workers/there.rs`): PowerShell over the same SSH, a boot task (S4U) in place of the unit; the app
    carries that worker, built on the Mac (`scripts/worker-windows`).
7. **The worker's overlay** (Windows first); then routines.
8. **macOS and Linux workers:** Seatbelt, Landlock or bubblewrap, their overlays; app control per
   OS. Linux overlays: X11 full with app control (AT-SPI); KDE and wlroots full, no app control;
   GNOME Wayland a tray and a companion window.

## Open decisions

1. ~~Company-managed?~~ Yes, both ends (2026-12-18).
2. ~~A dedicated user?~~ No: the account that starts the worker (2026-12-21).
3. **Schedules held by the worker.** Recommended: later, on a Mac Mini, by explicit transfer.
4. ~~A dedicated worker after reboot.~~ Starts at the user's login (2026-12-19).
5. ~~Diffs in the review pane.~~ The job's worktree as it is, in the code view (§13).
6. **One link crate for devices too?** Recommended: devices reuse `ottospace-link`'s frames.
7. ~~State under a second principal.~~ None (2026-12-21).
8. **IT's application control** (WDAC, AppLocker, EDR) and an unsigned worker. Recommended: ask
   before 4b ships; sign if required, at the latest for the install (slice 6).
9. **Unknown messages.** A peer meeting an unknown `msg` tag ends the session. Recommended: the
   main refuses an older `Hello.version` at `Welcome` with a reason (slice 5).
10. ~~A switch for evidence in the worker's policy~~ (§12)? None: a job's agent can already say what a file in its
    folder holds (2026-12-30).

## Later

- **Local approvals** (`AskLocal`): the robot asks on the worker.
- **Claude cloud** (the owner, 2026-12-23), after *Bring back*: a place to send a task, not a worker. Tried with
  `claude` 2.1.356: `claude --cloud "<task>"` needs a terminal and prints the session's id and link in about 5 s;
  a repository with no GitHub is uploaded once its user allows it, changes to tracked files too, new files not.
  `claude -p "<text>" --cloud <id> --output-format json` sends a follow-up from a script (1.7 s) and never the reply.
  Attaching (`--cloud <id>`) may be off for an account. `claude --teleport <id>` opens the conversation here, with
  none of the files it left uncommitted: its brief must say to commit and push. So: *Sent to Claude cloud*, Open,
  follow-ups, *Bring back* by teleport; no live rows, approvals or needs-you.
- **What a machine has** (the owner, 2026-12-23): beyond its OS, runners and folders, each worker says what it
  has: tools (`docker`, `xcode`), and what is attached (an Android phone, a simulator). Its user allows each, as
  a folder is; `Hello` carries the names, untrusted. A task or a routine's `machine:` may ask for one
  (`machine: [has:android]`), the box refuses a machine without it, and a device takes one task at a time.
