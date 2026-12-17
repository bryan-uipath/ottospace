# Stay awake

The owner (2026-12-16): agents and routines need the Mac awake and unlocked overnight. ottospace
replaces the `super-caffeinate` helper (`caffeinate -d`, and `caffeinate -u` every 4 minutes so
idle lock never fires). Refines **Awake** in `later.md`.

## The control

A ☕ item on the status bar; a click opens its menu:

- **Off**: no hold.
- **Auto** (default): holds while on the adapter and an agent works (the status bar's `working`),
  or while a routine or Later task is due or at work (`later.md`'s rule). Released 5 minutes after
  the last of them ends, so a gap between turns keeps it. Never on battery.
- **On for 1h / 4h / 8h**: holds until then, on battery too (you asked), then back to Auto.
- **Keep screen unlocked** (a toggle, default on): while a hold is on, the display stays on and
  idle lock never fires. Off: only idle sleep is stopped, the display may sleep and lock.

The item alone says what holds, no hover or toast: ☕ lit while held, grey in Auto with none,
crossed out when Off; a timed On adds the time left (`3h 12m`). The menu's footer says why.

## Mechanism

`ottospace-mac`, no child process, released by macOS if ottospace dies:

| Hold | Assertion |
|---|---|
| Any | `PreventUserIdleSystemSleep` (as `caffeinate -i`) |
| Keep screen unlocked | also `PreventUserIdleDisplaySleep` (`-d`) and `IOPMAssertionDeclareUserActivity` each 4 min (`-u`) |

It never wakes a sleeping Mac, never stops lid-close sleep, never runs `pmset`.

## In the core

- `AwakeMode { Off, Auto, On { until } }` and `keep_unlocked`, in settings. `Action::SetAwake`
  (user origin only: a client never keeps the Mac awake or unlocked) and `Action::SetPower`
  (source, charge; at launch and on each change).
- On each `Tick` the core judges the hold: `Effect::KeepAwake(Hold { None, System, Unlocked }, why)`,
  sent only on a change. A timed On past `until` turns to Auto.
- A timed On is not kept across a restart; the mode and the toggle are.

## Tests

- Core: each mode × power × working; the grace; On's end; origin refused. A maker in `MAKERS`.
- A test run holds no assertion: `counts.awake_holds` counts those asked for, the state's `awake`
  says the mode and hold. `OTTOSPACE_POWER` (read only under `OTTOSPACE_E2E`,
  `{"source":"battery","charge":25}`) stands for the power source; none named is the adapter.
- E2E: the menu sets each mode; Auto holds with a working fixture agent, releases on battery.

## Pull requests

1. Core: modes, the judgement, tests.
2. `ottospace-mac` assertions; the shell carries out `KeepAwake` and reads the power source.
3. The ☕ item and menu; e2e; before and after shots.
4. Auto's routine and Later due times, as those land.
