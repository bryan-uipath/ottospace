# Apps: small tools you build and change inside ottospace

A proposal, 2026-12-24. Built so far, behind `apps`: the section, +, the pane, `ready`, `store`, the theme, and
Design with pointing (`docs/reference.md`, "Apps"; "Design as built", below). Merged from three brainstorms, three rounds each
([opus](brainstorm-opus.md), [fable](brainstorm-fable.md), [astra](brainstorm-astra.md)).

Bryan: "bespoke, standalone apps that you can build and access in ottospace". Then the test that
decides: "it should be much faster and easier to iterate _in ottospace_ than outside".

## In short

- **The loop is the product, not the container.** Point at a part of the running app, say the change,
  see it in place about two seconds after you send it, keep or undo it.
- An app is a small folder of web files in its own git repo. The page has no network and no logins. What it needs from
  outside, ottospace fetches with a command you approved.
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
folder on Apps, or name it in the + line ("like `~/code/ff-matrix`"). It is copied, never moved or changed:

- It opens at once in the app's box. A tool that needs nothing from outside is an app already.
- What the box refused is listed for the builder, which swaps each part for its `otto` call:

| The tool uses | Becomes | Of 39 pages |
|---|---|---|
| nothing outside | as it is, plus `otto.ready()` | 20 |
| `fetch`, a local server | `otto.source`, or none | 9 |
| scripts or styles from a CDN | files in its folder | 8 |
| `localStorage` | `otto.store` | 7 |
| `navigator.clipboard` | `otto.tasks.propose`, or a plain copy | 4 |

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

**Home.** Pin an app to Welcome and its page shows there at widget size, three at most, live only
while Welcome shows. No badge, no sound. A click opens it whole.

## How it is built

```
~/.ottospace/apps/<id>/        git: app.json (name, model, uses), index.html, its files
~/.ottospace/app-data/<id>/    what it stored, and copies of it
~/.ottospace/apps.json         approved sources: ottospace's record
```

**Pane.** `Page::App` on `cef_pages` (`Kind::App` is another app's window).

**Drafts are commits.** After each finished edit ottospace commits to a `draft` branch and serves that
commit, never a file half written. Keep moves `main`. Undo, versions and "last good" are then all git.
ottospace's git runs none of the repo's hooks or filters.

**A draft shows only if** it calls `otto.ready()` in 2 s, with no error and no refused request.
ottospace checks this itself; the agent's word is not enough. A failure goes to the builder.

**The page's box.** Each app has its own origin, `ottospace://app-<id>/`. Today's local pages are close but
too open for this. Each of these is closed for apps:

- They share one origin and one in-memory context (`local_context`).
- They may load public `https:` images, styles, fonts and media (`report_loads`), each a way to send data out.
- A clicked link opens your browser with whatever address the page wrote (`on_before_browse`,
  `on_before_popup`). An app's link shows its address and asks.

**What the page may call** is in [api.md](api.md): `otto.store`, `otto.source`, `otto.windows`, `otto.ai.ask`,
`otto.tasks.propose`, `otto.editor`. They go over the conversation page's transport (marked console lines,
a closed set parsed in the core).

**Sources, so that no app needs new Rust.** `app.json` names a command:
`["gh", "pr", "list", …, "--jq", …]`. ottospace runs it, never the page.

- You approve the exact command once. Page edits never ask again; a changed command does.
- No shell. The page picks from choices you approved, never free text. JSON out; 60 s and 1 MB at most;
  60 s apart at least; only while the app shows. Design reuses the last output.
- Precedent: machine providers are the user's own argvs that print JSON (`settings::Provider`). The
  difference is that an agent writes this one: hence the approval.
- Approval is consent, not a sandbox: `gh api` can also write, and the command runs as you.

**Checking.** The builder gets the `web_*` tools on its own app's draft (today `agent_mode::grantable`
leaves ottospace's pages out), an app skill, and a small stylesheet that matches the UI.

**What this does not stop.** The builder runs as you: it could edit an app's data or `apps.json`
directly. The same limit was accepted for `routines.json`. The box protects you from what an app
*shows* (a hostile PR title), not from its author.

## Your scenarios

Three of the five start from something already in `~/code`. "Tried" means run on 2026-12-24.

**Team review stats** (counts, velocity, time). Tried on a busy repository:

- One `gh pr list` with a `--jq` filter gives 300 pull requests with every review in about 20 s, an eighth of
  the unfiltered size.
- 300 pull requests can be a week there. So the app keeps each read in its store, by pull request, and its
  history grows. Not opened for a week, it has a gap, and says so.
- `latestReviews` leaves most reviews out: use `reviews`.
- **A raw count would mislead:** it holds people's reviews on their own pull requests. Proposed: count a person
  once a pull request, never on their own; medians for time to first review and to merge.

**Drawing: Excalidraw in ottospace.** The real package (0.18.1, MIT). Tried in headless Chrome under an
app's limits (own origin, not secure, no network, strict policy): it loads and draws shapes made by code.

- 8.5 MB of script and 13 MB of fonts, so an app is a folder, not one file. It is built once, into a
  starter. Its fonts come from the folder; it also tries `esm.sh`, which is refused.
- A drawing is JSON with ids. So a comment can name the shape, not only the pixels, and "audit this" sends
  the diagram itself to `otto.ai.ask`; the answer comes back as notes on the canvas.
- Not tried: CEF, pen latency, and pasting pictures (the clipboard API needs a secure page).

**Flag audit: from `ff-matrix`.** Its page becomes the app, `build.py` the source. Tried: `collect` reads one
service's flags in 1.6 s.

- To change: a `--json` option (`collect` already returns the data), its styles from the folder in place of a
  CDN, `otto.store` in place of `localStorage`. The service picker is a source's choice.
- **Changes** now copies a prompt for you to paste. It becomes `otto.tasks.propose` on the flags'
  repo: edit cells, press, ↵, and an agent opens the pull request.

**Practice editor: ottospace's own.** The app is the problem, the timer and the results. The code is in the
native editor beside it (`otto.editor.open`), with your keys and vim. ▶ runs the tests and the app shows
what passed. For you, not for candidates: they would be on your Mac.

**Stand-up spinner: from `~/code/spinner`** (one file, 401 lines). `otto.windows` finds the meeting and reads
who is in it. Measured on 2026-11-12 ([zoom-ax.md](../1-initial-brainstorm/zoom-ax.md)): every name is readable
while Zoom's participants panel is open; the count always is. Closed, the app asks you to open it. You
drop rows that are rooms. ottospace's own reader has not been run on Zoom yet.

## Slices

1. **An app you can change in place**, behind `apps`: the Apps section, the pane in its box, `ready`, `store`, theme;
   Design: point at an element, say it, see the draft, Undo, Keep. Its app is your spinner, brought in by hand.
2. **Made in ottospace**: + with a sentence or a tool you have, the starter, the app skill.
3. `otto.source`, and the review stats.
4. `otto.windows`: the spinner reads Zoom.
5. `otto.tasks.propose`, and `ff-matrix` as an app.
6. Folders of files, `otto.ai.ask`, and Excalidraw.
7. Point and talk in one gesture. (Before it, dictation works once the box has the keyboard.)
8. The version slider, and data copies.
9. `otto.editor` and ▶: the practice app.
10. Widgets on Welcome, the review stats first.
11. A strip of the app's own knobs (`--row-gap`): drag, no model.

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
  It comes with slice 8.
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
- No app skill: the builder's prompt says what `otto` has.
- An app's name is its page's `<title>` where `app.json` gives none, so a change to it renames the app.
- Tried with the real builder, one run each, seconds from ↵ to the first version drawn: a tea timer 10.8, a day's list
  12.2, the spinner's own file made to run here 12.3 and 13.5 (its names kept by `otto.store`; it said that names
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
   No: the review stats and `ff-matrix` each need a call built in Rust.
2. **What counts as a review?** Proposed: one a person for each pull request, never on their own.
