# Curtain: a pseudo-lock screen

The owner's ask (task 365): a "pseudo-lock" screen. The Mac stays unlocked and awake, a dim overlay
covers it, and a suspicious face darts its eyes around. Maybe a PIN to unlock.

Three independent proposals: Opus, Fable 5.2, Codex gpt-6.3-astra. All three were read-only and
started from the same brief. None of this is built.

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
- **Turn on `DisableProcessSwitching`** while ottospace is frontmost. Without it, ⌘Tab sends keys
  to a hidden app. Keep Force Quit.
- **Unlock: never by a bare key.** Any key or click shows the prompt; only Touch ID or the Mac
  password (`LAContext`, `deviceOwnerAuthentication`) lifts it. An optional PIN (slice 4) is a
  faster way in, with backoff; after too many wrong tries only Touch ID or the password works.
  Force Quit stays the one way past it, and the curtain is drawn again if ottospace relaunches
  while it was up.
- **Agent counts: on.** They make the screen useful from across the room. A passer-by learns only
  that work is happening.
- **Manual start only in v1**, with ⌃⌥⌘L. Nothing covers the screen uninvited.

## Slices

1. **Core and an in-window curtain.** The `curtain` flag, the Actions and Effects, the eyes math
   (darts and blinks), the curtain drawn over ottospace's window only, Touch ID or the password to
   lift, `awake::Hold::Unlocked` while it is up, a shot scenario, and the tests.
2. **Real cover.** Per-display windows at screen-saver level, presentation options, display
   changes, burn-in drift and doze, and the first-use sheet that says it is not a lock.
3. **The face fully alive.** Pointer follow, squint, wrong-try reactions, agent counts, the
   curtain restored on relaunch.
4. **Optional PIN** with backoff, and an opt-in idle start.

## Decided (the owner, 2026-12-17)

1. **Name: Curtain.**
2. **⌘Tab and Exposé are off while it is up** (`DisableProcessSwitching`); Force Quit stays.
3. **Not trivially dismissed**: no Esc or Return lift; Touch ID or the Mac password, or a PIN.
4. **It holds off auto-lock and the screen saver on power**, released on low battery.
5. **Opus's design** (`mockups.html`, the top panel): blur plus 75% black, counts always on.
6. **No caption on the curtain.** That it is not a lock is said once, in the first-use sheet and
   the setting's description, not over the face.
7. **The eyes are shapes, no pupils, and mostly hidden.** Every so often they fade in, look left,
   look right, blink and fade out. A key or click fades them in at once in a suspicious squint
   (slanted lids), with the unlock prompt; 5 s without input and they fade out again. The curtain
   fades in when drawn; on unlock the eyes wink and fade, then the curtain lifts. Reduce Motion: at
   once.
8. **The code city behind the face is ottospace's own** (`city.rs`), faint, its agents live: the
   mockup's city stands in for it. Its radar ring (an agent that needs you), beam and rooftop glow
   were ported to the real city first, as their own change (#1104, merged): the beam and glow in
   the 3D picture, the ring a flat projected overlay (a ring in 3D would redraw the whole city
   every frame).
