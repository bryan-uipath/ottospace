# Remote devices: a headset on the home network (design note, 2026-12-07)

Status: proposed. Nothing of the design below is built. A smaller dev transport is, behind the
`remote` flag: [Dev transport (2026-12-10)](#dev-transport-2026-12-10), which overrides the
sections it names until the design below replaces it, and its
[phone's page (2026-12-16)](#the-phones-page-2026-12-16).
Guidelines for the app that uses it: [vr-app.md](vr-app.md). How each device asks agents to
present: [presentation.md](presentation.md). The checks: [slice-0.md](slice-0.md).

Scope (the owner, 2026-12-07): a personal Mac and personal devices. Remote connectivity is not
intended for a managed (MDM) device, on either end: an organisation's own rules decide what may
listen on its machines and which devices may read their content. API only for now: installed
apps, the Quest's first; the phone's browser page is dropped (Later). Reversed for the dev
transport on 2026-12-16: [the phone's page](#the-phones-page-2026-12-16).

Devices only: [workers](../remote-workers/plan.md) are managed work machines (2026-12-18). Devices
stay personal until the phone (work-managed) is revisited.

The owner, 2026-12-06 and 12-07: "mobile access", "being able to work with ottospace from a VR
headset", "a web UI for mobile, and a REST API for a quest 3 app", exposed "just in the local
network", with "authentication set up and pairing to avoid accidentally exposing it in a public
wifi". Decided in the same conversation: no TLS on a network the owner owns; after pairing, a key
pair and encryption underneath HTTP. Asked for here: the entities, streaming, and audio from the
device turned into text.

## Rules

1. **Off until the user turns it on, and open only on networks the user approved.** Elsewhere the
   port is closed, not refusing. Only the user's own act in the app turns it on, approves a
   network or pairs a device: never a socket request, an agent, or `settings_propose`.
2. **The network test keeps strangers' networks out; the key keeps everyone out.** Someone who
   knows the Wi-Fi's password can fake the network (§1). What they reach gives nothing without a
   paired key. Safety never rests on the network test alone.
3. **Shown while on.** The Devices tool's icon and the status bar say the listener is open and
   how many devices are connected (§8).
4. **A device is its key.** Pairing gives each device a key pair; every later connection proves
   it. No password, cookie or bearer token crosses the network.
5. **Everything after the handshake is encrypted.** Requests, replies, events and audio.
6. **A device's request is `Origin::Remote`, never `User` or `Socket`.** The core lets it do what
   its grants name and nothing else (§4), typing into a terminal included.
7. **A device gets a view made for it, never the socket's state.** What the state keeps out
   (decision words, meeting titles, a web pane's URL) stays out here too, or is given by one read
   that the device's grant covers.
8. **Audio is heard and dropped.** It is never stored, logged or sent on; the words go back to
   the device that sent the sound, never into the state (§7).
9. **The control socket does not change.** It stays a same-user Unix socket. This is a second
   listener with a second, smaller closed set of requests.

## Options

| Option | Verdict |
|---|---|
| SSH from the phone to a machine running a TUI (herdr's way) | Not for this: there is no TUI, and a headset wants an API. Worker machines: no longer SSH, a Noise link of their own ([remote-workers/plan.md](../remote-workers/plan.md)). |
| A Cloudflare tunnel with Cloudflare Access | The away-from-home path, later, under the owner's own account: real TLS and a sign-in, but a third party reads the content. It would carry the same routes (§6). |
| LAN, TLS with a pinned certificate | Would do for installed apps. Not chosen: the device proving itself needs client certificates on top, where Noise does both sides in one handshake; and the owner chose no TLS. |
| LAN, plain HTTP, signed requests | Stops replay and forgery; anything on the Wi-Fi reads every reply. |
| **LAN, plain HTTP, a Noise channel inside it** | Proposed. No certificate to trust, other devices see ciphertext, forward secrecy. |
| A browser page for the phone, served by the listener | Dropped for now (the owner, 2026-12-07). Its code would arrive unencrypted before the channel exists, so a tamperer on the Wi-Fi could swap it and take the phone's key. Built on the dev transport (2026-12-16), whose plaintext risk it shares: [the phone's page](#the-phones-page-2026-12-16). |
| Check the device's MAC address | Left out. The key proves more, a MAC is copied by anyone on the Wi-Fi, and a device's private Wi-Fi address changes, so it would raise false alarms. |

## 1. The listener

- Turned on by the user in the Devices tool (§8) and nowhere else; the palette's command opens
  that tool. The core refuses the action from
  any other origin, as `CaptureStart`. Whether it is on, the approved networks and the paired
  devices are not in `settings.json`: they are in the sealed file of §2.
- **Wi-Fi only, IPv4 only, at first.** A wired network has no name or password to test.
- **A trusted network** is one the user approved while joined to it. It is recognised by three
  things together: its name, that it is password-protected (WPA2 or WPA3), and the hardware
  address of its default gateway (the router, from the neighbour table). Not the access point's
  own address: a mesh has one for each node and band, and moving between them is not a new
  network. An open network is never trusted.
- **What the test does and does not stop.** A stranger's access point with the same name cannot
  complete the join without the Wi-Fi password. Someone who has the password (a guest, a device
  on the network that was taken over) can copy all three and stand up a twin: the listener would
  open there. So the test is one layer, and rule 2 is the other: on any network, a peer without
  a paired key gets a handshake that fails and nothing else.
- **Bound to the interface, not only its address.** macOS takes a packet for one of its
  addresses on any interface, so binding the address alone lets a second, untrusted network
  reach it. The socket is bound to the Wi-Fi interface (`IP_BOUND_IF`), and a peer whose address
  is not in that interface's subnet is dropped: traffic routed in from a guest network, another
  interface or a VPN is refused. A peer with the Mac's own address is dropped too.
- The network changes (a new Wi-Fi, a cable, sleep and wake, the gateway's address): the
  listener closes and **every open connection is closed with it**, then it opens again only if
  the new network is a trusted one. Nothing asks the user; the status bar's line says closed.
- Nothing is advertised (no Bonjour). A device learns the address at pairing. If the Mac's
  address changes, the device says it cannot find it and the Mac shows the address again
  (a QR code that carries no secret). A DHCP reservation on the router avoids this.
- What it serves on plain HTTP, to anyone on the network: the upgrade to a WebSocket at
  `/v1/channel`, and nothing else: no page, no file. The `Host` header must be the bound address
  and port, and a request with an `Origin` header is refused: no client is a browser, so a web
  page on any site cannot reach it, by DNS rebinding or otherwise.
- **Before a handshake succeeds a peer gets little.** At most 8 connections that have not
  finished one, 10 seconds to finish it, 4 kB to do it in, and a peer that fails is not heard
  again for a few seconds. No stream, queue or recogniser is made for a peer without a key.

To check in slice 0: reading the Wi-Fi's name needs Location Services for ottospace; whether the
security type and the gateway's hardware address are readable without more permissions.

## 2. Pairing

Started on the Mac, by the user, for one device at a time. A pairing window is open for two
minutes.

1. The Mac shows a QR code: its address, its public key, and a one-time secret of 256 bits
   (the size Noise's pre-shared key is). The
   secret travels through the headset's camera only.
2. The device makes its own key pair, keeps the private key, and starts the handshake of §3
   with the secret mixed in.
3. **The Mac holds the device as a candidate until the device has proved it knows the secret.**
   In this handshake the secret is mixed into the Mac's reply, so finishing the handshake proves
   nothing to the Mac: the proof is the device's first encrypted message after it. Only then is
   the candidate real. A peer without the secret never gets that far, uses up no try, and cannot
   close the window: the secret is too long to guess.
4. **The user confirms on the Mac.** Both screens show the same four digits (from the
   handshake's hash) and the name the device gave. The user presses Pair on the Mac. This stops
   a program on the Mac that read the QR code off the screen from pairing itself first: its
   pairing would show a name and digits the headset does not.
5. The Mac keeps the device's public key, its name, its grants, when it was paired and last
   seen. The window closes.

- **A headset that cannot scan** is not designed here. Eight typed digits cannot carry the Mac's
  address and public key, which the handshake needs before it starts: that path is its own
  design (the address typed too, a password-authenticated exchange that binds both keys). Open
  decision 4.
- **Where it is kept.** `<home>/remote/remote.json`, mode 0600: on or off, the approved
  networks, the devices. It is sealed: a check value made with a key in the Keychain, tested at
  every read. A file that fails the test is not used: the listener stays closed and the status
  bar says why. The Mac's own private key is in the Keychain.
- The Devices tool (§8) lists paired devices: name, last seen, each grant a switch, **Remove**.
  Changing a grant or removing a device **closes that device's connection at once**: its subscriptions and
  any speech stream end with it, and it connects again with what it now has.

## 3. The channel

The Noise protocol (the framework WireGuard is built on), not a design of our own, with
25519, ChaChaPoly and BLAKE2s; in Rust, the `snow` crate. The patterns are to be confirmed in
review against the libraries on each side.

- **At pairing: `IKpsk2`.** The device knows the Mac's key from the QR code and sends its own,
  encrypted; the one-time secret is the pre-shared key.
- **After pairing: `IK`, no pre-shared key.** Each side has the other's key pinned. The Mac
  looks the device's key up in its list and ends a handshake from a key it does not know. There
  is no long-lived shared secret to keep on either side.
- Each connection has fresh keys: what is recorded today cannot be read with a key stolen later.
- **One Noise message is one whole WebSocket binary message**, never a WebSocket frame: a sender
  may split a message over frames. Its size is checked before it is decrypted: 65,535 bytes at
  most, the 16-byte check included. A repeated, reordered or altered message ends the connection.
- A reply longer than that is sent as numbered parts, each a Noise message, and put together
  after each part has passed its check. A message over 4 MB whole is refused.
- No HMAC signing of requests on top: the channel covers both directions.

A new crate, `ottospace-remote`, holds what can be tested without a socket: messages and their
parts, the handshake, the pairing window's rules, the routes and their grants. Pure: std, serde,
`snow`; no I/O, no clock and no randomness of its own (the time and the random bytes for each
handshake are passed in, so a test's handshake is the same every run). The shell owns the
listener and the WebSocket, and translates a route into an `Action` with `Origin::Remote`.
CLAUDE.md's table gets the crate, and the shell's row one more clause: it listens, on networks
the user approved.

## 4. What a device may do

`Origin::Remote(Grants)`: a fourth origin. The shell passes the device's grants; the core decides.
An action from a remote device that its grants do not cover changes nothing, and the model's
property test checks that for every action.

| Grant | Lets the device | Default |
|---|---|---|
| `read` | List and follow tasks, sessions, cards, workspaces, routines, repositories; a terminal pane's text | On |
| `answer` | Answer a card's question; reply to a conversation at its turn | On |
| `speak` | Send audio to be turned into text (§7) | On |
| `start` | Start a task (slice 4) | On |
| `control` | Answer a card that is a permission prompt; insert text into a terminal and press its keys (slice 5) | On (decided 2026-12-07); a switch on the Mac turns it off |

- **Approving and typing are one grant** (the owner, 2026-12-07: "keep it simple and not
  differentiate typing and approve"). A device that can press keys in a terminal can approve an
  agent's prompt there, so two switches would withhold nothing. `control` is as strong as a
  shell as the user.
- **Typing goes through the core.** Today the socket's `type` and `capture` never become an
  `Action`: the shell writes to and reads the terminal itself. For a device they are actions
  (`RemoteInsert`, `RemoteKey`, `RemoteFollow`) that the core checks against the grants and
  answers with an effect, so the property test covers the strongest grant too.
- **A changed rule.** Today the state's `decisions` says "only the user opens it, answers,
  skips, puts off or closes it; a client is refused". An answer from a paired device is the
  user's, given on another screen: this note changes that rule to "the user, or a device the
  user paired and granted". A socket client is still refused.

Never for any device: the test-only requests, settings and their proposals, the week's focus,
sorting filed decisions (triage), pairing, hosting or moving a window, the capture key's capture
(`CaptureStart`), agent mode's grants.

## 5. Entities

Each has an `id` and its `machine`. A client treats names it does not know (a runner, a pane
kind, a state) as opaque: the lists grow.

| Entity | Fields | From |
|---|---|---|
| **Machine** | `id`, `name`, `os`, `os_version`, `arch`, `app_version`, `protocol`, `epoch`, `this` | New. One today: this Mac. Worker machines later |
| **Runner** | `name` (`claude`, `codex`), `display`, `models` | `RunnerSpec`. A runner is its spec: OpenCode or pi is a new row, not a new field |
| **Agent** | `name`, `runner`, `model`, `saved`; `prompt` only on a single read | `agents::Agent` (a tag: a runner and a model) and a saved agent's file |
| **Session** | `id`, `runner`, `model`, `task`, `pane`, `state` (`working`, `waiting`, `ended`), `waits_for` (`permission`, `question`, `input`, `turn`), `turn`, `station`, `context` | `sessions`, `activity::Station`. A run of an agent: one conversation |
| **Card** | `id`, `task`, `ticket`, `kind` (`question`, `permission`), `priority`, `since`; on a single read its form: each question and its options, or the tool and what it would run | `rank::Card::Ask`: an agent stopped on the person. What ⌘J's queue holds |
| **Filed decision** | `id`, `source`, `status`, `triage`, `revision`, `filed`, `expires`, counts; its words only on a single read. Read-only for a device | `filed::Decision` |
| **Task** | `id`, `title`, `state`, `priority`, `project`, `repo`, `worktree`, `agent`, `later`, `session` | `tasks::Task` |
| **Routine** | `name`, `trigger`, `next_fire`, `model`, `permission`; `body` only on a single read | `routines::Routine` |
| **Workspace** | `id`, `of` (`home`, `task`, `session`, `workbook`, `decisions`), `hidden`, `tabs`, each its `panes` | `spaces::Space`, `Tab` |
| **Pane** | `id`, `kind` (`terminal`, `app`, `file`, `explorer`, `review`, `decision`, `web`, `slot`), `cwd`, `name` | `model::Pane`. Never a web pane's URL, as in the state |
| **Repository** | `name`, `path`, `branch`, `worktrees`: each `name`, `path`, `branch` | `repos::Repo`, `Worktree` |

Answers to the owner's sketch:

- **Agent and Session are two things.** An agent is who would run (a runner, a model, a prompt);
  a session is one run of it. A task has a session; a session has no task when it was started in
  a terminal of the user's own.
- **Card is added: what needs the user**, and a device's first screen. It is the core's own
  queue (`decision_queue`), in its order: an agent's question, or its permission prompt once
  those are wired (`agent-runners.md`). A card is one ask: a form of one or more questions,
  each with one or several choices.
- **A session in a terminal that waits has no card.** Its runner draws its own prompt in the
  terminal: the device sees `waits_for`, opens the pane's text, and answers there with `control`.
- **A filed decision is read-only here.** Answering one from a device is later: some of its
  options act on the Mac (`open_link`, `go_to_pane`), which a device must never set off, and
  one starts a task, which needs `start`.
- **Not given to a device at all:** the week's focus card, a settings proposal, triage. They
  change what the Mac does or keeps.
- **Machine has no IP address.** The device already has the one it connected to, and a reply
  need not list the network. `id` is random, made once.
- **Worktree sits under its repository**, as the core has it; a task names both.
- **A prompt, a routine's body, a card's form and a filed decision's words are given by a single
  read, never in a list or an event**, as the socket's `decision` gives a decision's words. A
  device shows them as text, never as instructions to itself.

## 6. API

**One route table, carried inside the channel.** A plain REST call would show its path and method
to the Wi-Fi, so each request is a message in the encrypted channel, shaped as REST:

```
→ {"id":7,"method":"GET","path":"/v1/tasks?state=needs_you"}
← {"id":7,"status":200,"body":{"tasks":[…],"seq":412,"epoch":"k3f9"}}
```

A client library can present it as REST. If a TLS carrier is added later (the Cloudflare option),
the same routes are served as real HTTP, with `SUBSCRIBE` as server-sent events.

| Route | Grant | Gives or does |
|---|---|---|
| `GET /v1/machine` | `read` | This machine; the routes and grants this device has |
| `GET /v1/runners`, `/v1/agents`, `/v1/agents/{name}` | `read` | Runners; agents; one agent with its prompt |
| `GET /v1/tasks`, `/v1/tasks/{id}` | `read` | Tasks, filtered by `state` |
| `GET /v1/sessions`, `/v1/sessions/{id}` | `read` | Sessions; one with what it waits for |
| `GET /v1/cards`, `/v1/cards/{id}` | `read` | The queue in the order ⌘J gives; one card with its form |
| `GET /v1/filed`, `/v1/filed/{id}` | `read` | Filed decisions; one with its words |
| `GET /v1/workspaces`, `/v1/routines`, `/v1/repositories` | `read` | As §5 |
| `POST /v1/cards/{id}/answer` `{"ticket":41,"answers":[[1],[0,2]]}` | `answer`; `control` for a permission | Answers the form: the chosen options of each question. `409` if the task's ask is no longer that ticket |
| `POST /v1/sessions/{id}/reply` `{"turn":9,"text":"…"}` | `answer` | A reply at the turn it names. `409` if the session has moved on from that turn |
| `POST /v1/tasks` `{"text":"…","repository":"…"}` | `start` | Starts a task, as the new-task box does |
| `SUBSCRIBE /v1/events` `{"since":412,"epoch":"k3f9"}` | `read` | What changed (below) |
| `SUBSCRIBE /v1/sessions/{id}/events` | `read` | That conversation as it happens |
| `SUBSCRIBE /v1/panes/{id}/text` | `read` | A terminal pane's screen as text, as it changes (below) |
| `POST /v1/panes/{id}/insert` `{"text":"…"}` | `control` | Text into the terminal as one paste (below) |
| `POST /v1/panes/{id}/key` `{"key":"enter"}` | `control` | One key of a closed list: `enter`, `escape`, `tab`, `backspace`, the arrows, `ctrl-c`. A key is live: the program in front decides what it does |
| `OPEN /v1/speech` | `speak` | Audio in, words out (§7) |

Errors are HTTP's: `403` a grant the device lacks, `404` a path not in the table, `409` stale,
`422` refused as it stands, `429` too many. The table is a closed set, as `Request` is.

Conventions:

- **Versions.** `/v1` changes only by adding: a route, a field, an event, a value of a list. A
  client ignores a field or event it does not know, and shows a value it does not know plainly.
  A change that breaks is `/v2`; `GET /v1/machine` says which the Mac speaks (`protocol`).
- **Ids** are opaque strings to a client, even where the core's is a number. Times are
  milliseconds since 1970, as in the state.
- **Lists** take `limit` (100 at most) and `after` (the last id seen), and say `more`.
- **A write names what the user saw**: a card's `ticket`, a reply's `turn`. Stale is `409`,
  never applied to what came after. A key names nothing (a terminal's screen changes too often
  to pin): the device presses keys only in the pane on show (vr-app.md).
- **A write is applied once.** Each `POST` carries `op`, a random id the device makes. The Mac
  remembers each device's last 256 for ten minutes, across connections: the same `op` again
  gets the first one's reply and is not done twice. A device that lost its connection before
  the reply sends the same `op` again; it never guesses.

**Streaming.** A subscription is a stream of numbered events on the same channel:

```
← {"stream":7,"seq":413,"event":"task.changed","body":{…}}
← {"stream":7,"seq":414,"event":"card.opened","body":{"id":…,"task":…}}
```

- Events: `task.changed`, `task.removed`, `session.changed`, `card.opened`, `card.closed`,
  `filed.changed`, `workspace.changed`. A session's own stream: `text` (the reply as it is
  written), `call` (a tool call, by station), `waits` (it needs the user: what for, and its
  `turn`), `ended`.
- **One count for everything.** `seq` counts every change the Mac makes, and every list reply
  says the `seq` it is true at. A device subscribes first and then reads the lists, and applies
  an event to an entity only if the event's `seq` is higher than the reply that gave it the
  entity. So a change between two reads is never lost.
- **`epoch`** is a random id made each time ottospace starts. A device that reconnects sends
  the last `seq` it saw and the epoch it came with. Another epoch, or a `seq` too far back:
  `resync`, and the device reads the lists again.
- Each subscriber has a bounded queue. One that falls behind is sent `resync` and its queue
  dropped: a slow device never slows the app.
- **A terminal pane's text** is not what `capture` gives (that joins wrapped lines and drops
  blank ones). It is the screen as drawn: its columns and rows, then each row by its place, and
  after that the rows that change. A new whole screen follows a resize, a switch to or from the
  alternate screen, and a `resync`. What a live pass hides on the Mac (`[hidden]`) is hidden
  here too.

**Insert.** `insert` is dictation's `Effect::Insert` (dictation.md §4): one bracketed paste, and
only into a program that asked for brackets (`?2004h`). Then the text is text: a line break in
it is not a ↵, and a program that reads keys one at a time (Vim in Normal mode, a runner's
permission prompt, `less`) does not take its letters as commands. A program that did not ask for
brackets: `422`, nothing typed, and the device says so. Text with a control character is `422`.

## 7. Audio to text

The device's microphone, the Mac's recogniser. The Mac is the transcriber and nothing more:

```
→ {"id":9,"method":"OPEN","path":"/v1/speech","body":{"format":"pcm_s16le","rate":16000,"channels":1,"task":12}}
→ binary messages: the sound, 20 to 100 ms each
← {"stream":9,"event":"words","body":{"settled":"rebase it on main","volatile":"and run the"}}
→ {"stream":9,"method":"CLOSE"}
← {"stream":9,"event":"done","body":{"text":"rebase it on main and run the tests"}}
```

- **The words go back to the device.** It shows them and the user sends them, as a reply, a new
  task or text into a terminal, with an ordinary request. Nothing is inserted on the Mac by
  sound: dictation's rule "release inserts, never sends" holds on the device.
- **Into a terminal** (the owner, 2026-12-07: "type into a terminal (via dictation)"): the words
  wait in the device's field until the user sends them; `insert` puts them in as a paste, which
  runs nothing; Enter is `key`, a press of the user's own. Dictation's rule 4 holds: nothing
  spoken runs until the user presses Enter.
- The engine is the one transcripts and dictation use (Apple's `SpeechAnalyzer`, on the Mac,
  through `ottospace-mac`'s shim). `task` or `repository` only biases the vocabulary, as
  dictation's §5.
- Raw 16 kHz mono PCM: 32 kB a second, nothing on a LAN, and no codec to add.
- Dictation's rules, as they apply here: the Mac's own microphone is never opened by a device
  (rule 1: this is the device's microphone, opened there by the user); the audio never leaves the
  Mac once it arrives (rule 2); the words are never in the state (rule 5).
- One speech stream a device, five minutes at most, ended when its connection ends.
- The model missing: the stream fails saying so, as dictation's start does.

The shim takes pushed sound already (`Recogniser::feed`, as dictation feeds it). To check in
slice 0: that 16 kHz 16-bit sound gives words as good as the microphone's.

## 8. The Devices tool

Replaced (the owner, 2026-12-20): its controls are the **Remote UIs** and **Trusted networks**
sections of one Machines pane ([remote-workers](../remote-workers/plan.md) §7), beside worker
machines. Machines shows with the `workers` flag, at the left rail's foot; `remote` gates only
what those two sections hold. What follows holds for them, its icon and placement replaced.

The owner, 2026-12-07: "an additional 'tool' in the bottom right like a phone/mobile app to
manage connectivity". One place for all of it, beside the transcript's tool, wherever that is,
with a phone for its icon: with tabs in panes (`pane_tabs`, on by default) the left rail's foot,
after the tools there (`Section::tool`: Skills, Calendar, Marks, Changes); with them off the
drawer's rail at the window's right, in its foot under the divider, which is the bottom right.

Behind a feature flag, `remote`, off by default. **The flag only hides; it never opens.** Flags
are in `settings.json`, which an agent can write. So turning the flag off also writes "off" in
the sealed file, and turning it on shows the icon and nothing more: the listener opens only by
the panel's switch.

**The icon says the state**, with no words and no motion:

| Icon | Means |
|---|---|
| Grey | Off |
| Plain, a slash through it | On, but closed: this network is not trusted, or the file failed its seal |
| In colour | Listening |
| In colour, a number | That many devices connected |

It is a readout, as the status bar's count of agents is: it changes when the user turns it on
or off, the network changes, or a device comes or goes, and never with a toast, a sound or
motion. A device connecting needs nothing from the user.

A short window folds the rail's tools into one `…` cell. While that hides the phone, the `…`
cell wears its state (the slash, the colour, the number), so rule 3 holds at any size.

**A click shows its panel**: its section, shown as any tool's is; again hides it. Top to
bottom:

1. **Remote devices**, a switch: on or off. Under it one line of where things stand:
   `Listening on <network> · <address>`, or `Closed: this network is not trusted` with **Trust
   this network** (offered only on a password-protected Wi-Fi; an open or wired one says why
   not), or `Closed: its file failed its check`.
2. **Devices**: a row each. Its name, a dot while connected, when it was last seen, its grants
   as switches (`read`, `answer`, `speak`, `start`, `control`), **Remove**.
3. **Pair a device…**: the QR code and the time left; then, once a device has proved the secret,
   its name and the four digits with **Pair** and **Cancel** (§2). A pairing ends by Cancel or
   at its two minutes, never because the panel was hidden: the QR code is drawn only while the
   panel shows, and is there again when it is shown again.
4. **Trusted networks**: a row each, **Remove**. Removing the one in use closes the listener and
   every connection.
5. **Show this Mac's address**: the QR code that carries no secret, for a device that lost it.

- **Every control in it is the user's alone.** The core refuses each of its actions from any
  origin but `User`: a socket client's click or key on the panel does nothing, as on the quit
  question.
- **Only the user shows it.** The socket's `section` request opens any section today; for
  Devices it is refused. A client can still show another section over it, which hides the
  panel and changes nothing (a pairing goes on, above).
- **No sneak labels on the panel.** A label is typed into a buffer a socket client's keys also
  reach, so a client could change which control the user's last letter picks; and a labelled
  control's id and place are in the state while labels show. The panel's controls take the
  pointer and the panel's own keys only, and are never among `sneak.targets`.
- **Never in a picture ottospace takes.** The bug reporter photographs the window: with the
  panel on show it is masked in that picture, as a hosted app's pane is.
- **The status bar's line** (rule 3) shows whenever remote is on: `Remote: 2 devices`, or
  `Remote: closed` on a network that is not trusted. A click on it shows the panel.
- **Not Settings.** Settings is `settings.json` in an editor, which an agent can write and
  `settings_propose` can change. None of this is a setting (§1, §2): the panel is the only place
  it is changed.
- **Never in the state:** a device's name, an address, a network's name, the QR code, the
  digits. The state's `remote` stays counts (Tests). The panel's controls have ids that name
  nothing (`remote-device:2`, never a name). Where they are drawn is in `remote_rects`, null
  outside a test run.
- **Asks nothing by itself.** Pairing's confirm is in the panel the user opened to pair. A
  device whose key is no longer known is ended without a word on the Mac.

## Limits

- **At home, on Wi-Fi.** Away from home there is no path until a TLS carrier is added (the
  tunnel). A Mac on a cable only cannot use it yet.
- **A VPN may block it.** One on the Mac that sends everything through its tunnel may keep LAN
  devices from reaching it.
- **The port is visible** to the network while it is on: that something listens, not what it
  says.
- **Someone with the Wi-Fi's password can fake the network** (§1) and can keep a device from
  connecting. They cannot read the channel, pair, or act.
- **A key press is live.** `insert` cannot run anything; `key` can: Enter runs what is at the
  prompt, and the screen may have changed since the device drew it.

## Safety

- The listener is the one new way in. It is closed off trusted networks, serves nothing but a
  handshake to a stranger, bounds what a stranger can use (§1), and ends a handshake from a key
  it does not know.
- A paired device that is stolen: Remove ends it. Its grants bound what it did meanwhile; the
  defaults let it read, answer, approve, start a task and control a terminal: keep the
  headset's own lock on.
- With `control`, the pairing key and the channel are what stand between the Wi-Fi and a shell as
  the user. That is why a device is its key, nothing is served to a stranger, and each grant can
  be turned off on the Mac, for one device.
- **An agent on the Mac.** One held to the control socket or to ottospace's MCP tools cannot
  open the listener, pair, or raise a grant: those are the user's acts in the app (rule 1), and
  none is a setting. One with a shell as the user can already type into terminals; what it must
  not gain is a way in from the network that outlives it. Writing `remote.json` by hand does
  not give it one: the seal's key is in the Keychain, and a file that fails the seal closes the
  listener. This raises the bar; it is no wall against code running as the user, which can ask
  the Keychain too (the user is then asked to allow it). A program that reads the pairing QR
  off the screen is stopped by the confirm on the Mac (§2).
- Text a device receives (titles, questions, a conversation, a terminal's rows) is data from
  agents and files. The device's app shows it and never acts on it.
- New dependencies (`snow`, a WebSocket crate) pass `cargo deny` and the seven-day cooldown.

## Tests

- **Core.** `Origin::Remote`: each grant lets its actions through and no other; `RemoteInsert`,
  `RemoteKey` and `RemoteFollow` need their grants; a permission card needs `control`; a card
  answered with a ticket that is no longer the ask changes nothing; turning it on, pairing and
  approving a network are refused from every origin but the user, as is every control of the
  Devices tool's panel. The property test sends every
  action as a remote device with every set of grants.
- **`ottospace-remote`.** Both handshakes against the patterns' test vectors; a candidate is not
  a device until its first message passes; a peer without the secret closes no window; an
  unknown key, a repeated, reordered or altered message end the connection; a message split over
  WebSocket frames is read whole; one too long is refused before it is decrypted; every path not
  in the table is `404`, every route without its grant `403`; the same `op` twice is done once;
  replay from `since`, another epoch, and `resync`.
- **E2E.** A test run listens on loopback only, never an interface, with a made-up trusted
  network (`OTTOSPACE_REMOTE_NETWORK`, read only under `OTTOSPACE_E2E`) and keys in the folder
  `OTTOSPACE_HOME` names, never the Keychain. A test client pairs, reads, follows events, answers
  a card, inserts into a terminal that asked for brackets and is refused by one that did not,
  loses a grant and is disconnected, is removed. The tool's icon by state, and the `…` cell's
  in a short window; its panel shown by the user's click and refused to a client's `section`;
  a pairing that goes on while another section shows, confirmed by the user's press alone; the
  flag turned off and on again leaves the listener closed; with labels up no target is the
  panel's, and the whole reply holds none of the fixture's names, address or code. The made-up network changing closes its
  connection. Speech in a test run is a fixture's words, never the recogniser. The state's
  `remote`: `on`, `trusted`, how many devices are paired and connected; never a key, a name or
  an address.

## Slices

0. **Checks, before the listener** ([slice-0.md](slice-0.md): each with how to run it and what
   changes if it fails). What reading the Wi-Fi's name, security and gateway needs; binding to
   an interface. On the Quest: a Noise library, reading a QR code, a microphone stream. The
   speech shim taking pushed sound.
1. **The rules.** `Origin::Remote(Grants)` in the core with its tests; `ottospace-remote`:
   messages, handshakes, pairing rules, routes. No listener.
2. **Listen, pair, read.** The Devices tool: turning it on, trusted networks, the sealed file,
   its icon and the status bar's line, the device list, the `read` routes and `/v1/events`. First client: a command-line test
   client, then the Quest app.
3. **Answer.** Cards and replies; the grants.
4. **Speech, and starting a task.** With slices 2 and 3 this is the whole loop from the headset
   (the owner, 2026-12-07: "work from vr easily when on my local network"): say a task, watch it,
   answer and approve, read the result.
5. **Terminals.** A pane's text, insert and keys: words spoken on the headset into a terminal.
6. **Later**: answering a filed decision; worker machines behind the same entities; a wired
   Mac; a TLS carrier; a phone, as an installed app or, with its limit accepted, a page.

## Open decisions

Decided, 2026-12-07:

- **A device may approve and may type into a terminal**, by dictation, on by default: "as long
  as we can disable on the mac later that's ok, it's only in the local wifi anyway". One grant
  for both, `control`. Each grant is a switch on the Mac. (A filed decision's acting options
  come with slice 6.)
- **A fake of the home network by someone with its password is accepted** (§1): the key still
  keeps them out, and "i can set a private wifi later if needed". Nothing asks the user after a
  network change.
- **The Devices tool sits beside the transcript's tool** (§8), on whichever rail holds it: the
  owner, on the mockup, "let's roll with it".
- **API only for now.** The phone's browser page is dropped; an installed iOS app needs a paid
  Apple developer account, so the phone waits.

Open:

1. **Words to the device, or straight into the task?** Proposed: to the device (§7). Straight in
   is faster and breaks "release inserts, never sends".
2. **Finding the Mac after its address changes.** Proposed: show the address again on the Mac.
   Bonjour would be easier and tells the network ottospace is there.
3. **Words at a shell prompt.** Spoken words are a prompt to an agent in a terminal, but not a
   shell command. Dictation's §4 has an agent CLI translate them, and shows the command with its
   risk before it is inserted. Proposed: the same for a device, the Mac translating and the
   device showing the command; until then words go in as said.
4. **A headset that cannot scan a QR code** (§2). Proposed: design it only if slice 0 finds the
   Quest app cannot read its camera.

## Dev transport (2026-12-10)

What is built, so the headset's app can be written now. The owner, 2026-12-10: no
encrypted channel in the device's app; the network is the safety, the owner's own Wi-Fi now and
a tailnet later. The device's runtime speaks plain `http` and HTTP/1.1, with no TLS and no
custom headers.

**Decided.**

- **A bearer token in the path**: `http://<mac>:7878/v1/<token>/tasks`. 32 random bytes as hex,
  made once in `~/.ottospace/remote/token` (folder 0700, file 0600); `ottospace remote` prints it
  and the URLs. A wrong token is `404`, as a path not in the table; it is compared in constant
  time. Nothing logs a request's path; the event log has the listener's address count and port.
- **Off by default**: the Experimental `remote` flag. On, it opens the listener; off, it closes
  it. (Other flags only hide; this one also listens.)
- **Where**: 127.0.0.1, and the IPv4 addresses of the interfaces `remote.interfaces` names
  (`["en0"]` Wi-Fi, `["utun4"]` a tailnet), on `remote.port` (7878). Read again every 5 s: a new
  address is bound, a gone one closed with every connection it accepted, the rest left as they
  are (their sockets, the epoch); one that did not bind is tried again at the next read, loopback
  kept. A VPN or tailnet interface is allowed, where §1 refuses it.
- **The token** is made once: the first file linked in place wins (the app and `ottospace remote`
  at once), and a valid one is never replaced. No reply and no pushed message holds it, nor any
  live task pass (`pass::hide`, as the control socket's): a pass an agent quotes, a tab's title,
  the Mac's draft, a screen, each read `[hidden]`.
- **Grants**: `read`, `answer` (a card, or a message to a task's agent) and `start` (a new
  task, its agent started), always; `control` (type into a task's terminal) only with
  `remote.control: true`, default false, where §4 has it on. Telling an agent that asks nothing
  (`bypassPermissions`, started so or switched to it, or an armed routine's run that asks for it)
  is as strong as a shell: a message to one, or a start of one, needs `control` too (`403`), and
  a message queued without `control` is not sent by itself once its agent has come to ask
  nothing: the queue waits for the user's ↵. Claude's `auto` and `acceptEdits` still ask for
  commands: `answer` is enough. A device's action is
  `Origin::Remote(grants)`; the core refuses any other action from it, and the remote actions
  from anyone else (`model::remote`, the property test).
- **Polling or a socket.** The device reads snapshots over HTTP, then either long-polls
  `changes` or holds the WebSocket. Both say which topics changed; it reads those again.
- **Talking to tasks** (2026-12-10, for the headset's voice): a message to a task's agent is what
  ↵ in its composer does, the composer on the Mac untouched: sent now if the agent is idle,
  queued while a turn runs or a card waits, and queued for the start of one that does not run
  (which it is then; a new session's own first turn goes first). It waits in the task's queue,
  not the Mac's composer, so a start that fails leaves it there. An agent that is stopping
  refuses it (`409`): nothing restarts one for a device. A new task is what the new-task box's ↵ does: the line read for its tags, a long
  first line cut into the title and asked whole, the agent started. Neither changes what the
  Mac shows: no drawer, space, tab or focus; and neither makes a worktree (only the user's ↵ does).
  Nor does an answer: one to the card on show in Decisions, its last too, leaves Decisions on show
  until the person's next step. Typing into a terminal leaves its scroll position and the command
  a workspace offered there alone.
- **Speech** on the Mac: a device sends a clip (WAV, 16 kHz mono 16-bit, a minute at most) and
  the Mac hears it with Apple's on-device recogniser, the one dictation uses (§7's engine), then
  sends the words as a message or files them as a task. One clip at a time: another while one is
  heard is `503` at once, holding no connection. The sound is kept in
  memory only for the request and dropped; neither it nor the words are logged. A 4.8 s spoken
  clip takes about 0.25 s, 29 s about 0.6 s (an M3, the model in).
- **Say** (2026-12-11): a device sends what the user said (JSON words, or a clip heard as
  `voice` hears one) with what they looked at, and a router on the Mac decides: a message to a
  task, a new task, or nothing. The router is the summarizer's path: `claude -p` with no tools
  (since agents step 3b, the user's Claude permission rules: `translate::as_a_task`) and no MCP servers, the `summarize.model`, from an empty folder (`ottospace_agents::say`). Since
  2026-12-12 (the `say_warm` flag until 2026-12-20) a say with no tools (a device without control, or a preview) goes to one process
  kept between says, the dispatcher's model with no tools, a line of JSON in and out (measured,
  haiku: a router started for a say 4.4 to 4.8 s through the login shell, the kept one 0.5 s after
  its first); a say with tools still starts its own, so its job stays its own session. The kept one
  remembers earlier says, and is started again after 20 says, 10 idle minutes, a failure, or
  another dispatcher, grants or token (a device that lost `read` must not hear earlier titles
  back). It is
  told the words and the note fenced as untrusted content, the context as facts, and the
  candidates: the open tasks (id, state, and for a device with `read` the title; fenced), the repository names, the saved
  agents' names (`Model::remote_say_input`). It answers one line of JSON, one of
  `{"do":"message","task","text"}`, `{"do":"new_task","title","text","repo","agent","priority","project"}`,
  `{"do":"snooze","task","minutes"}`, `{"do":"ask","text","tasks"}`, `{"do":"reply","task","text"}`, `{"do":"none","why"}`. **The decision is data**: the core checks it (`model::remote_say`): a
  message only to a task `remote_message_check` takes; a repository listed, a saved agent, a
  priority 1 to 9, title and text non-empty, text 4,000 characters at most; anything else,
  malformed JSON or another `do` is `none`, saying why. Applied by default, through the routes'
  own paths (`POST tasks/<id>/message`, `POST tasks`, their checks again), so it changes nothing
  the Mac shows; `?propose=1` applies nothing and gives the decision, for the device to apply
  with those routes. **No confused deputy**: for a device with `read` the router sees other tasks'
  titles and the looked-at task's newest messages (a pass in them hidden first), and could be
  steered by either. So only the user's own words are carried out at once (a message to
  `context.task`, or a new task titled in their words, whose text says what they said:
  `same_words`, `of_words`). Words the router wrote, and a
  message to any other task, are a proposal (`did: "none"`): the reply's `show` says the action,
  the task and its title, the exact text, the request (`route`, `body`) that carries it out, and its
  `trust` (`send`, `arrange`, or null for words shown alone: the core's `Trust::of`, never the router's);
  the device shows it, holds it (its own cancel window), and sends it itself. A `reply` is words
  to show (a summary), nothing done, for a device with `read`. A title with a tag in it is
  refused (the line's last tag would outrank the checked field). The reply's `text` passes the
  replies' gate, as the decision does. **Caps**: a device with neither `answer` nor `start` is `403` before its
  clip is heard or the router runs, `propose` too; one router at a time, another `say` `503` at
  once, never queued; a call the device has stopped waiting for (40 s) runs no router. Neither
  words nor answer are logged. `POST say` only,
  not the socket (a router may take 30 s). Tested by the core's `remote_say` tests, the loopback
  test `said_words_are_routed_then_sent_filed_or_kept`, and the e2e test
  `a_remote_device_says_words_and_the_router_files_or_sends_them` (`OTTOSPACE_SAY` a stand-in).

**Deferred**: Noise (§3), pairing and per-device keys (§2), the Keystore, trusted networks and
`IP_BOUND_IF` (§1), the Devices tool and its status-bar line (§8), streamed speech and its
volatile words (§7: a whole clip here), a clip over the socket, a `repo` for a spoken new task, a
new task in a new worktree, the `speak` grant (a clip needs `answer` or `start`), replies at a
turn, sessions, filed decisions, `op` ids for retries, bracketed `insert` and the
closed key list (§6: `input` here writes the text as typed keys), limits per device.

**Accepted risk.** Anyone on the same Wi-Fi reads every request and reply, the token included,
and can replay it: with `control` on, that is a shell as the user. `start` and `answer` are on
always: a device with the token starts agents and tells them what to do, which with their tools is
close to that shell too; and a clip's sound crosses the Wi-Fi unencrypted, readable by anyone on
it. For the owner's own network only. The route to encryption is **Tailscale**: name the tailnet's interface and turn the Wi-Fi's
off; WireGuard carries everything, and only the owner's tailnet devices reach the port.

**Changed rules**, for the dev transport only:

- §1's "Wi-Fi only, trusted networks, VPN refused": any interface the user names.
- Rule 4 ("no bearer token crosses the network") and rule 5 (encryption): not held. See the risk.
- Rule 7 and §5's "never a web pane's URL": a web tab gives its URL with the query and fragment
  cut (`https://example.com/a?token=1#x` is `https://example.com/a`; `user:pass@` cut too); its
  title is made from that URL's host alone (`https://me:pw@host/a?x#y` is `host`), never the tab's.
- A card's id is its task's: `POST cards/<task>/answer` names the ticket and the run of the agent
  that asked it (`run`: tickets start again in each run) in its body.
- §5's Session: `GET agents` lists a session no task has (`task` null), with its runner's
  `session` id, never its title. Its `file` is a label (the path's last two parts), as the city
  names a building: the model holds no more.
- Rule 8 and §7's "the words go back to the device; nothing is sent by sound": `POST voice` hears
  the clip and sends its words in one request (the device's own send). The words come back in the
  reply, then are in the conversation as any message is; still never logged.
- A task's composer text on the Mac and its queued messages, which the state gives only as
  counts, are in `GET tasks/<id>/conversation`: one read of one task, its words as its entries are.
- Pull request titles, which the state never holds, leave the Mac on `GET prs`, cleaned to one
  line; a link only as a plain `https://github.com/<owner>/<repo>/pull/<n>`.
- Routine names, cron patterns and next fires leave the Mac on `GET routines` (2026-12-16): each
  routine's label, its repository's name, whether it is armed, its latest run's task, state and
  level and report kind (`html`, `markdown`). Never its file, model, agent or body (the prompt). A device's read also has the Mac read
  the routines folder while it follows (ten minutes from its last read), the section open or not.
- A task's summarized name, needs line and brief, which the state gives only as whether they
  show, are in `GET tasks/<id>/brief`: one read of one task, what the app holds. It never asks the
  summarizer.
- A task's changed files' paths and a changed file's lines leave the Mac (`GET tasks/<id>/changes`,
  `.../changes/file`): one read of one task, or of one file the list names; never on the feed.
- A code city's paths, which the state never names (its `city` gives counts and rects), are in
  `GET tasks/<id>/city`: one read of one task, each box's path from its checkout's top. A device's
  read also has the Mac read that checkout's files and change while the device follows it (ten
  minutes from its last read), city on show or not.

**Routes.** Every path starts `/v1/<token>/`. Every JSON reply adds `seq` (the change count it is
true at) and `epoch` (random, made each time the listener starts). Errors are
`{"error": "..."}` with `400` bad body or no text (or a broken WAV: cut short, half a sample; a `voice` `task` that is not one id; an answer without `run`; a socket without its key or version 13), `403` no `control` (to type, or to tell an agent that asks nothing), `404` no such thing or
wrong token, `405` wrong method, `409` stale card (or a message the task cannot take: done, run
in a terminal, its session at work elsewhere, its agent stopping, its queue full), `413`/`431` too large, `415` a clip
not `audio/wav`, `422` answers that do not fit (a clip of another format, a repository not listed,
no title, no words heard), `426` the socket without `Upgrade: websocket` and `Connection: Upgrade`, `503` the app did not answer in
5 s (a new task whose line is read later than that is not filed: the device may send it
again), the recogniser could not hear (the model missing, say), or another clip is being heard. A clip refused after it was heard
says its `text` beside the error, so the device keeps the words.

| Route | Gives or does |
|---|---|
| `GET machine` | `{"protocol":"dev-1","grants":{"read":true,"answer":true,"start":true,"control":false}}` |
| `GET tasks` | The Tasks inbox in its order; `repos`, the names a new task's `repo` takes |
| `GET cards` | The question cards waiting, in ⌘J's order, each with its questions |
| `GET status` | The status bar's agent counts, the cards waiting and the Mac's load: counts only |
| `GET prs` | Each listed repository's pull requests as the app last read them (Repos' read): never read for the device |
| `GET agents` | Each live agent session, a task's or none's: what it does now, as the code city's icon |
| `GET routines` | Each routine in Routines' order: its schedule, next fire, armed or not, its latest run. Never its file or body |
| `GET tasks/<id>/conversation` | The task's conversation as the drawer folds it |
| `GET tasks/<id>/workspace` | Its panes, each a stack of tabs; a terminal tab with its screen |
| `GET terminals/<pane>` | A task's terminal's screen |
| `GET tasks/<id>/brief` | Its summarized name, needs line and brief, as the app holds them |
| `GET tasks/<id>/changes` | Its checkout's files changed from its base, as the review list reads them |
| `GET tasks/<id>/changes/file?path=<percent-encoded>` | One of those files' diff, as hunks of lines (2,000 at most) |
| `GET tasks/<id>/city` | Its checkout's code city as boxes: each folder and file, where it stands, lit, changed |
| `GET changes?since=<seq>&wait=<ms>&epoch=<epoch>` | The topics changed after `since`, once one has or `wait` (25 s at most) passed |
| `GET events?since=<seq>&epoch=<epoch>` | The WebSocket (`Upgrade: websocket`): after `hello`, the topics changed after `since` |
| `POST cards/<task>/answer` `{"ticket":7,"run":2,"answers":[[0],[1,2]]}` | Each question's picked options. `{"answered":true}` |
| `POST terminals/<pane>/input` `{"text":"ls\r"}` | Typed into the terminal (`control`). `{"typed":true}` |
| `POST tasks/<id>/message` `{"text":"and run the tests"}` | To its agent, as its composer's ↵ (`answer`). `{"sent":true}` |
| `POST tasks/<id>/queue/send` | Its queued messages now, as its Send now (`answer`). `{"sent":true}`; `409` nothing to send |
| `POST tasks/<id>/stop` | Its running turn stopped, as Esc (`answer`). `{"stopped":true}`; `409` no turn runs |
| `POST tasks/<id>/snooze` `{"minutes":30}` | Off the inbox until then (`answer`; 1 to 10,080). `{"snoozed":true,"until":…}` |
| `POST tasks` `{"text":"fix the login","repo":"app"}` | A new task, as the new-task box's ↵ (`start`; `repo` optional). `{"task":2}` |
| `POST voice?task=<id>`, `POST voice` | A clip (`Content-Type: audio/wav`), heard on the Mac, then a message to `id`, or a new task. `{"text":"…","task":2,"created":true}` |
| `POST say[?propose=1]` `{"text":"…","context":{"task":1,"pane":3,"repo":"app","note":"…"}}`, or a clip with `?task=&pane=&repo=&note=` (URL-encoded) | Routed on the Mac to a message, a new task or nothing (`answer` or `start` for what it decides). `{"text":"…","did":"message","task":1,"created":false,"decision":{…}}`; with `propose`, `{"text":"…","decision":{…}}` |

```
GET tasks
{"tasks":[{"id":1,"title":"fix the login","group":"needs_you","state":"needs_you","priority":3,
  "project":null,"repo":null,"agent":null,"runner":"claude","doing":"Bash","card":7,"needs":false}],
 "repos":["app","web"],"seq":4,"epoch":"cbc020ff5f5a90d7"}

GET cards
{"cards":[{"task":1,"ticket":7,"run":2,"title":"fix the login","since":1765390000000,
  "questions":[{"header":"Scope","question":"Which login?","multi":false,
    "options":[{"label":"Web","description":"the site"},{"label":"CLI","description":""}]}]}],
 "seq":4,"epoch":"..."}

GET status   (usage null while none is read; a figure not read null)
{"working":2,"in_terminal":0,"needs_you":1,"cards":1,
 "usage":{"cpu":23,"gpu":8,"memory":61,"disk":{"free":412000000000,"total":994000000000}},
 "seq":4,"epoch":"..."}

GET prs   (`read: false`: the app holds no read of it; `prs` is then empty, not "none")
{"repos":[{"name":"app","read":true,"prs":[
  {"number":7,"title":"Fix the zoom","state":"open","draft":false,"branch":"fix/zoom","base":"main",
   "checks":"pending","worktree":"app-zoom","task":1,"url":"https://github.com/o/app/pull/7"},
  {"number":3,"title":null,"state":"merged","draft":false,"branch":"fix/zoom","base":null,
   "checks":null,"worktree":"app-zoom","task":1,"url":null}]},
  {"name":"web","read":false,"prs":[]}],"seq":4,"epoch":"..."}

GET agents
{"agents":[{"task":1,"session":"9f2c…","runner":"claude","model":"claude-opus-4-7","state":"working",
  "station":"files","file":"src/login.rs","mood":null,"subagents":{"count":1,"stations":["shell"]},
  "context":0.82,"context_level":"amber"},
 {"task":null,"session":"a41d…","runner":"codex","model":"gpt-6","state":"waiting","waits_for":"turn",
  "station":null,"file":null,"mood":null,"subagents":{"count":0,"stations":[]},
  "context":null,"context_level":null}],"seq":4,"epoch":"..."}

GET routines   (`on: false`: no routines folder; `routines` is then empty)
{"on":true,"paused":false,"broken":0,"routines":[
  {"name":"digest","repo":null,"group":0,"schedule":null,"kind":"event","next_fire":null,
   "bypass":false,"armed":"off","missed":false,"run":null},
  {"name":"ci","repo":"app","group":1,"schedule":"0 2 * * *","kind":"cron","next_fire":1765936800000,
   "bypass":false,"armed":"on","missed":false,"run":{"task":4,"state":"done","level":"normal","report":"html"}}],
 "seq":4,"epoch":"..."}

GET tasks/1/conversation
{"task":1,"native":true,"live":true,"doing":"Bash","entries":[
  {"kind":"user","text":"fix the login","tags":[">app"]},
  {"kind":"assistant","text":"Looking at the form.","streaming":false},
  {"kind":"tools","group":41,"title":"Read 3 files","calls":3,"running":0,"failed":0},
  {"kind":"tool","tool":"Bash","label":"cargo test","state":"running"},
  {"kind":"note","text":"..."},
  {"kind":"notice","notice":{"notice":"interrupted"}}],
 "draft":"and then","queued":[{"id":3,"text":"then push"}],
 "held":false,"seq":4,"epoch":"..."}

POST tasks/1/message {"text":"then push"}
{"sent":true,"seq":4,"epoch":"..."}

POST tasks {"text":"fix the login","repo":"app"}
{"task":2,"seq":4,"epoch":"..."}

POST voice?task=1   (Content-Type: audio/wav; a minute at most)
{"text":"check the logs","task":1,"created":false,"seq":4,"epoch":"..."}
POST voice          (no task: a new one)
{"text":"check the logs","task":3,"created":true,"seq":4,"epoch":"..."}
POST voice?task=9   (heard, then refused)
{"error":"not found","text":"check the logs"}

GET tasks/1/brief   (a field null: the summarizer has not run, or its flag is off)
{"task":1,"title":"fix the login","name":"Login","needs":"Choose: merge #12 or wait",
 "summary":{"state":"ready","stale":false,"age_ms":4200,"brief":{"status":"Fix done",
   "next":"Merge","needs_you":"Choose: merge #12 or wait","artifacts":[{"kind":"pr",
   "label":"#12","url":"https://github.com/o/r/pull/12"}],"reply":null,"choices":[],
   "recommended":null}},"seq":4,"epoch":"..."}
POST say {"text":"and the tests","context":{"task":1,"note":"the red one"}}
{"text":"and the tests","did":"message","task":1,"created":false,
 "decision":{"do":"message","task":1,"text":"and the tests"},"seq":4,"epoch":"..."}
POST say {"text":"fix the login","context":{"repo":"app"}}
{"text":"fix the login","did":"new_task","task":3,"created":true,
 "decision":{"do":"new_task","title":"Fix the login","text":"fix the login form","repo":"app",
   "agent":null,"priority":2},"seq":4,"epoch":"..."}
POST say?propose=1 {"text":"fix the login"}   (nothing carried out)
{"text":"fix the login","decision":{"do":"new_task",...},"seq":4,"epoch":"..."}
POST say {"text":"hmm"}   (nothing asked, or a decision the Mac refused: the words kept)
{"text":"hmm","did":"none","task":null,"created":false,
 "decision":{"do":"none","why":"the router's answer is not a decision"},"seq":4,"epoch":"..."}
POST say   (the router failed or took over 40 s: nothing filed)
503 {"error":"the router: the agent CLI took too long","text":"hmm"}
POST say   (decided, but the device lacks its grant; a route's own refusal as it is carried out
            is that route's status, the decision and words beside it)
403 {"error":"this device may not do that","decision":{...},"text":"..."}

GET tasks/1/workspace
{"task":1,"name":"fix the login","focused":3,"panes":[
  {"shown":2,"tabs":[{"id":2,"kind":"conversation","title":"fix the login","task":1}]},
  {"shown":3,"tabs":[{"id":3,"kind":"terminal","title":"~/src/app","screen":{...}},
                     {"id":4,"kind":"web","title":"example.com","url":"https://example.com/a"}]}],
 "seq":4,"epoch":"..."}

GET terminals/3   (and a workspace tab's "screen", without "pane")
{"pane":3,"cols":80,"rows":24,"cursor":{"row":2,"col":8,"visible":true},"alt_screen":false,
 "lines":[[{"text":"$ make"}],[{"text":"ERR","fg":"red","bold":true},{"text":" ok"}],[]],
 "seq":4,"epoch":"..."}

GET tasks/1/changes
{"task":1,"base":"main","files":[
  {"path":"src/a.rs","kind":"modified","added":1,"removed":1,"binary":false},
  {"path":"src/b.rs","from":"src/old.rs","kind":"renamed","added":0,"removed":0,"binary":false}],
 "totals":{"files":2,"added":1,"removed":1},"truncated":false,"seq":4,"epoch":"..."}

GET tasks/1/changes/file?path=src%2Fa.rs
{"task":1,"path":"src/a.rs","kind":"modified","binary":false,"max_lines":2000,"truncated":false,
 "hunks":[{"skipped":0,"old_start":1,"new_start":1,"lines":[
   {"kind":"context","old":1,"new":1,"text":"one"},
   {"kind":"remove","old":2,"new":null,"text":"two"},
   {"kind":"add","old":null,"new":2,"text":"TWO"}]}],"seq":4,"epoch":"..."}

GET tasks/1/city
{"task":1,"ready":true,"size":[1.6,1.0],"boxes":[
  {"id":0,"parent":null,"path":"src","folder":true,"rect":[0.02,0.02,1.1,0.98],
   "base":0.0,"height":0.016,"lit":false,"change":null},
  {"id":1,"parent":0,"path":"src/auth.rs","folder":false,"rect":[0.05,0.05,0.4,0.6],
   "base":0.016,"height":0.27,"kind":"code","lit":true,"change":"modified"}],
 "seq":4,"epoch":"..."}

GET changes?since=3&wait=20000
{"seq":4,"epoch":"...","resync":false,"changed":["cards","tasks","conversation/1","terminal/3"]}
```

- A tab's `kind` is `conversation`, `terminal`, `web`, or another pane kind's name (`app`, `file`,
  ...): a device shows those as a title alone. `focused` is the tab with the keyboard, or null.
- A screen is the live grid, whatever the user scrolled back to on the Mac. `lines` has `rows`
  rows; each is runs of `text` with optional `fg` (`dim`, `red`, `green`, `yellow`, `blue`,
  `magenta`, `cyan`; none is the default), `bold`, `inverse`. Blanks at a row's end are left out
  (a blank row is `[]`). A wide character is one character over two columns. A row that shows a
  live pass reads `PASS=[hidden]`, plain, as on the Mac.
- `repos` are read again for each new task, as the socket's `task_new` does; a change moves
  `tasks`.
- Topics: `tasks`, `cards`, `status`, `prs`, `agents`, `routines`, `conversation/<task>`, `workspace/<task>`, `brief/<task>`,
  `terminal/<pane>`, `changes/<task>`, `city/<task>`, for
  the tasks in the inbox and the terminals of their workspaces. `resync: true` (another epoch, or
  a `since` ahead of the Mac): read everything again.
- `status` moves with its counts alone: the load, sampled every 2 s, would fire it on an idle
  Mac. A device reads the load when the counts move, or on a timer of its own.
- `changes/<task>`: a task whose list a device read in the last 10 minutes, read again
  every 5 s while one waits. Changes are the commits since the merge base with the base, as the
  review list's; uncommitted work and review comments are later. A file's `path` must be one the
  list gives: else `404`, as is a task with no listed checkout. See data-model.md.
- A terminal a device may read or type into is one in a task's workspace; any other pane is `404`.
- Pull requests are read when the app wants them for itself, as before: `GET prs` runs no `gh` and
  asks for no read. `read: false`: the app holds none (not read yet, the last read failed, or
  `repos_prs` is off). Open ones carry title and
  checks; a worktree's merged and closed ones (its branch's own read) only their state. Nothing
  about the default branch's checks is held, so none is given.
- A city is its task's checkout (as its empty tab's city): `404` for a task in none listed.
  `ready: false` (no boxes) while the Mac reads its files; topic `city/<task>` moves when they
  come, when the files lit or its change move. Boxes are the city's own layout (`scene::layout`),
  in plan units: x across `size[0]`, z into `size[1]`, y up; a building stands on its folder's
  plinth (`base`). Folders come before what is in them; a folder of one child has no box (its
  child stands in its place). `id` is this reply's; `path` is a box's for good. A removed file
  has no box.
- A conversation's `draft` is its composer's text on the Mac; `queued`, the messages waiting for
  its agent, in the order they go: one the user's ↵ held on the Mac for its start first (`id`
  null), then its queue (a device's go there).
  `held`: the queue waits for the user's ↵ (they stopped the turn, or it was read back at a
  restart). A sent or queued message, a new task and a clip's message move `tasks` and
  `conversation/<task>` on the feed and the socket, as the Mac's own do.

**The phone's page** (2026-12-16): `GET /v1/<token>/` and `GET app.js`, HTML and its script
built into the binary; see [below](#the-phones-page-2026-12-16).

**WebSocket** (`GET events`, plain `ws://`). From the Mac, one JSON text message each:

```
{"type":"hello","protocol":"dev-1","epoch":"...","seq":4}
{"type":"changes","epoch":"...","seq":5,"resync":false,"changed":["terminal/3"]}
{"type":"terminal","pane":3,"seq":5,"screen":{"cols":80,"rows":24,...}}
{"type":"reply","id":1,"status":200,"body":{"typed":true}}
```

From the device: `{"op":"input","id":1,"pane":3,"text":"ls\r"}`,
`{"op":"answer","id":2,"task":1,"ticket":7,"run":2,"answers":[[0]]}`,
`{"op":"message","id":3,"task":1,"text":"go on"}` and `{"op":"task","id":4,"text":"fix it","repo":"app"}`,
each answered by a `reply` with its `id`, as the POSTs are. A device's message is 64 KB at most;
a clip goes by `POST voice` only. Opened with `since` and `epoch` (a snapshot's), its first
`changes` comes at once with the topics changed since; another epoch or a `since` ahead is a
`changes` with `resync: true`. The upgrade needs `Upgrade: websocket`, `Connection: Upgrade` (`426`
without), `Sec-WebSocket-Key` and `Sec-WebSocket-Version: 13` (`400`). A frame against RFC 6455 (a
length not in its fewest bytes, a close of one byte) closes the socket with `1002`.

**Rates and limits.** The Mac looks for changes every 100 ms, only while a long-poll or a socket
waits; a `changes` message and each changed terminal's whole screen go out at most once a look,
so 10 a second per terminal; that look does not keep the app's loop at full rate. 32
connections; a request has 10 s to arrive whole, head 16 KB and body 64 KB (a clip's, a minute of
sound: 1.9 MB); a reply, and each socket message, 10 s in all to be written, however slowly the
device reads. Off (the flag), the listener closes every connection it accepted: no long poll,
socket or clip is answered after, and a clip waiting on the recogniser is told to give up (no
model is fetched for it). A socket is pinged every 20 s and closed after 40 s with nothing from the device. An
answer or input the app has not taken within 4 s is dropped, not carried out late: the device
was told `503` and may send it again.

**Testing.** `ottospace-remote`'s tests serve a fake shell over loopback (every route, the socket,
fragments, clips with a made-up recogniser); the core's test the grants, views and checks; the
e2e tests `a_remote_device_reads_tasks_and_types_into_a_tasks_terminal` and
`a_remote_device_messages_a_task_and_starts_one_by_voice` drive the real app (a fake `claude`; a
clip's words from `OTTOSPACE_VOICE_FIXTURE`). The real recogniser by hand:
`say -o /tmp/s.wav --file-format=WAVE --data-format=LEI16@16000 "rebase it on main"`, then
`OTTOSPACE_VOICE_CLIP=/tmp/s.wav cargo test -p ottospace --bin ottospace voice::tests::a_real -- --ignored --nocapture`.
`ottospace-remote-client <url>` reads every route and listens on the socket
(`cargo run -p ottospace-remote --bin ottospace-remote-client -- <url> [get|answer|input|message|task|voice|events]`).

## The phone's page (2026-12-16)

The owner, 2026-12-16: "a corresponding HTML mobile web page", "only on the same intranet and
that's reasonable". This reverses the 2026-12-07 drop (Options) for the dev transport alone.

**Why now.** The drop's reason was that a page's code arrives unencrypted before a Noise channel
exists, so a tamperer on the Wi-Fi could swap it and take the phone's key. The dev transport has
no channel and no key: its token and every reply already cross the Wi-Fi in the clear (Accepted
risk). A swapped page there gives a tamperer nothing the token they can already read does not.
Once Noise lands (§3), this page goes or moves behind a TLS carrier; it never ships beside a
paired channel it would weaken.

**Decided.**

- **Served by the listener, same origin.** `GET /v1/<token>/` is the page, `GET /v1/<token>/app.js`
  its script: both built in (`include_str!`), static, asking the shell nothing. Every request the
  page makes is relative to its URL, so it needs no CORS, and the token is never typed: the URL
  `ottospace remote` prints is the page. A wrong token is `404`, as any path; `/v1/<token>` (no
  slash) is `404` too, since relative requests would miss the token.
- **Headers.** `Referrer-Policy: no-referrer` (the page's URL holds the token: a pull request's
  link must not send it to GitHub), a CSP of its own script and same-origin fetches and socket
  only (`script-src 'self'; connect-src 'self'`, styles inline, no frames, forms or `<base>`),
  `nosniff`, `no-store`. Links open `rel=noreferrer`, `https:` only.
- A task's first message comes as the Mac draws it: its words, and the tags its task took from
  the line (`>app`, `@opus`) apart, in `tags` (absent when none), shown as chips.
- **Text from the Mac is data.** Every word from a reply goes in by `textContent`: an agent's
  reply, a file's line or a terminal's screen never becomes markup.
- **What it does**, all with routes that exist. A drawer (☰) switches sections: Tasks, Repos
  (`prs`: each listed repository's pull requests, a task's opening its chat), Agents (`agents`:
  each live session, what it does) and Routines (`routines`: by repository, each one's schedule, next fire, armed or not, its
  latest run opening its task). Tasks: Decisions
  (`cards`, answered with a tap and Answer) over the inbox by group (`tasks`), the status counts
  (`status`); a task's Chat
  (`conversation`, a tools row's calls on a tap, its brief, a message, Stop, Send now, Snooze), its
  Changes (`changes`, a file's diff) and its Terminal (`workspace`, pushed screens; typing only with
  `control`); a new task with a repository (`POST tasks`). Controls a grant does not cover are not
  drawn.
- **The dispatcher** (`#/say`, Home's dock: tap for words, hold to talk where the browser gives a
  microphone): the slip is the whole screen. **Heard** shows once the Mac has written the clip down
  (the page hears nothing itself), then the open tasks as chips (three and `+N`, the one it went to
  lit; a device without `read` sees how many, never titles), **Will do** or **Did** with the trust
  tag (`arrange` says `on the Mac`), a held proposal's exact words with Send (its `route` and
  `body`), Edit (the words into that task's composer) and Drop under the thumb, a reply's words, an
  ask's choices (a pick says it again, that task looked at), and the **Outcome**, sealed. Each say
  is a session: leaving the slip drops its recording and any reply still on its way; while Send's
  request is out, Send, Edit and Drop wait. A held new task shows its line with its tags and where. No Undo:
  the transport has no route to take a message, task or snooze back.
- **Live.** The WebSocket (`events`) from the snapshot's `seq` and `epoch`; a view reads again the
  topics it shows (a terminal's `terminal/<pane>` too, for long polls). A socket that never
  upgrades (no hello in 5 s) falls back to long polls of `changes`; one that dropped after its
  hello is tried again with backoff. Back from sleep (`visibilitychange`), it reads its view again
  and reconnects. A response older than the newest applied for its topic is dropped; a new epoch
  forgets card picks, pushed screens and open tool groups.
- **Look.** The conversation page's (`assets/conversation/mockup.css`): zinc surfaces, cyan
  brand, mono caps labels; the composer and the view's inputs stay mounted across repaints.

**Not possible on plain `http://` from another device** (not a secure context): the microphone
(`getUserMedia`, so no clip for `voice` or `say`: the phone keyboard's own dictation types into
the box instead; the hold-to-talk button shows only in a secure context: loopback, or HTTPS), a service worker (no offline page) and Web Push (no notification while the page
is closed). A tailnet's HTTPS (`tailscale serve`) would make it a secure context; later.

**Tests.** `route.rs` (the page's paths, its token, its methods); the loopback test
`the_phones_page_and_its_script_are_served_with_its_token_alone` (its headers, nothing asked of the
shell).
