# Window layouts: which windows are there decides

Proposal, 2026-12-23, not built. Distilled from three independent ones (GPT 6.3 astra, Opus 5.6, Fable 5.2) on Bryan's
asks: "visualize the layout and slots, and make sure the filtering is right and general enough"; "for slack - i might want it
fullscreen _unless_ i pop out a window, and then have it side-by-side"; "similar for chrome in popping out devtools".

## The rule

- A **place** is a part of the display and a filter: which window goes there.
- An **arrangement** is a few places. It applies when **every place finds a window of its own**.
- Of those that apply, the one with the most places wins, then the most filters. None applies: the front window **fills** the display.

So "fullscreen unless I pop one out" is one saved arrangement: the pair. Without the pop-out it cannot be filled, and Slack fills.
The number of open windows, today's key, goes: three browser windows and DevTools is "DevTools is here", not "four windows".

**"Any other window"** is a place with no filter. It takes the frontmost window on the rail's display that no filter of that app
names. Main windows of Slack and Chrome are this: their titles follow what is in them.

A place with a filter takes only what that matches. (Today it takes a leftover window, which hides a wrong filter.)

| App | Saved | Alone | With it |
|---|---|---|---|
| Slack | any other ⅔ · any other ⅓ | fills | side by side, whatever popped out; the bigger window stays in the bigger place |
| Chrome | any other ⅗ · title starts `DevTools - ` ⅖ | front window fills, however many are open | the frontmost browser window beside DevTools; the rest stay put |
| Zoom | one each for meeting, meeting + chat, share + meeting | the meeting fills | the fullest one that can be filled |

```json
"com.google.Chrome": [
  { "places": [ { "at": [0, 0, 0.6, 1] }, { "title": "DevTools - *", "at": [0.6, 0, 0.4, 1] } ] } ]
```

## Seeing it

Right-click the icon. The map and matches are live, and come from the same core function as the click: they cannot disagree.

```
┌ Chrome ─────────────────────────────────┐
│ ┌────────────────┬──────────┐           │
│ │       1        │    2     │  applies  │
│ │                │          │  now      │
│ └────────────────┴──────────┘           │
│ 1 Any other window          takes 1 of 3│
│   ✓ Pull requests         (frontmost)   │
│   · Calendar   · Docs                   │
│ 2 Title starts "DevTools - "     1 open │
│   ✓ DevTools - example.com              │
│                                         │
│ Otherwise: the front window fills       │
│ [Save layout]  [Put back]  [Forget]     │
└─────────────────────────────────────────┘
```

- The pointer on a row lights that real window's border, with the save's surge.
- **Too tight**: "0 open", the windows with no place listed under it, and **Use for 2**: the filter becomes what the two titles
  share (`DevTools - a.com`, `DevTools - b.com`: `DevTools - *`).
- **Too loose**: "takes 1 of 2", both listed, the taken one ticked.
- A click on a filter offers: any other window, starts with, is, contains, its id, leave windows like this alone. Each says how many it matches now.

## What a save writes

The first that fits: the window's id, if it is the only one with it; no id and its title, beside a twin with an id (Zoom's share);
its title, for a dialog or panel (Zoom's chat); a known one (Chromium's `DevTools - *`); any other window. Never an ordinary window's exact title: one look
cannot say which part of it will last. Saved again with the same windows: new sizes, the same filters.

## Where the three differed

| Question | Chosen | Instead of |
|---|---|---|
| Which applies | Every place filled | Most places filled (Fable): leaves holes |
| Several match | The frontmost, and the map says so | Asking each time (astra): a click should not become a question |
| A place that may be empty | Not yet | Optional places (astra) |
| Resizing | Move the real windows, save again | Dragging the map (astra) |

## Slices

1. The rule, what a save writes, the live map (read-only). Old entries are read, their `windows` ignored.
2. Changing filters: the choices, Use for 2, leave alone.
3. The snap key.

## Weakest points

- **Zoom's combinations.** Share, chat and participants make up to eight, each saved once while it is open. If more than about four are
  needed in use, add places that may be empty, with neighbours taking their room.
- **Frontmost is a guess** for Chrome: macOS does not say which window DevTools belongs to. The wrong one: bring the right one forward, click again.
- **Slack's Preferences** counts as "any other": Slack goes side by side with it, until slice 2's "leave alone".
