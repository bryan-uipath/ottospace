# Apps: small tools you build and change inside ottospace

A proposal, 2026-12-24. Built so far, behind `apps`: the section, +, the pane, `ready`, `store`, the theme, and Design
with pointing (`docs/reference.md`, "Apps"; "Design as built", below). Added 2026-12-29, not built: the design system,
permissions, `taloplex.fetch`, `taloplex.open`, PR Dashboard, Home and its widgets. Merged from three brainstorms, three
rounds each ([opus](brainstorm-opus.md), [fable](brainstorm-fable.md), [astra](brainstorm-astra.md)).

Bryan: "bespoke, standalone apps that you can build and access in ottospace". Then the test that
decides: "it should be much faster and easier to iterate _in ottospace_ than outside".

## In short

- **The loop is the product, not the container.** Point at a part of the running app, say the change,
  see it in place about two seconds after you send it, keep or undo it.
- An app is a small folder of web files in its own git repo. The page has no network and no logins. What it needs from
  outside, ottospace fetches: from a host you allowed (`taloplex.fetch`), or with a command you approved
  (`taloplex.source`).
- An app looks like ottospace unless it says otherwise: plain HTML is styled as the shell's own controls.
- **ottospace is the substrate and the surface** (Bryan, 2026-12-24). Apps run on it, are made of its parts, and
  are changed in it. No browser, dev server, terminal or outside editor in the loop.

## Measured: the model is not the slow part

A warm `claude -p` (stream-json, low effort, Read and Edit only) editing a 70-line PR dashboard; six
comments ("red when older than three days", "group the rows by repo"), one run each, seconds from send:

| Model | First edit on disk, median | Slowest | Turn ends, median | Correct |
|---|---|---|---|---|
| Opus 5.6 | 2.2 | 4.1 | 3.7 | 6 of 6 |
| Sonnet 5.6 | 1.4 | 2.3 | 2.2 | 6 of 6 |
| Haiku 5.5 | 1.7 | 2.5 | 2.3 | 6 of 6 |

What follows:

- **Say it faster.** Describing which element you mean is what is left to remove. The peers guess
  10 to 20 s of it outside; not measured.
- **Draw at the edit, not at the turn's end:** 1 to 2 s saved each time.
- **No source anchors.** All three peers wanted elements stamped with their source line. Opus without
  the line was as fast (2.2 s). Look again when an app outgrows one file.
- **One comment can be several edits** (two of the six were), so a draft may be broken for a second or
  two: the last good one stays up.

Limits: a small file, simple asks, one run each, no page swap in the time. A larger app will be slower.

## Substrate and surface

| | What it means |
|---|---|
| Surface: where you work | Make, point, talk, try, undo, keep and go back, all on the app's own pane |
| Substrate: what it is made of | The theme and controls, the store, sources, windows, tasks, agents, the native editor beside it |
| Part of the whole | Found by ⌘P, its controls get sneak labels, it comes back after a restart, on Welcome as a widget |

One-off tools you have are templates: a start for an app, never a second place to work on it.

## Using it

**Find.** An Apps section on the rail. A row opens the app in a pane; ⌘P finds it by name.

**Make.** + opens the new-task box as an app's line, as Routines' + does (`RoutineNew`). One sentence,
↵: a workspace with a themed starter on the left and the builder's conversation on the right. The
first working version takes the starter's place.

**Bring one.** Bryan, 2026-12-24: "any one-off tool would be a useful template for this". Drop an HTML file or a
folder on Apps, or name it in the + box ("like `~/code/ff-matrix`"). It is copied, never moved or changed:

- It opens at once in the app's box. A tool that needs nothing from outside is an app already.
- What the box refused is listed for the builder, which swaps each part for its `taloplex` call:

| The tool uses | Becomes | Of 39 pages |
|---|---|---|
| nothing outside | as it is, plus `taloplex.ready()` | 20 |
| `fetch`, a local server | `taloplex.fetch` for a public host, `taloplex.source` for a program here, or none | 9 |
| scripts or styles from a CDN | files in its folder | 8 |
| `localStorage` | `taloplex.store` | 7 |
| `navigator.clipboard` | `taloplex.tasks.propose`, or a plain copy | 4 |

The 39 are the interactive pages found by a text search of `~/code` (4 folders deep, large
repositories left out); a page may count in several rows. None was opened.

An app may start another the same way: "like my review stats, for issues".

**Change: Design.** Comment in the top bar, then a click on the app, puts that pane in Design. Only you enter it.

| You | ottospace |
|---|---|
| Hover, ↑ ↓ | outlines the element, wider or narrower, as comment mode does |
| Click, type, ↵ | a small box at the element; ↵ sends it to the builder |
| Hold Right Option over it and talk | the element and the words in one gesture; release fills the box, ↵ sends |
| Drag | a region, for a canvas |
| Click with no pick armed | uses the app as usual, so you can try the change |
| ⌘Z | takes back the last comment's change |
| Hold Before | shows the kept version |
| Keep, or Discard | the draft becomes the app, or goes |

- The builder starts as you enter Design, so the first comment does not wait for it.
- You need not wait: the next comment queues while one is being made (`Chat.queue`).
- Filter, scroll and typed text hold over a change. A change to style alone swaps in place; any other
  loads hidden, takes the view's state, then shows.
- Esc leaves. The draft waits, never lost. Everywhere else the app is still the kept version.
- Nothing here joins needs-you, unless a change asks for new access.

**Versions.** Each Keep is one, named by its comments. A slider in the header runs over their pictures;
let go to try one, on a copy of its data. "Use this version" adds a new version on top.
Going back never takes your data back; when the data's shape changed between the two, it offers the
copy kept from then.

**Comments on an app.** Bryan, 2026-12-30: "more like the artifact experience in claude", "a general mechanism on top of the
apps", "the same interface for every app". One layer over every app, in place of the bar at the pane's foot.

- **It is a web page of ottospace's own**, so it can change quickly, as the conversation's is
  ([web-conversation.md](../web-conversation.md)). It is never inside the app's document: an app can neither read a comment
  nor make one.
- **The part you picked keeps an outline**, and the outline scrolls with it. Today only the part under the pointer has one.
- **The box opens beside that part.** ⌃G opens your words in the editor, as in the composer. Undo, Before, Discard and Keep
  stay in a slim bar.
- **A runner and model for each comment.** It starts from the app's own `model`.
- **A comment is a thread**, with a pin on its part: reply, or start another.
- **A new thread's agent may touch the draft's files alone**, as today. It is the default.
- **Or send it to a conversation you have** (decided 2026-12-30). It is told to edit only the draft, and keeps the access it
  already has, so nothing holds it to that. The picker says so. You still see the draft before you Keep it.
- To settle in the build: a runner other than Claude held to the draft's files as `claude -p` is. Until one is, it is not
  offered for a new thread.

**Home.** Bryan, 2026-12-29: "a 'Home Screen' where apps could contribute dashboards". It is Welcome, grown, not a second
screen (decided). It still holds no pane ([spaces.md](../spaces.md), "Home"). From the top:

1. **What needs you now**: three tasks at most, and the next meeting. (Decided 2026-12-29, over
   [ux-simplification.md](../ux-simplification.md) 16, which cuts the list.)
2. **Your widgets.** With nothing pinned: one line, Pin an app.
3. What goes there (the key caps) and the lattice of tasks, both smaller than today.

**The way there** (decided: a button at the top of the left rail). Today it is Go to Welcome (palette, View menu), or
closing the last space.

- A house, the rail's first cell, over Repos; it stays in view when the sections under it scroll. It does what Go to
  Welcome does: the one Home, nothing closed, never another tab. The sidebar stays as it was.
- **Home opens fresh each time**: scrolled to the top, its widgets read again. Pressed while Home shows, that is all it does.
- The rail's other cells open and close a panel; this one goes somewhere. So on Home it has the accent bar and the
  bright icon, not the raised ground joined to a panel (`rail_cell`'s `open`): a section may be open beside it, and that
  one keeps the look.
- No dot on it: Tasks' cell has that.
- To change: the rail's keys (`RailFocus` knows this rail's sections and … alone), and the count that folds its tools
  (`rail_folded`): one cell more.
- ⌘⇧H, proposed: no binding has it (⌘H hides the app).
- Against an earlier ask: Home was the top row's first item until the owner wanted it in the palette alone (#876). The
  rail is not that row, which stays as it is.

**Widgets.** Pin an app to Home and its page shows there at widget size (`taloplex.view`), three at most, live only
while Home shows. No badge, no sound. A click opens it whole.

- Only you pin. `app.json` offers it: `"widget": {"name", "size"}`, `small` or `wide` (two small ones across). One an
  app; an app without it is not offered.
- For looking at: every click opens the app. What it may not call: [api.md](api.md), `taloplex.view`. One that lacks a
  grant says "Open to allow".
- It draws what it kept last at once, then reads again, and says when that was: `updated 4m ago`.
- One that fails shows its name and why, in its place. It moves no other.

## How it is built

```
~/.ottospace/apps/<id>/        git: app.json (name, model, uses, widget), index.html, its files
~/.ottospace/app-data/<id>/    what it stored, and copies of it
~/.ottospace/apps.json         what each app may do, and what is pinned: ottospace's record
```

**Pane.** `Page::App` on `cef_pages` (`Kind::App` is another app's window).

**Drafts are commits.** After each finished edit ottospace commits to a `draft` branch and serves that
commit, never a file half written. Keep moves `main`. Undo, versions and "last good" are then all git.
ottospace's git runs none of the repo's hooks or filters.

**A draft shows only if** it calls `taloplex.ready()` in 2 s, with no error and no refused request (an `taloplex` call that
waits for your answer, or that a draft may not make, is neither; the 2 s stand still while a card is up).
ottospace checks this itself; the agent's word is not enough. A failure goes to the builder.

**The page's box.** Each app has its own origin, `ottospace://app-<id>/`. Today's local pages are close but
too open for this. Each of these is closed for apps:

- They share one origin and one in-memory context (`local_context`).
- They may load public `https:` images, styles, fonts and media (`report_loads`), each a way to send data out.
- A clicked link opens your browser with whatever address the page wrote (`on_before_browse`,
  `on_before_popup`). An app's link opens nothing, but to a site it lists and you allowed (`taloplex.open`).

**What the page may call**, and how you allow it, is in [api.md](api.md). The calls go over the conversation page's
transport (marked console lines, a closed set parsed in the core).

**Sources, so that no app needs new Rust.** `app.json` names a command:
`["gh", "pr", "list", …, "--jq", …]`. ottospace runs it, never the page.

- You approve the exact command once. Page edits never ask again, but in a repository's app ([api.md](api.md),
  "Permissions"); a changed command does.
- No shell. The page picks from choices you approved, never free text. JSON out; 60 s and 1 MB at most;
  60 s apart at least; only while the app shows. Design and widgets reuse the last output.
- Precedent: machine providers are the user's own argvs that print JSON (`settings::Provider`). The
  difference is that an agent writes this one: hence the approval.
- Approval is consent, not a sandbox: `gh api` can also write, and the command runs as you.

**The design system.** The stylesheet put before an app's own (`applets::css`) has twelve colours, the page's ground and its
font. So each app makes up its own buttons, rows and spacing. Three layers more, CSS alone, nothing to import:

1. **Variables** (`--taloplex-*`), printed from `theme.rs` as the colours are, so the two cannot drift: `SPACE_*`,
   `TEXT_*`, `RADIUS_*`, `CONTROL`, and the states' colours (`needs-you`, `running`, `sleeping`; `done` is `ok` today).
2. **Plain HTML**, no class: `button`, `input`, `select`, `textarea`, `table`, headings, links, the focus ring, the scrollbar.
3. **A few classes.** Named for the shell's builders ([ui.md](../ui.md)): `taloplex-row`, `taloplex-section`,
   `taloplex-chip`, `taloplex-notice`. With no builder there yet: `taloplex-tabs`, `taloplex-toolbar`, `taloplex-empty`,
   `taloplex-stat` (a number, its label, its change) and `taloplex-spark` (a small line, drawn by the app as SVG).

- Layers 2 and 3 are in a CSS `@layer`: any rule of the app's own wins, whatever its selector. No `!important`, which would
  turn that round.
- They are a sheet apart from the colours', the one a theme change replaces.
- The builder's prompt (`build::SYSTEM`) names the variables and classes, and says to use them before writing its own.
  The starter drops its own styles.
- A gallery, an app like any other, shows each part in each state. `scripts/shot` takes it dark and light, beside `ui-gallery`.
- Apps there are already change wherever they style nothing themselves. The stand-up spinner before and after
  (`scripts/shots/apps`) shows how much.

**What says "no network" today** changes with `taloplex.fetch`: the builder's prompt, what Discuss tells its agent
(`applets::discussing`), `docs/reference.md`, and the shell's row in `AGENTS.md`. The builder's folder holds the page alone: it
needs `app.json` too, to list what the page uses, and Keep then keeps both.

**Checking.** The builder gets the `web_*` tools on its own app's draft (today `agent_mode::grantable`
leaves ottospace's pages out) and an app skill.

**What this does not stop.** An agent that runs as you (Discuss's, any task's; the builder is held to its folder) could edit an
app's data or `apps.json` directly. The same limit was accepted for `routines.json`. The box protects you from what an app
*shows* (a hostile PR title), not from its author.

## Your scenarios

Three of the last five start from something already in `~/code`. "Tried" means run on 2026-12-24; for PR Dashboard, 2026-12-29.

**PR Dashboard**, the first real test of all of it: `taloplex.fetch`, `taloplex.open`, `taloplex.tasks.propose`, then a
widget. Bryan: "streamline how i find PRs to review and my open PRs".

| Tab | Shows |
|---|---|
| To review | Asked of you or assigned to you; then the authors you put first; then the rest of the last 14 days, 10 a repository. Smallest first in each. A filter: Assigned to me |
| Mine | Ready to merge (approved, green, no conflict); needs you (red, conflicts, changes asked for, threads unanswered); waiting for a reviewer, and how long; drafts |

- **The repositories are edited in the app** and kept in its store, each shown or hidden on every tab. They are a part of the
  query, so no command or file is needed.
- Select a pull request for its details, **Open for review**, **Review** and its link: a click opens it beside, a ⌘click in
  your browser.
- **Open for review** (Bryan, 2026-12-30: "open the pr in a new worktree, so that the code city shows it, so i can review
  there") is the worktree, its code city and its changes, with no agent (`taloplex.reviews.open`).
- **Review** proposes a task at its head, with `xreview`. That skill fixes what it confirms on your own, and on another's
  only reports; the words say so too: no edit, commit, push or comment. Another's branch has no upstream here.
- Words from GitHub (a title, a name) are drawn as text and never put in the proposal: the number is enough.
- "Approved" is read from `reviews`: `reviewDecision` stays empty where no rule asks for a review.
- Tried, by `gh api graphql` on a busy repository: 50 open pull requests with checks and reviews took 4 s. `mergeable` was
  `UNKNOWN` for 35 of them: GitHub works it out once asked. Ask again after a few seconds, and never show `UNKNOWN` as ready.

**The review itself**, on another's pull request (decided). You read the change first; what `xreview` found waits until you want it.

1. The review opens on that pull request, its list and diffs, not the task's conversation. `xreview` runs behind it,
   changing no file there.
2. It ends: the review list's header says `7 findings`, or `No findings`, and nothing else happens. No focus moved,
   nothing scrolled, no toast, sound or needs-you, no mark in a diff or its margins.
3. You open them, when you are ready: a list, the worst first. ↵ goes to a finding's lines; Esc, back to the list; Esc
   there, to the file and line you were reading.
4. Each on a line of the diff has its draft comment: keep it, edit it or drop it. A kept one is a draft there, as one you
   wrote. One on no line of the diff is only listed.
5. **Submit review…** posts what you kept, as one review (100 comments at most, today's limit). Only you submit.

- There today (`docs/reference.md`, "Diff comments", "Review changes"): with `pr_threads` and `pr_post` on, drafts on a
  pull request's lines, kept on this Mac over new commits, and Submit review. `gp` makes a draft of words the agent gave
  in a thread or of a note.
- Nearest to it: the tour (`review_tour`), whose stops wait, unseen, until you start them. But it takes 12 at most, and is
  refused unless the review is open.
- To build:
  - the checkout knows its pull request by number. Today it is found by its branch's name or upstream (`prs::pick`), and
    this branch has neither: no base, no thread, no draft, no Submit;
  - the review opens as the task starts, and nothing later moves it;
  - a call for the agent to hand in findings (file, lines, how bad, why, the draft comment), kept though the review is
    closed. `xreview` uses it in place of its table;
  - the count, the list, the way back to where you were, and `gp` on a finding;
  - no turn's end of such a task is needs-you, before its findings are in or after. A question it asks is, and a run that
    failed;
  - `xreview`'s reviewers are CLIs of their own, started in that checkout. They too load no settings, hooks or MCP servers
    from it ([api.md](api.md), "Another's head is untrusted").

**Reviews: am I the top reviewer?** A third tab, everyone's reviews in one repository over the last 7 days, both to
pick. It takes the place of your `review-stats` script, so it has its columns, a row a person: total, approved, changes
requested, commented, dismissed, and lines (added and removed, each pull request once).

- **Ranked by** (decided) the pull requests a person reviewed, each once, their own and bots left out. The script's
  total is a column, to compare.
- Tried on a busy repository, 7 days: 5,686 reviews, of which 3,523 were on the reviewer's own pull request (an answer
  in a thread is a review to GitHub) and 1,532 were bots'. The orders differ: the first by total is not the first by
  pull requests.
- The script's way of reading holds: the last updated first, stopping past the window. It took 9 pages of 50, 900 KB,
  36 s and 9 of the 5,000 points an hour, all of it reads. A page is 100 KB, within `taloplex.fetch`'s limits.
- 36 s is too long to look at. So the app keeps what it read, and next time reads only down to what was updated since.
- A pull request with over 100 reviews (2 of 450) needs its other pages; the script leaves them out.

**Its widget: PR review trends**, `wide`:

- your place over the last 7 days and the first three, by the same rule;
- reviews you gave, by week, eight weeks;
- how long your own waited for a first review, from when each was opened or left draft: the median, by week;
- one line for today: "4 to review · 2 mergeable".

All four just fit; the wait goes first. The times are GitHub's own (`submittedAt`,
`ReadyForReviewEvent`), so nothing collects while it is closed. Tried: eight weeks of one person's, given and got, was
about ten pages of 50, 4 s for two. Kept, as above.

**Team review stats, the rest** (velocity, time, longer than a week). Who reviewed how much is PR Dashboard's now, and this
starts from what its Reviews tab keeps. A review counts as there; medians for time to first review and to merge. Read
`reviews`: `latestReviews` leaves most out.

**Drawing: Excalidraw in ottospace.** The real package (0.18.1, MIT). Tried in headless Chrome under an
app's limits (own origin, not secure, no network, strict policy): it loads and draws shapes made by code.

- 8.5 MB of script and 13 MB of fonts, so an app is a folder, not one file. It is built once, into a
  starter. Its fonts come from the folder; it also tries `esm.sh`, which is refused.
- A drawing is JSON with ids. So a comment can name the shape, not only the pixels, and "audit this" sends
  the diagram itself to `taloplex.ai.ask`; the answer comes back as notes on the canvas.
- Not tried: CEF, pen latency, and pasting pictures (the clipboard API needs a secure page).

**Flag audit: from `ff-matrix`.** Its page becomes the app, `build.py` the source. Tried: `collect` reads one
service's flags in 1.6 s.

- To change: a `--json` option (`collect` already returns the data), its styles from the folder in place of a
  CDN, `taloplex.store` in place of `localStorage`. The service picker is a source's choice.
- **Changes** now copies a prompt for you to paste. It becomes `taloplex.tasks.propose` on the flags'
  repo: edit cells, press, ↵, and an agent opens the pull request.

**Practice editor: ottospace's own.** The app is the problem, the timer and the results. The code is in the
native editor beside it (`taloplex.editor.open`), with your keys and vim. ▶ runs the tests and the app shows
what passed. For you, not for candidates: they would be on your Mac.

**Stand-up spinner: from `~/code/spinner`** (one file, 401 lines). `taloplex.windows` finds the meeting and reads
who is in it. Measured on 2026-11-12 ([zoom-ax.md](../1-initial-brainstorm/zoom-ax.md)): every name is readable
while Zoom's participants panel is open; the count always is. Closed, the app asks you to open it. You
drop rows that are rooms. ottospace's own reader has not been run on Zoom yet.

## Slices

1. **An app you can change in place**, behind `apps`: the Apps section, the pane in its box, `ready`, `store`, theme;
   Design: point at an element, say it, see the draft, Undo, Keep. Its app is your spinner, brought in by hand.
2. **Made in ottospace**: + with a sentence or a tool you have, the starter, the app skill.
3. **The design system**: the variables, plain HTML, the classes, the prompt, the gallery.
4. **Permissions, and `taloplex.fetch`**, the first to need one. PR Dashboard starts here: its three tabs, the filter, its
   repositories.
5. In this order (decided 2026-12-30), each its own pull request:
   - **`taloplex.open`**: a pull request's link, beside or in your browser;
   - one permission dialog as an app opens, and what it needs on its row's hover;
   - a repository's app: your answers hold in all its worktrees, while its files are the same;
   - **Comments on an app**: the outline, the box in place, the model and ⌃G; then threads and your conversations;
   - **`taloplex.reviews.open`**: Open for review. Another's head runs nothing first ([api.md](api.md)).
6. **`taloplex.tasks.propose`** with a pull request: Review; then its findings, kept aside until you open them. PR Dashboard
   is whole.
7. **Widgets on Home**, PR review trends first.
8. The rest of the team review stats, on `taloplex.fetch`; then `taloplex.source`, and `ff-matrix` as an app.
9. `taloplex.windows`: the spinner reads Zoom.
10. Folders of files, `taloplex.ai.ask`, and Excalidraw.
11. Point and talk in one gesture. (Before it, dictation works once the box has the keyboard.)
12. The version slider, and data copies.
13. `taloplex.editor` and ▶: the practice app.
14. A strip of the app's own knobs (`--row-gap`): drag, no model.

1 and 2 are built. **Home** itself (its layout, the house, ⌘⇧H) is a step apart, any time before 7: it needs no app.

**Passes if**, over 20 real comments, the median from ↵ to changed pixel is under 5 s, filter and scroll
hold, and the spinner runs your stand-ups the next week.

Pointing is built so that web panes can have it later; it does not wait for them.

**Not planned:** sharing, a store, npm builds, apps that run unseen, app-to-app calls, variants side by side.

## Design as built

What differs from the above, 2026-12-24:

- One line at the pane's foot, not a box at the part; no voice gesture.
- **The top bar's Comment is the one way in** (2026-12-26): an app's header has no 💬 of its own. Esc in the line leaves.
- **Pointing is comment mode, the one there is** (Bryan, 2026-12-24: "the same comment experience as everywhere else"),
  started by the line's 💬 as by a composer's. Over an app it sees the page's elements (`__ottoAt`: those under the
  pointer), so any 💬 does. The top bar's on an app opens its Design about that part, and files no task (Bryan, 2026-12-26: it
  had filed one against a repository, its agent told nothing of apps); the new-task box and a conversation get the
  app's file and the element's selector.
  A page's words are quoted as content.
- **No copy of the data as you enter:** a draft writes the app's real store, and Discard does not put it back.
  It comes with slice 12.
- Only what you changed yourself is held over a change: typed text, opened details, scroll. A tick is held by its
  element's id alone. After a draft that hung or crashed, nothing is: its page is opened anew.
- Before is a press, not a hold. Every change loads the page again, style alone too.
- A commit a comment, once its turn is over and it drew, at `refs/ottospace/draft`: no branch of yours.
- The builder is `claude` on Sonnet with Read, Edit and Write alone, in a folder with the draft's file alone.
  Tried: reads and writes outside it were refused.
- Tried on the spinner, two runs of three comments, ↵ to the first draft that drew: 1.4 to 3.9 s, median 2.9 s
  (about 1.5 s where one edit did and the file was read before). "Add a list of who already went" took four edits:
  its last drew at 7.4 and 7.9 s.
- Pointed at, with words that name nothing ("make this square", "put a thin white ring round this"), one run of three:
  each changed the part meant, the first draft 1.9 to 2.9 s after ↵.

**Made in ottospace**, 2026-12-25:

- + opens the new-task box, for an app (its name, where it lives, its builder's model; a line in the section, then a dialog, until 2026-12-29), and what it makes opens in Design: one place to make and to
  change an app, no conversation beside it. The first change is asked for you.
- A file only, not a folder, nor "like `~/code/ff-matrix`" in the line. What the box refused is not listed: the
  builder reads the page and says what no longer works.
- No app skill: the builder's prompt says what `taloplex` has.
- An app's name is its page's `<title>` where `app.json` gives none, so a change to it renames the app.
- Tried with the real builder, one run each, seconds from ↵ to the first version drawn: a tea timer 10.8, a day's list
  12.2, the spinner's own file made to run here 12.3 and 13.5 (its names kept by `taloplex.store`; it said that names
  in a link no longer work). The Mac was busy (a load of 70 to 290).

## Where the three disagreed

| Question | Opus | Fable | Astra | Taken |
|---|---|---|---|---|
| Commands as sources | yes, in the PoC | yes, commands only | not yet: it is unattended code | Fable's. Else each app needs Rust, or an agent run per refresh |
| Showing a change | swaps after your comment | the same | you click Use | swaps, in Design only |
| Widgets | the page, small | a native card | a native card | the page: a card goes stale while its app is closed |
| First extra after pointing | live drafts | live drafts | knobs | drafts; at 2 s a comment, knobs can wait |
| PoC app | PR reviews | PR reviews, spinner | drawing | the spinner: it exists, so the PoC is all loop |
| Pages reading windows | no | no | a yes or no only | yes, read only, by app: Bryan asked, 2026-12-24 |

One call against all three: in Design the app uses your **real** data, copied as you enter. They wanted a
throwaway copy; then what you draw while designing would be lost at Keep. Discard offers the copy back.

## Yours to decide

1. **Commands an agent wrote, run on a timer after one approval.** Recommended, with the limits above.
   No: `ff-matrix` needs a call built in Rust.
