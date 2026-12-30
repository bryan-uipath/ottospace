# The home page

`site-src/build.sh` builds the code city and the home page into `site/`: `index.html`, `site.js`, `panes.js`, `city.js` and
`city-wasm.js`, from here and from the app's own sources in `crates/`. Never edit those five. **Merging a change to
`site/` publishes it.** `node site-src/build.mjs` builds the page alone.

Needs Node, Python 3, the `wasm32-unknown-unknown` target and wasm-bindgen 0.2.130 (`WASM_BINDGEN` names it).

| File | What it is |
|---|---|
| `src/page.html`, `src/style.css`, `src/site.js` | The page, the hero, the flight, the status bar, ⌘J |
| `src/demos.js` | The five windows and the call; loaded when the first is near, each built as it nears |
| `src/chat.css` | The only changes to the app's conversation page |
| `city.js` | Shows a still, then swaps in `city-wasm.js`; goes back to the still if WebGL is lost |
| `city-wasm/` | The app's renderer for WebGL2: `build.rs` copies `boxes_gpu.rs`, `city_gpu.rs` and `city_text.rs` and stops if a line it swaps has changed (CI checks that it compiles: `site-city.yml`); `data.py` writes this repository's paths, line counts and commit times and types (no subject or author) |
| `check/` | `shot.mjs` (pictures, errors, overflow), `poke.mjs` (clicks every button), `type.mjs` (types in each demo; the call's tabs), `scroll.mjs` (the city's largest step), `readme.mjs` (takes README's pictures) |
| `../site/city-*.jpg`, `share.jpg` | The still under the city, and the link preview: pictures of the live city, by `check/stills.mjs`. Newer history moves the buildings: after a rebuild take them again, set `ROOFS` in `city.js` to what it prints, and build again |

- Conversations are the app's own `page.html`, `page.js` and CSS, in an iframe, fed made-up events. Reports use the app's report CSS.
- The city holds its place and turns only with the scroll (`TURN` in `site.js`); on a phone it scrolls away with the first screen.
- Each demo has its app scenario, with the page's content: `scripts/shot site-bug site-fleet site-routines site-personas site-review`, and `site-city` for the hero.
- There is one city canvas. The review window borrows it (`lend` in `site.js`) while it shows.

## Measured

Chrome, local server, 2026-12-24, before the scroll and overlay were reworked. Phone: 390 px at 3x, CPU slowed 4x, 1.6 Mbps, 150 ms; six runs on a busy machine.

| | Phone | Desktop |
|---|---|---|
| LCP (the still) | 660-680 ms | 80-92 ms |
| TBT, all | 153-179 ms; 0 before the city loads | 0-18 ms |
| CLS, load / scroll | 0.0001 / 0 | 0.0055 / 0.0014 |
| City live | about 7.4 s | 0.6-0.8 s |

## Still differs from the app

- Window chrome, lists, terminal, diff and the bug's web page are HTML rebuilds; only conversations and reports are the app's code.
- The hero's question card is the site's own, simplified.
- The agent's cursor and the agents over the city are drawn by hand.
- The review's city lights files, names them and draws beams; as the app's, the stop's number stands on its building. The app's glass boxes on a cyan footprint and its commit bars are missing.
- Working agents over the city carry their task's name; the app says what the call is doing.
- Routine rows name the runner and the title shows the schedule; the app does neither.
- The sidebar is pinned beside the panes, with no hover cards or menus. Snooze, Stop, Project, Edit, Only changes, +, and pin do nothing.
- The conversation's faintest grey is lighter, for contrast. On a phone it is zoomed 1.2x, with no key hints or Chat/Terminal switch.

## Not verified

Safari, Firefox, a real phone, real touch on the city, a hidden tab, a screen reader.
