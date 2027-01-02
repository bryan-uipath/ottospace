# Web tools for agents

Proposed (2026-12-19). An agent debugging a web app (a portal on `https://localhost:5174`) could not
open a web pane, set the app's feature flags (local storage), run its eval driver (an injected
script) or see a request fail (a 404, a masked name). It fell back to the user's browser over
agent-tab-bridge. This note is the set of tools that removes that fallback, and its guardrails.

Built on what exists: web panes already speak to Chromium's DevTools
(`BrowserHost::send_dev_tools_message`, `agent_mode.rs`), for `app_read`, `app_look` and the five
acts (`agent-mode.md`, "Web panes: See").

## Owner's calls

- `web_open` opens in the **default profile** unless the agent names another.
- Profiles are the auth boundary: per profile, the user says whether agents may use it and
  whether DevTools are open to them. The logins the user puts in a profile are what an agent in
  it can use.
- **Develop on loopback needs no ask** from ottospace: a page on this Mac (`localhost`, `*.localhost`, `127.x`,
  `::1`: `ax_web`'s own test, by name, never a DNS answer) in a profile at `devtools: local` takes
  `web_eval` at See and act.

## Profiles

`settings.json`, the user's alone: it grants, so `settings_propose` refuses it (`setting_ask.rs`).

```json
"web_profiles": {
  "default":  { "agents": "act", "devtools": "local", "about": "alpha + localhost test tenants" },
  "personal": { "agents": "off", "devtools": "off" }
}
```

- `agents` (`off`, `see`, `act`): the most any pane of the profile may be granted. The pane's
  robot still sets its level, never above it. `off`: its panes are not read, it is not listed,
  no page opens in it.
- `devtools` (`off`, `local`, `on`): whether the Develop tools answer. `local`: loopback pages
  only. `on`: any page, the user's pick per profile.
- `about`: the user's words, so an agent picks a profile without ottospace reading its cookies.
- Defaults: `default` is `act`, `local`. A new profile: agent mode's default, `off`.
- An agent never makes a profile or moves a pane to another. Its logins come from the user
  (signing in, or `cookie_import`). `web_type` refuses credential fields, but a click on
  "Continue with Google" over a live session still signs in: not signing in is the guide's rule
  for agents, not a gate.

`workspace` adds each web pane's `profile`, and `profiles`: the ones not `off`, each `name`,
`agents`, `devtools`, `about`. An `off` profile's name is never in a reply: its panes carry no
`profile`, and `web_profiles` joins `settings::WITHHELD`, so the `settings` request does not list it.

## Tools

| Tool | Needs | What it does |
|---|---|---|
| `app_read` `root`, `query` | See | One subtree: by `ref`, or the first node of a role and name. |
| `web_console` | See and act | The page's errors and warnings since it loaded (`Runtime.consoleAPICalled`, `Log.entryAdded`, `Runtime.exceptionThrown`), at most 100, each address in them without sign-in, query or fragment. ottospace keeps none: Chromium keeps what a page logged, and a read enables `Runtime` and `Log` (which send it again before answering), then disables them. Refused while the user's DevTools inspect the page: one DevTools session, theirs. |
| `web_wait` | See | Until a node shows (`query`: its name's part; `root`: a `ref`), or with `gone` none does; the page's tree read every 500 ms, as `app_read`'s; at most 60 s. Its reply is `app_read`'s of that node. With `quiet` (See and act, as `web_network`): until no request (`requests`: an address part) has been in flight for `quiet_ms` (500), as Playwright's `networkidle`; a WebSocket, EventSource or request in flight 5 s after the wait first saw it (a long poll) never counts; WebRTC is unseen (4c). |
| `web_steps` | each step's own | A list of 1 to 20 steps run in order in one call, below. |
| `web_open` | profile not `off` | A web pane in the task's own workspace: a tab over its last page, unless the user is in that; else on show, a split beside its conversation, as `open_file`'s (the owner's call), the keyboard where it was; else, or if it would take the keyboard (no one's keys anywhere), in a tab behind, its page loaded unseen. The address as `web_go` allows; `profile` default `default`, one there and not `off` (refused alike otherwise); at most 5 a task. |
| `web_network` | See and act | Requests by URL pattern: method, status, type, timing, size; URLs without query or fragment (as `captured.url`) below Develop. `Authorization`, `Cookie`, `Set-Cookie` always dropped. Request bodies (`body`, 8 KB each, 64 KB a reply, 256 KB a page; `body_cut`) only for a request made while its document was under Develop, never a navigation's form, dropped as another document commits (`Page.frameNavigated`: an error page and Back too) or the grant changes. No response bodies. |
| `web_eval` | Develop | An expression in the page's main world, `returnByValue`, about 32 KB at most; in the execution context checked, never another document's; its result dropped if the grant or Develop changed meanwhile. One shot: a recorder is run again after each load. |

### `web_steps`

Single calls miss short-lived UI: a fresh `app_read` for each click's `ref`, at one read a second.
A list is declared, never script (`web_eval`'s limits stand): `click`, `hover`, `drag`, `type`, `select`,
`key`, `wait`, `read`, `snapshot`, `requests` (`ottospace_core::web_steps`).

- **Grant**: each step is its single tool's use (`Model::app_may`), all asked before the first runs, each
  again as it runs and all again before the reply: gone meanwhile, nothing read is given. Each is
  an `AppUsed` row. The time between two uses is not asked: the list paces itself, one a pane.
- **Target**: a role and a name (a part, or `exact`), `within` another, or a `ref`; looked for as the
  step runs. Two that fit are an error naming them, never the first. The page's own title
  never matches a name alone.
- **Wait**: a click or a type tries again every 200 ms while nothing reached the page
  (`Undone::early`: no such node, disabled, covered, not drawn, a field that lost the keys as it got them); once an event was sent, never.
  A field that has the keys already may be covered (an editor's own text area: click the editor first).
  A page over 20,000 nodes is cut: there only a ref is clicked.
- **Right-click** (`button: "right"`, `web_click` too): the page's own menu, its items then clicked as any
  node. A page that leaves it to the browser's (`run_context_menu`) gets it cancelled, never AppKit's menu, which
  takes the keyboard and waits for a hand; the result's `note` says so. Whose menu it is: the right
  press's at its place (`web_steps::RightPresses`), so the user's own right-click keeps theirs.
- **Hover** (`hover`): the click's move alone, left there; a disabled node too (its tooltip). The user's pointer wins:
  any event of theirs on the page (`Frame::hover`) ends it, and the hover, or a later step of the list that
  fails, says so. Theirs is never held back: a list may run a minute.
- **Drag** (`drag`): a press, moves (`web_steps::path`), a release, through DevTools as a click's. A page's own drag
  (HTML5) too: under DevTools' pointer Chromium carries and drops it itself and never asks `start_dragging`;
  `update_drag_cursor` says whether the page takes a drop, and where it does not the drag is cancelled. Who wins: a
  drag lasts about a second, so the user's bare moves are held back; their press, wheel or Esc ends it, and the step
  fails. However it fails (`Pages::carried`), a page's own is cancelled (`Input.cancelDragging`), a pointer's goes back
  to its start and is released there. Asked before each move: the grant, a stop, the time.
- **Select** (`select`): a native `<select>`'s option by label (`web_steps::choose`), set in the page with `input` and
  `change` (`isTrusted` false), as Playwright does. Not by clicks: its options are in the
  accessibility tree, the list closed too, but the list is a popup of its own (`on_popup_show`): none has a node a
  click finds. The choice counts as the task's act: a navigation it makes is checked.
- **Requests**: never a body: one is forgotten on a navigation or a change of Develop, and a list may run on
  after either.
- **Caps**: 20 steps, 5 pictures, 500 nodes read, 5 s a step unless named, 30 s in all (60 at most).
- **Stop**: the user's stop (`Model::stops`, counted as it is sent), a lowered grant or a dead pass ends it before the
  next look or act; a turn that ends by itself does not (a sub-agent may still run one). An agent in
  a terminal is stopped unseen: there, the grant alone.
- `replace` (`web_type` too): an input's own `select()`; any other field's ⌘A, so an editor that
  draws only some of its lines, or takes its keys in a small text area, selects them all.

Develop is See and act plus the profile's `devtools` for the page's address. It is checked again
at each call, so a page that leaves loopback loses it.

Every reply that carries page content is `captured`, `untrusted: true`, as `app_read`'s. Every
call is an `AppUsed` row in the task's conversation. MCP: `web_open`, `web_network` and `web_eval`
join `MCP_ACTS`: ottospace asks nothing on loopback, but the CLI asks per its own mode, as for the
five acts (the owner's call, 2026-12-19). `web_console` is at See and act, as `web_network`: what a
page logs may carry a token (the owner's call).

Not built: `web_storage`. Under Develop, `web_eval` sets local storage; elsewhere, reading cookies
through DevTools reads HttpOnly session tokens, for little gain.

Rejected: `on_load` (`Page.addScriptToEvaluateOnNewDocument`). A script added on localhost runs
in the next document too, a signed-in site's, with no call left to check.

Rejected: handing the agent a raw DevTools endpoint (`devtools_bridge.rs` serves one to the
user's DevTools). Unchecked control of Chromium, outside the grants; `Request` stays a closed set.

## Why `web_eval` is a level of its own

See and act gates credentials by field: `web_type` refuses a credential field and `app_read`
drops its value (`ax_web::secret`; `app_look`'s picture still shows a password the user reveals).
Script in the page passes every field gate: it reads a password field, a token in storage, and
sends requests as the signed-in user. So it is never implied by act.

## Risks left

- In a profile at `act`, an agent uses every login there, on any site `web_go` allows. Keep what
  matters in a profile at `off`.
- Each step of a page a task holds (a grant, or its `web_open`) is checked at its profile's
  `reach` (`on_before_browse`, `web::Guard`): a redirect, a script's, the task's click. The user's
  own is not: a new navigation within 2 s of their address or ‹ › ↻, or of a click or key Chromium
  marks as its gesture (not in a page a task ran script in, below), after the task's last act, and its redirects; a frame's step never is. A
  metadata address is stopped even then, but where the user typed it. A name not checked in the
  last minute is held, looked up (one at a time, at most 8 held; a newer navigation drops them), and
  loaded again once it passes (a GET); a form sent to one is stopped. Of
  `file:`, only the file the pane shows reloads, and its frames may show local files (`frame_hop`: no task
  reads such a page). A frame's step is never loaded again: its request, a
  form or a redirect too, is held on Chromium's IO thread until its name is looked up (`Framed`; at most
  32 at once), then sent or refused. Left: one a service
  worker answers is not looked up, and what that worker fetches is not checked.
- A task's script (`web_eval`) is its act too, as it is sent and as it answers: a navigation after it is
  checked, even just after the user's ↻. From then on a click in that pane is no longer
  the user's word (the script may have changed what it does, there or in a page Back brings
  back): while a task holds it, a link past the reach is stopped, and the user types its address
  instead. A form they send from there to a name not checked yet still goes, its response's address
  checked as any. Left: a script's timer navigates unchecked within 2 s of the
  user's address or ‹ › ↻ there, before their page loads.
- Rebinding (4b): while a task holds a page, `Network` is on and each response to a page that is
  held (never one the user went to, nor a pane's first page but a task's `web_open`'s: a restored
  one, a link the user opened) has its `remoteIPAddress` checked at the reach (`ax_web::came_from`), the
  page's own requests too. A port other than the address's is a proxy's (Chromium connects to a
  name at its own port) and passes;
  one past it leaves the page for `about:blank`, a read's refusal saying why. After the fact: a
  script may see that one response first (CEF's resource hooks carry no address; Chromium's
  Private Network Access is the inline guard). None for a service worker's response (no address:
  refusing them would blank every app with one), a WebSocket's, or the user's own navigation; nor
  a cross-site frame's or worker's (their own DevTools targets; `Target.setAutoAttach` would reach them).
- Local Network Access: a page on the internet that loads from this Mac or the local network is asked of the
  user, on a card over it (`model/local_access.rs`; `on_show_permission_prompt`). Chromium keeps Allow and Block per
  profile and site; ×, or a minute with no answer, fails the request and keeps nothing. No task answers: the core
  takes the user's word alone. A page a task holds, not where the user took it, is asked only within its
  profile's `reach`: past it the request fails unasked, and an Allow kept from before is checked only as 4b does, once
  the request was sent. A hidden page (not on show, no agent using it:
  "Live behind" in `agent-mode.md`) asks only once shown or used: until then its request waits.
  Within it a task's script on an allowed site reaches those servers too, as `web_go` could.
  Every other permission prompt (notifications, geolocation, clipboard reads, MIDI) also hung; with no card
  yet, each is refused at once.
- `cookie_import` keeps cookies under Chromium's fixed key, not the Keychain
  (`web-sign-in-via-chrome.md`): weightier for a profile agents use.

## Slices

Each: the `Action` and its core test, then the shell, behind `web_devtools`; guide, SDK and
`MAKERS` with it.

1. `app_read` `root`/`query` (#1219), `web_console` (#1235), `web_wait`. The MCP tool list has no total cap: each tool at most 800 bytes (#1231).
2. Profile settings (`agents`, `devtools`, `about`), the `agents` cap on grants, `profiles` in
   `workspace`. Not behind the flag: the cap only takes away.
3. `web_open` (#1259).
   3b. A self-signed page on this Mac loads where the pane was sent (#1280); each profile's `reach`
   (`public`, `local` the default, `network`: the local network, a VM), `web_go_loopback: false`
   capping every one at `public` (#1293); then each step of an agent's navigation checked against it.
4. `web_network` (4a: recorded from `Network` events while a task holds the page, the last 500;
   no bodies until Develop), the address each response came from checked at the reach (4b:
   rebinding), and `web_wait` until the network is quiet (4c: `quiet`, `quiet_ms`, `requests`).
5. Develop and `web_eval` (5a: `Runtime.evaluate` by value, top-level `await`, 32 KB each way;
   Develop checked at the model's address, then at the main frame's script context's origin, the
   script run in that context alone (`uniqueContextId`: another document refuses it); refused while
   the user's DevTools are open); request bodies under Develop (5b: `Net::develop`, `Net::navigated`).
