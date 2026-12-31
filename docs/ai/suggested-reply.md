# Suggested reply: the likely answer, in the empty composer

Status: decided by the owner 2026-12-06. Builds on task summaries (`docs/ai/task-summaries.md`);
mockup: section 5 of the conversation design pass.

When a task's turn ends needing you, the brief's one Haiku call also drafts what you would most
likely answer. It fills nothing by itself: you take it, edit it, send it.

## Decided

1. **One call.** The brief's JSON gains `reply` (one line, at most 240 characters, cleaned as the
   other fields, a link made `(link)`) and `choices` (0 to 3 answers of at most 80 characters) with
   `recommended` (an index, or null). `Summary::parse` checks them; a bad suggestion drops itself,
   never the brief. No new call, budget, bound or trigger. With `summarize.suggested_reply` off the prompt
   does not ask (`Effect::SummarizeTask { suggest }`, `summarize::SUGGEST`) and what comes is dropped.
2. **Free answer: ghost text.** In the empty composer, as its placeholder. ⇥ takes it into the
   composer, editable, never sent; typing hides it. ⇥ acts only while it shows; otherwise ⇥ does
   what it did.
3. **Choices: chips.** When `choices` is not empty, up to three chips above the field instead of
   the ghost, the recommended one lit; ⌥1–3 or a click takes that one into the composer.

## Rules

- **Never sends.** A take only fills the composer: `Action::Brief { does: Act::Take(which) }`, the
  user's alone (`summary::USERS_ALONE`), the setting `summarize.suggested_reply` (on by default; its flag retired 2026-12-20). It needs
  `task_summaries` too: no brief, no suggestion.
- **Model text.** Drawn only. The state says `drawer.native.chats[n].summary.suggestion`: `{kind:
  "reply"}` or `{kind: "choices", count, recommended}`, never words. A taken suggestion marks the
  draft untrusted (`Chat::untrusted`, as btw's "Use as my answer"): out of the state until emptied.
- **Stale is gone.** Shown only for the brief of the reply that needs you now (`brief`), while the
  shown composer is empty and free (no card, Deny's message, btw or editor). A new turn, a sent
  message, anything typed or an answer of yours in the queue hides it; emptying the composer (or
  taking the answer out of the queue) shows it again.
- **The core decides** which key takes it (`Model::suggestion_key`: ⇥ for a reply, ⌥1–3 for
  choices) and what goes in; the shell draws ghost and chips and sends the key or click.

## Tests

- Core: parse and clean (`summary`); ⇥ and ⌥n only while shown; a client's take refused; never
  sent; stale on a new reply; not without both flags (`model/names.rs`). Property: a maker for
  each take, `check_briefs` (a suggestion only over an empty draft with no answer queued, a
  recommended choice it has).
- e2e: `a_briefs_suggested_reply_is_taken_into_the_composer_by_the_users_tab_or_option_digit`, the
  `OTTOSPACE_TASK_SUMMARY` stand-in answering the extended JSON with both flags on.
