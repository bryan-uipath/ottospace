# Curtain: a pseudo-lock screen

The owner's ask (task 365): a "pseudo-lock" screen. The Mac stays unlocked and awake, a dim overlay
covers it, and a suspicious face darts its eyes around. Maybe a PIN to unlock.

Three independent proposals: Opus, Fable 5.2, Codex gpt-6.3-astra. All three were read-only and
started from the same brief. None of this is built.

Where the sections below disagree, **Decided** (at the end) wins, then **Slices** and
**Recommendation**; the proposals' sections are the record of what each one said.

## Where all three agree

- **Name it honestly.** It is a privacy curtain, not a lock. Opus and Fable call it *Curtain*;
  Astra calls it *Watch Mode*. It shows a line such as `this Mac is not locked · ⌃⌘Q locks it`.
  It never shows a padlock.
- **Cover the screens with one borderless window per display.** Covering only ottospace's own
  window is not enough, because hosted app windows draw above GPUI. The windows join every Space
  and are laid out again when the displays change.
- **Never `DisableForceQuit`.** Force Quit is the way out if ottospace hangs.
- **Keep the display awake.** Use `PreventUserIdleDisplaySleep`, which also stops idle system
  sleep. Main has since shipped Stay awake (`ottospace-core/src/awake.rs`): its `Hold` is
  already a level, `None | System | Unlocked`. The curtain asks for `Unlocked` while up, and the
  strongest request wins.
- **Draw the face in pure core math.** The core computes it like `seal::frame`, the shell draws
  it with GPUI paths, and it asks for no frames at rest. Motion is capped at 30 fps. Under Reduce
  Motion the face is still.
- **The face is eyes and brows only.** It is about 220 pt wide and sits slightly above center.
  Idle, it darts and blinks. It follows the pointer and squints at a key. On a wrong try it
  shakes or gives an unimpressed blink.
- **Only the user starts it or lifts it.** The socket and remote devices are refused. The state
  carries `curtain: { on, since }` so clients can see it.
- **Agents keep running underneath.** If agent counts show, they are counts only
  (`3 working · 1 needs you`), never a title.
- **A test run never covers the real screens.** It draws the curtain inside the test window,
  with stand-ins for authentication and the power assertion.
- **The bare PIN is not the safety.** Force Quit gets past the curtain anyway, so Touch ID or the
  Mac password (`LAContext`) is always offered and is the forgot-PIN way out.

## Where they differ

| Question | Opus | Fable 5.2 | Astra 6.3 |
|---|---|---|---|
| Window level | Screen saver (the system's own dialogs, including Force Quit, still show) | Shielding (`CGShieldingWindowLevel`) | Screen saver |
| Turn off ⌘Tab and Exposé | Yes | Yes, and re-activate once if ottospace loses focus | No: put the windows behind the new app instead |
| Dimming | Blur plus 75% black, so nothing is readable | 90% black | Opaque near-black |
| Default unlock | Touch ID or password | Return or Esc; with a PIN set, the PIN | Esc; Touch ID optional |
| PIN | Optional, 4–8 digits, in slice 4 | Optional, 4–8 digits, in slice 3 | Deferred; if added, 6 or more digits and Argon2id |
| Agent counts | On by default | On by default | Opt in |
| Start | Palette, menu, ⌃⌥⌘L; idle start optional | Palette, menu, status bar, ⌃⌥⌘L; idle start off in v1 | ⌃⌘⇧K, menu, palette; manual only |
| Burn-in | Solid black after 30 min; the face drifts | The face drifts every minute; dozes after 10 min | Dims after 1 min; the face moves |

## Recommendation (merged)

- **Window level: screen saver.** Shielding hides the Force Quit dialog, which is the way out.
- **Presentation options `DisableProcessSwitching | HideDock`** while ottospace is frontmost:
  AppKit refuses `DisableProcessSwitching` without `HideDock` or `AutoHideDock`. It turns off ⌘Tab;
  whether it also stops Mission Control and Exposé is checked in slice 2, not assumed. Without it,
  ⌘Tab sends keys to a hidden app. Keep Force Quit.
- **Unlock: never by a bare key.** Any key or click shows the prompt; only Touch ID or the Mac
  password (`LAContext`, `deviceOwnerAuthentication`) lifts it. An optional PIN (slice 4) is a
  faster way in, with backoff; after too many wrong tries only Touch ID or the password works.
  Force Quit stays the one way past it, and the curtain is drawn again if ottospace relaunches
  while it was up.
- **Origins.** Only the user's key, click or menu item draws it or opens the prompt (`Origin::User`;
  the socket and remote devices get a refusal, as `awake::USERS_ALONE`). The lift is the shell's
  authentication result (`Origin::System`), taken only while a prompt the user opened waits for it.
  Restoring it at relaunch is its own transition, from a saved user start, not a new start.
- **Lifting never waits for its animation.** The model lifts and input reaches the workspace at
  once; the wink and the fade play over it, letting input through.
- **Agent counts: on.** They make the screen useful from across the room. A passer-by learns only
  that work is happening.
- **Manual start only.** Nothing covers the screen uninvited: no idle start without the owner
  asking for one (a timer's start would be `Origin::System`).
- **Awake.** The curtain holds `awake::Hold::Unlocked` while it is up, whatever the ☕ mode, its
  flag or the Keep screen unlocked toggle say: `judge_awake` takes the stronger of Stay awake's
  hold and the curtain's (`Hold` gets an order). On the adapter it holds for as long as the curtain
  is up; on battery, until the charge falls below a floor (proposed 20%), which needs the battery's
  level read (`power.rs` reads only the source today).
- **Frames.** No frames between peeks: each peek and each prompt is woken by a timer and capped at
  30 fps. The city behind keeps its own frame rules (#1104: the radar pings 1.6 s, then rests).
- **The city behind is quiet about names.** Drawn in a curtain mode: no file or folder names, no
  agents' lines, no hover and no task titles; buildings, agents' icons by colour, beams, glow and
  the radar only. It shows on the display the curtain was drawn from; the others are curtain alone.
- **Test runs.** A test run sets no presentation options, holds no power assertion, opens no
  `LAContext` and covers no screen: the curtain draws inside the test window, and the state counts
  what it would have done. Tests draw and answer it through requests that answer only under
  `OTTOSPACE_E2E` (`control::test_refusal`), documented in `docs/test-runs.md`, never in the guide.

## Slices

1. **Core and an in-window curtain.** The `curtain` flag (retired 2026-12-21: always on); its Actions, Effects and origins; the
   face as decided (hidden, the peek: fade in, look left, look right, blink, fade out; a key or
   click: in at once squinting, with the prompt; 5 s idle: out); the curtain's fade in and the
   wink over a lifted model; drawn over ottospace's window only; Touch ID or the password to lift;
   the awake hold above; a shot scenario, and the tests.
2. **Real cover.** Per-display windows at screen-saver level, the presentation options (Mission
   Control and Exposé checked), display changes, burn-in drift, the battery floor, and the
   first-use sheet that says it is not a lock.
3. **The city and reactions.** The real city in its curtain mode (built 2026-12-27, see Decided 9), agent
   counts, pointer follow while the prompt is up, wrong-try reactions, the curtain restored on
   relaunch.
4. **Optional PIN** with backoff.

## Decided (the owner, 2026-12-17)

1. **Name: Curtain.**
2. **⌘Tab and Exposé are off while it is up** (`DisableProcessSwitching | HideDock`); Force Quit
   stays.
3. **Not trivially dismissed**: no Esc or Return lift; Touch ID or the Mac password, or a PIN.
4. **It holds off auto-lock and the screen saver on power**, released on low battery (the floor
   proposed: 20%).
5. **Opus's design** (`mockups.html`, the top panel): blur plus 75% black, counts always on.
6. **No caption on the curtain.** That it is not a lock is said once, in the first-use sheet and
   the setting's description, not over the face.
7. **The eyes are shapes, no pupils, and mostly hidden.** Every so often they fade in, look left,
   look right, blink and fade out. A key or click fades them in at once in a suspicious squint
   (slanted lids), with the unlock prompt; 5 s without input and they fade out again. The curtain
   fades in when drawn; on unlock the eyes wink and the curtain fades, over a workspace already
   taking input. Reduce Motion: at once, and no peeks: the face shows only with the prompt, still.
8. **The code city behind the face is ottospace's own** (`city.rs`), faint, its agents live: the
   mockup's city stands in for it. Its radar ring (an agent that needs you), beam and rooftop glow
   were ported to the real city first, as their own change (#1104, merged): the beam and glow in
   the 3D picture, the ring a flat projected overlay (a ring in 3D would redraw the whole city
   every frame).
9. **The city replaces the face** (2026-12-27; changes 7 and 8). While an agent works or waits in a
   listed repository, its city fills the prompt's display, opaque, with no eyes. Its `owner/name` shows,
   in the terminal's type with the blue cursor; files, folders, tasks and what agents ask stay hidden.
   One repository at a time: those with an agent in turn, faded through dark, each name typed and taken
   back. On the power adapter each turns slowly.
10. **The other displays list them** (2026-12-28). Beside a city, each other display shows every repository
   with an agent and its counts, in a terminal's type: `agents --all`, then the rows. One cursor: the
   command's while it types, then the row's whose city shows.
11. **Its numbers add up** (2026-12-28). An agent between turns that goes on by itself is `waiting`, not left
   out; those in no listed repository get a last row, `no repository`.
12. **The machines under them** (2026-12-30; `workers` flag). `machines --all`, typed once the rows are in: this
   Mac and each paired machine, its cores as the status bar's dots (a block is an agent), CPU, memory, and its agents, which add up to the rows'.
   Nine rows in all: a long list leaves the other its share, the machines left out on one line.

## On a Windows worker (2026-12-31)

The worker's window draws one of its own (`crates/ottospace-worker-window/src/window/{curtain,cover}.rs`), by the rules above:
the user alone draws it, no padlock, its agents counted and never quoted.

- **Lifted by Windows Hello**, asked at a key or click. Not set up: it is not drawn. Hello failing leaves another way:
  Ctrl+Alt+Del, Lock, then sign in, which lifts it. Ctrl+Alt+Del and Esc does not: only the session's own lock counts.
- **Keys kept:** the Windows key, Alt+Tab, Alt+Esc, Alt+F4, Alt+Space, Ctrl+Esc. Left: Ctrl+Alt+Del, Ctrl+Shift+Esc, and Win+L, which locks.
- **It goes with its process:** a crash uncovers the screen, and never leaves the user stuck behind it.
- **A lock by the machine's policy still comes.** No input is made up to put it off. Locked, no agent reads or acts in an app.
- **Not yet:** the eyes, the board on the other displays, a fade, drawing it again after a restart.
