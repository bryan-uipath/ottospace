# Agents as personas

The request: an Agents section in the rail, before Routines. Each agent is a runner, a model and
instructions. You can tag one with `@` and pick it in the new-task box's agent picker. The built-in
personas are the worker (the default agent) and the secretary (today's hard-coded haiku). You can
also make your own (`@bob`, a deep-diver for pull request reviews). The section shows what each
agent works on, and each agent has an icon. Later: a "call" with several agents, and `@bob @alice`
talking in parallel while the main conversation distills them.

The plan was chosen from three independent briefs and one cross-talk round: Claude Opus, Claude
Fable and Codex gpt-6.3-astra. All three converged on it.

## Decisions

Planned, not built, past the stack's steps 1, 2, 4 and 5: an alias model, and `secretary.md` picking
the summarizer's, translator's and a device's say router's model (`Model::secretary`, asked as each job starts).

| Question | Decision | Why |
|---|---|---|
| File | `~/.ottospace/agents/<name>.md`: YAML frontmatter (`runner`, `model`, later `icon`, `description`), body = instructions. Not a `.yml` | Already read (`ottospace-routines/src/agents.rs`), the same format as routines and ottobot skills. A long prompt reads and diffs better as markdown than as a YAML block scalar |
| Built-ins | `worker` and `secretary` are built into the core, never seeded on disk. A file with the same name replaces the built-in as a whole. Customize writes the whole file the first time; deleting it restores the default | A seeded copy drifts on upgrade and would be a write the user never made. With one file, what you see is what runs |
| Secretary | The core resolves it, and the four effects carry it (`NameTask`, `SummarizeNeeds`, `SummarizeTask`, `Translate`). The shell stops reading `summarize.model` and `dictation.translate_model` | Decisions go in the core. One file edit reaches every caller |
| Precedence | `secretary.md`, then the legacy setting for that job, then haiku | Settings that are already set keep working |
| Secretary's body | Not added to the job prompts in v1. It applies only when a task is tagged `@secretary` | The job prompts hold the untrusted-input fences and strict output formats (JSON) |
| Codex as secretary | Refused, with its reason, until `RunnerSpec` declares a verified tool-free one-shot run. Never a silent fallback | Today only Claude summarizes because `--tools ""` runs nothing. A read-only Codex sandbox can still read files |
| Identity | `Task.persona`, set when the task is filed. A model pick changes `Task.agent` only | Picking a model rewrites `Task.agent` (`chat.rs`, `set_agent`), so `@bob` would drop off Bob's row |
| Many agents | `@bob @alice` keeps "last `@` wins" for now. Later: a parent conversation with one child per persona and a distiller turn | Identity is the persona's name, not a runner/model pair, so a call can be a view over personas |

## Stack

1. `fix(agents): a saved agent keeps a Claude alias as its model`. Before this, `runner: claude` with
   `model: haiku` ran Claude's default model, so a `secretary.md` could not choose haiku or sonnet.
2. `feat(agents): the secretary persona picks the summarizer's and translator's model`. Adds
   `agents::OneShot`, `Model::secretary`, and a `by` field on the four effects.
3. `feat(agents): codex runs one-shot jobs`. Adds `RunnerSpec.one_shot`, only with a verified
   tool-free mode.
4. `feat(agents): an Agents section in the rail`, behind the `agents` flag. Adds
   `Model::personas`: each persona and its undone tasks (by `@agent` until step 5's `Task.persona`).
   The secretary's jobs in flight are not shown yet.
5. `feat(agents): a task keeps its persona`. Adds `Task.persona`: the saved agent a task was filed
   for, kept when a model pick rewrites its `@agent`, so it stays on that agent's row and keeps its
   instructions. Personas come first in the agent picker (#977). Then `feat(agents): a saved agent
   may be the default`: `default_agent` may name one; the worker's row says which.
6. `feat(agents): customize an agent, or make one, drafted by an agent`: `Action::AgentDraft`
   (the header's + or a row's ✎, as `RoutineNew`) opens the box; the task it files, in the agents
   folder, carries `Task.agent_draft` and its agent is told how to write that file. The agent writes
   it, not the core: no `Effect::WriteAgent`. Reset is deleting a built-in's file (a later step may
   add ↺).
7. `feat(agents): an icon per agent that shows its work`.
8. `chore(settings): retire summarize.model and dictation.translate_model`.
