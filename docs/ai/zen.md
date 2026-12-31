# Zen: the focused pane alone

⌘⇧↵ shows the focused pane alone over the whole display; again, all is back. Asked for as "a 'zen
mode' that just makes the current pane full screen, and a way to exit out".

- **A view.** `Model::zen` names the pane; the split tree is untouched, so nothing can come back
  wrong. The shell draws `drawn_panes` (the one) instead of `shown_panes` (the tab's). Hidden
  panes are not laid out: their terminals keep their size, their agents run on, and a web page rests as
  one behind a tab does.
- **The whole display**, through `FillDisplay`. If zen filled it, its end puts the window back, and
  `layout.json` does not keep it.
- **The way out is always on screen**: a button in the pane's header, which grows to the top row's height
  to clear the window's lights. An app's title bar covers its header while live, so there a row
  above it has the button. Esc is not a way out: it stops an agent, and vim needs it.
- **It follows your focus**: ⌘], ⌘⌥ arrows, ⌘J, ⌘P. At the edge an arrow stops: the rails are hidden.
- **It ends when it would hide what you opened**: a split, the sidebar, the drawer, the zoomed-out canvas,
  a name typed on the top row (Rename Tab). Also when the window leaves the display, or no pane is left.
- **An agent's pane or tab opens behind it**, and takes no focus, nor the keyboard from a live app. Its
  sidebar, new-task box or `enter` is refused: `the user is in zen`.
- **Distraction free** (the owner): no needs-you count in the header; ⌘J still goes to what's next. Cards
  of the app's news (a meeting's, the settings', a start's: `Kind::waits_in_zen`) wait until it ends, their time not
  running. Answers to your own step, failures and unsaved work still show. A meeting's system
  notification is macOS's and stays as `calendar_notify` says; a card whose meeting ended meanwhile is in Past
  Notices.
- **In ⌃G's editor** (a message, the new task) it shows that editor alone, for a longer brief: its text in a
  column a page wide, over any pane's zen. ⌘⇧↵ or the button puts it back where it was; ⌃G, ⌘S or Back puts the
  text back and ends it. It ends too when the keyboard goes under it.
  In a pane already in zen there is nothing to widen: ⌘⇧↵ leaves, as that pane's button always does. A comment's editor has none: it stays
  beside the lines it is about.
- The key is iTerm's Maximize Active Pane. In the new-task box itself it stays "for later".

Limit: in an app pane the app is in front, so macOS brings back its menu bar and the Dock
([fill-display.md](fill-display.md)).
