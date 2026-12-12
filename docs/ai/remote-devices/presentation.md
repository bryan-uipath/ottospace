# Presentation per client: each device says how it reads (design note, 2026-12-12)

Status: proposed. Nothing built. Builds on [plan.md](plan.md) (the API) and [vr-app.md](vr-app.md)
(the headset app).

The owner, 2026-12-12, on an agent that answered "create a visual brief for the open decisions"
with an HTML page opened in the Mac's browser and a reply of "1A 2A 3A 4A": "i wonder if we can
have per-client settings for how they want to present information. ie, for the headset/quest
scenario - maybe the client should send up some context about how it prefers data to be
presented? (in that world, there might be an alternate presentation that is better, like a mini
functor app)".

## The problem

An agent picks how to present by guessing at a Mac with a browser. Asked from a headset, that
page opens on a Mac nobody is looking at, and the decisions come back as a code to type. The same
four decisions as a card (plan.md §5: a form, each question with its options) would be one
glance and four presses on every client, the Mac's ⌘J included.

## Proposal

1. **A device declares what it renders, once, at connect.** After the handshake,
   `PUT /v1/presentation` (grant `read`): a closed set of values, never free text, as each ends
   up read by an agent. A value the Mac does not know is dropped.

   | Field | Values | Headset's |
   |---|---|---|
   | `renders` | `text`, `markdown`, `table`, `form`, `image`, `html` | `text`, `markdown`, `form` |
   | `width` | `narrow` (one column, short lines), `wide` | `narrow` |
   | `opens_files` | `true`, `false`: a file the agent opens on the Mac is seen | `false` |

   The Mac's own window is a client too: everything, `wide`, `true`.

2. **The user's setting wins.** The Devices tool (plan.md §8) shows each device's declared
   profile under its grants and lets the user change it. Kept in the sealed file with the device.
   A device cannot widen what the user narrowed.

3. **The agent is told whose turn it is.** A turn sent from a device (`/v1/sessions/{id}/reply`,
   `POST /v1/tasks`) reaches the agent with one line ottospace writes, from the profile, never
   the device's words: e.g. "The user is reading on a headset: no files opened on the Mac; ask
   decisions as a question with options; short lines, no wide tables." A turn from the Mac adds
   nothing. The core picks the line (`Origin::Remote` carries the device), with a unit test.

4. **Decisions go as forms.** The one presentation every client renders natively is the card:
   the runner's ask (`AskUserQuestion`, Codex's equivalent) becomes `rank::Card::Ask`. A device
   draws it as its own panel: the "mini app" for a decision, with nothing new to build per agent.
   So the line in 3 asks for that, and the skill guide says it for every client: a choice for the
   user is a question with options, not a code to type.

5. **A rich result is a file the device may fetch.** An HTML or image the agent made is listed on
   the session (`artifacts`: kind, title, size) and fetched by a device whose `renders` has that
   kind, by a read its `read` grant covers. A device without it shows the title and "open on the
   Mac". Never opened on the Mac for a device's turn.

## Why not

| Option | Verdict |
|---|---|
| The device sends a free-text hint to the agent | No: text from the network into an agent's prompt. The closed set in 1 is turned into words by ottospace. |
| ottospace converts the agent's output (HTML to a card) | No: guessing the structure back out of a page. The agent knows the structure; ask it for the form. |
| A presentation per session, not per turn | No: the user moves between Mac and headset mid-task. The turn's sender decides. |
| A generated app per answer (a mini app the agent writes) | Later, maybe: code from an agent run on the device. Forms first; see Open 2. |

## Open

1. **"Mini functor app"**: what the owner means is unconfirmed. Read here as a small panel made
   for one kind of answer (a decision, a diff, a progress readout). Recommendation: forms (4) now;
   a closed set of further panel kinds (`diff`, `progress`) only as a need shows.
2. **Agent-made panels.** A device that runs a page or code an agent wrote is a new trust
   decision (vr-app.md: text is data, nothing in it obeyed). Recommendation: not until 4 and 5
   are in use.
3. **Where the turn line goes.** As the first line of the user's message (both runners, no new
   wire) or a runner-specific system note. Recommendation: the message, marked as ottospace's,
   as the task brief marks captured text.
4. **The Mac's window as a profile.** Whether a narrow pane (a side drawer) should also say
   `narrow`. Recommendation: no; a pane resizes, a headset does not.
