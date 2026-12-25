# The hub: one ottospace, several screens (design note, 2026-12-25)

Status: proposed. Nothing here is built. The transport for a phone is, in the clear
([remote-devices](../remote-devices/plan.md#dev-transport-2026-12-10)), and so is the link it would
move to ([remote-workers](../remote-workers/plan.md#2-the-link)).

The owner, 2026-12-25: a personal machine that is always on runs ottospace, "have the mobile UI on my
private wifi", and "connect to it from my macbook (which won't always be on)". Order agreed: the
MacBook's app, the phone, then moving tasks.

## The idea

One machine is the **hub**. It owns its tasks: their files, agents, sessions and decisions. A phone, or
another ottospace, is a **screen** onto it, and may go away at any time with nothing lost.

| | A worker | The hub |
|---|---|---|
| Who owns the task | The Mac that sent it | The hub |
| That Mac asleep | The job stops at `offline_limit` | Nothing changes |
| What runs there | `ottospace-worker`, no window | The whole app |
| Who dials | The worker | The screen |
| Crosses the wire | A job's events | Views and requests: the phone's routes |

So a worker is not the answer here: its tasks live on the MacBook, which is the one that sleeps. The hub
may have workers of its own.

## Rules

1. **One owner a task.** A screen keeps no copy on disk and never writes one into its own tasks. What it
   shows offline is its last read, dimmed, with its time, and it can send nothing.
2. **A screen is `Origin::Remote(grants)` on the hub,** as a phone is today: the core's refusals hold
   unchanged. No request reaches the hub's control socket.
3. **A screen is its key.** Paired once, by code, by its user at both ends; removed alone, at once.
4. **Nothing it does moves the hub's screen, focus or keyboard.**
5. **What comes from the hub is data:** untrusted text to the MacBook's app, and never read by its
   agents unless its user puts it there.
6. **Personal machines only,** both ends (remote-devices' scope). See decision 2.

## Step 1: the MacBook's app

**What it shows.** The hub's tasks are in the Tasks list, in their usual groups, its name on each row.
Click one: its conversation, changes and terminal, in the usual views. Its questions join ⌘J and the
`needs you` count. The new-task box takes the hub as a machine (`%studio`), its repositories in the `>`
list. A task with a question on both screens is answered once: the other's card closes with the event,
and a late answer is refused (`ticket`).

**The link.** `ottospace-link` as it is: `XXpsk3` with the 21-character code and six digits, `IK` after,
the same frames, limits and two-phase commit. Changed:

- The prologue: `ottospace-hub/1;initiator=screen;responder=hub`. A worker's handshake never opens a hub
  session, nor the other way.
- The hub shows the code and the MacBook types it: the hub's user is letting something in.
- A port of its own, on interfaces its user names. Wi-Fi, Ethernet or a tailnet.
- Keys and pins in the Keychain, as a worker's; no token on this path.

**The messages.** The phone's route table, one request a message, so both screens share one set of
answers and checks: `Request{id, op, method, path, body}`, `Response{id, status, body}`,
`Changed{seq, topics}`. `op` makes a retried write happen once. `changes`' `seq` and `epoch` catch a
screen up after sleep: it asks for what changed, or reads again on a new epoch.

**In the core.** `hubs::Hub { id, name, state, rows }` beside `workers`, a remote task named
`(HubId, u32)`, never a `Task`: nothing that saves, starts or deletes a local task can take one. An
answer to a remote card is an effect that sends a request, never a local change.

**Not in step 1:** the hub's app and web panes, its layout, its settings, answering its filed decisions.

## Step 2: the phone

Works today on a home network behind the `remote` flag, with one token for every device and all of it
readable by anyone on that Wi-Fi.

**A web page on plain `http://` cannot be given the link's encryption.** Its script would arrive in the
clear, so whoever can change it takes the key; and off HTTPS a browser withholds its own cryptography,
the microphone and notifications. So:

| Way | Encrypted | Needs |
|---|---|---|
| **HTTPS over a tailnet** (`tailscale serve` to the hub's loopback) | Yes; microphone and notifications become possible; works away from home | Tailscale on the hub and the phone |
| Home Wi-Fi, a token a device | No | Nothing |
| A native app on the link | Yes | An app, a paid developer account |

Proposed: the first, and the second kept as an explicit choice that says it is readable on that Wi-Fi.
Either way each device gets its own token: a QR code shown on the hub, a name, its grants, Remove. The
shared token goes.

## Step 3: moving a task

As *Move to…* and *Bring back* ([§11](../remote-workers/plan.md)): a handoff, one writer, then the work as
a git pack (`ottospace-moves`), into a branch and worktree of its own. Different here: **the task itself
moves.** The hub files it as its own and owns it; the MacBook's becomes a closed record that links to it.
The order is offer, land, filed on the hub, then closed here: a break before *filed* leaves it here with
its agent stopped, and asking again with the same id never files two.

Not moved: ignored files (`.env`, builds), and the session itself; the conversation up to there stays
readable on the MacBook.

## The hub as a machine left alone

Checked on the real machine before slice 1, since any may change the design:

1. Its screen locked, a night: agents start, run and ask; the listener answers; a locked screen draws
   nothing, so no view a screen reads may wait for a frame.
2. Asleep: Stay awake is `auto` for work only. A hub must be reachable while idle: a held `on`, or wake
   for network access, tried on Wi-Fi.
3. Restarted: with FileVault on, nothing runs until someone signs in at the machine. The app must then
   open at login. Which agents go on by themselves, and which wait for a message.
4. Updated: `osi` replaces the app under running agents.

## Slices

Each stands alone, behind the `remote` flag.

0. The checks above, on the dev transport as it is.
1. **Link and rules:** the prologue, the hub's messages, `hubs` in the core under the property test. A
   loopback test: pair, read tasks, miss events, catch up.
2. **Read:** pairing in Machines on both sides; the hub's tasks in the list and their conversations.
3. **Act:** answer, message, stop, a new task there; ⌘J. Changes and terminal.
4. **The phone:** a token a device, the QR code, Remove; then the tailnet's HTTPS.
5. **Move there,** then back.

## Decisions for the owner

1. **Is the hub a Mac?** The app runs on nothing else. Assumed: yes. Otherwise it is a worker's job, or a
   headless hub, which is another project.
2. **Is the MacBook managed by an employer?** Then remote-devices' scope excludes it, and this needs that
   scope changed knowingly. Proposed if so: reading and answering personal tasks on it only, and moving
   off in both directions, so no company code reaches a personal machine.
3. **Tailscale for the phone?** Proposed: yes.
