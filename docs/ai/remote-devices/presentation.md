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
four decisions as a question card (`ask.rs`: each question with its options) would be one glance
and four presses on the headset and in ⌘J alike.

## Proposal

1. **A profile per device, the user's setting.** Two closed values, never free text:

   | Field | Values | Headset's |
   |---|---|---|
   | `kind` | `headset`, `phone` | `headset` |
   | `sees_mac` | `true`, `false`: a file or page opened on the Mac is seen | `false` |

   The device proposes its own in its first message after the pairing handshake, beside its name
   (plan.md §2, step 3). It takes effect only with the user's Pair, which shows it; the Devices
   tool (plan.md §8) shows it under the device's grants and lets the user change it. Kept in the
   sealed file with the device. A device never changes it after pairing: plan.md §4 gives no device
   a setting. A Mac that predates this ignores the field (plan.md §6: `/v1` grows by adding).

2. **The agent is told who reads, when the reader changes.** The core keeps each session's last
   reader (the Mac, or a device). A turn from another reader than the last reaches the agent with
   one line ottospace writes from the profile, never from the device's words or its name: e.g.
   "The user now reads on a headset and cannot see the Mac: open nothing on the Mac; plain text,
   short lines, no tables." Back at the Mac: "The user is at the Mac again." The profile travels
   on the action (`RemoteReply`, `RemoteStart`), not on `Origin::Remote`, which keeps its grants
   alone (plan.md §4). Core decides, with a unit test.

3. **Decisions go as question cards, where the runner has them.** A card is drawn natively by the
   headset (vr-app.md) and in ⌘J: the "mini app" for a decision, with nothing to build per agent.
   So for a runner whose spec has `structured.asks` (Claude Code's `AskUserQuestion`), the line
   adds "ask each decision as a question with options, at most 8 questions of 8 options"
   (`ask::MAX_QUESTIONS`, `MAX_OPTIONS`: past them a card becomes a permission card, which a device
   answers only with `control`). A runner without (Codex today: `asks: None`) gets "numbered
   options, one per line, answered by their numbers" instead. Asked by capability, never by name.

4. **A request, not a guarantee.** ottospace cannot stop an agent's `open x.html`; the line asks.
   What ottospace controls it keeps: nothing of its own (a report, a link) opens on the Mac for a
   turn a device sent.

## Where it does not reach

- **A session in a terminal** (the user's own `claude` or `codex`): a device answers it with
  `insert` (plan.md §5). No line is written there: ottospace never adds words to the user's
  process (CLAUDE.md, "Wherever the conversation happens"). The agent keeps presenting for the
  Mac.
- **A card's answer** goes back as the runner's structured answer, with no message to carry the
  line. Open 2.

## Why not

| Option | Verdict |
|---|---|
| The device sends a free-text hint to the agent | No: text from the network into an agent's prompt. The closed values in 1 are turned into words by ottospace. |
| The device sets its profile at each connect | No: a device writes no setting (plan.md §4). It proposes once; the user decides. |
| A list of formats it renders (`markdown`, `html`, `table`) | Not now: vr-app.md draws all text plain, no markup read. A format joins when a client renders it safely. |
| ottospace converts the agent's output (HTML to a card) | No: guessing the structure back out of a page. The agent knows the structure; ask it for the card. |
| A line on every turn, or one per session | No: every turn repeats itself; per session misses the user moving between Mac and headset mid-task. On a change of reader only. |

## Later

- **Results a device can open.** An HTML or image the agent made, fetched by a device that renders
  it. It would reuse routines' reports (`Report::Html`, a fixed file in the run's folder, not a
  path the agent names), each with an id and a size within the channel's limit (plan.md §3).
- **Agent-made panels** (a page or code an agent wrote, run on the device): a new trust decision
  (vr-app.md: text is data, nothing in it obeyed). Not until cards are in use.

## Open

1. **"Mini functor app"**: what the owner means is unconfirmed. Read here as a small panel made
   for one kind of answer. Recommendation: question cards (3) now; a closed set of further panel
   kinds (`diff`, `progress`) only as a need shows.
2. **The reader of a card's answer.** Claude Code's answer to `AskUserQuestion` is a tool result
   ottospace writes; the line could follow the answers there. Recommendation: check that the
   runner passes it on as written; else the line waits for the next turn with a message.
3. **Where the line goes.** As the first line of the user's message, marked as ottospace's, as
   the task brief marks captured text (both runners, no new wire), or a runner-specific system
   note. Recommendation: the message.
