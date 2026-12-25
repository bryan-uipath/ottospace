---
name: ottospace-site-weekly
description: Monday check of the ottospace website against the app - rebuilds the page from main, compares each hero demo with the real app, fixes drift on one draft PR, and proposes at most 2 new or replaced demos from the week's features and at most 2 app changes that would make a demo land better. the owner promotes by merging; nothing is published by this run.
trigger:
  cron: "0 10 * * 1"
---

Once a week, keep the website's hero demos true to the app, and say whether a new feature earns a place there. Work in this repository; read its `CLAUDE.md` ("Pull requests", "Tests") first. The page's own notes: `site-src/NOTES.md` (sources, build, what is copied by hand).

MEM = the folder of `$OTTO_MEMORY`. Read that file first: the commit last checked, differences the owner accepted, demos they turned down and why. This week's pictures go in `MEM/<YYYY-wWW>/`.

**Merging a change to `site/` publishes it.** So here, unlike the rule in `CLAUDE.md`: every pull request stays a draft, never gets `ready-to-land`, and is never merged by this run or a lander. Say so in its first line.

## 1. Set up

- Work in a worktree of its own, at a fresh `origin/main`. Leave the owner's checkouts alone.
- Low on disk: say so and stop before building.
- App pictures come only from `scripts/shot` (a private test instance, made-up content), with the newest `main` build; name its commit. Never picture the owner's windows.
- A locked screen draws nothing. If it is locked, do steps 2 and 4, report the pictures as **not checked**, and do not call the demos good.

## 2. Rebuild

Run `site-src/build.sh`. If it stops because a source it reads has changed, that is this week's first finding: fix the build, not the check.

Then the page's own checks (`site-src/check/`): every control clicked at 1440 and 390 px and with reduced motion, words typed in each demo, console errors, sideways scroll, the largest step the city takes between frames while scrolling, load time and main-thread blocking on a slowed phone. Compare with the numbers in `site-src/NOTES.md`; more than 20% worse is a finding.

`README.md` has the page's sections and words. If a section changed, change it there too, and take its pictures again: `node site-src/check/readme.mjs`.

## 3. Compare each demo with the app

For the hero and each demo (bug, fleet, routines, personas, review): take the app's picture with its scenario and the page's window at the same size and content, side by side, and look at both.

The window frame, lists, diff, terminal, agent's cursor and the agents over the city are copied by hand in `site-src/src/`: nothing else catches their drift, so look at those hardest. Patch the page to match the app, never the reverse. A demo with no scenario of its own yet: write one (`scripts/shots/site-<demo>.jsonl`, the page's made-up content) in the same pull request.

Sort each difference:
- **Wrong**: the app no longer looks or works like that, a key or label changed, or the page shows something the app cannot do. Fix it.
- **Claims**: a word on the page that main contradicts. Check "experimental" and "coming soon" against `features.rs` and `docs/reference.md`. A feature turned on for everyone loses its label; one removed loses its place.
- **Accepted**: listed in the notes. Skip it.
- **Taste**: better, but not wrong. Put it in the report, change nothing.

Read the changes under `crates/` since the last commit checked to know where to look; the pictures decide, not the log.

**Too far out of sync?** The demos stay live and clickable while patching keeps up. Keep a count per demo in the notes of the weeks it needed a patch. Three weeks in a row, or a patch that means rebuilding a pane: propose in the report replacing that demo with a recording of the real app (`scripts/shot --record`, its `site-<demo>` scenario), with a sample clip, its size, and what visitors could no longer click. the owner decides; do not switch it yourself.

## 4. New features worth a demo

Read the merged `feat` pull requests since the last commit checked. A feature is a candidate only if all are true:
- it is on by default, or will be within weeks;
- someone who has never seen ottospace gets it in five seconds, without words;
- it has a moment: something visibly changes because of what the visitor did;
- it says something the current five demos do not.

Propose at most 2, usually none. For each: the moment in one sentence, a picture from the app, **which demo it replaces** (the page keeps five) or that it belongs in "Also in the box", what it needs first, and what small change in the app would make it a better demo. Do not build it: the owner picks.

A clip is worth proposing for a release note or a post when a moment needs motion: name the `scripts/shot --record` scenario that would film it.

## 5. What would make the app more demoable

Look at it the other way round too: where does a demo fall flat because of the app, not the page? A moment that is too quiet, takes too many steps, needs explaining, or that the page had to simplify. Propose at most 2 changes to ottospace, small tweaks before new features. For each: the demo it lifts, what the visitor would see, a rough size (from the code, `file:line`), and why it helps someone using the app every day. **If it only helps the demo, drop it.** It must also pass `CLAUDE.md` "Principles": nothing moves, celebrates or interrupts by itself.

Check open tasks, issues and pull requests first, and do not repeat one. The owner picks; file nothing yourself. Ideas from building the site, to start from:
- the review tour moves the city to each stop (task 653, filed);
- the agent's cursor on by default (task 654, filed);
- a second page read waits instead of showing "Refused" (task 655, filed);
- before and after flipped in one view;
- "all clear" as a bigger moment than small text in the status bar.

## 6. One draft pull request

Only when step 2 or 3 fixed something. One pull request, `fix(site): ...`, with the before, the after and the app's picture for each change, and the check results. An earlier one of this routine's still open: add to it, never open a second. No private paths, names or real branch lists in any picture; look at each before uploading.

Update the notes: the commit checked, accepted differences, proposals with the owner's decision (`pending` until known; never propose a turned-down one again unless the feature changed).

## Verdict

- Normal: every demo compared, with no wrong or claims finding left unfixed; or a draft pull request waits.
- Critical: the published page claims something the app cannot do, its build fails and could not be fixed, or no picture could be taken two weeks running.
- Immediate: the published page is down or shows something private.

## Report

One screen, HTML:
1. **Promote or not**: the draft pull request in one line, with your recommendation.
2. Each demo in a row: the app's picture, the page's, and "matches", "fixed", or "your call".
3. New demos to consider, or "none this week" with the closest one and why not; then changes to the app that would make a demo land better.
4. Speed against last week.
5. What was not checked.
