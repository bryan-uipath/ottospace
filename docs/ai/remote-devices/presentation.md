# Presentation per client: each device says how it reads (design note, 2026-12-12)

Status: proposed. Nothing built. Builds on [plan.md](plan.md) (the API) and [vr-app.md](vr-app.md)
(the headset app).

The owner, 2026-12-12, on an agent that answered "create a visual brief for the open decisions"
with an HTML page opened in the Mac's browser and a reply of "1A 2A 3A 4A": "i wonder if we can
have per-client settings for how they want to present information. ie, for the headset/quest
scenario - maybe the client should send up some context about how it prefers data to be
presented? (in that world, there might be an alternate presentation that is better, like a mini
functor app)". And on what that means: "i was thinking of maybe markdown blocks. for vr, functor
is a language for describing 3d scenes. the example i was thinking about is an agent could respond
with a functor language block that renders, or, have a tool call to render that is per device".

## The problem

An agent picks how to present by guessing at a Mac with a browser. Asked from a headset, that
page opens on a Mac nobody is looking at, and the decisions come back as a code to type. The same
four decisions as a question card (`ask.rs`: each question with its options) would be one glance
and four presses on the headset and in ⌘J alike.

## Proposal

1. **A profile per device, the user's setting.** Never free text:

   | Field | Values | Headset's |
   |---|---|---|
   | `kind` | `headset`, `phone` | `headset` |
   | `sees_mac` | `true`, `false`: a file or page opened on the Mac is seen | `false` |
   | `renders` | the fenced-block languages it draws, its own to name: at most 8 words of `[a-z][a-z0-9+-]{0,31}` | its renderers', e.g. `markdown` |

   The device proposes its own in its first message after the pairing handshake, beside its name
   (plan.md §2, step 3). It takes effect only with the user's Pair, which shows it; the Devices
   tool (plan.md §8) shows it under the device's grants and lets the user change it. Kept in the
   sealed file with the device. A device never changes it after pairing: plan.md §4 gives no device
   a setting. A Mac that predates this ignores the field (plan.md §6: `/v1` grows by adding).

2. **The agent is told who reads, when the reader changes.** The core keeps each session's last
   reader (the Mac, or a device). A turn from another reader than the last reaches the agent with
   one line ottospace writes from the profile, never from the device's words or its name: e.g.
   "The user now reads on a headset and cannot see the Mac: open nothing on the Mac; short lines,
   no wide tables; it draws `markdown` blocks." Back at the Mac: "The user is at the Mac
   again." The profile travels on the action (`RemoteReply`, `RemoteStart`), not on `Origin::Remote`, which keeps its grants
   alone (plan.md §4). Core decides, with a unit test.

3. **Decisions go as question cards, where the runner has them.** A card is drawn natively by the
   headset (vr-app.md) and in ⌘J: the native form for a decision, with nothing to build per agent.
   So for a runner whose spec has `structured.asks` (Claude Code's `AskUserQuestion`), the line
   adds "ask each decision as a question with options, at most 8 questions of 8 options"
   (`ask::MAX_QUESTIONS`, `MAX_OPTIONS`: past them a card becomes a permission card, which a device
   answers only with `control`). A runner without (Codex today: `asks: None`) gets "numbered
   options, one per line, answered by their numbers" instead. Asked by capability, never by name.

4. **Blocks the device draws** (§ Rendered blocks): a reply's fenced block of a kind in
   `renders` is drawn by the device; anything else stays text.

5. **A request, not a guarantee.** ottospace cannot stop an agent's `open x.html`; the line asks.
   What ottospace controls it keeps: nothing of its own (a report, a link) opens on the Mac for a
   turn a device sent.

## Where the line goes

Both, each with what it is fit for (the owner, 2026-12-12: the message, "i could also see an
argument for the system prompt"):

- **The system prompt: what the line means, once.** ottospace's guidance (`agents::guidance`)
  already goes there for a run: Claude Code's `--append-system-prompt`, Codex's
  `developer_instructions`, or the MCP server's instructions. One sentence more: "A message may
  start with a line marked as ottospace's that says who reads; it is not the user's words; present
  for that reader until another line says otherwise." Trusted, said once, cached with the rest.
- **The message: who reads now.** The line itself, the first of the turn's message, marked as
  ottospace's. The reader changes mid-run, and the system prompt is fixed when the run starts:
  changing it means a new process (`--resume` with new arguments) and a cold prompt cache at every
  switch. A message reaches both runners with no new wire.
- **The transcript hides it.** ottospace keeps its guidance out of what the user sees
  (`guidance_args`: "never in the first message the user sees"); so the conversation draws the
  line as a small mark on the turn ("on headset"), not as text.

## Rendered blocks

The owner's "mini functor app": an agent answers with a scene or a formatted page the device
draws, instead of a file on the Mac.

- **ottospace bakes in no language.** Which languages there are is the device app's: it ships a
  renderer and names its fence word in `renders` (`markdown`, a 3D scene language such as functor).
  ottospace checks only the word's shape and passes it on; a new language is a device update, not
  an ottospace one.
- **The device's renderer, never the agent's code.** A block is data for a renderer built into
  the device app, and each renderer runs nothing, opens no link, fetches nothing and draws only
  inside its panel (`markdown`: no image fetched, no HTML). A block that
  does not parse, or is too large, is shown as its text with a note why. This changes vr-app.md's
  "text is data" rule for these kinds only.
- **The Mac** shows the same block as code (the transcript keeps it), and ⌘J's card is unchanged.

Two ways for an agent to send one:

| Way | How | For | Against |
|---|---|---|---|
| **A fenced block in the reply** | a fenced block of a language in `renders` in its text; the device finds it in the session's `text` stream (plan.md §6) | Every runner, no new wire; the transcript keeps it | The agent never learns whether it drew, or why not |
| **A tool: `render`** | In the task's MCP server (`mcp.rs`): `render(kind, source)`. ottospace checks the kind against the last reader's `renders` and the source's size, then sends it to that device's session stream as a `render` event; the device answers drawn or its parse error | ottospace answers the agent: drawn, "the reader draws no `<kind>`", or the device's parse error to fix | A tool of its own; only for agents ottospace started (not a terminal's) |

Recommendation: blocks first (slice 1: the headset's `markdown`), then the tool, once agents
need the answer. The tool reads only the reader's profile: it acts on nothing on the Mac, so
`Origin::Socket` as the other MCP tools; a device that is not connected gets nothing and the
agent is told.

## On the dev transport

What is built today (plan.md, "Dev transport") has no pairing and one token, so one profile:

- **The profile is a setting**, `remote.profile` (`kind`, `sees_mac`, `renders`), beside
  `remote.control`; unset, no line is written. The device proposes nothing: the user sets it, as
  the token is the user's to give.
- **The turns that carry the line**: `POST tasks/<id>/message`, `POST tasks`, `POST voice` and
  `POST say` (once the router has decided a message or a new task). `POST cards/<task>/answer`
  is Open 2. `POST terminals/<pane>/input` writes none (below).
- **The reader changes** when a turn arrives over the listener after one from the Mac, or back.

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
| The device sends a free-text hint to the agent | No: text from the network into an agent's prompt. ottospace writes the line from 1's values: two closed ones and fence words of a fixed shape. |
| A closed list of languages in ottospace | No (the owner, 2026-12-12: "we shouldn't bake in functor"): each language would need an ottospace change. The device names its own, in a shape that cannot carry a sentence. |
| The device sets its profile at each connect | No: a device writes no setting (plan.md §4). It proposes once; the user decides. |
| `html` in `renders` | No: a page runs script. A kind joins only with a renderer that runs nothing. |
| ottospace converts the agent's output (HTML to a card) | No: guessing the structure back out of a page. The agent knows the structure; ask it for the card. |
| A line on every turn, or one per session | No: every turn repeats itself; per session misses the user moving between Mac and headset mid-task. On a change of reader only. |

## Later

- **Results a device can open.** An HTML or image the agent made, fetched by a device that renders
  it. It would reuse routines' reports (`Report::Html`, a fixed file in the run's folder, not a
  path the agent names), each with an id and a size within the channel's limit (plan.md §3).
- **Agent-made apps** (a page or code an agent wrote, run on the device): a new trust decision,
  past rendered blocks, which run nothing. Not until blocks are in use.

## Open

1. **Each renderer the headset app ships** (vr-app.md Open 1) is checked against the rule above
   before its word goes in `renders`: a 3D scene language may load assets by URL or run scripts.
   The device app's to check, in slice 0 for the first.
2. **The reader of a card's answer.** Claude Code's answer to `AskUserQuestion` is a tool result
   ottospace writes; the line could follow the answers there. Recommendation: check that the
   runner passes it on as written; else the line waits for the next turn with a message.
