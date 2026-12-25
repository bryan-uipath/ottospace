# Apps: Claude Opus 5.6's brainstorm

2026-12-24, read-only at 0e6b3608a, unedited. Three rounds: alone, after reading the other two, then on Bryan's "much faster and easier to iterate in ottospace". What was decided is in [plan.md](plan.md).

---

**Round 1**

The code checks are done; this is my position. I read "web_app use" as the agents' `web_*` tools.

## 1. Thesis
An app is a sealed page plus a commit and a small data store, opened in a pane. It is not a website, an extension or a process: it has no server, network, credentials or build step.

**The insight: agents fetch, apps show.** Because nothing leaves the box, a read grant can survive code edits. That matters because routines' "any hash change disarms" rule (`routines::Arm`) would re-prompt on every iteration.

## 2. UX
**Entry:** an Apps rail section, like Routines. Rows open the app; + opens the new-task box in an app mode modelled on `compose_routine`.

**First 60 seconds**
- ↵ opens a workspace with a themed, working starter app and the agent's conversation beside it.
- The agent replaces the starter once its version passes checks. The pane never shows a half-written file.

**Edit loop**
- 💬 cannot do this today: `comment::own_tree` gives rows only for viewers and terminals, so a Chromium page is one "pane N" block.
- For app panes, ask DevTools for the node under the pointer. Send its selector, text, box, version and picture.
- Comments become pins, sent as one batch to the app's builder instead of a new task. The agent answers with `comment_reply`.
- When the new version lands, the pins remain so each can be checked.

**Versions**
- The slider previews a commit against a *copy* of the data, with writes discarded. "Use this version" adds a new commit; it never resets.
- **Rewinding code never rewinds data.** The manifest carries a data version, and a snapshot is kept whenever it changes. If the versions differ, offer "restore the data from then too".

**Widgets**
- Same app, `view=widget`, pinned by the user only, three at most, with no badges or sounds. A click opens the app.
- Home may never hold a pane (`spaces.md`), so a widget is a new page host beside `ChatHost`, not a pane.

**Conversation:** one builder task at a time, in the app's workspace. Opened from the rail, an app shows only itself; "Change…" resumes the builder or starts one.

## 3. Architecture
**On disk**
```
~/.ottospace/apps/<id>/       git repo: app.json, index.html, checks.json
~/.ottospace/app-data/<id>/   values, snapshots (outside git)
~/.ottospace/app-grants.json  written by ottospace
```
Use one repo per app, so its history is the slider. The agent can write `.git/config`, so the host's git must ignore hooks, filters and fsmonitor, as `child::git_read` and `ottospace-moves/src/git.rs` do.

**Serving**
- Add `Page::App { id }`, served from the landed commit's bytes, not the working tree.
- Give each app its own host, `ottospace://app-<id>/`. Today every local page shares the origin `ottospace://local` and one in-memory context (`local_context`).
- Use the strict `local_allows`, not `report_loads`: a public https image is an exfiltration channel.
- **Existing hole:** `Local::on_before_browse` and `on_before_popup` open any clicked link in the browser, so data can leave in a URL. For apps, show the full address and ask.
- The scheme isn't secure, so there is no `crypto.subtle` or async clipboard. Accept that in v1.

**Bridge**
- Reuse the console transport, with two changes:
  - A per-load token, because `on_console_message` doesn't check which frame spoke.
  - Request ids with acknowledgements, because the queue silently drops past 256.
- v1 calls, a closed set parsed in core:
  - `ready()`
  - `store.get / set / delete / keys / onChange`
  - `prs.list()`
  - `task.draft({title, body})`
  - `openLink(url)`
- Next: `ai.ask({prompt, data, schema})`, a one-shot run with no tools, started by a user click. `translate.rs` already builds a `--tools ""` run.

**Storage:** JSON values, one file per key, atomic writes, 1 MB a value and 20 MB an app. `set` takes a revision so a widget and a pane cannot overwrite each other. Page `localStorage` is lost at quit.

**Trust**
- `app.json` lists `uses`; the user grants each on first call. Code edits keep grants; a newly listed use needs a new one. A rewind never adds any.
- `task.draft` only fills the new-task box, quoted as untrusted, and the user presses ↵. Otherwise a hostile PR title becomes an agent's prompt.
- Known limit, as with `routines.json`: an agent running with the user's rights could edit the grants file while ottospace is closed.

**Network and credentials:** none in the page. The host reads through `gh`, or an agent writes data with an `app_data_put` tool.

**Theming:** inject the `chat_page::theme_vars` names and push changes live, without the reload reports need. Ship one small stylesheet of buttons, lists and fields.

**Ownership**
- Core: manifest, grants, version rules, bridge parsing, quotas.
- Shell: serving, files, git, checks.
- No new crate for the PoC.
- Name it `mini_app` internally until `remove-app-pane.md` lands; `app_*` tools still mean Mac apps.

## 4. Self-test
The agent calls `app_check`; **the host runs it and lands the commit, so the agent cannot claim a pass.** In a hidden page with throwaway data and fixture replies:
1. `ready()` arrives, with no exceptions, console errors or refused requests.
2. It draws at widget, half and full size, in a dark theme and a second one. The pictures go to the agent.
3. `checks.json` runs as `web_steps`; a `wait` that fails is a failed assertion.
4. A written value survives a reload.
5. It opens on a copy of the user's real data, returning only pass or fail.

`web_*` tools refuse these panes today: `agent_mode::grantable` omits `Kind::Page`. Allow the builder task on its own app only. On failure the user keeps the old version, with "Show anyway".

## 5. Scenarios

| Scenario | v1 | Gap |
|---|---|---|
| PR reviews | Works: decision and checks, from `prs.rs` | No reviewer names or times; reads run only for Repos, an open chat or a review. Add `latestReviews` and widget-driven reads |
| Drawing | Drawing and local simulation work | AI audit needs `ai.ask`. A comment on a canvas gets pixels unless the app names its objects. Pen latency is unmeasured |
| Flag audit | Works as a view of data an agent writes | Refresh is an agent run, not live |
| Interview editor | **Practice only**: JavaScript in a killable Worker | See below |
| Stand-up spinner | Names, spin, history | See below |

**Interview editor:** don't use it with candidates. There is no remote link, and handing over the keyboard hands over your agents and terminals. Other languages need a large WASM runtime or a real sandbox. Never bridge to a terminal.

**Zoom spinner**
- `meeting::call()` says only that *some* app is using a microphone, and `on_screen::desktop` can list Zoom's window.
- Reading participants needs `window_read`, which is unbuilt, and Zoom's tree is unproven.
- Never give apps raw accessibility. If a spike works, add one named call, `meeting.participants()`.

## 6. PoC and slices
**PoC, behind an `apps` flag:** one-file apps, own origin, theme, `store`, `prs.list`, + to create, element comments, and `app_check` steps 1 and 2. Build the PR dashboard and the drawing tool.

**Kill it if**, after two weeks, Bryan opens neither unprompted, or most comments need a second round.

**Then:**
1. Version slider and data snapshots
2. Full checks
3. Home widgets
4. `task.draft` and `ai.ask`
5. `app_data_put`, with routines refreshing data
6. Zoom spike

**Cut:** sharing, a store, npm builds, background apps, app-to-app calls, network allowlists, remote interviews.

## 7. Risks
1. **The box is too tight.** If most wanted apps need live APIs, "agents fetch" feels slow. I'd then switch to local dev servers in web panes with a dedicated profile.
2. **It duplicates a web pane on localhost.** The difference is comments, checks and versions. If element comments don't clearly beat typing in chat, stop.
3. **The bridge sprawls.** Each scenario wants one more call. Add one only when two real apps need it.

I'd also reverse "grants survive edits" if any silent way out of the box can't be closed.

---

**Round 2**

**A. Grants: 2, narrowed to the delta.** A code-only edit keeps every grant. A new or changed ask suspends only that ask. Reason: re-approval dozens of times an hour trains blind approval. I concede to Peer B that this holds only once the exits close:

1. **Clicked links:** `Local::on_before_browse` and `on_before_popup` pass any http(s) URL to `open_url` on a gesture, address unseen. For apps, refuse both.
2. **Public https images, styles and fonts:** `open_in` builds `Local::new(url, !chat, …)`, so anything opened as `Opened::Local` gets `report_loads`. Apps need their own variant on `local_allows`.
3. **Frames:** the header is only `connect-src 'none'`. Take Peer A's stricter CSP.
4. **Clipboard:** nothing in `web.rs` stops a copy on click. The user must then paste it, so accept.
5. **Downloads:** `PageClient` has no download handler. Test, then refuse.
6. **Agents:** the builder has network and may see real data in pictures, console or proposals. This is the largest exit, and no page policy closes it.

**B. Landing: swap automatically, with Undo, when all of these hold:**
- the version answers a comment sent from that pane;
- it asks for nothing new;
- the page has had no key or press for about 5 seconds.

Otherwise the header offers "Use", and never swaps later by itself. Reason: sending the comment *is* asking for the change, so "nothing moves unless you asked" holds. I concede to Peer A that unrequested versions must not reload the pane. I reject the `task_decision` card, which would flood needs-you.

**C. Sources: yes, in the PoC, replacing `prs.list()`.** I concede: my "one named call per need" was the bridge creep I warned about. Agent-fed data is stale and costs a run per refresh. There is precedent: `settings::Provider` holds user-named argvs, run without a shell and with a timeout and output cap by `workers/hosts.rs::run_most`.

The attacks that matter:
- **The hash covers less than it seems.** Imports, `PATH`, `gh` aliases and config sit outside it. Resolve the program to a full path, allow one self-contained script, and run the *armed commit's* bytes.
- **Arming is consent to unattended code, not a sandbox.** `gh api` can also write. Show the full argv and script, and a diff on re-arm.
- **Laundering:** a script that reads app-data can send page-written values out. Pass it no data path. Only reading the script catches the rest.
- **macOS permissions:** a child process probably inherits ottospace's Accessibility and Screen Recording rights. Agents' terminals probably do too, but a source runs unwatched. Verify before the Zoom source.
- **Load:** run only while the app shows, one at a time, with a minimum interval and a size cap. A page's refresh request obeys the same floor.

The arm hash covers argv, script, timeout and interval, never `index.html`, so page iteration never re-prompts. The output is untrusted text.

**D. Widgets: the same page at widget size.** Reason: a native card can only show what we designed, and the owner asked for a small *app*. Peer B's memory concern is right: three at most, alive only while Home shows. Not in the PoC.

**E. Comments: neither a picker nor per-move DevTools calls.** When comment mode starts, make one `Runtime.evaluate` through the existing `Pages::devtools`, returning visible elements with box, text, selector and `data-otto-id`. Convert them to the `Node` rows `comment::own_tree` already builds, so its hover, outline and picture code should carry over. Re-read on scroll. Reason: least code, and nothing stays in the page.

Canvas gets a region, a crop and coordinates; an app may later publish its object boxes. Comments go to the app's one builder conversation. Peer B is right: a new task loses context and pays start-up each time.

**F. AI: `otto.ai.ask` first.** Reason: the answer returns where the user clicked, while a proposed task needs a task-to-store binding and a new MCP write. `ottospace-agents/src/translate.rs` already builds a `--tools ""` run. The page can fake a click, so the host confirms the first use, shows what is sent, and allows one at a time. After the PoC.

**G. PoC: the PR review dashboard only, with reviewer names.** Pieces:
1. An app pane: own origin, strict loads, commit bytes, live theme variables.
2. Apps section; + opens a prefilled new-task box.
3. `ready`, `store.get`, `store.set`, `source`.
4. One armed source runner.
5. Element comments to the builder.
6. Host boot check (`ready`, no errors, one picture), swap and Undo.

**It must prove:** clicking an element and typing a sentence gives a checked change in place within two minutes, and the owner prefers that to chat.

**Over-built in my round 1:** `prs.list`, `checks.json`, write revisions, data snapshots, per-load tokens (unneeded once frames are denied), `task.draft`, and the drawing tool in the PoC.

**Strongest objection to the consensus:** we are sealing the page while its author runs with the user's full rights, and sources now give it a backend. A localhost web pane already has network, hot reload, a secure context and the `web_*` tools. What it lacks is element comments and an Apps list. Build E for *all* web panes first. If that alone delivers the loop, origins, bridge, grants and commit serving are a platform nobody needed.

---

**Round 3**

I've finished checking the code, and this is my answer. Times marked "est." are guesses; the rest are measured in the repo's docs.

## 1. Latency budget

| Step | Outside | Ottospace |
|---|---|---|
| Describe the element | 10–20 s est. | 2–4 s: point and speak |
| Start the agent | 0 if open | 0: start it on entering edit |
| Find the code | 3–10 s est. | ~0: send the source anchor and snippet |
| Model writes the edit | 3–8 s est. | 2–5 s: one file, low effort |
| Validate, commit, end turn | 3–10 s est. | off the path: draw first |
| Reload, restore state | 0–5 s est. | under 0.1 s: swap in place |

- **Warmth matters:** a cold router took 4.4–4.8 s, the kept one 0.5 s (`docs/ai/remote-devices/plan.md:594`).
- **Draw per finished file write, not per token.** `claude.rs:231` only counts `partial_json`, and half an edit is broken HTML.
- **Knobs** skip the model: one frame.
- **A small model** helps only once anchors make edits local. Try low effort first.
- **Variants** multiply cost and add a choice, so they don't cut latency.

Hot reload alone only ties with outside. The win is in asking, finding and keeping state.

## 2. Five assets

1. **Warm conversation** (`ottospace-agents/src/claude.rs`, `mid_turn`; `docs/ai/agent-runners.md:445`). One process spans turns. ↵ queues the next comment; ⌘↵ steers the running turn.
2. **Comment mode** (`comment.rs:106` `comment_start`, `block.rs:59` `Pick::at`). Hover outlines, ↑↓ resizes, click attaches. *Gap:* it reads the accessibility tree. App pages need a DOM pick returning a source anchor.
3. **Script push into a live page** (`web.rs:2383` `chat_run`, `themes.rs:93` `theme_page`). Themes already recolour the conversation page without a reload. Use the same route for draft swaps and app themes.
4. **Right Option dictation** (`dictation.rs:24` `Target::Reply`). It works today if the comment lands in the builder's composer; a box on the element needs a new `Target`.
5. **Cached source data** (new; precedent `prs.rs:33` `Reader`). Drafts redraw with real rows and never rerun the command.

## 3. Sixty seconds

- **0:00** PR dashboard open, filtered to "mine", scrolled halfway. Click ✎. The builder warms; its conversation opens beside the app.
- **0:03** Hover a row, press ↑ for the whole row, click. A chip appears in the composer.
- **0:06** Hold Right Option: "failing checks first, and make them red." Release, ↵.
- **0:10** Hover the age column, click, type "drop this", ↵. It queues.
- **0:15** Rows reorder and turn red. Filter and scroll hold.
- **0:21** The age column goes.
- **0:25** Click the title, say "smaller, show the repo too", ↵.
- **0:32** It changes, but the repo name wraps. "One line, cut it off." ↵
- **0:39** Fixed. Hold Before: the kept version shows. Release.
- **0:44** Click Keep. The draft becomes the app.
- **0:47** Back to reviewing PRs.

## 4. Edit mode

Yes, one per pane, because a click must mean either "use" or "point".

- **Enter:** ✎ in the header, the user's act only.
- **Leave:** Keep or Discard. Esc first drops the pick, then leaves with the draft parked, never lost.
- **Live in it:** the draft page, picking, the builder and cached data. Holding a modifier passes clicks through to the app.
- **Not live:** source reruns, new argv and real store writes. The draft gets a copy of the store.

**Only commits are served, still literally true:** after each finished write, the host checks the files and commits them to a draft ref. The edit pane serves that ref; every other opening serves `main`. Keep fast-forwards `main`.

If a draft fails to parse or throws on load, the last good draft stays up and the error goes to the builder. Drafts get the same sandbox and no new authority. A changed source argv needs arming again.

**State across swaps:** replace CSS in place. For HTML or JS, reload in a hidden page, restore scroll, focus, fields and declared `otto.store` view state, then flip. Don't promise arbitrary JS state survives.

## 5. Build one, refuse one

**Build the live draft with a state-keeping swap.** Without it, ottospace feels slower than localhost however good the comments are. PoC gate: median under 8 s from ↵ to changed pixel on 20 small comments, with scroll and filter kept.

Declared knobs come next: the only zero-second edit, but they cover styling alone.

**Refuse parallel variants.** They break the one-builder rule, multiply tokens and merges, and turn a quick fix into a review. "Try another", with Before to compare, covers most of the need.
