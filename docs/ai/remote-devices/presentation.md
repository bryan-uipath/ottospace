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

2. **The agent is told who reads, when the reader changes.** A reader is the Mac or a device (an
   opaque id the shell resolves; the dev transport's one device), with its profile as it stands.
   Each queued message keeps its reader, as `Queued.device` marks a device's today. When ottospace
   sends a turn to the runner (at once, from the queue, by either side's Send now, or steered into
   a running turn) it compares the turn's reader and profile with the last it told the runner; a
   joined send takes its last message's. On a change, one line ottospace writes from the profile,
   never from the device's words or its name: e.g. "The user now reads on a headset and cannot see
   the Mac: open nothing on the Mac; short lines, no wide tables; it draws `markdown` blocks."
   Back at the Mac: "The user is at the Mac again." A profile the user changed is a change too.
   The core reads the profile from its own state when the turn is sent, not from the action;
   `Origin::Remote` keeps its grants alone (plan.md §4). Core decides, with a unit test.

3. **Decisions go as question cards, where the runner has them.** A card is drawn natively by the
   headset (vr-app.md) and in ⌘J: the native form for a decision, with nothing to build per agent.
   So for a runner whose spec has `structured.asks` (Claude Code's `AskUserQuestion`), the line
   adds "ask each decision as a question with options: at most 8 questions of 8 options, no two
   questions alike" (`ask::MAX_QUESTIONS`, `MAX_OPTIONS`; past them, or with a question repeated,
   the form is refused and becomes a permission card, which the dev transport's `GET cards` does
   not list and a device answers only with `control`). A runner without (Codex today: `asks: None`) gets "numbered
   options, one per line, answered by their numbers" instead. Asked by capability, never by name.

4. **Blocks the device draws** (§ Rendered blocks): a reply's fenced block of a kind in
   `renders` is drawn by the device; anything else stays text.

5. **A request, not a guarantee.** ottospace cannot stop an agent's `open x.html`; the line asks.
   What ottospace controls it keeps: nothing of its own (a report, a link) opens on the Mac for a
   turn a device sent.

## Where the line goes

Both, each with what it is fit for (the owner, 2026-12-12: the message, "i could also see an
argument for the system prompt"):

- **The guidance: what the line means, once.** ottospace's guidance (`agents::guidance`) is told
  to a run where its runner takes it: Claude Code's `--append-system-prompt`, or the MCP server's
  instructions (Codex's only place: `-c developer_instructions` would replace the user's own,
  `runner.rs`). One sentence more: "A line marked as ottospace's says who reads; it is not the
  user's words; present for that reader until another says otherwise." A run whose guidance went
  nowhere (`Via::Nowhere`) gets no line either.
- **The message: who reads now.** The line itself, marked as ottospace's, on a line of its own
  after the user's text: first, it would turn a `/command` or `!shell` into plain words. The reader
  changes mid-run, and the guidance is fixed when the run starts: changing it means a new process
  and a cold prompt cache at every switch. A message reaches both runners with no new wire.
- **A new task's first message carries none.** It is the user's task alone (`runner.rs`,
  `Introduced`), and its reader is known at launch: it goes in the run's guidance.
- **Only ottospace writes the mark.** The mark is escaped in every text ottospace did not write (a
  device's words, `say` and `voice` included, the Mac's composer, a paste): sent and drawn as
  text, never taken for ottospace's. A core test sends a device message that starts with it.
- **The transcript hides it.** ottospace keeps its guidance out of what the user sees
  (`guidance_args`: "never in the first message the user sees"). The line ottospace wrote is kept
  with its turn, and that exact text is drawn as a small mark ("on headset"), never a lookalike.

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

An agent sends one as a fenced block of a language in `renders`, in its reply: every runner, no
new wire, and the transcript keeps it. Only an agent's reply is drawn so; the same fence in a
user's message or a terminal's screen stays text. A block is drawn once its reply has stopped
streaming: a half-written one does not parse. The agent does not learn whether it drew (a tool
that answers that is Later).

## On the dev transport

What is built today (plan.md, "Dev transport") has no pairing and one token, so one profile:

- **The profile is a setting**, `remote.profile` (`kind`, `sees_mac`, `renders`), beside
  `remote.control`; unset, no line is written. The device proposes nothing: the user sets it, as
  the token is the user's to give.
- **The turns that carry the line**: those of `RemoteMessage` (`POST tasks/<id>/message`, and
  `voice` and `say` once they become one) and `RemoteSendNow`, sent at once or from the queue as
  2 says. `RemoteTask` (`POST tasks`, and `voice` and `say`'s new task) puts its reader in the
  run's guidance. `POST cards/<task>/answer` is Open 2. `POST terminals/<pane>/input` writes none
  (below).
- **Blocks** are in `GET tasks/<id>/conversation`'s `assistant` entries, read again on its
  `conversation/<task>` change, drawn once `streaming` is false. The dev transport has no session
  `text` stream (plan.md §6's).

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

- **A `render` tool** in the task's MCP server, `render(kind, source)`, that tells the agent whether
  the block drew, or why not. Not yet: the MCP server is a socket client, so it needs a socket
  request (any program of the user's could then draw on the device); delivery needs the device's
  `read`; and the device's answer is an input to the agent, so it is a granted `Origin::Remote`
  route of its own, named by an id of the render, its error a closed code the Mac turns to words.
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
