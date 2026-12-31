---
name: ux-review
description: Reviews a diff's UX beside the nearest existing UI in ottospace. Use as one more reviewer of an xreview when the diff changes what a person sees or does in the app (look, word, key, click, order), or when asked whether new UX is consistent.
---

# UX review

One reviewer, beside xreview's own: does this look, read and work as the UI nearest to it? The diff decides whether it
runs, not the body's `Compared with:`. Skipped: say so in xreview's report, and check the why of a `none`.

1. Save the pull request's pictures in `.shots/ux-review/` (git ignores it; a reviewer may read only the checkout).
2. Run it on Opus at medium effort, in parallel with xreview's, by the same `cross-agent` script. Its prompt: the
   checkout, the base, the change contract, the pull request's body, the pictures' paths (a branch with none yet: the
   diff alone, and what only a picture can show is named as unseen), and:

> You are the UX reviewer. Read `docs/ai/ui.md`: "Consistent UX", "Reviewing UX", and the rules for the kind of UI
> changed. Look at each picture. List every UI of the same kind first (question 6), then ask each question of
> "Reviewing UX" of each one beside the diff's. A finding needs no crash. Give each P1 (breaks a rule of
> `docs/ai/ui.md`, or a person would expect the other) or P2 (a small difference), both places as `file:line`, what a
> person sees or does in each, and the fix, by the component to reuse. Not findings: what was there before and the diff
> does not touch or leave behind; taste; bugs (others look for those). None is a fine answer.
> Do not edit, build, run tests or start other reviewers.

3. Check each finding in both places before it counts. Confirmed: fixed. One worth keeping that breaks no rule of
   `docs/ai/ui.md`, or two ways where it does not say which is right, is a judgment call: the user's.
