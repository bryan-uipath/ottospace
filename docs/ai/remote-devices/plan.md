# Remote devices: a headset on the home network (design note, 2026-12-07)

Status: proposed. Nothing built. Slice 0's checks decide whether it is built as written.
Guidelines for the app that uses it: [vr-app.md](vr-app.md).

Scope (the owner, 2026-12-07): a personal Mac and personal devices. Remote connectivity is not
intended for a managed (MDM) device, on either end: an organisation's own rules decide what may
listen on its machines and which devices may read their content. API only for now: installed
apps, the Quest's first; the phone's browser page is dropped (Later).

The owner, 2026-12-06 and 12-07: "mobile access", "being able to work with ottospace from a VR
headset", "a web UI for mobile, and a REST API for a quest 3 app", exposed "just in the local
network", with "authentication set up and pairing to avoid accidentally exposing it in a public
wifi". Decided in the same conversation: no TLS on a network the owner owns; after pairing, a key
pair and encryption underneath HTTP. Asked for here: the entities, streaming, and audio from the
device turned into text.

## Rules

1. **Off until the user turns it on, and only on networks the user approved.** Elsewhere the port
   is closed, not refusing. Only the user's own act in the app turns it on, approves a network or
   pairs a device: never a socket request, an agent, or `settings_propose`.
2. **Shown while on.** The status bar says the listener is open and how many devices are connected.
3. **A device is its key.** Pairing gives each device a key pair; every later connection proves
   it. No password, cookie or bearer token crosses the network.
4. **Everything after the handshake is encrypted.** Requests, replies, events and audio.
5. **A device's request is `Origin::Remote`, never `User` or `Socket`.** The core lets it do what
   its grants name and nothing else (§4).
6. **A device gets a view made for it, never the socket's state.** What the state keeps out
   (decision words, meeting titles, a web pane's URL) stays out here too, or is given by one read
   that the device's grant covers.
7. **Audio is heard and dropped.** It is never stored, logged or sent on; the words go back to
   the device that sent the sound, never into the state (§7).
8. **The control socket does not change.** It stays a same-user Unix socket. This is a second
   listener with a second, smaller closed set of requests.

## Options

| Option | Verdict |
|---|---|
| SSH from the phone to a machine running a TUI (herdr's way) | Not for this: there is no TUI, and a headset wants an API. Still the plan for worker machines. |
| A Cloudflare tunnel with Cloudflare Access | The away-from-home path, later, under the owner's own account: real TLS and a sign-in, but a third party reads the content. It would carry the same routes (§6). |
| LAN, TLS with a pinned certificate | Would do for installed apps. Not chosen: the device proving itself needs client certificates on top, where Noise does both sides in one handshake; and the owner chose no TLS. |
| LAN, plain HTTP, signed requests | Stops replay and forgery; anything on the Wi-Fi reads every reply. |
| **LAN, plain HTTP, a Noise channel inside it** | Proposed. No certificate to trust, other devices see ciphertext, forward secrecy. |
| A browser page for the phone, served by the listener | Dropped for now (the owner, 2026-12-07). Its code would arrive unencrypted before the channel exists, so a tamperer on the Wi-Fi could swap it and take the phone's key. |
| Check the device's MAC address | Left out. The key proves more, a MAC is copied by anyone on the Wi-Fi, and a device's private Wi-Fi address changes, so it would raise false alarms. |

## 1. The listener

- A setting the user turns on in the app (Settings, the palette): `remote`. The core refuses the
  action from any other origin, as `CaptureStart`.
- It binds the address of one interface, never `0.0.0.0`, on a port kept from its first start.
- **A trusted network** is one the user approved while joined to it. It is recognised by three
  things together: its name, that it is password-protected (WPA2 or WPA3), and its router's
  hardware address. A fake access point with the same name but without the Wi-Fi password cannot
  complete the join, so the name alone is never the test. An open network is never trusted.
- The network changes (a new Wi-Fi, a cable, sleep and wake): the listener closes, then opens
  again only if the new network is a trusted one. Nothing asks the user; the status bar's line
  goes away.
- Nothing is advertised (no Bonjour). A device learns the address at pairing. If the Mac's
  address changes, the device says it cannot find it and the Mac shows the address again
  (a QR code that carries no secret). A DHCP reservation on the router avoids this.
- What it serves on plain HTTP, to anyone on the network: the upgrade to a WebSocket at
  `/v1/channel`, and nothing else: no page, no file. Everything else is inside the channel. The
  `Host` header must be the bound address and port, and a request with an `Origin` header is
  refused: no client is a browser, so a web page on any site cannot reach it, by DNS rebinding
  or otherwise.

To check in slice 0: reading the Wi-Fi's name needs Location Services for ottospace; whether the
router's address and the security type are readable without more permissions.

## 2. Pairing

Started on the Mac, by the user, for one device at a time. A pairing window is open for two
minutes, takes one device, and closes after three failed tries.

- **By QR code** (a headset whose app can read its camera). The Mac shows a QR code: the
  address, the Mac's public key, and a one-time secret. The secret travels through the camera
  only.
- **By code** (a headset that cannot scan). The Mac shows eight digits; the user types them on
  the headset. A password-authenticated key exchange (SPAKE2) turns the short code into a strong
  secret without sending it. Built only if slice 0 finds the Quest app cannot scan.
- The device makes its own key pair and keeps the private key. The Mac keeps the device's public
  key, the name the user gave it, its grants, when it was paired and last seen:
  `<home>/remote/devices.json`, mode 0600. The Mac's own private key is in the Keychain.
- Settings lists paired devices: name, last seen, each grant a switch, **Remove**. A grant
  turned off holds from the next request; removing a device ends its connection at once.

## 3. The channel

The Noise protocol (the framework WireGuard is built on), not a design of our own:
`Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s`, to be confirmed in review against the libraries on each
side. In Rust, the `snow` crate.

- The device starts each connection with its key and the Mac's; the Mac looks the device's key up
  in its list and drops a connection from a key it does not know. Each connection has fresh keys:
  what is recorded today cannot be read with a key stolen later.
- At pairing the one-time secret is mixed into the handshake; later connections mix a secret
  agreed then.
- Each WebSocket frame is one Noise message: encrypted, checked, counted. A repeated, reordered
  or altered frame ends the connection.
- A Noise message holds 65,535 bytes at most. A frame's first byte says what it carries (JSON,
  sound, or more of the message before it), so a long reply is split over frames and put together
  again before it is read. A message over 4 MB whole is refused.
- No HMAC signing of requests on top: the channel covers both directions.

A new crate, `ottospace-remote`, holds what can be tested without a socket: frames, the handshake,
the pairing window's rules, the routes and their grants. Pure: std, serde, `snow`; no I/O, no
clock (the time is passed in). The shell owns the listener and the WebSocket, and translates a
route into an `Action` with `Origin::Remote`. CLAUDE.md's table gets the crate, and the shell's
row one more clause: it listens, on networks the user approved.

## 4. What a device may do

`Origin::Remote(Grants)`: a fourth origin. The shell passes the device's grants; the core decides.
An action from a remote device that its grants do not cover changes nothing, and the model's
property test checks that for every action.

| Grant | Lets the device | Default |
|---|---|---|
| `read` | List and follow tasks, sessions, decisions, workspaces, routines, repositories | On |
| `answer` | Answer a decision whose chosen option does nothing by itself; reply to a conversation; answer its question | On |
| `approve` | Answer a permission prompt, and a decision whose option acts (`Choice.act`) | On (decided 2026-12-07) |
| `speak` | Send audio to be turned into text (§7) | On |
| `start` | Start a task (slice 4) | On |
| `type` | Type into a terminal and press its keys (slice 5): as strong as a shell | On (decided 2026-12-07); a switch on the Mac turns it off |

Today the state's `decisions` says "only the user opens it, answers, skips, puts off or closes
it; a client is refused". An answer from a paired device is the user's, given on another screen:
this note changes that rule to "the user, or a device the user paired and granted". A socket
client is still refused.

Never for any device: the test-only requests, settings, pairing, hosting or moving a window,
`capture`, agent mode's grants.

## 5. Entities

Each has an `id` and its `machine`. A client treats names it does not know (a runner, a pane
kind, a state) as opaque: the lists grow.

| Entity | Fields | From |
|---|---|---|
| **Machine** | `id`, `name`, `os`, `os_version`, `arch`, `app_version`, `protocol`, `this` | New. One today: this Mac. Worker machines later |
| **Runner** | `name` (`claude`, `codex`), `display`, `models` | `RunnerSpec`. A runner is its spec: OpenCode or pi is a new row, not a new field |
| **Agent** | `name`, `runner`, `model`, `saved`; `prompt` only on a single read | `agents::Agent` (a tag: a runner and a model) and a saved agent's file |
| **Session** | `id`, `runner`, `model`, `task`, `state` (`working`, `waiting`, `ended`), `waits_for` (`permission`, `question`, `input`, `turn`), `station`, `context` | `sessions`, `activity::Station`. A run of an agent: one conversation |
| **Decision** | `id`, `task`, `source`, `status`, `filed`, `expires`, counts; its `question`, `options`, `recommend`, `why` only on a single read | `filed::Decision` |
| **Task** | `id`, `title`, `state`, `priority`, `project`, `repo`, `worktree`, `agent`, `snoozed_until`, `session` | `tasks::Task` |
| **Routine** | `name`, `trigger`, `next_fire`, `model`, `permission`; `body` only on a single read | `routines::Routine` |
| **Workspace** | `id`, `of` (`home`, `task`, `session`, `workbook`, `decisions`), `hidden`, `tabs`, each its `panes` | `spaces::Space`, `Tab` |
| **Pane** | `id`, `kind` (`terminal`, `app`, `file`, `explorer`, `review`, `decision`, `web`, `slot`), `cwd`, `name` | `model::Pane`. Never a web pane's URL, as in the state |
| **Repository** | `name`, `path`, `branch`, `worktrees`: each `name`, `path`, `branch` | `repos::Repo`, `Worktree` |

Answers to the owner's sketch:

- **Agent and Session are two things.** An agent is who would run (a runner, a model, a prompt);
  a session is one run of it. A task has a session; a session has no task when it was started in
  a terminal of the user's own.
- **Decision is added.** It is what needs the user, and a device's first screen.
- **Machine has no IP address.** The device already has the one it connected to, and a reply
  need not list the network. `id` is random, made once.
- **Worktree sits under its repository**, as the core has it; a task names both.
- **A prompt, a routine's body and a decision's words are given by a single read, never in a
  list or an event**, as the socket's `decision` gives a decision's words. A device shows them as
  text, never as instructions to itself.

## 6. API

**One route table, carried inside the channel.** A plain REST call would show its path and method
to the Wi-Fi, so each request is a message in the encrypted channel, shaped as REST:

```
→ {"id":7,"method":"GET","path":"/v1/tasks?state=needs_you"}
← {"id":7,"status":200,"body":{"tasks":[…],"seq":412}}
```

A client library can present it as REST. If a TLS carrier is added later (the Cloudflare option),
the same routes are served as real HTTP, with `SUBSCRIBE` as server-sent events.

| Route | Grant | Gives or does |
|---|---|---|
| `GET /v1/machine` | `read` | This machine; the routes and grants this device has |
| `GET /v1/runners`, `/v1/agents`, `/v1/agents/{name}` | `read` | Runners; agents; one agent with its prompt |
| `GET /v1/tasks`, `/v1/tasks/{id}` | `read` | Tasks, filtered by `state` |
| `GET /v1/sessions`, `/v1/sessions/{id}` | `read` | Sessions |
| `GET /v1/decisions`, `/v1/decisions/{id}` | `read` | The queue in the order ⌘J gives; one decision with its words |
| `GET /v1/workspaces`, `/v1/routines`, `/v1/repositories` | `read` | As §5 |
| `POST /v1/decisions/{id}/answer` `{"option":1,"revision":3}` | `answer` or `approve` | Answers it. `409` if its revision changed or it is closed: the device shows the new one |
| `POST /v1/sessions/{id}/reply` `{"text":"…"}` | `answer` | A reply in its conversation, sent only while the session waits for one |
| `POST /v1/sessions/{id}/permission` `{"allow":true,"ask":"<id>"}` | `approve` | Answers the permission prompt it names, once |
| `SUBSCRIBE /v1/events` `{"since":412}` | `read` | What changed (below) |
| `SUBSCRIBE /v1/sessions/{id}/events` | `read` | That conversation as it happens |
| `OPEN /v1/speech` | `speak` | Audio in, words out (§7) |
| `POST /v1/tasks` `{"text":"…","repository":"…"}` | `start` | Starts a task, as the new-task box does |
| `SUBSCRIBE /v1/panes/{id}/text` | `read` | A terminal pane's screen as text, as it changes: what `capture` gives |
| `POST /v1/panes/{id}/type` `{"text":"…"}` | `type` | Inserts the text at the terminal's cursor. A newline or a control character in it is `400`: text never runs anything |
| `POST /v1/panes/{id}/key` `{"key":"enter"}` | `type` | One key of a closed list: `enter`, `escape`, `tab`, `backspace`, the arrows, `ctrl-c` |

Errors are HTTP's: `403` a grant the device lacks, `404` a path not in the table, `409` stale,
`429` too many. The table is a closed set, as `Request` is.

Conventions:

- **Versions.** `/v1` changes only by adding: a route, a field, an event, a value of a list. A
  client ignores a field or event it does not know, and shows a value it does not know plainly.
  A change that breaks is `/v2`; `GET /v1/machine` says which the Mac speaks (`protocol`).
- **Ids** are opaque strings to a client, even where the core's is a number. Times are
  milliseconds since 1970, as in the state.
- **Lists** take `limit` (100 at most) and `after` (the last id seen), and say `more`.
- **A write names what the user saw**: a decision's `revision`, a permission's `ask`. Stale is
  `409`, never applied to what came after.
- **A write is applied once.** A request repeated with the same `id` on one connection gets the
  first one's reply. After a reconnect a client reads again before it writes again.

**Streaming.** A subscription is a stream of numbered events on the same channel:

```
← {"stream":7,"seq":413,"event":"task.changed","body":{…}}
← {"stream":7,"seq":414,"event":"decision.opened","body":{"id":…,"task":…}}
```

- Events: `task.changed`, `task.removed`, `session.changed`, `decision.opened`,
  `decision.closed`, `workspace.changed`. A session's own stream: `text` (the reply as it is
  written), `call` (a tool call, by station), `waits` (it needs the user), `ended`.
- A device that reconnects sends the last `seq` it saw. The Mac replays from there, or says
  `resync` when that is too far back: the device reads the lists again.
- Each subscriber has a bounded queue. One that falls behind is sent `resync` and its queue
  dropped: a slow device never slows the app.
- A terminal pane's text is a stream of its own: the whole screen first, then the rows that
  changed.

## 7. Audio to text

The device's microphone, the Mac's recogniser. The Mac is the transcriber and nothing more:

```
→ {"id":9,"method":"OPEN","path":"/v1/speech","body":{"format":"pcm_s16le","rate":16000,"channels":1,"task":12}}
→ binary frames: the sound, 20 to 100 ms each
← {"stream":9,"event":"words","body":{"settled":"rebase it on main","volatile":"and run the"}}
→ {"stream":9,"method":"CLOSE"}
← {"stream":9,"event":"done","body":{"text":"rebase it on main and run the tests"}}
```

- **The words go back to the device.** It shows them and the user sends them, as a reply, a new
  task or text into a terminal, with an ordinary request. Nothing is inserted on the Mac by
  sound: dictation's rule "release inserts, never sends" holds on the device.
- **Into a terminal** (the owner, 2026-12-07: "type into a terminal (via dictation)"): the device
  sends the words with `type`, which inserts and never runs; Enter is `key`, a press of the
  user's own on the device. Dictation's rule 4 holds: nothing spoken runs until the user presses
  Enter.
- The engine is the one transcripts and dictation use (Apple's `SpeechAnalyzer`, on the Mac,
  through `ottospace-mac`'s shim). `task` or `repository` only biases the vocabulary, as
  dictation's §5.
- Raw 16 kHz mono PCM: 32 kB a second, nothing on a LAN, and no codec to add.
- Dictation's rules, as they apply here: the Mac's own microphone is never opened by a device
  (rule 1: this is the device's microphone, opened there by the user); the audio never leaves the
  Mac once it arrives (rule 2); the words are never in the state (rule 5).
- One speech stream a device, five minutes at most, ended when its connection ends.
- The model missing: the stream fails saying so, as dictation's start does.

To check in slice 0: that the shim takes sound pushed to it from outside (it takes an app's from
ScreenCaptureKit and the microphone's today).

## Limits

- **At home only.** Away from home there is no path until a TLS carrier is added (the tunnel).
- **A VPN may block it.** One on the Mac that sends everything through its tunnel may keep LAN
  devices from reaching it.
- **The port is visible** to the network while it is on: that something listens, not what it
  says.

## Safety

- The listener is the one new way in. It is closed off trusted networks, serves nothing but
  a handshake to a stranger, and drops a key it does not know.
- A paired device that is stolen: Remove ends it. Its grants bound what it did meanwhile; the
  defaults let it read, answer, approve, start a task and type into a terminal: keep the
  headset's own lock on.
- With `type`, the pairing key and the channel are what stand between the Wi-Fi and a shell as
  the user. That is why a device is its key, nothing is served to a stranger, and the listener
  is closed off trusted networks. Each grant can be turned off on the Mac, for one device.
- A compromised agent on the Mac cannot open it, pair, or raise a grant: those are the user's
  acts in the app (rule 1), and the paired list is not a setting an agent can propose.
- Text a device receives (titles, questions, a conversation) is data from agents and files. The
  device's app shows it and never acts on it.
- New dependencies (`snow`, a WebSocket crate) pass `cargo deny` and the seven-day cooldown.

## Tests

- **Core.** `Origin::Remote`: each grant lets its actions through and no other; a decision whose
  option acts needs `approve`; turning it on, pairing and approving a network are refused from
  every origin but the user. The property test sends every action as a remote device with every
  set of grants.
- **`ottospace-remote`.** The handshake against the pattern's test vectors; an unknown key, a
  repeated, reordered or altered frame end the connection; the pairing secret works once and
  expires; three failed tries close the window; every path not in the table is `404`, every route
  without its grant `403`; replay from `since`, and `resync`.
- **E2E.** A test run listens on loopback only, never an interface, with a made-up trusted
  network (`OTTOSPACE_REMOTE_NETWORK`, read only under `OTTOSPACE_E2E`) and keys in the folder
  `OTTOSPACE_HOME` names, never the Keychain. A test client pairs, reads, follows events, answers
  a decision, is removed. Speech in a test run is a fixture's words, never the recogniser. The
  state's `remote`: `on`, `trusted`, how many devices are paired and connected; never a key, a
  name or an address.

## Slices

0. **Checks, before the listener.** What reading
   the Wi-Fi's name, security and router needs. On the Quest: a Noise library, reading a QR code,
   a microphone stream. The speech shim taking pushed sound.
1. **The rules.** `Origin::Remote(Grants)` in the core with its tests; `ottospace-remote`: frames,
   handshake, pairing rules, routes. No listener.
2. **Listen, pair, read.** The setting, trusted networks, the status bar's line, the device list,
   the `read` routes and `/v1/events`. First client: a command-line test client, then the Quest
   app.
3. **Answer.** Decisions, replies, permission prompts; the grants.
4. **Speech, and starting a task.** With slices 2 and 3 this is the whole loop from the headset
   (the owner, 2026-12-07: "work from vr easily when on my local network"): say a task, watch it,
   answer and approve, read the result.
5. **Terminals.** A pane's text, typing and keys: words spoken on the headset into a terminal.
6. **Later**: worker machines behind the same entities; a TLS carrier; a phone, as an installed
   app or, with its limit accepted, a page.

## Open decisions

Decided, 2026-12-07:

- **An installed app may approve** permission prompts and decisions whose option acts.
- **A device may type into a terminal**, by dictation, on by default: "as long as we can disable
  on the mac later that's ok, it's only in the local wifi anyway". Each grant is a switch on
  the Mac.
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
