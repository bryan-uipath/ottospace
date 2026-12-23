# Stay awake

The owner (2026-12-16): agents and routines need the Mac awake and unlocked overnight. ottospace
replaces the `super-caffeinate` helper (`caffeinate -d`, and `caffeinate -u` every 4 minutes so
idle lock never fires). Refines **Awake** in `later.md`.

## The control

A ☕ item on the status bar; a click opens its menu:

- **Off**: no hold.
- **Auto** (default): holds while on the adapter and an agent works (the status bar's `working`),
  or while an armed, unchanged routine's run (none while paused) or an armed Later start or
  a sleeping agent's own wake-up is due
  within 12 hours (`WITHIN_MS`, `later.md`'s `later.awake.within`): a run only due stops sleep
  alone, the screen free to lock (the owner, 2026-12-17), until its agent works with Keep screen unlocked on. Released 5 minutes after
  the last of them ends, so a gap between turns keeps it. Never on battery.
- **On for 1h / 4h / 8h**: holds until then, on battery too (you asked), then back to Auto.
- **Keep screen unlocked** (a toggle, default off since its flag was retired, 2026-12-21): while a
  hold is on, the display stays on and idle lock never fires. Off: only idle sleep is stopped, the
  display may sleep and lock.

The item alone says what holds, no hover or toast: ☕ lit while held, grey in Auto with none,
crossed out when Off; a timed On adds the time left (`3h 12m`). The menu is the app's row menu
(`MenuOf::Awake`), opening above the bar; its rows say why: `✓ Auto · 1 working · on power`,
`Auto · paused on battery`, `✓ On for 4 hours · 3h 12m left`, `✓ Keep screen unlocked`.

## Mechanism

`ottospace-mac`, no child process, released by macOS if ottospace dies:

| Hold | Assertion |
|---|---|
| Any | `PreventUserIdleSystemSleep` (as `caffeinate -i`) |
| Keep screen unlocked | also `PreventUserIdleDisplaySleep` (`-d`) and `IOPMAssertionDeclareUserActivity` each 4 min (`-u`) |

It never wakes a sleeping Mac, never stops lid-close sleep, never runs `pmset`.

## In the core

`ottospace-core::awake` (its flag `awake` retired: always on):

- `Mode { Off, Auto, On { until, hours } }` and `unlocked`, kept in settings as `awake` (`off`, `auto`:
  a timed On keeps Auto) and `awake_unlocked`. `Action::Awake` and `Action::AwakeUnlocked`: the
  user's pick (written back, `Effect::SaveAwake`) or the settings' (the shell's); a client's is
  refused. `Action::SetPower { power }` (`Adapter`, `Battery`), the
  shell's alone.
- Judged on each `Tick`, pick and power change: `Effect::KeepAwake { hold }`
  (`None`, `System`, `Unlocked`), sent only on a change. A timed On past `until` turns to Auto.
  `due` and `next_due` include the time a hold may end (On's `until`, Auto's grace) and the time
  the soonest run comes within 12 hours, so an idle shell still ticks then. A run at work is an
  agent at work.
- The menu's rows read why from the model (`Awake::label`: mode, `working`, the run due, power;
  `next run in 3h · on power`); a pick is
  `Awake::action`. Opening or choosing in it is the user's alone.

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
4. Auto's routine and Later due times.
