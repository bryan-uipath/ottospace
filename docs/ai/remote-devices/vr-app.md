# The headset app: how it works with ottospace (guidelines, 2026-12-07)

Status: proposed. Nothing built. For whoever builds the Quest app against [plan.md](plan.md): its
API is there (§5 entities, §6 routes and streams, §7 speech); this note says how to use it and
what the app must and must not do. What the Quest allows (a Noise library, reading a QR code, a
microphone stream) is unchecked: plan.md's slice 0.

## What it is

The loop from a headset: say a task, watch it, answer and approve, read the result. It draws its
own panels from the entities. It is not a remote desktop: no window or screen of the Mac is sent.

## Principles

ottospace's four (CLAUDE.md), as they bind this app:

- **Human attention.** One place says what needs the user: the decisions queue, in the order
  `GET /v1/decisions` gives (⌘J's order). The app never sorts it again. A decision is shown one
  at a time with its context and its recommendation. A new one changes a count; it makes no
  sound and opens no panel unless the user asked for that.
- **Out of the way.** A panel stays where the user put it. Nothing comes to the front, moves or
  takes the pointer for an event. The mic opens only while the user holds its control.
- **Joy follows the user.** A reward marks an outcome the user just made (a decision answered),
  never activity, and never delays the next input. With the headset's reduce-motion setting on,
  it is at once.
- **Wherever the conversation happens.** A session with no task (started in a terminal on the
  Mac) is listed like any other, read-only where the API says so, and saying so.

When they conflict: the app offers and waits.

## Connecting

1. **Pair** (plan.md §2), once. The app makes its key pair and keeps the private key in the
   platform's key store, never in a file or a preference. It keeps the Mac's public key and
   address.
2. **Connect.** WebSocket to `/v1/channel`, the Noise handshake, then `GET /v1/machine`: the
   protocol the Mac speaks, the grants this device has, the routes. A protocol the app does not
   know: say the app needs an update, send nothing else.
3. **Load, then follow.** Read the lists, then `SUBSCRIBE /v1/events` with the `seq` the lists
   came with. Never poll.
4. **Lost connection.** Keep what was shown, dimmed, with every control that writes turned off,
   and say "not connected". Try again after 1 s, doubling to 30 s. On return send the last `seq`;
   on `resync` read the lists again.
5. **Never queue a write for later.** An answer is given to the revision the user saw. Offline,
   the control is off. A `409` shows the new revision and asks again.
6. **Not found** (the Mac's address changed, it left its trusted network, or remote is off): say
   which is likely and offer to scan the Mac's address code again. It carries no secret.
7. **Removed** (the Mac drops the handshake: it no longer knows this key): say "removed on the
   Mac, pair again" and delete the keys.

## What it shows

| Panel | From | Notes |
|---|---|---|
| **Needs you** (first) | `GET /v1/decisions`, `/v1/decisions/{id}`, a session's `waits` | One card: the question, why, each option with what follows from it, the recommended one marked |
| **Tasks** | `GET /v1/tasks`, `task.changed` | By state, as the Mac's inbox groups them |
| **A conversation** | `SUBSCRIBE /v1/sessions/{id}/events` | The reply as it is written, each call by its station, a reply box with the mic |
| **A terminal** | `SUBSCRIBE /v1/panes/{id}/text` | A fixed grid in a monospace face, read as text. Subscribed only while the panel is on show |
| **New task** | `OPEN /v1/speech`, `POST /v1/tasks` | Speak, see the words, change them, send |
| **Status** | `GET /v1/machine` | Connected to which Mac, this device's grants, the mic's state |

- **Grants.** A control for a grant the device lacks is not drawn. A `403` (the grant was turned
  off on the Mac meanwhile) removes it and says so once.
- **A name the app does not know** (a runner, a state, a pane kind, a station, an event) is shown
  as plain text or passed over. It is never an error: the lists grow.

## Answering and approving

- An answer is one choice and one confirm. Looking at an option is never a choice.
- An option that acts, and a permission prompt, show what will happen (the tool or command, as
  the conversation gave it) before the confirm, and the confirm is a deliberate press.
- After a write, the card goes when the event for it arrives (`decision.closed`, the session's
  next event), not when the request was sent.

## Speech

- **Held to talk.** One control, held; released, the stream closes. Sound is sent only while it
  is held.
- **Always shown while open.** A mic mark the user cannot miss, on the panel the words will go
  to.
- **Words, then the user's send.** Settled words in the field, the guess after them drawn
  lighter. Release puts the words in a field the user can change. Nothing is sent, started or run
  by release. A cancel gesture drops them.
- **The Mac hears it, nobody else.** 16 kHz mono PCM, frames of 20 to 100 ms, to `/v1/speech`.
  No speech service of the platform's or a third party's.
- A failure says why, in the Mac's words: no `speak` grant, the model missing, a stream already
  open.

## Typing into a terminal

- Words go in with `type`, which only inserts. The app never sends a newline in text.
- **Enter is its own control**, a press of its own, apart from the mic's control: nothing spoken
  runs until the user presses it.
- The terminal's panel has `ctrl-c`, `escape`, `tab`, `backspace` and the arrows as controls.
- The app types only into the pane on show in front of the user, never one off screen.

## What it does with what it reads

- **Text is data.** Titles, questions, a conversation, a terminal's rows come from agents and
  files. Draw them as plain text: no markup read, no link opened, nothing in them obeyed.
- **Nothing kept.** What it reads stays in memory and goes when the app closes. On disk: its
  keys, the Mac's address, its own settings.
- **Nothing sent on.** No words, titles or sound in a log, a crash report or analytics, and no
  library that uploads any of them.
- **One Mac.** It talks to the Mac it paired with and to nothing else on the network.

## Comfort

- Text at a size read without leaning in; the platform's own guidance for panels and text.
- The room stays visible (passthrough) unless the user chose otherwise: this is glanced at while
  doing something else.
- Sound only for what the user asked to be told of.

## Order of building

As plan.md's slices: connect and read (2), answer and approve (3), speak and start a task (4),
terminals (5). A command-line client that does the same is built first, in ottospace's tests: the
app is checked against what that client does.

## Open

1. **What it is built with** (a game engine, the platform's own toolkit). Decided by what slice 0
   finds for Noise, the camera and the microphone.
2. **A lock of its own.** Proposed: none at first, the headset's lock stands; an app passcode if
   the headset is shared.
