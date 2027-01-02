# The hub: one ottospace, several screens (design note, 2026-12-25)

Status: proposed. Nothing here is built. It builds on two things that are: the phone's routes, sent
unencrypted ([remote-devices](../remote-devices/plan.md#dev-transport-2026-12-10)), and the workers'
encrypted link ([remote-workers](../remote-workers/plan.md#2-the-link)).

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
| What runs there | `ottospace-worker`, a small window to manage it | The whole app |
| Who dials | The worker | The screen |
| Crosses the wire | A job's events | Views and requests: the phone's routes |

So a worker is not the answer here: its tasks live on the MacBook, which is the one that sleeps. The hub
may have workers of its own.

## Rules

1. **One owner a task.** A screen keeps no copy on disk and never writes one into its own tasks. What it
   shows offline is its last read, dimmed, with its time, and it can send nothing.
2. **A screen is `Origin::Remote(grants)` on the hub,** with its own grants (below). No request reaches
   the hub's control socket.
3. **A screen has its own credential:** a key for an ottospace, a token for a phone's page. Paired by its
   user at both ends; removed alone, at once, its waiting requests with it.
4. **Nothing it does moves the hub's screen, focus or keyboard.**
5. **On the MacBook, only `Origin::User` acts on the hub.** The hub cannot tell the MacBook's user from an
   agent there, so the MacBook's core refuses every other origin, under the property test.
6. **What comes from the hub is data,** untrusted, and never in the MacBook's socket state, captures or
   MCP tools.
7. **Personal machines only,** every end (remote-devices' scope). See decision 2.

## Grants

`read`, `answer`, `start`, `control` as today, and `move` (step 3; never a phone's). `control` is a shell on
the hub, and so off until its user turns it on. Kept for each screen in a sealed file (remote-devices §2),
changed by the hub's user alone in Machines: never in `settings.json`, which an agent can write. A change
closes that screen's connection.

Today every device has one set, made in the shell, with `read`, `answer` and `start` always on, and most
reads are not checked. So each request carries its screen's id, reads are checked too, and the grants are looked
up again when a request that waited is carried out.

## Step 1: the MacBook's app

**What it shows.** The hub's tasks are in the Tasks list, in their usual groups, its name on each row.
Click one: its conversation, changes and terminal. Its questions join ⌘J and the `needs you` count. The
new-task box takes the hub as a machine (`%studio`), its repositories in the `>` list.

These are views of their own, drawn from the routes, and show less than a local task's: a terminal's live
screen with no scrollback, a call's output cut short, no paths that open files. Two gaps are closed for
them, and the phone gains both:

- **Permission prompts.** Today a device sees question cards alone: an agent that stops to ask for a
  command shows none, and waits until someone is at the hub. A card for it, answered with `control`, bound
  to the request's digest.
- **Uncommitted changes.** Today `changes` has commits alone.

**The link.** `ottospace-link`'s frames, limits, code, digits, `XXpsk3` then `IK`, and pending pins. New in it:

- A role: its own prologue, key and pins. The key and pins are what keep a worker out; a prologue alone
  would not, since the dialer picks it.
- Its own greeting. Today's carries a worker's runners, folders and policy.
- The order turned round: the hub shows the code and grants access, so it presses *Allow* first and the
  MacBook *Pair* second.
- A port of its own, on interfaces its user names and networks they approved; closed elsewhere.
- The hub's key readable while its screen is locked, once signed in (`AfterFirstUnlockThisDeviceOnly`).

**The messages.** `Request{id, op, call}`, `Response{id, status, body}`, `Changed{seq, topics}`, where `call`
is a closed list of the task operations the phone's routes also call: one set of answers and checks, none
of the page, voice or dispatcher routes.

- **After sleep** the MacBook asks what changed since its `seq`, or reads again on a new `epoch`.
- **A write names what its user saw:** an answer its epoch, `run` and `ticket` (tickets and runs start again
  from 1), a Stop its turn. Anything else by then: refused.
- **Once:** the hub keeps each `op`'s result by screen; a new task's is saved with the task. A write whose
  reply never came is not sent again after a new epoch: the MacBook says it does not know, and reads.
- **Pages:** a conversation comes in pages by size, since a whole one can pass the link's 4 MB.

**In the core.** `hubs::Hub { id, name, state, rows }` beside `workers`, a remote task named
`(HubId, u32)`, never a `Task`: nothing that saves, starts or deletes a local task can take one.

**Not in step 1:** the hub's app and web panes, its layout, its settings, its filed decisions.

## Step 2: the phone

Works today on a home network behind the `remote` flag, with one token for every device and all of it
readable by anyone on that Wi-Fi.

**A web page on plain `http://` cannot be given the link's encryption.** Its script would arrive in the
clear, so whoever can change it takes the key; and off HTTPS a browser withholds its own cryptography,
the microphone and notifications.

Proposed: **HTTPS over a tailnet** (`tailscale serve` to the hub's loopback). It needs Tailscale on the hub
and the phone, works away from home, and makes microphone and notifications possible. Each device gets its
own token by a QR code, a name, grants and Remove. Every device's token is hidden from every reply, not
only its own.

The plain Wi-Fi page goes when this lands, as remote-devices decided: a token read off the Wi-Fi would
undo the MacBook's encryption. A native app on the link is the other way, and needs a paid developer
account. The headset's app uses the shared token today, so it needs a way to get its own first.

## Step 3: moving a task

As *Move to…* and *Bring back* ([§11](../remote-workers/plan.md)): a handoff, one writer, then the work as
a git pack (`ottospace-moves`), into a branch and worktree of its own. Different here: **the task itself
moves.** The hub files it as its own and owns it; the MacBook's becomes a closed record that links to it.

- **Only the MacBook's user starts it, either way,** with the `move` grant. Its messages are the link's
  alone, never routes a phone can call.
- **No two owners.** The MacBook saves *moving* before it asks the hub to file. From then its agent cannot
  start here, after a restart either, until the hub says *filed* or *refused* for that id. A break only
  leaves it asking again; the same id never files two.

Not moved: ignored files (`.env`, builds), and the session itself; the conversation up to there stays
readable on the MacBook.

## The hub as a machine left alone

Checked on the real machine before slice 1, since any may change the design:

1. Its screen locked, a night: agents start, run and ask; the listener answers; a locked screen draws
   nothing, so no view a screen reads may wait for a frame.
2. Asleep: a hub must be reachable while idle. Stay awake's On ends after 8 hours at most, so this needs a
   lasting one, set by its user; or wake for network access, tried on Wi-Fi.
3. Restarted: with FileVault on, nothing runs until someone signs in at the machine. The app must then
   open at login. Which agents go on by themselves, and which wait for a message.
4. Updated: `osi` replaces the app under running agents.

## Slices

Each stands alone, behind a flag of its own, `hub`: `remote` opens the unencrypted listener.

0. The checks above, on the dev transport as it is.
1. **Grants for each device,** with reads checked, and permission cards. The phone gains both.
2. **Link and rules:** the role, the greeting, the messages, `hubs` in the core under the property test. A
   loopback test: pair, read tasks, miss events, catch up, a write sent twice.
3. **Read:** pairing in Machines on both sides; the hub's tasks in the list and their conversations.
4. **Act:** answer, message, stop, a new task there; ⌘J. Changes and terminal.
5. **The phone** over the tailnet's HTTPS, a token a device; the plain page goes.
6. **Move there,** then back.

## Decisions for the owner

1. **Is the hub a Mac?** The app runs on nothing else. Assumed: yes. Otherwise it is a worker's job, or a
   headless hub, which is another project.
2. **Is the MacBook, or the phone, managed by an employer?** remote-devices' scope excludes both, and says
   the phone was, as of 2026-12-18. Proposed if so: check the organisation's rules first; then reading and
   answering personal tasks only, `move` off, so no company code reaches a personal machine.
3. **Tailscale for the phone?** Proposed: yes.
4. **The page first on the MacBook too?** Over the tailnet's HTTPS it opens the phone's page in a browser with
   nothing new to build, but outside the Tasks list and ⌘J. Proposed: use it until slice 4, not instead.
