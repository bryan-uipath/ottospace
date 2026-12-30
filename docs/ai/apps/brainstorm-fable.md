# Apps: Claude Fable 5.2's brainstorm

2026-12-24, read-only at 0e6b3608a, unedited. Three rounds: alone, after reading the other two, then on Bryan's "much faster and easier to iterate in ottospace". What was decided is in [plan.md](plan.md).

---

**Round 1**

**Reading of "web_app use":** the agents' `web_*` tools (`mcp.rs`: `web_steps`, `web_eval`, `web_console`, `web_click`…) working on an app's pane. No plan file written: this is an answer, not a change.

## 1. Thesis
An app is a pinned git commit of a static folder, shown in a no-network page, plus a grant the user gave that commit. It is not a web pane, not a process and not a backend. The page only shows and stores; anything that reaches outside goes through ottospace or an agent.

The insight: this is the routine pattern. `routines::Arm` pins a file's SHA-256 and "changed since" fires nothing (`docs/ai/routines.md`, 3a). Serve the commit, never the working tree, and versions, the slider, self-test gating and trust all become the one question of which commit is pinned.

## 2. UX
- **Entry:** an Apps sidebar section whose rows open a pane, with `+` beside it, as Routines' `+` (`Action::RoutineNew`, slice 4c).
- **First 60 seconds:** `+` opens the new-task box as `NEW APP`. One sentence starts an agent in a worktree of `~/.ottospace/apps/<slug>`, with a live pane on a starter commit beside its conversation. The first passing version swaps in.
- **Edit loop:** 💬 on an app pane uses a picker we inject (we own the page), not the accessibility tree comment mode reads elsewhere (`comment-anywhere.md`). A comment carries selector, text and picture into a task on that app; the agent answers with `comment_reply`.
- **New version:** a `task_decision` card with before and after pictures, so it joins needs-you rather than a place of its own. The pane never reloads by itself.
- **Slider:** scrubs commits in the pane header, as a preview over a scratch copy of the data. "Use this version" pins that commit; history is never rewritten.
- **Data on rewind:** not rewound. Data lives outside the repo; `app.json` has `data_version`, and a snapshot is kept at each bump. An older version opens on its snapshot only if the user asks.
- **Widgets:** the same commit at `#widget` in a fixed tile on Home. Home holds no pane (`spaces.md` property rule), so it is a Home element: at most three, paused off-screen, never badging. Last slice.
- **Conversation:** in tasks, with no per-app chat. The header's ✎ opens the box bound to the app.

## 3. Architecture
- **Disk:** `~/.ottospace/apps/<slug>/` is a git repo holding `app.json` (name, entry, widget size, `sources`, `data_version`), `index.html`, vendored JS, `checks.json` and `fixtures/`. Data is in `<home>/app-data/<slug>/store.json`. Pins and grants are in `<home>/apps.json`, ottospace's memory, under the `routines.json` write-back guard (`Action::RoutineArmsChanged`).
- **Serving:** today `Served` reads one file once, and `local_allows` permits only that file. Every page shares the host `ottospace://local`, so two apps would share an origin. Apps need a host each (`ottospace://app-<slug>/`) and a handler serving blobs of the pinned commit.
- **Isolation:** keep `shut` and the WebRTC removal. Do not reuse `report_loads`: public `https:` images are an exfiltration channel once an app shows PR data. Tighten the header (`web.rs:838`, now only `connect-src 'none'`) to `default-src 'self' data: blob:` with no frames or form actions.
- **Bridge:** `window.otto`. Page to app is marked console lines with ids, as the chat page (`on_console_message`, `web.rs:1385`), parsed as a closed set in the core. App to page is executed JS. v1 calls:
  - `otto.ready()`
  - `otto.store.get(k)`, `.set(k, v)`, `.delete(k)`, `.keys()` (1 MB a value, 16 MB an app)
  - `otto.theme()` and a `themechange` event
  - `otto.source(name)`: `"prs"` only, from what `prs.rs` already holds, so no new network
  - `otto.task.propose({title, body})`: opens the new-task box filled in, and the user sends it. It never starts an agent, because dispatch is the one way out of the sandbox.
- **Trust:** the user grants `sources` per pinned commit, on the version card. A new commit that changes `app.json`'s asks loses the grant until accepted; code-only changes keep it. Agents run as the user and can write the repo, so only the pin in ottospace's memory counts.
- **Credentials:** none reach the page. `gh` stays the shell's, fixed argv.
- **Agent as backend:** an MCP `app_store_set`, for the task bound to that app only, lets a run or routine compute data that the app displays. This is the answer for anything needing files or network.
- **Theming:** inject the vars sheet as `Bytes::in_theme` does (`routines::report_vars`, `chat_page::theme_vars`), plus a small `otto.css` of components.
- **Crates:**
  - Core: `applets.rs` with the manifest, pin, bridge messages, grant rules and actions. `Kind::App` is taken until `remove-app-pane.md` lands, so the code noun is `applet`.
  - `ottospace-routines`: reads `app.json`, as it reads skills and agents.
  - Shell: the handler, `git` at fixed argv, the pane.

## 4. Self-test
- **ottospace's own boot check**, not the agent's word: the candidate loads on fixtures and a scratch store, calls `otto.ready()` within 2 s, logs no console error and has no refused request.
- **The agent's proof**, through existing tools: `web_steps` runs `checks.json`, `web_console` is clean, and `pane_snapshot` in a dark and a light theme goes to `task_evidence`.
- **Needed change:** `agent_mode::grantable` excludes `Kind::Page`. An app pane must be grantable to its own task.

## 5. Scenarios
- **PR dashboard:** the best fit and works in v1 for open PRs. Review threads load only for an open diff (`pr_threads`), so they need a new source or an agent-fed store.
- **Drawing tool:** works (canvas and store). Audit is `task.propose` with the diagram's JSON; the result returns through `app_store_set`. Libraries must be vendored: no CDN.
- **Interview editor:** the wrong product. Candidates are not on your ottospace, and there is no sharing. Nothing runs code but in-page JS, and the scheme is not SECURE (`web_scheme::register`), so no `SharedArrayBuffer` for a WASM Python. A local JS practice pad works; build nothing for interviews.
- **Flag audit:** the page cannot read repos or a flag service. It works only as agent-computes, app-shows.
- **Zoom spinner:** the spinner is trivial. Zoom detection from a page is the "separate trust decision" CLAUDE.md names, and I would refuse it. The route is `task.propose` to an agent with desktop tools, which takes ten seconds or more. Pasting the names beats it.

## 6. PoC and slices
The PoC is a hand-written PR dashboard, served from a pinned commit on its own host, with store and theme, then one comment-to-new-version loop by an agent. Kill it if one sentence does not give a native-looking, boot-checked app in five minutes, or a comment a new version in two.

1. Folder handler, pane, Apps section, theme.
2. Bridge: `ready` and `store`.
3. `+`, the authoring guide, `web_*` on the task's own app, boot check.
4. Pin, version card, slider.
5. Comment picker.
6. `source("prs")`, `task.propose`, `app_store_set`.
7. Home widget.

Cut: network, accessibility from pages, sharing, build steps, per-app chat, app-to-app calls.

## 7. Risks
1. **Bridge creep:** each scenario wants one more call, and the bridge becomes a second control socket. I hold the line at "pages show, agents act".
2. **Quality without a CDN or secure context:** vendored libraries, no `crypto.subtle` or clipboard API. If the PoC's apps look poor, I would add a separate SECURE scheme for apps only.
3. **Apps are used once:** then git, pins and the slider are over-built. If PoC apps are not reopened within a week, I would make them reports with a store and cut versions.

---

**Round 2**

No plan file: this is an answer. Positions below, checked against `crates/ottospace/src/web.rs`.

**A. Grants: survive code edits; reset only when `app.json`'s asks change.** A read grant protects where data can go, which is the sandbox's property, not the code's. Peer A's reset-on-any-change dies at dozens of edits an hour. Ways out today:
1. **Links.** `Local::on_before_browse` (:1791) and `Lives::on_before_popup` (:1304) hand any http(s) URL to `meeting::open_url` on a user gesture. The page picks the URL, so any click can carry data out. Peer B found this; I missed it. Apps must show the address and ask.
2. **Clipboard.** `Pages::edit` Copy/Cut (:3204) and the context menu's Copy (`Menus`, given to every page, :3889). A `copy` listener chooses the bytes.
3. **The builder agent.** It reads the store and DOM, has the network, and a comment's captured text enters its prompt. Quote that text as untrusted, as capture does.
4. **Network: one gate, not two.** `shut`'s proxy bypasses `https://*:443` (:727), so only `Shut::on_before_resource_load` → `local_allows` (:1744, :214) and the CSP stop https. Apps must never take `report_loads`.
5. **A way in:** `Files::on_file_dialog` (:1984) opens the native picker for a page on show.

Closed: drags stay in the page (`start_dragging`, :1022), there is no download handler, permission prompts are dismissed (:1935), WebRTC is out.

**B. Landing: swap automatically with Undo, only for a version that answers the user's own comment and only if they have not touched the page since.** The comment is the ask, so "Out of the way" holds. Otherwise show a header offer. A needs-you card appears only when the asks changed. I concede my `task_decision` card: it made every iteration a decision.

**C. Sources: better than `otto.prs.list()`, and in the PoC, argv only.** `prs.rs` lacks reviewer names, and an agent run per refresh costs tens of seconds and tokens. Attacks:
- **Arming is thin.** It guards against change after approval, not a bad first version, because nobody reads a 200-line script. So scripts wait.
- **A script's imports escape the hash.** Later, hash a `sources/` tree served from the commit and run with that as cwd; the page's code stays outside the hash, or A breaks.
- **It is cron without a task.** Run only while the app is on show, 60 s minimum, 10 s timeout, 1 MB, no stdin, program resolved to an absolute path at arming, each run logged, last run in the header.
- **Children inherit ottospace's TCC grants** (Accessibility, Screen Recording). Terminals already do, so no new power, but the arm card must say it.
- **No page parameters** means every new query is an agent edit and a re-arm. That is acceptable.

Safe enough because it adds only persistence to what the agent can already run.

**D. Widgets: a native card from a published summary.** I concede to Peer A: Home stays pane-free, there is no second page host, and no two-writer store. Charts wait. Not in the PoC.

**E. Comments: DevTools, not an injected picker.** I concede to Peer B. `Pages::ask` (:2908), `DOM.describeNode` and `agent_mode::node_quad` exist; add `DOM.getNodeForLocation` and draw the outline in GPUI. An injected picker shares a JS world with agent-written code. Canvas returns `<canvas>`, so fall back to a dragged rectangle plus picture (Peer A). Comments go to the app's one builder conversation, batched while it works; I concede a task per comment floods Tasks.

**F. AI: `otto.ai.ask` first** (Peer B). With no tools, injected text can only yield wrong JSON. A console line carries no gesture, so "user-clicked" is unprovable: it needs a grant, a host rate cap and a native "asking" mark. Proposed tasks second; neither in the PoC.

**G. PoC**, behind an `apps` flag:
- Each app's repo on its own host, serving `main`'s commit.
- An Apps section with rows and +.
- `otto.ready`, `store.get/set`, theme variables.
- One argv source.
- `grantable` admits the builder's own app.
- A host boot check (ready in 2 s, clean console), then fast-forward and swap with Undo.
- DevTools comments into the builder conversation.

It builds the PR-reviews dashboard and the spinner without Zoom. It must prove that an element comment becomes a checked, landed version in under two minutes, ten times running, and that the owner reopens the app the next day.

Over-built in my round 1: per-commit pins, the version card, the slider with scratch data, `data_version` snapshots, `checks.json` and fixtures, `otto.css`, `task.propose`, `app_store_set`, the Home tile, the injected picker.

**Strongest objection to the consensus:** the new value is the loop (element comment, agent, checked reload), not the container. A web pane on a localhost dev server already has `web_*`, Develop and DevTools. Building the comment picker for web panes first would prove the loop on the owner's real projects with no new sandbox. We are building a second, weaker browser to contain an author who already has a shell.

---

**Round 3**

**Verdict:** ottospace wins by removing the describing and the waiting, not by a faster model. Nothing for apps exists in the repo yet (`apps.rs` is the installed-apps picker), and keys below are proposals.

## 1. Latency budget

Outside, a tweak costs roughly 40–60 s (my estimate, not measured):

| Stage | Outside | In ottospace | What removes it |
|---|---|---|---|
| Describe which element | 10–20 s | 1–2 s | Click the element and speak; the pick carries selector, text, picture and source line |
| Process start | 2–5 s | 0 | Builder kept between turns |
| Model finds the code | 5–15 s | ~0 | Brief names file and line (builder stamps `data-src` on elements) |
| Edit | 3–10 s | 3–10 s | Irreducible; only removed by using no model |
| Turn tail (checks, summary) | 5–10 s | off the path | Draft swaps on file write, not turn end |
| Reload | <1 s, state lost | <100 ms, state kept | Swap CSS or morph DOM; `otto.store` and the source's cached data survive, no argv re-run |

- **Target:** comment to first pixel in 4–8 s.
- **Knobs:** a strip of the app's `:root` variables changes pixels in 16 ms with no model, written to source on release.
- **Later:** parallel variants and a small-model router; both add a choice or a guess per edit.

## 2. Five assets

1. **Comment mode** (`ottospace_core::block::Pick::at`, `comment.rs` `Comments`, `docs/ai/comment-anywhere.md`; page elements over CDP per `pick-and-app-profiles.md`). The pick replaces the description.
2. **Dictation** (`dictate.rs` `Spot::Compose`/`Reply`, `docs/ai/dictation.md`). Hold Right Option and say the change while pointing.
3. **The structured driver** (`ottospace-agents/src/lib.rs`: `claude -p`, stream-json both ways; `say.rs` is the precedent for a kept router). One live builder per app. I did not confirm the process stays up between turns.
4. **Before/after evidence** (`ottospace_core::evidence::Role`, `task_evidence`, with `web_steps::check` for the builder's self-check). Each change lands as one before/after card with Keep or Undo.
5. **Theme variables** (`chat_page::theme_vars`, `docs/ai/theming.md`). Apps inherit the tokens, so the knob strip and theme switching need no app-side work.

Pane tabs (`docs/ai/pane-tabs.md`) put Draft and Working in one pane; suggested reply (`docs/ai/suggested-reply.md`) offers the next tweak on ⇥.

## 3. Sixty seconds on a PR dashboard

- **0:00** ⌘P, type `prs`, ↵. The dashboard opens with cached data.
- **0:03** Press E. The header reads Draft.
- **0:05** Hover a row's age cell, ↑ widens to the column, click.
- **0:07** Hold Right Option: "red when older than three days." Release, ↵.
- **0:13** Cells turn red; scroll position and filter unchanged.
- **0:16** Click the title, say "group by repo", ↵.
- **0:25** Rows regroup.
- **0:28** Drag the `--row-gap` knob; rows tighten live.
- **0:33** ⌘Z. The grouping reverts (one draft commit).
- **0:36** Click a CI dot: "show the failing job's name on hover", ↵.
- **0:46** Hover a dot; the tooltip shows.
- **0:50** ⌘↵ Keep. One card shows before, after and three changes.
- **0:52** The header reads Working again.

## 4. Edit mode

Yes, one mode per pane, entered only by the user (`Origin::User`): E or the pane's 💬. Esc leaves with the draft kept; ⌘↵ keeps it; Discard drops it.

- **Live in it:** element hover outlines, the knob strip, dictation, ⌘Z per change.
- **Only commits are served, literally:** the host commits each builder write to a `draft` branch in the app's repo, and the edit pane serves that branch's tip.
- **Working version stays usable:** every other pane and the Apps section serve `main`. Keep squashes the draft onto `main`.
- **Bridge in a draft:** `otto.store` is a copy; `otto.source` returns cached data and runs nothing. A changed argv waits for Keep and the user's re-arm.

## 5. PoC

- **Add:** the state-keeping draft swap. Without it ottospace only ties localhost hot reload; with it, pick plus dictation (already built) wins on every edit.
- **Refuse:** free in-place editing. Mapping data-rendered DOM back to source is unbounded; knobs are its bounded form and come next.
