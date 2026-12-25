# Apps: Codex gpt-6.3-astra's brainstorm

2026-12-24, read-only at 0e6b3608a, unedited. Three rounds: alone, after reading the other two, then on Bryan's "much faster and easier to iterate in ottospace". What was decided is in [plan.md](plan.md).

---

**Round 1**

## 1. Thesis

An app is a versioned, interactive HTML document that ottospace runs in a pane, with durable private state and explicitly granted access to native capabilities. Its source is a small Git repository that an agent maintains.

**The product is the ability to change software while using it.** Keep the working version usable throughout every edit, and make trying a change as cheap and reversible as accepting a suggestion.

## 2. Experience

**Apps** gets a sidebar section, a library pane and a **+ New app** button. Reserve the existing `Kind::App` for hosted windows until removal (`model.rs:Kind`, `docs/ai/remove-app-pane.md`).

**First 60 seconds**

1. Click +. The existing new-task box asks “What should this app do?” Choose a blank app or a starter.
2. Type “Show my PRs grouped by review status.” A builder task gets the app skill, starter files and example data.
3. The app pane shows a working starter immediately. The builder tests its replacement privately.
4. A validated preview arrives with **Try**, **Use this version** and a concise permission request. The user chooses repositories.

**Iteration.** A native pane header holds 💬 Comment, Edit and History. Edit opens the app’s persistent builder conversation in the existing drawer. It’s an ordinary task, accessible from Tasks, with approvals in needs-you. Closing the app leaves the conversation intact.

Comment mode outlines a component. Click, type “Group these by reviewer,” submit. Attach a cropped picture, version, accessible role/name and stable `data-otto-id`. Drag selects arbitrary regions, including canvas. Batch comments and reuse `comment_reply` threads.

This requires new targeting. `comment.rs:own_tree` knows pane bounds and selected GPUI content, not arbitrary DOM elements. Combine `ax_web.rs:tree` and `agent_mode.rs:node_quad` for CEF targets. Treat captured content as untrusted. Extend `diff_comments.rs:comment_reply` with app anchors.

**History.** A slider scrubs cached screenshots of accepted versions, labelled by intent. Release to try that revision against a disposable data copy. Restore creates a new commit. Keep current data when schemas match. Otherwise offer the matching checkpoint, clearly stating its date and preserving today’s data for undo. Never silently downgrade data.

**Widgets.** Pin a compact, read-only summary to Welcome. Render native cards from a constrained app-provided summary, refreshed on app use, with an age label. Click opens the full app in a workspace. No background Chromium per widget. Home’s zero-pane invariant survives (`model/tests/prop.rs:check`).

## 3. Architecture

```text
~/.ottospace/apps/my-app/
  .git/
  app.json        # id, title, API/schema versions, capabilities
  index.html      # self-contained HTML/CSS/JS
  tests.json      # interaction scenarios
~/.ottospace/app-data/<id>/
  state.json
  checkpoints/
```

Keep grants and accepted revision pointers in host-owned settings. Give builders a draft checkout. Serve immutable, validated bytes from commits. Never build npm packages, execute repository hooks or serve arbitrary filesystem paths.

**Runtime.** Add `Kind::MiniApp` backed by `cef_pages`, with a distinct `Opened` variant. Use `ottospace://app-<id>-<generation>/index.html`, a fresh memory-only request context per instance and an exact resource allowlist. Deny navigation, frames, popups, downloads, external resources, network and WebRTC. Keep the scheme STANDARD.

Existing local pages share their context, and the proxy allows HTTPS for reports. Apps need stricter, independently initialized contexts (`web.rs:local_context`, `shut`, `open_local`, `web_scheme.rs:register`, `web_helper.rs:on_context_created`).

**Bridge.** Reuse marked console requests and serialized JS replies, with a separate bounded parser and request IDs (`web.rs:on_console_message`, `chat_page.rs:ask`). The host derives identity from the browser and document generation. Reject stale replies. Treat every request as hostile.

Exact v1 JavaScript API:

| Call | Contract |
|---|---|
| `otto.state.read()` | JSON document and revision |
| `otto.state.write(value, revision)` | Atomic compare-and-swap, 1 MiB cap |
| `otto.prs.list()` | Cached, filtered PR summaries for granted repositories |
| `otto.tasks.propose(prompt, context)` | Native reviewable task draft |
| `otto.widget.publish(summary)` | Bounded text, counts and status |

**Trust.** Only `Origin::User` grants capabilities, bound to app ID, content digest and scope, following `routines.rs:Routines::armed`. Changed code inherits no grants. Show the permission delta at acceptance. Drafts get synthetic records and scratch storage. A builder’s filesystem permissions are a separate boundary requiring runner confinement.

No credentials, raw `gh`, generic HTTP, shell or accessibility bridge. Render external strings as text. Task proposals show their exact payload in native UI, require explicit submission and create separate ordinary tasks. No automatic results channel.

**Appearance.** Inject semantic CSS variables and push theme changes live using `chat_page.rs:theme_vars` and `theme_json`. Ship a small native-looking stylesheet with the builder skill.

**Ownership.** `ottospace-core` owns lifecycle, grants, validation rules, versions and actions. The shell owns Git, files, CEF, bridge transport and existing service adapters. All changes pass through `Workspace::dispatch`.

## 4. Validation

I read `web_app use` as the existing web agent tools.

Give the builder exclusive access to its disposable preview through an explicit core grant. Current gates recognize `Kind::Web` and HTTP(S) Develop targets (`model/agent.rs:app_may`, `ax_web.rs:develops`). Extend preview eligibility separately.

Before showing a candidate:

- Validate manifest, bundle limits and requested capabilities.
- Run `web_steps` against fixtures, including empty/error states, keyboard interaction and persistence after reopening.
- Check `web_console`, narrow/wide layouts and both themes. Allow `web_eval` only in the disposable preview.
- Attach screenshots and results to the exact candidate digest using `task_evidence` (`evidence.rs:tree`). Failed candidates stay with the builder.

Host-maintained checks must run independently of agent-authored tests.

## 5. Scenario verdicts

| Scenario | Verdict |
|---|---|
| PR dashboard | **Ship.** Existing `prs.rs:read` provides review decisions. Latest individual reviews require another fixed read adapter. |
| Drawing tool | **Ship.** Canvas, persistent diagrams, local simulation and explicit audit task proposals. |
| Interview editor | **Editor only.** Executing candidate code requires a separate isolated runner with resource limits. Sharing with candidates needs distribution and identity too. |
| Feature flag audit | **Imported snapshots work.** Live auditing needs a scoped, read-only provider adapter. |
| Stand-up spinner | **Spinner works. Zoom does not.** Later expose a granted meeting-presence boolean. Never expose arbitrary AX access to app JavaScript. |

## 6. Smallest proof

Build one PR dashboard with fixture data, persistent filters, one comment-driven edit, automatic preview testing, acceptance and undo. Then connect real PR summaries.

**Kill criterion:** if changing the grouping through a comment feels slower or riskier than asking an agent for another HTML report, stop.

Next slices, in order: reusable creation skill and library → permissions and PR adapter → history/checkpoints → task proposals → widgets.

Cut package management, marketplaces, sharing, background execution and general-purpose plugins.

## 7. What would change my mind

1. **Trust fatigue.** Frequent blanket reapproval would push me toward declarative views with host-owned behavior.
2. **State loss.** If realistic edits routinely require migrations, prioritize versioned data contracts before more integrations.
3. **CEF overhead.** If several idle apps materially affect typing latency or memory, suspend hidden apps and restore from state before expanding the library.
---

**Round 2**

### A. Grants — survive unchanged asks (2)

Peer B wins. Bind read grants to app identity and normalized capabilities, including repository scope. Reconfirm changed asks on acceptance. My digest-per-edit rule would train the owner to approve blindly.

**The remaining exits matter.** From `web.rs`:

- `open_in` passes `!chat` as the report flag. **Every non-chat local page** can silently load public HTTPS images, fonts, stylesheets and media (`report_loads`). `shut` explicitly exempts HTTPS:443. Close both exceptions for apps.
- `Local::on_before_browse` and `Lives::on_before_popup` forward HTTP(S) URLs through `meeting::open_url` on a user gesture. An innocent-looking button can encode data in that URL. Disable both.
- `Pages::edit` and `Menus::run_context_menu` expose clipboard operations. `main.rs:web_edit` requires user origin for clipboard commands. `start_dragging` confines drags to the page.
- `Shapes::on_console_message` leaves ordinary lines to logging. Chat additionally accepts trace payloads (`chat_trace::page`). Suppress app logs outside disposable previews.
- Agent reads, screenshots, console, evaluation, comment attachments and proposed prompts can carry content to a model (`mcp.rs`, `capture::with_comments`). Restrict builder tools to fixture previews. Show exactly what an explicit export sends.

Persistent storage also lets successive versions communicate. Revoking a source cannot retract previously saved copies.

### B. Landing — header Try / Use

One click on **Use** immediately swaps the version, with Undo. Try is optional. Never reload someone’s drawing mid-stroke.

Peer A is right about speed. Peer B is right about preserving focus. A passing build requires no answer. `conversation.rs:task_decision` actually holds a native turn waiting for one. Reserve needs-you for genuine blockers.

### C. Sources — adopt the interface, reject arbitrary execution

`otto.source("reviews")` is better than accumulating scenario methods. Start with host-defined providers and agent-published snapshots.

A pinned command is still scheduled execution with the owner’s privileges. JSON constrains its output alone. A script can read credentials, transmit files or modify repositories before printing `{}`. Hashing its text misses imports, executable resolution, configuration and environment. Agents already having access makes unattended persistence **more** consequential.

Later, require:

- Native approval of exact execution, scope and cadence, with revocation.
- Immutable executable and dependency closure, isolated working directory, minimal environment, explicit filesystem/network permissions.
- Bounded JSON, refresh floor, no overlapping runs, whole-process-tree termination (`child::run_fed` currently kills only the child).
- No page-triggered refresh or page-controlled inputs, including stored data.

Peer A’s agent-fed model wins for arbitrary computations. Use `prs.rs:read` for reviews, extend its fields for reviewer names. Zoom presence warrants a narrow native boolean (`on_screen::desktop`). **No executable sources in the PoC.**

### D. Widgets — native summary

Published counts, short text, freshness and click-through. Both peers are right that a separate CEF host could preserve Home’s invariant (`prop.rs:5126`). Idle Chromium and a second interactive state lifecycle cost too much for a glance.

### E. Comments — injected picker, existing builder

Peer B wins on code size. Inject `elementFromPoint`, `closest`, bounding rectangle and stable ID. `agent_mode.rs:HIT` already demonstrates hit testing. DevTools’ `node_quad` requires task authorization and asynchronous calls.

Canvas gets a crop and normalized coordinates. Object identity requires app cooperation. Send through the existing conversation’s comment attachment path (`comment-anywhere.md` §5). Peer A wins on continuity.

### F. AI — one-shot first

Peer A wins. Native confirmation showing the exact diagram payload, `translate.rs:bare`, bounded schema-validated response. An audit needs neither a tool-capable task nor a durable write channel. Keep longer investigations as tasks.

### G. PoC — one drawing app

- Themed single-file starter and builder instructions.
- Persistent JSON drawing state.
- Element picker and canvas-region comments.
- Disposable preview with host-checked readiness, console errors and a `web_steps` draw/reload check.
- Header Use and one-step Undo.

**Prove one thing:** Bryan can request a change while drawing, continue drawing, then adopt the tested change without losing his latest strokes.

I overbuilt checkpoints, evidence packaging, threaded replies and a validation matrix. Defer all four.

**Strongest objection to consensus:** the builder runs as Bryan. Unless its filesystem access is constrained, it can alter app data and persisted grants directly. The page sandbox protects against hostile content, but the authoring workflow still depends on trusting the author.
---

**Round 3**

**Make the app itself the editing surface.** Claude Code already has a warm conversation and hot reload. Ottospace wins by eliminating the work of describing, locating, reproducing and checking a change.

## 1. Latency budget

Targets for a small change, unmeasured.

| Stage | Budget | How |
|---|---:|---|
| Identify and explain the target | 1–4 s | Point and dictate |
| Dispatch | <100 ms | Keep the builder process alive |
| Understand and produce an edit | 2–6 s | Supply the element, screenshot, source location and current state. Use a fast model for small edits |
| Commit, validate and paint | <300 ms | Local checks, incremental CSS replacement |
| Finish turn and verify | 3–15 s | Off the critical path |

**Show the first coherent edit before the turn ends.** Have the host snapshot a completed file edit into a private draft commit, validate it and preview it. Never serve the working tree or partial writes. Preserve scroll, filters, selection and expanded rows. CSS changes need no reload.

For declared CSS variables and editable text, bypass inference entirely. Target **one frame** for visual feedback, persist on release. Parallel variants help exploration but add decision time and competing edits. Defer them.

## 2. Five assets, ranked

1. **Conversation comments** — `model/comment.rs:comment_take`. Already attaches a boxed screenshot and context to an existing conversation. Add DOM identity, computed styles and source location. Route directly to this app’s builder.
2. **Warm conversation** — `model/chat.rs:send_or_queue`. Reuse the live process and conversation. Accept the next correction while the previous turn finishes.
3. **Right Option** — `docs/ai/dictation.md`. Point, hold, speak, release, ↵. Keep eyes on the dashboard throughout.
4. **Pane tabs and splits** — `model/stacks.rs:stack_onto`. Keep Working and Draft alive at identical dimensions. Flip between them or explicitly split for comparison.
5. **Web interaction replay** — `web_steps.rs:Step`. Reuse its click, type, wait and snapshot vocabulary to check the changed interaction against cached source data in an isolated preview.

## 3. One minute

Proposed gestures, with a warm builder.

| Time | Interaction |
|---|---|
| 00–05 | Apps → PRs. Click **Needs my review**. Scroll to PR #842. |
| 05–12 | Click 💬. Hover its status badge, ↑ to select the row, click. Hold Right Option. “Put the failing check beside the title.” Release, ↵. |
| 12–18 | The check appears. Same PR, same scroll position. Builder still working. |
| 18–25 | Drag **Row height** from 48 to 34 px. Watch five more PRs fit. Settle at 38. |
| 25–34 | 💬 → click the check. Right Option. “Only show failures. Expand the details on click.” Release, ↵. |
| 34–44 | Click the updated check. Read the failure. Collapse it. |
| 44–51 | Click **Working**, then **Draft**. Compare density at the same width. |
| 51–60 | Click **Keep**. Esc. Open the next PR. |

## 4. Edit mode

A lightweight, pane-local **Design** mode. 💬 enters and arms one pick. After picking, ordinary clicks work again. Esc cancels a pick, then exits Design.

Draft uses cached source results and a disposable store overlay. No source execution or production writes. Working remains available throughout. **Keep** promotes a validated commit. Exiting leaves an unpublished draft resumable.

## 5. PoC decision

**Build the declared-knob strip.** Typed CSS variables, immediate local feedback, one source edit per gesture, undo. Tell the builder what changed.

**Refuse parallel AI variants.** First prove that someone can try ten spacing choices in five seconds without spending a token. That is the advantage over localhost.