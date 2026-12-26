# Motion: one clock for the shell's animations

Asked for by Bryan (2026-12-22): "building a common framework + motion recorder for ones in the
framework, and then we can look at migrating other animations over on top of the audit work".

A bug in task 515 (a city rose several times) came with one still picture and no word of what had
moved. Each animation had its own clock, so nothing could say.

## The parts

- `ottospace_core::motion`: `Anim` (every animation's name), `Phase` (`start`, `restart`, `turn`, `end`, `cut`,
  `gave_up`), `Why`, and the `Log` of the last moments. Enums and numbers: no field can hold text.
- `crates/ottospace/src/motion.rs`: `Clock`, the clock. The bug brief reads its log (`recent`), and
  `{"cmd":"trace"}` shows the same moments as `"ev":"motion"`.

## Using it

1. Add its name to `Anim`.
2. Keep a `Clock::new(Anim::X, pane, how_long)` where its state is, and `begin(Instant::now())` it.
3. As it draws: `clock.frame(window)` gives how far through it is (0 to 1, before any easing) and asks
   for the next frame; `None` once it is over. `step(now, calm)` is the same without the frame, for
   one that draws elsewhere.
4. `stop(Why::..)` if it cannot play. Dropped or replaced while it plays, it says `cut` itself.

`end()`: over before its length, for one whose length is only the most it may take (the new-task box
waiting for its pane's page).

`fades()`: under Reduce Motion it plays too, for one that then only fades (Done's ✓).

What creeps for seconds and may wait (a notice's bar) is no `Clock`: `again_once`, asked at each paint,
draws again once it has moved.

What slides in and back out is a `Slide`, not a `Clock`: `frame(anim, shown, why_not, ms, window)` each
frame, with whether it should be in. Sent back midway it goes on from where it is, noted as `turn`. A value that eases
to a new place, as long each way, is an `Ease`: `go` when that changes, `frame(to, window)`.

## Reading a report

    -2.310s city_rise start pane 3
    -1.905s city_rise end pane 3

- Several `start`s of one animation: it played again. `restart x40`: begun again 40 times within a second.
- `start` and `end` at the same time: no frame of it showed between.
- `cut` with a `start` at once after: replaced by another of itself.

It says what the clock did, not how it looked. For that, film it: `scripts/shot <scenario> --record`.

## Not on it yet

`OWN_CLOCKS` in `motion.rs` lists the files that still ask for frames themselves. A test fails when a
file asks more often than its number there; lower the number as each moves over. The animation audit
moves them, as it fixes each. The city's agents loop on Core Animation (`motion_layer.rs`),
with no frame of the app's. Other loops (shimmer, pulses), springs with a moving target (the editor's
scroll, the city's icons) and the conversation page's CSS need more than `Clock` has today.
