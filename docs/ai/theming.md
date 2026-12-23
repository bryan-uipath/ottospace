# Theming: colour themes, from VS Code's

Status: a design, nothing built. Written 2026-12-23 against `main` 6d3b21d40. Six decisions wait for
Bryan (last section).

Asked for by Bryan: theming, with VS Code's themes as the start, since VS Code extensions may be
supported later. This note is colour themes alone: no extension code runs, no icon themes, no fonts.

## In short

- The core names colours (`Token`), a `Theme` gives them values, the shell looks them up as it draws.
  Most call sites (`rgb(theme::MUTED)`) stay as they are.
- A VS Code theme colours what VS Code has: grounds, text, lines, accent, code, the terminal's 16
  colours. What ottospace means by a colour (needs you, running, done, whose task) stays ours, in a
  dark and a light set.
- Theme files are incomplete and sometimes loud, so each token has a chain of keys, a rule it must
  pass, and a colour derived from the theme's own ground and text when none does.
- Dark themes come first. Light needs more: our state colours fail on white, and so do programs
  in a terminal set to dark.

## What is there today

| Surface | Its colours | Follows `theme.rs`? |
|---|---|---|
| Native UI | `theme::X`: 1,337 colour uses in 75 files, 978 of them exactly `rgb(theme::X)` | yes |
| Its exceptions | hex in `city_gpu.rs`, `city.rs`, `curtain.rs`, `viewer.rs` (`FLOOR`, `ONLY_ME`), `bug.rs`, `comment.rs`, `finish.rs` (`DONE`), `progress.rs`; 22 `black()`/`white()` veils and shadows | no |
| Terminal | `palette.rs`: text and ground from `theme`, its own 16 ANSI colours; the 256 cube is xterm's | half |
| Code | `highlight::colour`: 11 `Token`s onto UI tokens, e.g. a keyword is `VISUAL` | yes, by look |
| Conversation page | `mockup.css`'s 16 colour variables, written by hand, and rgba copies of them: 122 literals in the two stylesheets | no: its brand is `#22d3ee`, the app's `#00b8db` |
| Code city | `city_gpu.rs`'s tones, `city_colours.rs`'s hues at a fixed lightness, `city_kinds.rs`, `strata.rs`, `review.rs` | ground and lit only |
| Routine reports | `routines::REPORT_CSS`, copied into each report; drawn clear over the pane | no |
| A phone's page | `ottospace-remote/src/page/index.html`: the conversation's variables, with a light set already | no |
| The worker's window | `look.rs`: a mirror of 12 tokens | no |

The task's grep found 3 literals because most are written `rgb(0x…)` in forms it did not match, or
sit in core and CSS. The conversation page draws code in one colour: it has no highlighting to theme.

## 1. A theme at run time

**Names in the core, values in a `Theme`.** The constants keep their names and change type:

```rust
pub enum Token { Background, Raised, /* … */ }
pub const MUTED: Token = Token::Muted;           // was u32
pub struct Theme { kind: Kind, ink: [u32; Token::COUNT], ansi: [u32; 16], identity: [u32; 8] }
impl Theme { pub const DARK: Theme = /* today's values */; }
```

The functions that choose (`accent(mode)`, `task(group)`, `station(..)`) return a `Token`. They stay
pure and their tests hold: they assert which token, not which hex.

**The shell resolves.** `crate::look::rgb(Token)` takes the place of `gpui::rgb` in the 69 files that
import it, so `rgb(theme::MUTED)` compiles unchanged. The 359 other uses (a `u32` parameter, a mix)
change by hand; the compiler finds each one.

**Who holds it.** The model holds the theme in use. The shell reads the file and sends
`Action::ThemeRead { text, .. }`; the core parses it (`theme_vscode::read`, pure, on `serde_json`) and
answers `Effect::ApplyTheme`. The shell then sets a thread-local `&'static Theme`, a mirror for
drawing only, as `config::set_live` is for settings. Work on another thread (the city's picture) takes
the theme with its job, never from the thread-local.

*Not chosen:* a global in the core (hidden state, and tests run side by side); `&Theme` passed to every
builder (1,337 sites, for nothing the lookup lacks); GPUI's `Global` (the free functions in `ui/` have
no `cx`).

**Cost per frame.** Measured in a loop on an M4 Pro: a constant 0.5 ns, the thread-local and index
0.3 ns (both are noise), `config::live()`'s lock and `Arc` clone 8 ns. At 20,000 lookups a frame, more
than a full terminal needs, that is under 0.02 ms for the first and 0.16 ms for the last. Use the
first. `scripts/bench` proves it in the slice.

**Switching live.** `ApplyTheme` sets the mirror and asks for a frame. What keeps a colour must hear:

| Kept | How it changes |
|---|---|
| Views, shaped lines | drawn again each frame; GPUI's glyph masks hold no colour |
| Code colours (`syntax`, `recolour`) | nothing to do: they keep `highlight::Token`s, not colours |
| Terminal cells, scrollback too | nothing to do for named and indexed colours; a program's 24-bit ones stay |
| City pictures | `Key` gains the theme's number, so each is made again once |
| Pages | a new variable set (section 5) |

A built `&'static Theme` is leaked at each load, under 500 bytes; only a changed file or a new choice
loads one. No fade between themes: all at once.

## 2. Tokens: a role or a look

| Named for | Tokens |
|---|---|
| A role, good as is | `BACKGROUND`, `TEXT`, `MUTED`, `BORDER*`, `SCROLL_THUMB*`, `SELECTED`, `SELECTION`, `ERROR`, `RECORDING`, `MEETING*`, `ARMED`, `MERGED`, `CODE_PUNCTUATION`, `AGENT_*` |
| A place, also a role | `RAISED`, `WELL`: in a light theme "raised" may be darker than the ground. The name can stay, meaning "chrome" |
| A mode, but used for more | `SNEAK` is needs you, warnings, meetings and a function's name. `PICK` is done, added lines and strings. `PRIMARY` is the primary button, running, network calls and JSON keys. `VISUAL`, `INSPECT`, `APP`, `MARK` also colour code |

The third row is what blocks theming: one value cannot be both Dracula's accent and "running". Split,
each new token starting at today's value, so nothing changes on screen:

| New token | From | Its uses |
|---|---|---|
| `NEEDS_YOU` | `SNEAK` | `task`, `pulse`, `AGENT_ACT` |
| `WARNING` | `SNEAK` | notices, `level` |
| `RUNNING` | `PRIMARY` | `task`, `pulse`, `station` |
| `ACCENT` | `PRIMARY` | the primary button, links, normal mode's line |
| `DONE` | `PICK`, `finish::DONE` | `task`, Done's seal. `finish::DONE` is `#34c38f`: a visible change, so in a later slice |
| `ADDED`, `REMOVED`, `MODIFIED` | `PICK`, `ERROR`, `review.rs` | diffs; the city keeps its brighter ones |
| `SYNTAX_*`, one per `highlight::Token` | as `highlight::colour` | code alone |
| `ON_ACCENT` | `BACKGROUND` | words on a filled button |
| `SHADOW`, `VEIL`, `SHEEN` | `black()`, `white()` | a dialog's shadow, its dim, the light on its top edge |

Mode names stay for the mode's own accent. `SHEEN` matters in light: white at 7 % shows nothing there.

**Light.** `Theme::LIGHT` is made by hand, as `DARK` was. Beside values it needs: shadows softer,
hover darkening where it lightens now, alpha tints (162 `opacity` calls) looked at one by one in
`ui_gallery`, and the window's `NSAppearance` set to match so AppKit's menus and sheets agree.

## 3. Mapping a VS Code theme

### Reading it

- JSON with comments and trailing commas: a small stripper in the core, then `serde_json`.
- `include` names another file, one after another (Dark Modern → Dark+ → Dark). The shell reads them,
  the core merges.
- Light or dark comes from `uiTheme` in the extension's `package.json`: none of the four files tried
  says it itself. A lone file: by its ground's luminance.
- A colour is `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`; one with alpha is laid over the ground at load.

**A missing key is common.** Dark Modern names 152 colours but no `terminal.ansi*` and no selection:
VS Code fills those from defaults in its code. So the 16 ANSI defaults, dark and light, are copied from
VS Code (MIT, credited); every other gap is derived from the theme's ground and text.

### `colors` to tokens

First key that is present and passes; else derived. "Mix n %" is n % text over ground.

| Token | Keys, in order | Rule | Else |
|---|---|---|---|
| `BACKGROUND` | `editor.background` | opaque | the theme is refused |
| `TEXT` | `foreground`, `editor.foreground` | 4.5:1 | ours for its kind |
| `RAISED` | `sideBar.background`, `editorWidget.background` | | mix 5 % |
| `WELL` | `input.background`, `editorWidget.background` | | mix 3 % |
| `SELECTED` | `list.inactiveSelectionBackground`, `list.hoverBackground`, `list.activeSelectionBackground` | 1.08:1 or more | mix 12 % |
| `BORDER` | `sideBar.border`, `panel.border`, `editorGroup.border` | under 2:1 | mix 12 % |
| `BORDER_STRONG` | `input.border`, `dropdown.border`, `editorWidget.border` | under 2:1 | mix 25 % |
| `MUTED` | `descriptionForeground`, `sideBar.foreground`, `tab.inactiveForeground` | 4.5:1 | mix 65 % |
| `ACCENT` | `textLink.foreground`, `focusBorder`, `button.background` | 3:1 | ours |
| `ERROR` | `errorForeground`, `editorError.foreground` | 4.5:1 | ours |
| `SELECTION` | `terminal.selectionBackground`, `editor.selectionBackground` | 1.08:1 or more | mix 25 % |
| Terminal ground, text | `terminal.background`, `terminal.foreground` | | `BACKGROUND`, `TEXT` |

`list.activeSelectionBackground` is last on purpose: many themes make it a loud fill with its own text
colour, and ours sits under ordinary text. A colour short of its ratio moves in lightness (OKLCH), its
hue kept, until it passes. Text must pass on `RAISED` and `SELECTED` too, not on the ground alone.

### Tried on three themes

Run with a throwaway script on the published files: VS Code 1.151.1's Dark Modern, Dracula 2.25.1,
GitHub Light Default 6.8.0. Contrast with the ground in brackets.

| Token | Dark Modern | Dracula | GitHub Light |
|---|---|---|---|
| `BACKGROUND` | `#1f1f1f` | `#282a36` | `#ffffff` |
| `TEXT` | `#cccccc` (10.3) | `#f8f8f2` (13.4) | `#1f2328` (15.8) |
| `RAISED` | `#181818` | `#21222c` | `#f6f8fa` |
| `WELL` | `#313131` | `#282a36` | `#ffffff` |
| `SELECTED` | `#343434` derived | `#353747` | `#eceef0` from alpha |
| `BORDER` | `#2b2b2b` | `#41434d` derived: its `#bd93f9` is 5.9:1 | `#dfe4e9` from alpha |
| `BORDER_STRONG` | `#3c3c3c` | `#191a21`, darker than the ground | `#d1d9e0` |
| `MUTED` | `#9d9d9d` (6.1) | `#7f90c4` (4.5), moved from `#6272a4` (3.0) | `#59636e` (6.1) |
| `ACCENT` | `#4daafc` (6.7) | `#6272a4` (3.0) | `#0969da` (5.2) |
| `ERROR` | `#f85149` (4.9) | `#ff5555` (4.5) | `#d1242f` (5.2) |
| `SELECTION` | `#4a4a4a` derived | `#44475a` | `#bbdfff` from alpha |
| ANSI | 0 of 16: VS Code's | 16 | 16 |

What it taught:

- **Loud lines.** Dracula's panel border is bright purple. VS Code draws one; we draw dozens. Hence the
  2:1 ceiling.
- **`MUTED` is our most used colour** (370 uses) and themes are weakest there. Even moved, Dracula's is
  3.7:1 on `SELECTED`: hence the rule to test on every ground.
- **Dracula's accent is dull**: the purple people know it by is under no key we read. Fine for a
  first version; a theme's "accent" is not a thing VS Code has.
- **Low contrast can be the design.** Solarized Light's text is 4.1:1 and its comments 2.5:1. The rules
  would darken it. That is decision 4.

### `tokenColors` to code

For each `highlight::Token`, ask the theme for one TextMate scope: the longest matching selector wins,
of equals the last. Selectors with a space (`source.json string`) are skipped at first.

| `Token` | Scope asked | Dark Modern | Dracula | GitHub Light |
|---|---|---|---|---|
| `Keyword` | `keyword` | `#569cd6` | `#ff79c6` | `#cf222e` |
| `Type` | `entity.name.type` | `#4ec9b0` | `#8be9fd` | `#953800` |
| `String` | `string.quoted` | `#ce9178` | `#f1fa8c` | `#0a3069` |
| `Number` | `constant.numeric` | `#b5cea8` | `#bd93f9` | `#0550ae` |
| `Comment` | `comment` | `#6a9955` | `#6272a4` | `#59636e` |
| `Key` | `support.type.property-name` | `#9cdcfe` | `#8be9fd` | `#0550ae` |
| `Function` | `entity.name.function` | `#dcdcaa` | `#50fa7b` | `#6639ba` |
| `Punctuation` | `punctuation` | none: `TEXT` | none: `TEXT` | none: `TEXT` |
| `Added`, `Removed`, `Hunk` | none | ours | ours | ours |

Diffs stay ours: Dark Modern's `markup.inserted` is its number colour and `markup.deleted` its string's,
so red and green would be lost.

**What will not match VS Code.** Our grammars say less than TextMate: `if` and `fn` are both `keyword`
(VS Code's Dark Modern has `if` purple, `fn` blue), and variables and operators are plain, where it
colours variables `#9cdcfe`. `Token::Variable` and `Token::Operator` are a later slice; `if` apart from
`fn` needs queries of our own. `semanticTokenColors` is ignored: we run no language server. Bold and
italic (`fontStyle`) are ignored at first.

## 4. What VS Code has no word for

Task state, task identity, modes, dial stations, meetings and the city's kinds. They are ottospace's
language: "amber needs you" must not change with a theme. So they come from ours, by kind, dark or
light, and a theme cannot set them.

**On dark themes they hold.** Against Dark Modern and Dracula every state colour passes 4.5:1 but the
two meant to recede (captured 3.4 and 3.0, on hold 2.1 and 1.8). Identity colours: 4.8:1 at worst.

**On white they fail.** Amber 1.7:1, done 1.9, running 2.4, error 2.4; all eight identity colours are
under 3:1. Moving lightness alone rescues contrast but costs difference: at 4.5:1 amber is a brown
(`#9a6e04`), and the closest pair, running and done, goes from 0.152 apart (OKLab) to 0.104.

So a light set by hand, from the phone page's, which has one already:

| | Light | On white |
|---|---|---|
| Needs you | `#b45309` | 5.0 |
| Running | `#0e7490` | 5.4 |
| Done | `#047857` | 5.5 |
| Error | `#dc2626` | 4.8 |

Its closest pairs are also about 0.10 apart, running and done, needs you and error. Colour is thus never
the only sign in light: each state keeps its glyph or word, and needs you is drawn filled (amber
`#ffb900` under dark words) where it now is amber ink. Eight identity colours apart from each other
*and* from these is the hard part: in a first try three of the eight were under 0.05 from a state. It gets its own slice and a test.

**Holding on any ground.** At load, each of our colours is checked on the theme's `BACKGROUND`,
`RAISED` and `SELECTED` and moved in lightness if short: 4.5:1 for words, 3:1 for dots, lines and
badges. Captured and on hold keep a floor of 2:1. A property test: random grounds, every pair the UI
draws passes, and state colours stay a least distance apart, or the built-in set is used.

## 5. The other surfaces

**The conversation page.** Its stylesheets already use variables. Three steps:
1. Every literal becomes a variable or a `color-mix` of one, e.g. `rgba(34,211,238,.28)` →
   `color-mix(in srgb, var(--brand-hi) 28%, transparent)`.
2. The core makes the variables from the `Theme` (`chat_page::theme_vars`), and `window.chat`'s patch
   carries them when they change. The page sets each by `style.setProperty`, which its policy allows
   (its nonce guards `<style>`, not the script's own writes). Values are made from parsed `u32`s: no
   text of a theme file reaches the page.
3. Task colours are sent as `#rrggbb` in each row today. Sent as a place in `IDENTITY` they become
   `var(--id-3)`, and a switch sends no rows again.

First paint: the `data:` URL is made once a run, so the variables come with the first patch, before
rows. Its brand and the app's cyan differ now; which one wins is seen in the pictures of that slice.

**Reports.** A marked report is drawn clear over the pane, so a light ground would put its pale text on
white. The app sets the same variables on a marked page (`REPORT_MARK`), old reports included. An agent
is still told the dark values. Unmarked pages are never touched.

**The code city.** `Tones` (ground, plates, plain and lit buildings, edges, fog) goes in with each
picture's job. A dark theme moves the ground and fog to `BACKGROUND`, the rest by the same step in
lightness. Light needs its own: folder hues sit at lightness 0.34 with lighter edges, made for black,
and glass and glows add light. Until then the city keeps its dark ground under a light theme, as a
picture in a frame; behind a see-through pane it is off in light, or text loses its contrast.
Synthwave stays itself.

**Terminals.** `palette` becomes part of `Theme`: text, ground, 16 colours, cursor, selection. The
cube and the grey ramp stay xterm's. Three things to fix on the way:
- A cell on the default ground is found by comparing colours (`bg != palette::BACKGROUND`,
  `terminal.rs:1118`). With a theme two of these may be equal by chance; ask the cell for its name.
- A phone's terminal gets a word for each colour from its hue and lightness (`remote::tone`). In a light
  theme, dark text would be called `dim`. Use the cell's name or index first.
- **Programs pinned to dark.** Bryan's own Claude Code is set to `"theme": "dark"`: near-white 24-bit
  text on white is 1.04:1. OSC 11 already answers with our ground, so programs that ask are right at
  their next start. For the rest, do as VS Code does: move text to a least contrast of 4.5:1
  (`terminal.integrated.minimumContrastRatio`, its default), in light only at first. A running program
  is not told of a switch: `alacritty_terminal` 0.26 has no mode 2031. Out of scope.

**The curtain** stays dark: it is a cover, not a page. **The worker's window** and **the phone's page**
stay as they are; each runs where the main app's theme may not be.

## 6. Where themes come from

| Source | For | Against |
|---|---|---|
| Bundled | works at once, tested by us, shown in pictures | licences to carry; which ones is a taste |
| Installed VS Code extensions | the theme the person already uses, no download | other people's folders to read; some are ours to refuse |
| A file the person picks | anything, their own too | they must find it |

All three are one reader. The setting names one, and a palette command, Color Theme…, lists them:

```json
{ "theme": "Dracula" }
{ "theme": { "file": "~/themes/mine.json" } }
{ "theme": { "dark": "Dracula", "light": "GitHub Light Default", "follow_system": true } }
```

The list shows each theme as the highlight moves and puts the old one back on Esc. Preview is drawn,
never written; ↵ writes the setting. Only the user changes it (`Origin::User`): a client's request is
refused, as for features. An agent may propose it like other settings.

Folders read: `~/.vscode/extensions/*/package.json` for `contributes.themes`, and VS Code's own in
its app. Only when the list opens or the setting names one, never at start for its own sake.
Cursor and Insiders are one more path each, when asked for. Nothing is fetched from a marketplace.

**A theme file is untrusted data.** Anyone can publish one.
- Parsed in the core as data: no code, no URL followed, `$schema` ignored.
- At most 1 MB a file (the largest tried is 40 KB), 4 `include`s, 2,000 rules, 64 levels of JSON.
- `include` and `path` are resolved with links followed and must stay inside the extension's folder
  (for a picked file: its own folder); a regular file, opened as routines' are.
- Only `#` colours are taken. A theme's name is drawn as data: one line, control characters out, cut.
- It cannot hide what matters: needs you, errors and permission cards are not its to set, and text
  passes 4.5:1. A wrong value drops that key; a broken file keeps the theme in use and says why.
- A test run reads none of the user's: `OTTOSPACE_THEMES_DIRS` names made-up folders, under
  `OTTOSPACE_E2E` alone.

**Licences.** Dracula, GitHub, Catppuccin and One Dark Pro are MIT by their Open VSX records, as VS
Code's own are. MIT asks for the copyright notice: `assets/themes/<name>/LICENSE` beside each, listed in
the app's credits. Checked again when bundled, from the source repository. Names are trademarks to their
owners: used to say what the theme is, no logos. A theme with no licence is never bundled; reading the
copy a person installed is not distribution.

## 7. Slices

Each is one PR and works alone.

| # | What | Seen | Proof |
|---|---|---|---|
| 1 | `Token` and `Theme::DARK`; the shell's `look::rgb`; constants change type | nothing | `ui-gallery`, `ui-dialogs`, home and city pictures unchanged; `scripts/bench` |
| 2 | Split `SNEAK`, `PICK`, `PRIMARY` and `SYNTAX_*` by role; literals become tokens; a test that counts literals per file and only goes down, as `OWN_CLOCKS` | nothing | the same |
| 3 | The conversation page's literals to variables, made by the core | the page's cyan may become the app's | `chat-page` pictures |
| 4 | The palette in `Theme`; a cell's default ground by name; `tone` by index | nothing | unit tests, OSC 10/11/4 |
| 5 | `theme_vscode::read`, pure, with fixtures of made-up themes; contrast rules; the property test. Not wired | nothing | `cargo test` |
| 6 | The `theme` setting, dark only, behind a `themes` flag: a file or a bundled one; switched live; the city's ground; reports | dark themes | before and after for two themes; e2e: change the setting, read a token in the state |
| 7 | Color Theme…, with preview; installed VS Code themes | the list | e2e with made-up folders |
| 8 | `Theme::LIGHT`: our own, states and identity by hand; shadows and tints; `NSAppearance`; least contrast in terminals | light | the whole gallery in light |
| 9 | Light VS Code themes; follow the system | | |
| 10 | The city in light | | city pictures |
| Later | `Variable`, `Operator`, `fontStyle`, selectors with a space | | |

Slices 1 and 2 touch most of the shell: each lands in a day or it rots. Slices 3, 4 and 5 can go side by
side after 2. `docs/ai/ui.md` gains the token table with slice 2, and the rule "a colour is a token named
for its role". The weekly audit's UX pass then has a rule to check against, and the literal count does
part of its work.

## Decisions for Bryan

1. **May a theme change what colours mean?** Needs you, running, done, error glyphs, task identity,
   modes. *Recommended: no.* A theme sets grounds, text, lines, accent, code and terminal. Amber stays
   "needs you" in every theme.
2. **Dark first, or light with it?** *Recommended: dark first* (slices 1 to 7). Light is a design job of
   its own, with the most risk in terminals and the city. If light is why you want theming, slice 8 can
   go before 7.
3. **Which themes to bundle?** *Recommended: few.* Ours as the default, Dark Modern and Dracula; GitHub
   Light Default with slice 9. The rest come from installed VS Code.
4. **Contrast or the author's colours?** *Recommended: contrast*, for UI text, at 4.5:1; code and the 16
   terminal colours as the author chose, but for the least contrast in light terminals. Solarized's UI
   text then differs from VS Code's.
5. **Read installed VS Code extensions' folders?** *Recommended: yes*, read-only, `package.json` and
   theme files alone, only when you open the list or have chosen one.
6. **The theme of your VS Code, followed by itself?** (`workbench.colorTheme` in its settings.)
   *Recommended: no.* It reads another app's settings and changes ottospace when you did not ask.
   Color Theme… can mark the one you use there, later.
