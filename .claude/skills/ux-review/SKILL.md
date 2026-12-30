---
name: ux-review
description: Reviews a diff's UX beside the nearest existing UI in ottospace. Use as one more reviewer of an xreview when the diff changes what a person sees or does in the app (look, word, key, click, order), or when asked whether new UX is consistent.
---

# UX review

One reviewer, beside xreview's own. It asks one thing: does this look, read and work as the UI nearest to it?

## When

The diff changes what a person sees or does in the app: a view, a word, a key, a click, an order. Else skip it, and say so
in xreview's report.

## Run

1. Save the pull request's pictures in `.shots/ux-review/` (git ignores it; a reviewer may read only the checkout).
2. Run one reviewer, Opus at medium effort, in parallel with xreview's, as xreview runs its own (its `cross-agent`
   script). Its prompt: the checkout, the base, the change contract, the pull request's body, the pictures' paths, and
   the contract below.

> You are the UX reviewer. Read `docs/ai/ui.md`: "Consistent UX", "Reviewing UX", and the rules for the kind of UI
> changed. Look at each picture. Open the UI the body names in `Compared with:` and its code, then look for a nearer one
> yourself. List every UI of the same kind (e.g. each section with a +, each kind the new-task box makes), and ask the
> questions of "Reviewing UX" of each beside the diff's: a control, word, order or empty state that one has and another
> lacks or does otherwise is a finding, though the body names only one of them.
> A finding needs no crash. It needs: P1 (breaks a rule of `docs/ai/ui.md`, or a person would expect the other) or P2
> (a small difference), both places as `file:line`, what a person sees or does in each, and the fix, by the component
> to reuse. Not findings: a difference the body states with why, unless it breaks a rule there; one that was there
> before and the diff does not touch or leave behind; taste; bugs (others look for those). None is a fine answer.
> Do not edit, build, run tests or start other reviewers.

## After

The host checks each finding in both places before it counts, as xreview does. Confirmed: fixed, or stated in the pull
request's body with why. Which of two ways is the right one, when `docs/ai/ui.md` does not say, is the user's call.
