# Removing the app pane

A plan. 2026-12-21.

The owner: remove the "app pane" (another app's real window, parked off screen and mirrored into a
pane by ScreenCaptureKit), to free the name "Apps" and simplify. "There's a different effort to look
at just helping to position windows / handling layout, but we can remove the screen mirror piece."
That other effort is [desktop-tools.md](desktop-tools.md): agents reach windows without hosting
them. This note brings its stage 5 ("placement and parking go") forward, before its stages 2 to 4.

## What goes

Core (`ottospace-core`):

- `Kind::App`, `Kind::Slot`; `Pane.fit`, `Pane.owned`; `Mode::App`, `Model.live`, `back_to`;
  `Confirm.edited`; `PickItem::{App, NewWindow, Window, Closed}`, `Picker.{installed, app}`,
  `NewWindowWait`, `PickWindow`.
- Files: `hosted.rs`, `slot.rs`, `model/slots.rs`, `model/offers.rs`, `new_window.rs`,
  `app_wheel.rs`, `same_title.rs`; `model/pick.rs`'s window step; `sneak_apps.rs` but what the kept
  `ottospace-mac/src/ax_press.rs` and `agent_mode` use (`check`, `Press`, `MOVED`, `focuses`,
  `AppRead`, `without_text`), moved beside them; `rules.rs` but what comment mode and
  `ax::Window::find` read (`Rule`, `Facts`, `Action`, `first`, `built_in`, `ignores`, `judged`,
  `glob`); `restore.rs`'s `hosted.json` record (`reachable`, `centred` stay); the inspector
  (`Kind::Inspector`, `inspect.rs`, `model/inspector_pane.rs`), judgment call 2.
- Actions: `Adopt`, `PaneWants`, `Fit`, `Enter`, `PickerWindows`,
  `NewWindowFailed`, `NewWindowCame`, `WindowEdited`, `SneakApp`, `AppWheel`, `Titles`, `Unfilled`,
  `UnfilledOpen`, `MarkBind`, `BugApps`, `AxFacts`, `AxModeOff`, the `Inspector*` and
  `ToggleAxOverlay`, the `Slot*`, `WindowGone`,
  `WindowOffered`, `OfferAccept`, `OfferList`, `OfferDismiss`, `OfferGone`. Their `MAKERS`, gen
  helpers (`app_pane`, `slot_pane`, `offered`, ...), `check_slots`, `check_offers`, and their
  seeded regressions.
- Effects: `Live`, `Parked`, `PickWindows`, `NewWindow`, `CloseWindow`, `HostPicked`, `HostSlot`,
  `HostOffer`, `Placed`, `WatchSlots`, `GiveBack`, `SlotSwapped`, `LaunchApp`, `PressApp`,
  `HostWindow`.
- Model fields: `new_window`, `edited`, `slots`, `slot_*`, `not_placed`, `offers`,
  `offer_panes`, `offer_list`, `window_rules`, `ax_mode.facts`, `ax_mode.sneak`.
- Settings: `wheel_to_apps`, `restore_apps`; `windows` keeps only its `ignore` rules (comment
  mode's). Retired keys go in `ORPHANED`, dropped silently from an old file. `capture.ax` stays:
  it is comment mode's switch (`comment.rs:111`).

Shell (`ottospace`):

- The mirror: `main.rs`'s `Frame`, `Shows`, `Held`, `Latest`, `Output`, `stream_config`, `Hosted`
  and its `impl` (the SCK stream, parking, placing, pausing); `render_pane`'s hosted arm; the
  hosted frames in `zoom.rs` and `collect.rs`; the parking half of `sync_layout`; the click replay
  in `click_pane`; `attach`, `open_app`, `host_in_new_pane`, `launch`, `host_launched`,
  `follow_front_app`, `drop_closed`, `adopt_new_windows`, and their tick hooks.
- Files: `give_back.rs` (the record, the guardian, `ottospace rescue`, Bring All Windows Back),
  `slot_panes.rs`, `slot_icon.rs`, `pop_ups.rs`, `pick.rs`, `app_wheel.rs`, `sneak_apps.rs`;
  `marks.rs`'s app marks; `inspector.rs`, and `ax_debug.rs`'s `Hosted`, `read_hosted` and
  `Overlay` (its `read_window`, `read_with` stay for comment mode and capture). `apps.rs`'s
  picker half: its installed-apps scan stays (below), and `NOT_WRITTEN`, `save_list` (repositories'
  saves) move to `main.rs`. `give_back.rs`'s `locked` and `me` move beside `ax_mode.rs`, which
  keeps its record.
- Keys and menus: ⌘⌃0 Fit, ⌘⌃A overlay, the Developer menu's inspector items, Bring All Windows
  Back; ⌘E keeps terminals, the city, web pages, files and the explorer, its apps step goes.
- Requests: `fit`, `open_app`, `enter`, `leave`, `app_press`, `app_set`, `ax_overlay`,
  `sneak_app_tree`, `app_fixture`, `ax_mode_fixture`, `window_fixture`, `window_fixture_close`,
  `slot_windows`, `slot_make`, `inspector_fixture`. State: `parking`, `hosted`, `crop`, `apps`,
  `ax_overlay`, `inspector`, `offers`, `offer_list`, `offer_rects`, `slots`, `slot_dialog`, `live`,
  `back_to`, `new_window`, `edited`, `app_presses`, `ax_mode_rects`, `sneak.app`, and the counts
  `live`, `window_picks`, `new_windows_*`, `frame_reads`. The event log's `hosted` and `live`.
- MCP: `app_press`, `app_set`. `app_read`, `app_look` stay for web panes (their wording changes),
  and `ax_tree`, `app_read`'s older name, which serves web panes too (`agent_mode.rs:415`).
- SDK, guide, `docs/reference.md` (App panes, Slots, How app windows are hosted, the inspector),
  `cheat-sheet.md`, README, `site/` (the hosting section), `docs/development.md`, `CLAUDE.md`
  (the app-window loop, the fixtures above).
- Tests: `e2e_apps.rs` but its transcript and fill-display tests; about 30 `e2e.rs` tests touch an
  app pane, about two thirds go, the rest drop an incidental `app_fixture`. Shots: `slots*`, `pop-up-offer*`, `ax-mode`,
  `agent-mode*`, `app-header-narrow`, `pick-windows`, `pick-same-title`, `pane-tabs-inspector`,
  `transcript-app-dot`, `transcribe-offer`; `status-meeting-now` and `top-row-marks` reworked.
- CI: `app-windows.yml`, `pr-e2e-apps`, the e2e-apps job of `reliability.yml` and step of
  `macos.yml`, the `e2e-apps` alias, once the kept tests have moved (below).

Rough size: 25,000 lines, half of them tests.

## What stays, and why

- **Window positioning** (the other effort): `ottospace-mac`'s `ax.rs`, `on_screen.rs` (`place`),
  `display.rs` (not its `parking_scale`, `parking_spot`), `recovery.rs`'s `screens`, `to_frame`,
  `to_rect`, `window_exists`, `put_back`, `stranded`; `input::click`; `wheel.rs`. The core's
  `model/desktop.rs` (`holds` becomes always false), `model/displays.rs`, `restore::{reachable,
  centred}`. The shell's `desktop.rs`. `DesktopWindows`, `DesktopGrant`, `WindowPlace`,
  `WindowTile`, `AppOpen`, `LayoutUndo`, `MoveWindows`, `OpenApp`.
- **AX building blocks** for desktop tools' stages 2 and 3: `ax_tree.rs`, `ax_press.rs`,
  `ax_mode.rs` (mac); the core's `ax_mode` checks (comment mode uses them). A primitive left
  unused by the cut keeps a one-line `#[allow(dead_code)]` naming desktop tools.
- **Transcripts**: `listen::Source::App { pid }` (the picker's sound apps) needs no pane. An app
  pane's Transcribe offer and ⌘⌃T on one go. `Source::Pane` stays: in a test run a terminal pane is
  a source (`transcribe.rs:19`), and about 17 `e2e.rs` transcript tests and `model/chat.rs` start
  so. `e2e_apps.rs`'s transcript and `audio_probe` tests stay, started through the picker;
  `OTTOSPACE_HOST_ONLY` becomes `OTTOSPACE_HEAR_ONLY`, and the canary keeps its audio.
- **Installed apps** (`SetInstalled`, `Model.installed`, `apps.rs`'s scan): the new task box's `@`
  references (`named_refs`) and Ask's Open (`ask_bar.rs:976`) read them. Only the picker's
  `PickItem::Closed`, `Picker.installed` go.
- **`Action::Leave`**: it also takes the keyboard from the conversation (`talk.keys`, the side
  question's field, `btw.rs:155`). It stays, its live-app half gone; its request `leave` goes.
- **Comment mode** (on-screen windows, `on_screen`, `capture::window_rgba`): unchanged.
- **Capture** of terminals, and comment mode's `capture::Source::App` (an on-screen window,
  `comment.rs:299`). Only `capture_model.rs`'s path from a `Kind::App` pane goes.
- **Agent mode** for web panes: the robot, `AppUsed`, `app_read`, `app_look`. Its app and slot
  branches and `RecordKind::App` go.
- **Marks, layouts, workbooks**: terminal, file and explorer marks stay. A saved app pane must be
  read and dropped, never an error. Layouts already map an unknown kind (`layout_file.rs:312`);
  `marks.json` parses whole (`marks.rs:616`), so `RecordKind::App` becomes a legacy variant read
  and dropped (a mark alone, and a pane in a tab's mark), with a test of a mixed file.
- `ScreenCaptureKit` stays (audio, `window_rgba`, `record.rs`, `pane_record.rs`).

## Judgment calls for the owner

1. **Agents lose app reads and presses until desktop tools' stages 2 and 3.** Today a task reads
   and presses a hosted Slack through `app_read`, `app_look`, `app_press`, `app_set`. The owner
   said he loves this ("tasks can interact with them via the accessibility tree"). Options: (a)
   cut now, accept the gap; (b) ship stages 2 and 3 (`window_read`, `window_press` on any granted
   window) before the cut; (c) repoint `app_*` at a desktop window id as part of the cut.
   Recommendation: (a), the owner asked for the cut first, and the AX primitives stay for (b).
   This also skips desktop tools' stage 4 gate: whether ScreenCaptureKit pictures a covered,
   unhosted window (`app_look` on a parked one today) is still untested.
2. **The accessibility inspector and overlay** (⌘⌃A, Developer menu) read only hosted panes.
   Recommendation: cut; rebuild on desktop windows if wanted.
3. **Sneak labels in apps** (`docs/ai/sneak-apps.md`) need the window under the pane. Cut;
   desktop tools' `window_point` is its successor.
4. **`ottospace rescue` and the guardian.** desktop-tools.md planned to keep them (a window
   stranded by anything; the guardian also turns off an Electron app's accessibility mode after a
   crash, `ax_mode::reset_left`). Without parking nothing strands windows, but comment mode still
   turns that mode on. Recommendation: cut `rescue`, Bring All Windows Back, the hosted record and
   the guardian; a crash's leftover mode is reset at the next start (`reset_left`).
5. **`new_window.rs`'s recipes** (desktop-tools.md: "serve `app_open`"). `AppOpen` is unwired
   today. Recommendation: cut; `app_open` launches through Launch Services.
6. **Screen Recording permission** is then needed only for transcripts of apps, comment mode's
   picture and recordings. The permission docs change to say so.

## The stack

Each pull request builds, passes `cargo test`, clippy `-D unused`, and the smoke set alone. A test
goes or moves in the pull request that removes what it drives, never later: `cargo e2e-apps` on
`main` stays green at every step.

1. `docs(apps): plan the app pane's removal`: this note.
2. `test(apps): transcripts and fill display without an app pane`: `e2e_apps.rs`'s transcript
   tests start through the picker's sound apps; the fill-display test keeps only its own window's
   bounds; `OTTOSPACE_HEAR_ONLY`. Nothing removed yet.
3. `refactor(apps)!: no slots or offers`: `Kind::Slot`, slots (with their picker mapping,
   `Pick::of`), offers, the slot ⋯ menu; their requests, shots and tests. `rules.rs` keeps what
   hosting still uses (`manages`, `decide`, `float_to`, `refused_width`, `unpickable`).
4. `refactor(apps)!: no way in to an app pane`: ⌘E's apps step (`PickItem::{App, NewWindow,
   Window, Closed}`, `PickerWindows`, `NewWindow*`, `LaunchApp`, `pick.rs`), `open_app`, ⌘⌃0, the
   inspector and overlay, Bring All Windows Back; their requests, SDK methods, guide, docs, tests.
5. `refactor(apps)!: no app pane`: `Kind::App`, `Mode::App`, live, fit, the mirror and parking,
   `give_back.rs` (its `locked`, `me` moved), the rest of `rules.rs`, `hosted.rs` with the mac
   crate's `parking_corner(s)`, `parking_scale`, `parking_spot`, `Screens.spots`,
   `capture::Target`; marks' and layouts' app records read as legacy; sneak in apps, `app_press`,
   `app_set`, `AxFacts`; agent mode on web panes only; `e2e_apps.rs`'s hosting tests, the canary's
   window commands.
6. `ci(apps): the canary's loop is transcripts only`: `cargo e2e-apps`, `app-windows.yml`,
   `pr-e2e-apps` and the jobs renamed for what is left (or folded into `cargo e2e` if it needs no
   permission the e2e runner lacks); docs' last mentions.
