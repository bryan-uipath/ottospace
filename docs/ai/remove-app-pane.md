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
  `app_wheel.rs`, `sneak_apps.rs`, `same_title.rs`; `model/pick.rs`'s window step; `rules.rs` but
  what comment mode reads (`ignores`, `Selector`); `restore.rs`'s `hosted.json` record (`reachable`,
  `centred` stay).
- Actions: `Adopt`, `PaneWants`, `Fit`, `Enter`, `Leave`, `SetInstalled`, `PickerWindows`,
  `NewWindowFailed`, `NewWindowCame`, `WindowEdited`, `SneakApp`, `AppWheel`, `Titles`, `Unfilled`,
  `UnfilledOpen`, `MarkBind`, `BugApps`, `AxFacts`, `AxModeOff`, the 19 `Slot*`, `WindowGone`,
  `WindowOffered`, `OfferAccept`, `OfferList`, `OfferDismiss`, `OfferGone`. Their `MAKERS`, gen
  helpers (`app_pane`, `slot_pane`, `offered`, ...), `check_slots`, `check_offers`, and their
  seeded regressions.
- Effects: `Live`, `Parked`, `PickWindows`, `NewWindow`, `CloseWindow`, `HostPicked`, `HostSlot`,
  `HostOffer`, `Placed`, `WatchSlots`, `GiveBack`, `SlotSwapped`, `LaunchApp`, `PressApp`,
  `HostWindow`.
- Model fields: `new_window`, `edited`, `installed`, `slots`, `slot_*`, `not_placed`, `offers`,
  `offer_panes`, `offer_list`, `window_rules`, `ax_mode.facts`, `ax_mode.sneak`.
- Settings: `windows`, `wheel_to_apps`, `restore_apps`, `capture.ax`, and `agent_mode` if the
  robot goes (see judgment calls): moved to `ORPHANED`, so an old file only warns.

Shell (`ottospace`):

- The mirror: `main.rs`'s `Frame`, `Shows`, `Held`, `Latest`, `Output`, `stream_config`, `Hosted`
  and its `impl` (the SCK stream, parking, placing, pausing); `render_pane`'s hosted arm; the
  hosted frames in `zoom.rs` and `collect.rs`; the parking half of `sync_layout`; the click replay
  in `click_pane`; `attach`, `open_app`, `host_in_new_pane`, `launch`, `host_launched`,
  `follow_front_app`, `drop_closed`, `adopt_new_windows`, and their tick hooks.
- Files: `give_back.rs` (the record, the guardian, `ottospace rescue`, Bring All Windows Back),
  `slot_panes.rs`, `slot_icon.rs`, `pop_ups.rs`, `pick.rs`, `apps.rs`, `app_wheel.rs`,
  `sneak_apps.rs`; `marks.rs`'s app marks; `inspector.rs` and the overlay (judgment call).
- Keys and menus: ⌘⌃0 Fit, ⌘⌃A overlay, the Developer menu's inspector items, Bring All Windows
  Back; ⌘E keeps terminals, the city, web pages, files and the explorer, its apps step goes.
- Requests: `fit`, `open_app`, `enter`, `leave`, `app_press`, `app_set`, `ax_tree`, `ax_overlay`,
  `sneak_app_tree`, `app_fixture`, `ax_mode_fixture`, `window_fixture`, `window_fixture_close`,
  `slot_windows`, `slot_make`, `inspector_fixture`. State: `parking`, `hosted`, `crop`, `apps`,
  `ax_overlay`, `inspector`, `offers`, `offer_list`, `offer_rects`, `slots`, `slot_dialog`, `live`,
  `back_to`, `new_window`, `edited`, `app_presses`, `ax_mode_rects`, `sneak.app`, and the counts
  `live`, `window_picks`, `new_windows_*`, `frame_reads`. The event log's `hosted` and `live`.
- MCP: `app_press`, `app_set`. `app_read`, `app_look` stay for web panes (their wording changes).
- SDK, guide, `docs/reference.md` (App panes, Slots, How app windows are hosted, the inspector),
  `cheat-sheet.md`, README, `site/` (the hosting section), `docs/development.md`, `CLAUDE.md`
  (the app-window loop, the fixtures above).
- Tests: `e2e_apps.rs` but its transcript and fill-display tests; 31 `e2e.rs` tests touch an app
  pane: 19 go, 10 drop the incidental `app_fixture`. Shots: `slots*`, `pop-up-offer*`, `ax-mode`,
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
- **Transcripts**: `listen::Source::App { pid }` (the picker's sound apps) needs no pane. Only
  `Source::Pane` and an app pane's Transcribe offer go. `e2e_apps.rs`'s transcript and
  `audio_probe` tests stay, started through the picker; `OTTOSPACE_HOST_ONLY` becomes
  `OTTOSPACE_HEAR_ONLY`, and the canary keeps its audio.
- **Comment mode** (on-screen windows, `on_screen`, `capture::window_rgba`): unchanged.
- **Capture** of terminals and web panes; its `Source::App` goes.
- **Agent mode** for web panes: the robot, `AppUsed`, `app_read`, `app_look`. Its app and slot
  branches and `RecordKind::App` go.
- **Marks, layouts, workbooks**: terminal, file and explorer marks stay. A saved app pane is read
  and dropped (unknown `type`), never an error.
- `ScreenCaptureKit` stays (audio, `window_rgba`, `record.rs`, `pane_record.rs`).

## Judgment calls for the owner

1. **Agents lose app reads and presses until desktop tools' stages 2 and 3.** Today a task reads
   and presses a hosted Slack through `app_read`, `app_look`, `app_press`, `app_set`. The owner
   said he loves this ("tasks can interact with them via the accessibility tree"). Options: (a)
   cut now, accept the gap; (b) ship stages 2 and 3 (`window_read`, `window_press` on any granted
   window) before the cut; (c) repoint `app_*` at a desktop window id as part of the cut.
   Recommendation: (a), the owner asked for the cut first, and the AX primitives stay for (b).
2. **The accessibility inspector and overlay** (⌘⌃A, Developer menu) read only hosted panes.
   Recommendation: cut; rebuild on desktop windows if wanted.
3. **Sneak labels in apps** (`docs/ai/sneak-apps.md`) need the window under the pane. Cut;
   desktop tools' `window_point` is its successor.
4. **`ottospace rescue` and the guardian.** desktop-tools.md planned to keep them (a window
   stranded by anything; the guardian also turns off an Electron app's accessibility mode after a
   crash, `ax_mode::reset_left`). Without parking nothing strands windows, but comment mode still
   turns that mode on. Recommendation: cut `rescue`, Bring All Windows Back and the hosted record;
   keep the guardian for the mode alone (its `ax_mode.json` record), or cut it too and reset a
   crash's leftovers at the next start only.
5. **`new_window.rs`'s recipes** (desktop-tools.md: "serve `app_open`"). `AppOpen` is unwired
   today. Recommendation: cut; `app_open` launches through Launch Services.
6. **Screen Recording permission** is then needed only for transcripts of apps, comment mode's
   picture and recordings. The permission docs change to say so.

## The stack

Each pull request builds, passes `cargo test`, clippy `-D unused`, and the smoke set alone.

1. `docs(apps): plan the app pane's removal`: this note.
2. `refactor(apps)!: no way in to an app pane`: ⌘E's apps step, `open_app`, ⌘⌃0, the
   inspector and overlay, Bring All Windows Back; their requests, SDK methods, guide, docs. The
   core's picker items and actions go with them (`PickerWindows`, `NewWindow*`, `LaunchApp`).
3. `refactor(apps)!: no slots or offers`: `Kind::Slot`, slots, offers, `rules.rs`'s rest, their
   shell, requests, shots, tests.
4. `refactor(apps)!: no app pane`: `Kind::App`, `Mode::App`, live, fit, the mirror and parking,
   `give_back.rs`, marks' and layouts' app records, sneak in apps, `app_press`, `app_set`,
   `AxFacts`; agent mode on web panes only.
5. `test(apps): transcripts without an app pane`: `e2e_apps.rs` down to its transcript and
   fill-display tests, `OTTOSPACE_HEAR_ONLY`, the canary's window commands gone.
6. `ci(apps): no app-window loop`: `app-windows.yml`, `pr-e2e-apps`, the jobs and alias, if 5 left
   none; else they run the kept tests under a new name.
7. `refactor(mac): drop parking`: `parking_scale`, `parking_spot`, `capture::Target`, and other
   leftovers clippy finds; the positioning primitives above stay.
