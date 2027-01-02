# What only a test run has

The switches, requests and state fields for test runs (`OTTOSPACE_E2E`). Read it before you write or
change an e2e test, a `scripts/shot` scenario or a benchmark; search it by name (`grep -n compose_rects`), it is
long. The rules every test follows are in [AGENTS.md](../AGENTS.md), "Tests". One you add goes here and on
`Request` in `control.rs`, never in `skill/guide.md` or `skill/socket.md`: an agent must not learn them.

## Environment

- `OTTOSPACE_APPS_DIRS` (folders, `:` between them) replaces the folders scanned for installed apps.
  An E2E run that names none lists none, and never starts an app.
- `OTTOSPACE_RECENT_APPS` (paths of made-up apps, `:` between them, the last used first) is the side rail
  grid's Recent, read only under `OTTOSPACE_E2E`; a test run that names none has none, never the user's.
- `OTTOSPACE_SYSTEM_USAGE` (made-up JSON: `cpu`, `gpu`, `memory` in percent, `cores` each core's, `ram` `[used, total]`
  and `disk` `[free, total]` in bytes, `network` `[down, up]` in bytes a second with the `network_usage` flag) is the Mac's load the status bar says, read only under `OTTOSPACE_E2E`; a
  test run that names none says none, and never samples the real Mac. The state's `status_bar.usage`
  (its `text`, `rect` and `cores`, each dot in a word: `idle`, `working`, `busy`, `pegged`; null left out) is null while
  none shows.
- `OTTOSPACE_INTERFACES` (made-up JSON: `[{"name":"en0","ip":"192.0.2.10","kind":"Wi-Fi"}]`) are the
  network interfaces the Machines pane lists and workers' listener binds, read only under
  `OTTOSPACE_E2E`; a test run that names none has none (loopback alone), and never reads the Mac's.
- `OTTOSPACE_PAIRING` (`waiting`, `compare`, `allowed` or `failed`) plays a made-up worker (`atlas`,
  digits `482913`) through the Machines pairing dialog once it opens, for screenshots; read only
  under `OTTOSPACE_E2E`. No worker or socket is involved.
- `OTTOSPACE_POWER` (`{"source":"battery","level":15}`, else the adapter; `level`, the battery's charge in
  percent, optional) is what powers the Mac for Stay awake and the Curtain's battery floor,
  read only under `OTTOSPACE_E2E`; a test run never reads the real power source and holds no power
  assertion: `counts.awake_holds` counts the holds asked for.
- `OTTOSPACE_CURTAIN_BOARD` draws in the window what the Curtain's other displays show beside a city (a test
  run covers none): each repository with an agent, and each machine with the `workers` flag, read only under `OTTOSPACE_E2E`.
- `OTTOSPACE_CURTAIN_COVERS` has the Curtain open its windows over the screens, read only under `OTTOSPACE_E2E`:
  CI's app-window run alone, never on a Mac someone uses.
- `OTTOSPACE_SKILLS_HOME` (a made-up home) stands for the user's home whose skills folders the Skills
  section and `$skill` read, read only under `OTTOSPACE_E2E`; a test run that names none reads none, never the user's.
- `OTTOSPACE_SYSTEM_LOOK` (a file that says `light` or `dark`) is macOS's appearance, for a `theme` that
  follows it, read only under `OTTOSPACE_E2E`; a test run that names none is dark, never the user's.
- `OTTOSPACE_THEMES_DIRS` (made-up folders of VS Code extensions, `:` between them) are those Color Theme…
  lists and an installed theme is read from, read only under `OTTOSPACE_E2E`; a test run that names none
  finds none, never the user's.
- `OTTOSPACE_CHROME_HOME` (a made-up Chrome folder: `Local State` and a profile's cookie file) and
  `OTTOSPACE_CHROME_KEY` (its made-up Safe Storage password) stand for the user's Chrome and its
  Keychain item in a cookie import (a web pane's ⋯), read only under `OTTOSPACE_E2E`; a test
  run that names none lists no profile and gets no key, never the user's Chrome or Keychain.
- `OTTOSPACE_KEY_WAIT` (a file) stands for a Keychain prompt over this Mac's worker key: the load waits
  until that file is there, read only under `OTTOSPACE_E2E`; a test run keeps the key in a file, never the Keychain.
  Every Keychain call of the app goes through `keychain::call`, off the main thread, which logs it (`keychain`).
- `OTTOSPACE_CLIPBOARD_IMAGE` (a made-up image file) is what the test run's stand-in clipboard
  holds as an image (⌘V attaches it), read only under `OTTOSPACE_E2E`; a test run never reads the
  user's clipboard. Pasted images are kept in `<home>/images` (a test names `OTTOSPACE_HOME`).
- `OTTOSPACE_LISTEN_APPS` (a JSON file of made-up apps) stands for the apps the transcript's picker
  lists, read only under `OTTOSPACE_E2E`; a test run that names none lists none, never the user's.
- `OTTOSPACE_CAFFEINATE` (a program) stands for `/usr/bin/caffeinate` in a worker's test run, which keeps no Mac awake
  without it.
- A machine provider in a test run is a stand-in its `settings.json` names by a full path (`workers.providers`):
  one named by a word alone is never found, so none is the user's. `OTTOSPACE_WORKER_LINUX` stands for the Linux
  worker it installs, `OTTOSPACE_WORKER_WINDOWS` for the Windows one, read only under `OTTOSPACE_E2E`. `OTTOSPACE_E2E_LOAD` (percent) is the CPU and memory a
  test run's worker says it uses, in place of the machine's: whether it is offered a task does not hang on it. The state's `machines.workers[].worktrees`
  (`list`, `reading`, `why`: a paired machine's, once its row was opened) is a test run's alone.
  The state's `machines.hosts` (`providers`: each `name`, its
  `list` (each `name`, `ready`, its `worker`, `signed_in`: Claude there, `codex`: Codex, `github`: its `gh`, each null not known; no `gh`: null), `reading`, `making`, `unmade`, `why`; `asked`: `connect`, `create`, `delete`, `access`, `remove` or `tree`; `connecting`, `cloning`, `deleting`, `signing` (whether the open sign-in's code is known, never the code), `vars` (the variables open: `names`, never a value, `busy`, `why`), `desktops` (each desktop's pane: `up`, or why not; never its address), `failed`, `unclonable`: the clones that failed) is null outside a
  test run: a machine's name is the user's data. No provider's name or commands are in the code: they are settings.
- `OTTOSPACE_HEADS_HOLD` (a file's path) is a slow disk under the Repos section's read of the `HEAD` logs:
  a read ends only once that file is gone. Read only under `OTTOSPACE_E2E`.
- `OTTOSPACE_BUN` (a program, by its full path) stands for the app's `bun`, which runs `config.ts`. A test run that
  names none runs the app's own (a bare cargo build has none), never the user's, and has none of Taloplex's own commands and
  sections, so no Skills: name the app's, with an `OTTOSPACE_HOME` (`launch_skills` in `e2e.rs`), for it.
- `OTTOSPACE_PRS_WATCH`: a test run asks its stand-in `gh` where the pull requests on show are now, every second (`gh api graphql`,
  `prs_watch.rs`); without it, never.
- `OTTOSPACE_LAND_LOOK` (ms): how often a test run looks at the pull requests at a factory's gate through its stand-in `gh`
  (`gh api graphql`, `factory_land.rs`), in place of every minute.
- `OTTOSPACE_GH` (a program) stands for `gh` in a test run: a stand-in script with fixture JSON. A test run
  that names none runs no gh, and never the user's. The state's `counts.pr_opens` (test runs only) counts
  the pull requests the user's click opened; a test run opens none. `counts.link_opens` (test runs only) counts the
  links the user's act opened: a terminal's by ⌘-click, a sign-in's page (`Effect::OpenWeb`); a test run opens none, and no URL is in the state.
  `counts.report_opens` (test runs only) counts the HTML reports the user's ▤ opened (`Effect::OpenReport`); a test run opens none.
  `counts.web_file_picks` (test runs only) counts the file pickers web pages would have opened; a test run shows none.
  `counts.web_menus` (test runs only) counts the browser's menus the user's right-clicks would have opened; a test run shows none.
  `counts.browser_opens` (test runs only) counts the pages the user's title menu opened in the browser
  (`Effect::OpenFileInBrowser`); a test run opens none.
- `OTTOSPACE_DICTATE_FIXTURE=<file.jsonl>` (read only under `OTTOSPACE_E2E`) is what dictation's
  mic hears: timed lines (`{"after_ms":50,"settled":"made-up words","volatile":"guess"}`) replayed
  while it is open, the rest at its close. With none, a start fails with "no microphone in a test
  run": never the mic. The state's `dictation` (target, press, start) never carries the words.
  `dictate_rects` (null outside a test run): where its `mic`, `strip`, `cancel`, `keep`, `ring`,
  the status bar's `status` and the command `card` were drawn; never the words. `dictate_card` (pane,
  stage: `ask`, `translating`, the command's risk `read`/`change`/`delete`, `confirm`, `failed`)
  never carries the words or the command. `option_key` takes `"shift": true` (⇧: as said).
- `OTTOSPACE_SPEECH_FIXTURE=<json>` (read only under `OTTOSPACE_E2E`) is what each engine heard in Compare
  Speech Engines: `{"apple": {"text": "made-up words", "ms": 180}}`; one it leaves out has no model. No
  microphone opens. The state's `speech_compare` (null outside a test run) says where each engine is, never the words.
- `OTTOSPACE_VOICE_FIXTURE=<file>` (read only under `OTTOSPACE_E2E`) is what every clip a remote
  device sends (`POST voice`) says: the file's text. With none, a clip fails with "no recogniser in
  a test run": never Apple's recogniser — unless `OTTOSPACE_VOICE_REAL=1` asks for it (a private instance
  a person talks to from a headset).
- `OTTOSPACE_MEDIA=<program>` (read only under `OTTOSPACE_E2E`) stands for what pauses the user's player
  (`dictation.pause_media`): run once dictation's mic is open 300 ms, its stdin closed when the mic closes. A
  test run that names none pauses nothing.
- `OTTOSPACE_TRANSLATE=<program>` (read only under `OTTOSPACE_E2E`) stands for dictation's translator:
  given `<words>…</words>`, the folder and the shell on its stdin, it prints one JSON line
  (`{"command","why","risk"}`). A test run that names none translates nothing: never the user's
  `claude`.
- `OTTOSPACE_MODELS=<program>` (read only under `OTTOSPACE_E2E`) stands for each runner's CLI asked
  which models it offers, with their effort levels (`models_read.rs`): given that CLI's arguments (Codex's start `app-server`)
  and its request lines on stdin, it prints the CLI's answer line. A test run that names none asks
  none: never the user's `claude` or `codex`, and the built-in lists stay.
- `OTTOSPACE_SUMMARIZE=<program>` (read only under `OTTOSPACE_E2E`) stands for the summarizer that
  names tasks (`summarize.task_names`): given `<title>…</title>` on its stdin, it prints the name; given
  `<reply>…</reply>` (a needs line), what the agent needs. A test run that names none names nothing:
  never the user's `claude`. A row's `needs` says a line shows; its words are never in the state.
- `OTTOSPACE_TASK_SUMMARY=<program>` (read only under `OTTOSPACE_E2E`) stands for the summarizer that
  briefs a task (`summarize.task_summaries`): given `<task>…</task>` on its stdin, it prints the brief's one
  line of JSON. A test run that names none briefs nothing: never the user's `claude`.
- `OTTOSPACE_BUILDER=<program>` (read only under `OTTOSPACE_E2E`) stands for the `claude` that changes an app in
  Design (`applets/design.rs`): run in the draft's folder, it reads a change a line on its stdin, edits `index.html` and
  prints a `tool_result` line an edit and a `result` line at its end (`scripts/shots/apps/bin/builder`). A test run
  that names none changes nothing: never the user's `claude`. The state's `apps_bar.design.rects` (null outside a
  test run) are where its bar's controls are drawn, as sneak mode waits while its line has the keyboard,
  and `loads` (null too) how many versions its panes were given.
- `OTTOSPACE_SAY=<program>` (read only under `OTTOSPACE_E2E`) stands for the router of a remote
  device's `POST say`: given the fenced words, context and candidates on its stdin
  (`Model::remote_say_input`), it prints one decision's line of JSON. A test run that names none
  routes nothing: never the user's `claude`. `OTTOSPACE_SAY_WARM=<program>` stands for the router
  kept between says: each line it reads (a say, as JSON) it answers with a
  `{"type":"result","result":"<the decision>"}` line; Ask's may first look something up as the CLI does, a
  `control_request` line (`mcp_message`, `scripts/shots/dispatch-block/kept.sh`) answered by one on its stdin; `OTTOSPACE_BRIEFER_MODEL` names the dispatcher's model.
  With a `dispatcher.md` on Codex it stands for `codex app-server`: its JSON-RPC lines (`thread.rs`,
  `scripts/shots/dispatch-codex/codex.sh`); so do `OTTOSPACE_SAY` and `OTTOSPACE_TRANSLATE`, for a job with tools. With none, a test run keeps no router.
- `OTTOSPACE_LISTEN_FIXTURE=<file.jsonl>` (read only under `OTTOSPACE_E2E`) is a transcript's sound:
  timed lines (`{"after_ms":300,"from":"them","text":"made-up words","final":true}`) replayed as
  what was heard, and a terminal pane may then be a source (a test run hosts no app);
  `{"after_ms":100,"mic_lost":"denied"}` the mic lost as the shell would say it (`ListenMicLost`). With none, a
  test run's start fails with "no audio source in a test run": never SCK, the mic or real audio.
  `listen_end` (`"why"`: `app_quit`, `stream_failed`) ends the one on as the shell would; the state's
  `listen_lines` (the drawer's rows) and `listen_rects` (where its controls are drawn) are null
  outside a test run. See `docs/ai/transcripts.md`.
- Transcripts in a test run: the sound is `OTTOSPACE_LISTEN_FIXTURE` (made-up lines and levels;
  read only under `OTTOSPACE_E2E`), never SCK or the mic. The one exception is
  `OTTOSPACE_HOST_ONLY=<pid>`: then only that app (the canary, `{"cmd":"play"}` on its socket) is
  heard by SCK and the real recogniser. A test run never downloads the speech model and shows no
  menu-bar dot. The meter and its label are draw-only: never in the state.
- `OTTOSPACE_HOST_BESIDE=<pid>`, with `OTTOSPACE_HOST_ONLY`: a second process of the same name, which
  `open_app` by name and the pane picker count and list, and never host.
- `OTTOSPACE_E2E_WEB` (read only under `OTTOSPACE_E2E`): a test run
  starts Chromium, its profile in the folder
  `OTTOSPACE_HOME` names (none named: no browser). `cargo e2e` sets it for every test that names a home:
  Chromium draws conversations and the new-task box. Without it a test run starts none, and a web pane
  says so. `fails` stands for a Chromium that did not start: a conversation says so, and offers Relaunch
  (`chromium-relaunch`; a test run only quits).
- `OTTOSPACE_E2E_WEB_SPACES` (`127.0.0.1:38931=public`, read only under `OTTOSPACE_E2E`): that server's pages
  are the internet's to Chromium, so their requests to this Mac ask first (Local Network Access).
- `OTTOSPACE_E2E_WEB_NAMES` (`framed.test=127.0.0.1,lan.test=10.255.255.1`, read only under `OTTOSPACE_E2E`):
  made-up names, and what looking each up answers for a step of a task's page (`web::look_up`). Chromium finds each on
  this Mac, so a test's server sees a request that should have been refused.
- `OTTOSPACE_E2E_SLOW_PAGE` (read by the e2e tests, set by `macos.yml` and `reliability.yml` alone): the runner cannot
  draw the page at 60 Hz, so its two timing tests measure against a short transcript's scroll there
  (`slow_page`). Unset, 60 Hz's limits hold.
- `OTTOSPACE_E2E_NO_PRESENT` (read by the e2e tests, set by `macos.yml` and `reliability.yml` alone): the
  runner's VM Metal gives every frame a presented time of 0 (none shown, all dropped), so the city's
  frame tests count frames handed there and take no saved freeze (judged by frames shown) as one (`says_shown`). Unset, frames shown count.
- `OTTOSPACE_E2E_WEBRTC_STAYS` (read only under `OTTOSPACE_E2E`, by the web helper): a page of ours'
  renderer skips taking WebRTC out, as an eval that runs nothing would. Unconfirmed, it quits before
  the page's first script with status 77 (`WEBRTC_EXIT`), and the page says it stopped for safety
  (`bin/web_helper.rs`). It also proves the mark (`web_scheme::OURS`) still reaches the renderer: an
  unmarked page would draw. The state's `page_stops` lists each page whose renderer ended
  (`pane`, null the drawer's; `stop`: `webrtc`, `crashed` or `silent`; `reload`; `end`), never its address.
- `OTTOSPACE_E2E_PAGE_HOLD` (a file, read only under `OTTOSPACE_E2E`): the conversation's page, and Ask's, are not opened
  while it exists, for what stands in its place: `drawer.page.loading` after 1 s, a `silent` stop after 10 s.
- `OTTOSPACE_E2E_FRAMES_LOST` (`once` or `always`, read only under `OTTOSPACE_E2E`): a conversation's page paints no
  more once laid out, as when Chromium stops painting it; `once`: but one opened again. Such a page opens
  again by itself after 2 s, once (`counts.page_reopens`, test runs only; the event log's `page_lost`), then stops as `silent`.
- `OTTOSPACE_REDUCE_MOTION` (read only under `OTTOSPACE_E2E`) stands for the system's Reduce Motion
  in Done's seal. `counts.seal_frames` and `counts.seal_confetti_frames` count the frames of Done's
  seal and of its confetti (`seal.rs`), and `counts.repo_pulse_frames` for a Repos
  dot's commit pulse; `counts.repo_pulses` counts the pulses (none under Reduce Motion);
  `counts.overlay_frames` for a side overlay's slide out of its rail and back (`overlays.rs`);
  `counts.toast_bar_frames` for a notice's bar running down (none while it waits, none under Reduce Motion);
  `counts.zoom_frames` for zoom-out's zoom both ways (`zoom.rs`);
  `counts.editor_frames` for the editor's caret glide and eased scrolls (`viewer.rs`, `glide`);
  `counts.shimmer_frames` for a working line's sweep (`ui::shimmer`): none at rest;
  `counts.space_pulse_frames` for a working space's mark breathing on the top row (none while none
  works); `counts.breath_frames` for a waiting task's dot breathing (a background task runs, its turn over;
  not the page's: none once none waits); `counts.ghost_frames` for the ghost cursor's glides (`ghost.rs`: none at
  rest). The state's `act_rects` (null outside a test run) gives each pane's ghost cursor drawn:
  its tip (`cursor`), its act's `target` (null: the header, or a use of the whole page), where it is bound (`to`: `target`, `header`, `corner`),
  its `mark` (`whole`: the page's outline), how much of that shows (`lit`), whether its `trail` shows, the last act's still going (`left`), whether another
  task's cursor still fades there (`leaving`), how much of it shows (`alpha`), its task's `number`, whether its agent's `status` is said and what it `typed` shown (never the words), how far
  the `wash` is across the field and the reaction (`float`, 👋 or 🥂; both null once over).

## Requests

By one gate (`control::test_refusal`).

- `mouse` (`down`, `move`, `up`, `wheel`, `exit`, `enter`) and `drag` hand events to the window's
  own AppKit handlers, never posted. `wheel` takes `dx`, `dy`: lines, or with `precise` points,
  both rounded to whole numbers. `"button":"right"` makes a `down` or `up` the right button's
  (a right click: a Repos worktree row's menu), never a drag. `"button":"middle"` makes a `down` or
  `up` the middle button's (a mouse's wheel, pressed), and every `move` between them its drag (the
  code city's pan).
- `"as":"user"` on `key`, `mouse`, `drag` and `section`: the event is `Origin::User`, for what a socket
  client is refused (sneak mode, a name being typed, the quit question, opening
  the sidebar overlay).
  Every key and pointer event a client sends is otherwise the client's. Zoom-out
  is the user's alone: a test zooms with `cmd-|` and clicks a tile (`zoom_tiles`) this way.
  Outside a test run a client that passed for the user could quit over running programs, end the
  mode the user is typing in, or write their settings. A test run hosts no window and is the test's own
  instance, on its own socket.
- `repo_add` (`"path"`): the folder the user's picker would give the Repos section's +, as the
  user's own act. Outside a test run only the user adds a directory to their settings, and a
  test run that names no `OTTOSPACE_HOME` writes none.
- `capture_start`: the user's capture key, pressed by the test (`"pane"` optional). Outside a
  test run only the user starts a capture; the core also refuses a `CaptureStart` of any other
  origin, so a client's key, click or sneak label starts none in a test run either.
- `bug_start`: the user's bug key, pressed by the test, while `developer.ottospace_repo` is a
  checkout. Outside a test run only the user starts a bug report (it pictures the window); the
  core refuses a `BugStart` of any other origin. The state's `bug.controls` (where the overlay's
  controls are drawn, by id, while a report is open) is null outside a test run.
- `ask_bar` (`"text"`, `"confirm"`): Ask as the user's: `text` opens its panel and asks
  it, `confirm` is ↵ on the dispatcher's proposal (a test run's dispatcher is `OTTOSPACE_SAY`'s
  stand-in, its kept router `OTTOSPACE_SAY_WARM`'s). The state's `ask_bar` (`said`, `waiting`, `proposal`, `step`: the card's
  `name`, `listening`, `asking` with its `secs`, `proposal`, `outcome` with `here`, a local match's; `keys`: the Esc and ↵ its
  panel takes now, and `send`, ⌘↵ from another app, armed 500 ms after a proposal shows, as ↵ on an answer; `life`: the seconds it still shows, `left` of `of`, `paused` under the pointer, `keeps`: then moved to Needs you; null: until closed) and `ask_rects` (`panel`: where its card is drawn, `close` its ×; `slip`: the web
  build's page drawing it, `shown`, the `step` painted, and its `box`, lines and controls by name,
  never words; a test run draws it in the window, never a float panel) are null outside a test run. Outside a test run only the user asks.
- `city_spin`: the Developer command "Spin the City and Time Its Frames", as the user's: the city
  on show turns once round (`CameraStep::Spin`, a step a frame), its camera then back; the numbers
  in the state's `city.spin` (`scripts/bench`'s spin). Outside a test run only the user moves the
  city's camera; the core refuses a `CityCamera` of any other origin.
- `auth_answer` (`"ok"`): macOS's answer to the Curtain's ask for Touch ID or the password,
  as the system's: yes lifts it. A test run never asks macOS: the state's
  `counts.auth_asks` counts the asks. Outside a test run only macOS answers. The user draws it
  with the palette's Draw the Curtain (`"as":"user"` keys). It opens no window of its own over
  the screens: the state's `curtain_covers` (null outside a test run) lists the ones it would,
  one per display in screen order (`frame`, `prompt`, `blur`; `displays_set` changes them).
  `OTTOSPACE_REDUCE_TRANSPARENCY` (read only under `OTTOSPACE_E2E`) stands for the system's
  Reduce Transparency: no blur, opaque. A test run sets no presentation options: the state's
  `curtain_guard` (null outside a test run and while it is down) says what it would, `options`
  (`NSApplicationPresentationOptions` bits), the covers' `level` and `all_spaces` (the main window
  joins every Space) (under modals once macOS's
  sheet, never found in a test run, is a second late).
- `side_rail` (`"at"` with `"now"`, or `"drop"`): the pointer at a global point at `now` ms, or the side
  rail dropped at one, over `displays_set`'s displays (`side_rail` flag). A test run opens no
  panel: its window draws the rail at its side (controls `side-rail:comment`, `side-rail:new-task`,
  `side-rail:pin`), and `counts.main_moves` counts the times a drop would have moved ottospace's
  window, `counts.surges` the saved layouts whose windows lit up. `counts.main_fronts` the times the rail would have brought it to the front. The state's `side_rail` (`display`, `alone`: with one display, `side`, `out`, `pinned`, `boxed`: the new-task box is on its display, `grid`: its grid of every app is open, `menu`: a pinned app's menu is, `code`: its code backdrop is, `code_front`: over the apps there, `stage`: the pane moved there, `frame`) is null outside a
  test run and with no rail. Outside a test run only the user's own hand calls or moves it.
- The state's `code_button`: the top row's Code button (`on`, `here`: the code view is in the panes' place,
  `added`: the change's lines). Null outside a test run and with no button.
- `app_activated`: another app came to the front, as the shell would see it: under the Curtain
  ottospace is brought back, but not while macOS asks; a test run brings nothing forward, the
  state's `counts.curtain_fronts` counts it. Outside a test run only macOS says which app is in front.
- `typing_time` (`"full"`, `"busy"`, both optional): the Developer command "Time Typing in This
  Terminal", as the user's: made-up keys into a throwaway `cat` in a new pane (`full`: the made-up
  full-screen `ottospace typing-echo`; `busy`: a pane printing without end beside it), each timed
  from its key (written to that terminal as its key handler writes one) to the frame that paints
  its echo, by stage; the panes then closed. The
  numbers in the state's `typing` (`running`, `result`: `keys`, `missed`, and per stage `n`,
  `p50`, `p95`, `p99`, `max` in ms: `key_write`, `write_echo`, `echo_taken`, `taken_painted`,
  `app` (the app's own share), `total`; `hz` the display's refresh). Null outside a test run.
  `scripts/bench`'s typing. Outside a test run only the user's command types into the window.
- `city_under` (`"pane"`, `"opacity"`): that terminal pane's folder's city
  drawn on its live layer under it, the pane's background at `opacity` over it (the
  `city-under` shot: text over the city); `"pane": null` ends it. Outside a test run the city
  behind panes is not built.
- `comment_fixture` (`"windows"`: each `id`, `frame`, `app`, `title`, `tree`, frontmost first): the
  windows on screen comment mode finds, as if listed and read (a test run reads
  none), and `comment_input` (`"input"`: `{"at": [x, y]}`, `{"key": "up"}`, `{"click": "left"}`,
  `{"press": [x, y]}`, `{"release": [x, y]}`) the user's pointer, keys, clicks and drags over its
  overlay (a test run opens none). Outside a test run only the user points at a window.
- `sneak_app_tree`: a fixture tree as if read from the focused pane's window while sneak mode
  is on (a test run hosts no window), so its elements get labels. The state's `app_presses`
  (null outside a test run) lists each press a label asked for.
- `compose_drop` with `"pane"`: files dropped on that pane as the user's own drop (`Action::PaneDrop`:
  a terminal types the quoted paths; a web pane's page gets them as a drop, `web::Pages::drop_files`; an explorer copies them into its folder). Outside a test run only the user drops files; `type` is a
  client's way to type.
- `window_fixture` (`"pane"`, `"size"`, optional `"title"`, `"subrole"`, `"modal"`): a new window of
  that app pane's app, as if just seen (a test run hosts none), judged, logged and offered as a real
  one (to a slot that selects it first); its id (800001 on) is in `offers`. Put in a pane on it opens a pane with no window.
  `window_fixture_close` (`"window"`): it closed (also an `app_fixture` pane's own, as its app runs on). Outside a test run only ottospace sees an app's windows.
  `window_fixture` also takes `"identifier"` (its `AXIdentifier`).
- `slot_windows` (`"look"`: an app's windows as a slot's look reads them) and `slot_make` (`"pane"`,
  `"slot"`: the slot dialog's Keep, as the user's act), for slots in a test run, which
  hosts no window. A slot's Bring it here then fills with a pane of no window.
- `record_start` (`"dir"`) and `record_stop`: ScreenCaptureKit films ottospace's own window
  into `dir`, a raw BGRA file a change and `frames.jsonl` (`record.rs`), for
  `scripts/shot --record`. Outside a test run no client films the window.
- `audio_probe_start` and `audio_probe_stop`: ScreenCaptureKit hears the app
  `OTTOSPACE_HOST_ONLY` names (the canary), with no recogniser; the stop's reply lists each
  buffer's `pts_ms`, `samples` and `rms`, to see whether silence comes as buffers. Outside a test
  run no client hears an app.
- `pinch` (`"x"`, `"y"`, `"magnification"`, `"as"`): a trackpad pinch as the native hook
  (`ottospace_mac::magnify`) hands it over: the zoomed-out canvas or a code city zooms about it.
  Outside a test run only the user's trackpad pinches; a real pinch needs a trackpad.
- `zoom_press`: the window's green button, pressed as the
  user would (`performZoom:`). The zoom fills the window's display instead
  (`ottospace_mac::window::zoom_asks`); refused if that hook is not in, so it never zooms the
  test's window. Outside a test run only the user's hand fills the display.
- `modifier_flags` (`"changes": [{"at", "cmd", "others", "input_at"}]`): modifier changes as ⌘⌘'s
  listener would hear them in another app (`double_cmd`; a test run listens to no keyboard); a
  double tap says anything (Ask, `SayToggle`), without bringing the window forward. The state's
  `counts.double_cmds` counts them. Outside a test run only the user's own ⌘⌘ opens Ask.
- `ask_front` (`"front"`): ottospace's window in front, or another app, as Ask is told: a proposal
  unanswered meanwhile comes back. A test run's own window counts as in front.
- `option_key` (`"down"`): Right Option alone, down or up, as the user's: dictation's key.
  Outside a test run only the user opens their microphone; a test run never
  opens one (`OTTOSPACE_DICTATE_FIXTURE`).
- `input_method` (`"mark"`, `"selected"`, or `"commit"`): the input method's words in the field or editor with the
  keyboard, as the user's, as macOS hands them to its handler; the reply is the candidate window's
  rect (`candidate`; null in an editor), not the state. The page composer's `drawer.page.foot.marked` counts the
  marked UTF-16 units. Outside a test run only the user's input method types.
- `display_change`: the displays changed, as macOS's reconfiguration callback says (a test
  cannot unplug one). The shell then kicks GPUI to draw again, as after a real change
  (`stall.rs`, `ottospace_mac::window::redraw`); the state's `counts.redraws` counts the kicks.
  Outside a test run only macOS says the displays changed.
- `ui_gallery` (`"on"`, `"page"`): every component of `ui/` in every state over the window
  (`docs/ai/ui.md`), for `scripts/shot ui-gallery`; `"page":"dialogs"` or `"examples"`: the
  dialogs' parts, or a question and a form whole (`ui-dialogs`). Outside a test run no client covers the
  user's workspace.
- `displays_set` (`"displays": [{"uid", "frame": [x, y, w, h], "scale", "visible"}]`, `visible` optional: below a made-up menu bar and Dock, `"main"`: a uid, default
  the first): made-up displays in place of the real ones from then on, sent to the core as the
  display watcher would (`Action::SetDisplays`). Leaving one out unplugs it, putting it back
  plugs it in again (`model/displays.rs`). Outside a test run only ottospace reads the displays.
- `"repeat":true` on `key`: each key as one still held down. A key that types is a real repeat
  to `keyDown:`: `enter`, `tab`, `space`, or a character the layout types with no modifier on
  key codes 0 to 50 (`a`, `7`, `/`; not `A`). A `cmd-` shortcut, by the flag alone, is pressed as
  without `repeat` while `key_repeating()` says held. `escape`, `backspace` and arrows answer
  "no key to hold down".
- `app_fixture` (`"name"`, `"user"`): an app pane with no window (a test run hosts none), as the
  user's pick (`user`) or a client's `open_app`, for agent mode's robot and its grants. A read of it,
  once granted, finds no window. In an app-window run (`OTTOSPACE_HOST_ONLY`, no user to grant a
  level) `ax_tree` reads the canary's pane as before. See `docs/ai/agent-mode.md`.
- `act_fixture` (`"pane"`, `"target"`: `[x, y, w, h]` in the pane, `"text"`: what it set, `"status"`; a task's pass): the
  ghost cursor of an `app_press` (with `text`: `app_set`) on an `app_fixture` pane, which has no window to act on.
  Outside a test run only ottospace shows an agent's act.
- `ax_mode_fixture` (`"pane"`, `"already"`, `"filled"`): an `app_fixture` pane as an Electron app's,
  of a made-up process, for the extended accessibility mode: its mode on already or
  not, its tree filling after a write or not; nothing is written to any app. The state's
  `counts.ax_mode_ons` and `counts.ax_mode_offs` count the writes asked for, and `ax_mode_rects`
  (null outside a test run) where each pane's accessibility icon was drawn. In an app-window run
  `OTTOSPACE_E2E_ELECTRON` makes the canary an Electron app's, and the canary with
  `CANARY_AX_MANUAL` (`on`/`off`) answers `AXManualAccessibility` and counts writes (`manual` in its
  state). See `docs/ai/pick-and-app-profiles.md`.

## State fields

- State field `curtain_drawn`: what the Curtain draws besides the counts and prompt while it is up:
  its first-use `note` (once ever, `curtain_noted` in the settings), the `low_battery` line (on
  battery below 20% its hold is let go) and its words' `drift` from the middle (points; a jump each
  minute, none under `OTTOSPACE_REDUCE_MOTION`), and its `city` (the repository's `name`, `working`, `background`, `queued`,
  `needs_you`, `elsewhere` (what it says of the other agents), the letters of its name `typed` and how `dark` its turn has it; null with none, the face instead), and its `board`, the other displays' list
  (the letters of its command `typed`, whether it is still `typing`, how many rows are `in`, whether its `cursor`
  is lit, and `rows`: `name` (null: in no listed repository), `working`, `background`, `queued`, `needs_you`, `here` for the city's, and `machines`: the letters of theirs `typed`, whether it is still `typing`, how many lines are `in`, and `rows`: `name`, `away` (its state while not up), `cpu`, `memory`, `load` (each dot in a word), `agents` (null with the `workers` flag off); null with none). Null outside a test run and while it is down.
- State field `rail_review`: the change read on the side rail's display, while its code backdrop is over a checkout: `page` (`city`,
  `map`: the city small over the files, `files`: hidden), `tree`, `lines` (rows of the files), `read` (how many files), `uncommitted` (how many files are), `commits` (how many are listed), `history` (with no change, while the branch's history is listed: its `branch` and what it `says` of where it stands; else null), `past` (a commit of it is read), `lights` (the subject of the one whose files the city lights: pointed at, the keyboard's in the history, or picked), `commit` (the picked one's subject; null: the whole change), `commit_prs` (the whole stack's headings over them: `number`, null for those of none, `commits`, `shut`),
  `open` (the diff's file), `fate` (what the page says became of it: deleted, renamed; null: neither), `brief` (the pull request's description is, not a file), `open_uncommitted` (its uncommitted change is open), `diff` (its read, as a viewer's), `keys` (whether it has the keyboard; its view is the highest id in `viewers`), `row` (the row of the files the keyboard is on; null: they have it not), `drawn`, `last` (kept from the last workspace), `kept` (a picked checkout pinned; null:
  none picked), `function` (the one its caret is in: `name`, `missed`, `callers` and `uses` once found, `arcs` as last drawn;
  null: none), `places` (the list of checkouts while shown: `path`, `part`, `lines`, `shown`), `checks` (of the pull request that shows: `passing`, `running`, `failing`; null: none to say), `refreshing` (GitHub is being asked for it again), `unread` (the last ↻ failed), `seen` (each change of the open diff, whether it was on show at rest), `tour` (as a review list's), `stack` (the same). Controls: `side-rail:tour`, `side-rail:pr` (that pull request), `side-rail:refresh` (↻ after it), `side-rail:piece-<n>` and `side-rail:piece-brief` (the progress bar's, by the file's place in the change), `side-rail:stack:pr:<n>` (by place),
  `side-rail:stack:base`, `side-rail:stack:base:<i>` (a row of either menu), `side-rail:stack:others` (the task's other pull requests), `side-rail:stack:fold:<n>:<m>` (a `…`, by its first and last place), `side-rail:stack:fetch` (Fetch stack: a test run's fetches from a folder alone, `url.<folder>.insteadOf`), `side-rail:stack:update` (Update), `side-rail:stack:update:why` (what git said where it failed), `side-rail:places` (the
  name), `side-rail:place-<n>`, `side-rail:keep`, `side-rail:file-<n>` and
  `side-rail:done-<n>` by row, `side-rail:tree`, `list`, `city-hide`, `city-expand`, `city-show`, `diff-done`,
  `function` (the line that names the caret's function, once it is in one), `function-close`, `links-both`, `links-callers`, `links-uses`. Null outside a test run: a path is the user's data.
- State field `window_opacity`: the main window's alpha: just under 1 while what it covers draws on for an agent, else 1.
- State field `curtain_face`: the Curtain's face while it is up or its lift plays: its `phase`
  (`hidden`, `peek`, `prompt` (squinting), `out`, `wink`, `look`: the user's pointer moved, a
  `mouse` `move` with `"as":"user"`), how much of it shows (`alpha`) and of the curtain (`veil`,
  fading in), where it looks (`gaze`, `[x, y]`, -1 left or up to 1 right or down) and how open each
  eye is (`lids`, left and right, 0 to 1). The first peek comes 1.5 s after it is drawn. Null outside a
  test run and once lifted. `counts.curtain_frames` counts the frames its fades, peeks and wink
  asked for (none at rest, none under `OTTOSPACE_REDUCE_MOTION`); `counts.curtain_steps`, its city's
  steps as it turns.
- State field `goto_rows`: go-to's rows (⌘P) while it lists places or files, each place's
  `place` (`workspace`, `checkout`, `task`), `name` (its lit chars: `hits`), `detail` and `why` (`label` and `text`:
  the words it was found by that the row does not show), or each `file` (a path in the
  place's folder) with its `hits` (the chars the query lit), `kind` (its swatch's, `city_kinds`) and
  `heading` (`recent`, `files`: drawn over it with nothing typed); `palette_rows` is null meanwhile, and outside a test run while Color Theme… lists. Null outside a test run: a file's path is in
  no other state.
- State field `clip_lights`: what a copy or paste lights while its notice shows (the pulse is its first
  600 ms): the copied `cells` (row, first column, last column) or the pane's border (`ring`). `counts.clip_frames` counts the frames its pulse asked for. Null outside a test run.
- State field `status_bar.notices`: the bell (`rect`) and how many past notices it lists (`count`), and
  `row_menu` while it lists them (`notices`), never their words. Null outside a test run: they are the user's.
- State field `status_bar.limits`: the usage limits drawn (`text`, `machine`: the worker's name drawn first, `bars`: their bars too, `stale`: dimmed, `rect`).
  Null outside a test run: how much of the user's plan is used is theirs.
- State field `drag_region`: the parts of the title bar AppKit moves the window by (`[x, y, w, h]`), as it last told
  the window server: no `mouse` or `drag` request goes that way. Null outside a test run.
- State field `counts.bar_zooms`: the double-clicks of `mouse` requests on the title bar that would have zoomed (or
  minimised) the window; a test run zooms none.
- State field `overflow`: each scroll area laid out (not a terminal), also one that fits, and which of its edges
  fade (`top`/`bottom`, the tab row's `left`/`right`). Null outside a test run.
- State field `terminals[n].styled`: each span on show drawn with a style (`row`, `text`, `fg` with
  dim already in it, `bg`, `bold`, `italic`, `strike`, `underline` `{curly, color}`). Null outside a test run.
- State field `viewers[n].styled`: each coloured run of a viewer's lines on show (`row`, bytes
  `from` and `to` in it, never its text; `token`: `keyword`, `string`, `function` and the rest).
  Null outside a test run.
- State field `counts.cell_art`: terminal cells drawn as shapes (box drawing, blocks), each frame's
  added up. Null outside a test run, as all of `counts`.
- State field `counts.task_saves`: tasks whose files are behind the state (`task_store.rs`: written on a thread).
  A test waits for it before it reads a task's file (`Otto::tasks_on_disk`).
- State field `clone`: the clone dialog (From GitHub… of the Repos section's +) while open, its `rows`
  (`owner/name`), `selected`, `destination` (in full) and `said`; and the clone on its way (`repo`,
  `dest`, gh's last `line`, `cancelled`). `counts.folder_picks` counts Local folder…'s folder pickers
  (a test run shows none). Null outside a test run: a repository's name is the user's data (the
  dialog's line is a hidden field, `field_hidden`; a clone's toasts name no repository). Tests
  drive the dialog with the user's keys and clicks, `clone_dir` from their own `OTTOSPACE_HOME`,
  `OTTOSPACE_GH` a stand-in that makes a local repository; no request clones.
- State field `profile_rules`: Agent Permissions… (a web pane's ⋯, its profile chip) while open: its
  picks (`agents`, `devtools`, `reach`), never the profile's name. Its controls: `rules:<row>:<option>`,
  `rules:save`, `rules:close`. Null outside a test run.
- State field `cookie_import`: Import Sign-in from Chrome's dialog (a web pane's ⋯)
  while open, in counts: `stage` (`listing`, `picking`, `reading`, `writing`), `sources`,
  `source`, `sites`, `shown` (those its filter shows), `ticked`, `said`. Null outside a test run: a site or a Chrome profile's name is
  the user's data, never in a reply. Its controls (`cookie:source:<n>`, `cookie:site:<n>`,
  `cookie:tick-shown`, `cookie:import`, `cookie:cancel`) are by place, never by name.
- State field `local_access`: web pages asking to load from this Mac or the local network (`asks`: `pane`,
  `site`, `target` `this_mac` or `network`) and the panes whose site has an answer kept (`kept`). Null outside a
  test run: a site is the user's data. Controls: `local-allow:<pane>`, `local-block:<pane>`, `local-later:<pane>` (its ×).
- State field `permission_buttons`: where each button that gives a permission is, by id (those, an app's
  `applet-allow:<pane>`, `applet-block:<pane>`, `applet-later:<pane>`, `applet-switch:<pane>:<n>`, `talk:chat-allow`, `talk:chat-deny`,
  `talk:chat-deny-send`, `language:on`, `copy:<pane>.<ask>`, `copy-always:<pane>.<ask>` and `machines:pair`): none
  has a sneak label. Null outside a test run.
- State field `drawer.page.head.number` (null outside a test run): the number the page's header shows, e.g. `T1`.
- State field `drawer.page.card_drawn`: whether the page painted the shown conversation's waiting card, so a key
  may answer it. Null outside a test run.
- State fields `drawer.native.chats[k].transcript.entries[n].images` and `images_read`: how many
  images a user's message (or an `app_look`'s row) carries, and of them how many are read (drawn as thumbnails,
  `chat-image:<key>:<id>:<n>`); never their names or bytes. Absent outside a test run.
- State field `drawer.native.chats[k].transcript.entries[n].memory`: an `agent_memory` call's row once
  done, `remembered` or `forgot`; never its note, key or section. Absent outside a test run.
- State field `drawer.native.chats[k].transcript.entries[n].proof`: a `task_evidence` call's piece
  (`n`), where it is on the brief (`place`, null before a check) and its item's id (`row`, its
  control `chat-proof:<key>:<row>`); never the agent's words. Absent outside a test run.
- State field `drawer.native.chats[k].transcript.cards[0].proof`: a `task_decision`'s pieces on its
  card, each tile's `n`, its pair's `before`, `old` (verified on older code) and `gone` (its copy
  gone); controls `talk:card-proof:<n>`. Never the agent's words. Absent outside a test run.
- State field `drawer.page.dispatched`: the page's blocks of what sent the task its words, in order: each one's row
  (`id`, `at`: how many rows are over it), `open`, `held`, its steps' states and how many `lines`; never words.
- State fields `drawer.page.card.task` (whose card the page has), `drawer.page.rows.board` (a call's
  board: `open`, its numbered `posts`, a count) and `.asking` (how many of its tabs need you); never a word.
- State field `theme`: the theme in use (`theme` setting), its `name` (a file's as the settings
  write it) and the `background` everything is drawn on. Null outside a test run.
- State field `reviews[n].rows[m].path`: a review list's file row's path from its checkout's top.
  Null outside a test run.
- State field `repos_bar[n].name_cut`: a repository's name as drawn in its heading (`cut_text`), its box
  (`room`) and its shaped width (`drawn`). Null outside a test run.
- State field `compose_rects`: where the open new-task box's controls were drawn, by id
  (`compose-attach`, `compose-sheet`, `compose-edge` its bottom row, `compose-tags` the row of pickers under it, `compose-start`, `picker:#`,
  `picker:>`, `picker:@`, `picker:!`, `picker:?`, `picker:~`, `picker-list` the open picker's list; `picker:%` machine, `&` its "+N", `…` those with no room, `compose-comment` and `attached-off:<n>` (an attachments' list row's ×). Sneak mode over the box
  labels only its own controls (`sneak::in_compose`).
  Null outside a test run and while the box is closed.
- State field `offer_rects`: where an offer chip's words (`words:<pane>`) and their tooltip (`tip`,
  while it shows) were drawn; never the words. Null outside a test run.
- State field `viewers[n].marked_rect` (drawn): where a viewer's first marked line is drawn, while
  its pane shows. Null outside a test run.
- State field `viewers["4294967295"]` (`model::editor::DRAFT`): the editor on a message or the new-task line
  (⌃G), as a viewer's, drawn or not; in `state.viewers`, its `insets` are its wrapped lines' next rows (`id` and
  `after` the line). Absent outside a test run: only `editor` says one is open.
- State field `viewers[n].factory`: a factory's file shown as its city: `flat` (2D), `picked` (a station's card is open), `power` (`Off`, `On`, `Changed`), `told` (its
  agent's instructions unfolded),
  `moved`, and once its picture is made `stations` and `broken` (how many) and `code` (its repository's city stands in it).
  Of its work: `demo` (made-up work plays), `moving` (items on belts), `held` (each station's count), `landed` (packets merged) and `running` (stations a
  routine or an agent works at). Null otherwise.
- State field `viewers[n].numbers`: each of a viewer's lines on show, from 0, and the number drawn beside it. Null outside a test run.
- State fields `viewers[n].caret_rect` and `lines_rect` (drawn): where a viewer's
  caret bar lands (its glide's end, the view at rest) and where its lines are drawn;
  `caret_glow_rect`, the glow at the edge past which the caret was scrolled (null while it shows);
  `drawn_caret_rect`, where the caret is drawn this frame (on its way it rides over the view,
  within the lines), and `trail_rect`, its trail's span (null with none: at rest, under Reduce
  Motion). Without the keyboard only `drawn_caret_rect` is given, and only vim's (its outlined block).
  Null outside a test run.
- State field `viewers[n].program_rects` (Done, Cancel): the foot's buttons over a file a program waits for
  (`terminal_editor`), drawn. Null outside a test run.
- `language` (the state): the language server's `hover` (`{text}`, `{trust: repo}`, `{failed}`, `{naming: {was, wrong}}` while a new name is typed, or a word such as `waiting`), its `rect`, `wrong` (the words of what is wrong there), `problems` (what is
  wrong in the focused viewer, each `[row, from, to, "error"]`), `call`, the call typed (`words`: before its parameter, that, and after; `about`, `rect`), `references`, the palette's list of a word's uses (`rows`, each `[place, text, the name's characters]`), `uses`,
  the word's other uses lit in the viewer with the keyboard (each `[row, from, to]`), `leads`, the word underlined as defined elsewhere (`[row, from, to, how many places]`), `stops`, a snippet's places as `uses`, and `servers`, the repositories whose server runs. Null outside a test run. A test names a made-up server in its
  `settings.json`: `scripts/shots/language-hover/bin/tsc`.
- State fields `viewers[n].plus_rect` (the gutter's + on the caret's
  line) and `conflict_rects` (`mine`, `theirs`, `diff`: the conflict foot's buttons, while it asks)
  (drawn). Null outside a test run.
- State field `viewers[n].threads`: where the controls of the comment thread in focus were drawn in
  the focused viewer (`reply`, `collapse`, `close`, `write_up`; `to`, who one not sent is for; `agent`, `note`, `pr` and, on a
  whole stack, `pr_next` while it is typed in), and each
  folded one's chip by its id (`chips`); never its words. Null outside a test run.
- State field `city`: the code city of the first empty place on show that draws one:
  `on` (`"tab"`, `{"pane": id}`, `"rail"`, the side rail's code backdrop, or `"curtain"`), `pictures` (kept, one per folder, lit files and
  size), `small` (the places too small for a city, drawing their lattice), `places`, `groups`,
  `picture` (its size in pixels), `bounds` and `scale` (where it was painted), `lit` (each lit
  building's rect), `lit_tops` (the middle of each one's top), `labels`, `failed` (why there is
  no picture), `reads`, `renders`, `paints`, `render_us`, `hovered` (the beam of the box under
  the user's pointer: `file`, `lit`, a file's `beam` its foot and dot `[x0, y0, x1, y1]`, a folder's `outline`
  (its top face's four corners), `beacon` its label's rect, `kind` a capped file's kind (`city_kinds`); null with none), `names` (each name drawn: its
  `tier`, `wall`, `folder` or `file`, and its `rect`; never the name; every one is the renderer's, `plinth`: a top folder's on its plinth, others on
  labels over their boxes, its `rect` (a plinth's em box, a label's pill) and `hidden`, a standing box in
  front of what it names: a plinth's name is hidden by a solid one, dimmed by glass; a label is drawn on top, dimmed), `spots` (a point
  over an outer district's own ground, `folder`, and over a building, `file`, for a test's pointer), `lit_beams` (each lit building's beam drawn, as `beam`), `glass` (its buildings see-through:
  `developer.city_opaque` off), `lower` (how far below the picture's middle the fitted city's is,
  a share of its height: `developer.city_frame`), `folder_colors` (how many `city_folder_colors` the
  picture's colours had), `kinds` (how many buildings drawn each kind's roof cap, `code`,
  `test`, `docs`, `config`, `data`; never a path), `changes` (the changes layer: `listed`
  and `lit`, the change's files and the buildings lit, each by `added`, `modified`, `renamed`,
  `removed`; `glows`, closed boxes glowing for a change (`change_dots` off); `dots`, with it on, a dot for each
  changed file too small to see or in a closed folder, at its own place, close ones merged (`kind`,
  `at`, `files`); `pins`, with it on, how many changed files' names stand on beams from their places (no
  other file is named), `read` how many of those the user ticked and `comments` how many comments they say; `spots`, a kind and a point over each lit
  building's top; `cursor`, the review list's cursor's beam; never a path), `first_ms` (the place laid out to its first picture painted),
  `read_us` (the last file list's read), `agents` (each agent's icon drawn: `task` (null: a session no
  task has), `rect`, `cone` (it is over a building or a searched folder, lit in the picture), `rests` (at no file: over the one it was last at, its light low), `over` (its turn is over and it needs nothing: dimmed, no light), `elsewhere` (it works in another worktree of the repository), `trail` (how many faint lines run to files it touched), `fan` `[k, n]`, `hovered`, `pulsing` (a call of it runs), `subagents` (the sub-agents it runs), `station` (its call's station, `shell`; its icon drawn at its corner where it fits), `caption` (where its call's line was drawn; never the words), `followed` (a terminal session's, followed by its file while its city shows, caught up), `effect` (what its running call draws round it: `beam`, a shell line's, falling to its building or the ground; `antenna`, a network or MCP call's, rising over it), `context` (the share of its context window used, two places, its arc drawn round it) and `context_level` (`calm`, `amber`, `red`, as the dial colours it), `mood` (what it does between calls: `thinking`, dots over it; `talking`, its reply streaming, a bubble beside it; `sent`, a message just sent to it, a ring drawing in once), `subs` (each sub-agent's icon drawn, tied to it: `rect`, `cone` (over its call's building; else in a row under its agent), `station`, `tool`, `rows`), `tool` (its call's icon: `read`, `edit`, `search`, `file` (a file call, what it does not known), `shell`, `web`.., null where it does not fit), `rows` (the green and red rows of code on its file's roof, `[added, removed]`, a read's `[0, 0]`; null with none drawn), `needs` (it needs you: its task under Needs you, or a session's card; over the file it was last at, its radar pinging)), `glimmer` (the reads' flashes, searches' sweeps and
  found files' lights playing now: `flash`, `sweep`, `found`, counts), `behind` (drawn behind its
  tab's panes: each pane that lets it show, `pane` and `opacity`; null in front), `prs` (each open pull request's disc drawn over a repository's own city: `rect`, `look`, `ties` (the lines to its files, while pointed at) and `hovered`; never its number, title or files), `layers` (each of `config.ts`'s on in it: `layer`, `built_in`, `reading`, `read`, `failed`, `pins`, `heat` (files with heat; null: it gave pins) and `missing`, how many, and `line`, where its line is), `heat` (the picture drawn is in a layer's heat: of how many files, else null) and `own_pins` (each of their dots: `layer`, `pins`, how many it stands for, `rect`, `tone`, `named`, `hovered`; never a word of them), `roof` (the open roof's `parts`, how many, and
  how much they show at its size, `shown`, 0 to 1; never a name), `goto` (⌘P's
  matches lit: how many boxes, `lit` (a closed folder stands for its files), each lit building's
  beam, `beams`, and the highlighted one's, `selected`; null with none lit), `stop` (the number of the review's tour's stop marked on its building; null with none), `spin` (`running`, and the last
  spin's `result`: `steps`, `done`, `frames`, each frame's time from the one before as `mean`, `p50`,
  `p95`, `p99`, `max`, `over_16`, `over_33` (ms), `repeats` (frames with no new picture since the
  frame before: no new image painted, or no present on the live layer), a
  new picture from made to painted `wait_p50`, `wait_p95`, `wait_max` (0 on the live layer), a step's
  picture from its place asking to it shown (painted, or presented) `shown_p50`, `shown_p95`,
  `shown_p99`, each picture's render `render_p50`, `render_p95`, `live`, the pictures made for its place `made`, its place's paints `paints`, the new
  pictures seen there (painted, or presented) `new`, `boxes`). `counts.city_reads`: the reads, a city on show or not;
  `counts.city_beam_frames`: the frames the hovered beam's fade asked for (none under Reduce Motion);
  `counts.city_fade_frames`: the frames a place's first picture's fade-in (its grid's, else its city's) asked for, and
  `counts.city_rise_frames` those its rise painted (none at rest, none under Reduce Motion), `counts.city_rises` the rises started
  (one a folder a place shows);
  `counts.city_glides`: the glides of a new task's city pane in from where its city stood across
  the workspace (`Effect::CityGlide`; none under Reduce Motion), their frames in `city_frames`;
  `counts.city_agent_frames`: the frames an icon gliding to another file asked for (none at rest
  or under Reduce Motion); `counts.city_motions`: the marks Core Animation moves over the cities on show (a busy
  agent's ring, a call's beam or waves, a mood, a radar, a read's rows: no frame of the app's; none at rest, none under
  Reduce Motion); `counts.city_glimmer_frames` those the reads' and
  searches' effects asked for (none once they end, none under Reduce Motion). `view` (its camera: `yaw`, `pitch`, `zoom`, `pan`), `grabbed` (a drag of a
  city's camera is in flight); `counts.city_frames`: frames a camera's reset or glide asked for while easing
  back (none at rest, none under Reduce Motion). Never a path or a name; a task's title is drawn, never in the state.
  `ranges` (the commits round it: the front row's `bars`, their `commits`, how many of those touched the change on show, `related`, where to point for one of them, `bar`, and the
  bar under the user's pointer, `hovered`, `lines` (the front row's) or `commits` (the back's) and its number; null with none read, or off).
  Null outside a test run and while none is on show. `OTTOSPACE_CITY_NO_GPU` (read only under
  `OTTOSPACE_E2E`) stands for a machine with no GPU: every picture fails, the lattice stays. A
  number above 1 fails only the first that many opens (`=2`), logged as `city_gpu_failed` (a streak's 1st, 2nd, 4th..);
  a `display_change` opens it again at the next picture, not after its backoff.
- State field `city_card`: a waiting agent's card open in a code city (`chat_page::city_card`): its `task`, `keys`
  (it has the keyboard), `kind` (`permission`, `question`), `note` (how many characters of a Deny's words, null while
  none are written), and, once its page painted that request, its `rect` and its `controls`' rects by name
  (`chat-allow`, `chat-deny-note`, `chat-ask:0:1`); never a word of it. Null outside a test run and while none is open.
  `counts.city_glows`: the buildings lit for the user's answer (`Effect::CityGlow`; none under Reduce Motion).
- State fields `keys_known` (the ids of the key bindings the user knows) and `key_reference`
  (while ⌘/ shows: its groups' row ids, the known ids, whether Known is open, its header's
  rect). Null outside a test run: what the user's keys are used for is never on the socket.

## Measuring

- `scripts/typing-latency --loaded --no-record` measures New Task script delivery, DOM updates,
  animation callback and Chromium paint.
- `scripts/chat-latency --bin <web bundle>` times the conversation page
  (clicks, keys, first show, reopen, frames at rest): `OTTOSPACE_CHAT_TRACE=<file>` (read outside a test run too) makes the app and
  the page append each stage there, and `OTTOSPACE_INJECT_NO_DRAW` draws no frame around a `mouse`
  request's events, as real input. See `docs/ai/web-conversation.md`.
