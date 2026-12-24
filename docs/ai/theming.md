# Theming: colour themes, from VS Code's

Status: slices 1 to 10 (last but one section) are built; the rest is a design. Written 2026-12-23 against `main` 6d3b21d40. Its six
decisions are made (last section).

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
| Terminal | text, ground and 16 ANSI colours from the `Theme` (slice 4); the 256 cube is xterm's | yes |
| Code | `highlight::colour`: 11 `Token`s onto UI tokens, e.g. a keyword is `VISUAL` | yes, by look |
| Conversation page | variables from the `Theme` (`chat_page::theme_vars`, slice 3) and mixes of them; was 122 literals, its brand `#22d3ee`, the app's `#00b8db` | yes |
| Code city | `city_gpu.rs`'s tones, `city_colours.rs`'s hues at a fixed lightness, `city_kinds.rs`, `strata.rs`, `review.rs` | ground and lit only |
| Routine reports | `routines::REPORT_CSS`, copied into each report; drawn clear over the pane | no |
| A phone's page | `ottospace-remote/src/page/index.html`: the conversation's variables, with a light set already | no |
| The worker's window | `look.rs`: a mirror of 12 tokens | no |

The conversation page draws code in one colour: it has no highlighting to theme.

## 1. A theme at run time

**Names in the core, values in a `Theme`.** The constants keep their names and change type:

```rust
pub enum Token { Background, Raised, /* … */ Identity(u8) }
pub const MUTED: Token = Token::Muted;           // was u32
pub struct Theme { kind: Kind, ink: [u32; INKS], ansi: [u32; 16], identity: [u32; 8] }
impl Theme { pub const DARK: Theme = /* today's values */; pub fn hex(&self, t: Token) -> u32 }
```

The functions that choose (`accent(mode)`, `task(group)`, `identity(..)`, `notice(level)`) return
`Token`s and stay pure. Tests of a choice hold as they are. Tests of a value (identity colours apart from
the states, `review.rs`'s changes apart from the kinds, `REPORT_CSS` against the tokens) must read
`Theme` values, for each built-in theme: compared as names they would pass whatever the colours are.

**The shell resolves.** `crate::look::rgb(Token)` takes the place of `gpui::rgb` in the 69 files that
import it, so `rgb(theme::MUTED)` compiles unchanged. The 359 other uses (a `u32` parameter, a mix)
change by hand; the compiler finds each one. The core's own users of a number (`palette.rs`,
`chat_page.rs`'s `#rrggbb`, `calendar.rs`) read `Theme::DARK` until their slice.

**Who holds it.** The model holds which theme is in use (`model/themes.rs`). A bundled one is made at once
(`Effect::ApplyTheme`). For a file the shell gives the core's reader (`theme_vscode::read`, pure, on `serde_json`) its text and
that of each include, at most 4 deep (`Effect::ReadThemeFile`), and answers with the theme
(`Action::ThemeRead`). A file is read again at each save of the settings. The shell draws with `look::theme()`: a pointer to the theme in use, read by any thread (the views,
the city's pictures, the terminal's reader, which answers OSC 10, 11, 12 and 4). A switch leaks the last one,
some 500 bytes: a thread may still read it, and its address is the theme's number for what keeps a colour.

*Not chosen:* a global in the core (hidden state, and tests run side by side); `&Theme` passed to every
builder (1,337 sites, for nothing the lookup lacks); GPUI's `Global` (the free functions in `ui/` have
no `cx`).

**Cost per frame.** One atomic load and an index into an array where a constant was: about what the thread-local
of an earlier draft cost, under 1 ns. A 240×80 terminal looks up about 40,000 colours a frame. `scripts/bench` is the proof.

**Switching live.** `ApplyTheme` sets the mirror and asks for a frame. What keeps a colour must hear:

| Kept | How it changes |
|---|---|
| Views | drawn again each frame; GPUI's glyph masks hold no colour |
| The multi-line field's shaped lines (`field.rs`, `drawn.shaped`) | their key gains the theme's number, or a draft keeps the old ink |
| An inspected building's roof (`city/roof.rs`, `Part::color`) | keeps a `Token`, not a number |
| Code colours (`syntax`, `recolour`) | nothing to do: they keep `highlight::Token`s, not colours |
| Terminal cells, scrollback too | nothing to do for named and indexed colours; a program's 24-bit ones stay |
| City pictures | `Key` gains the theme's number, so each is made again once |
| Pages | a new variable set, sent also when nothing else changed (section 5) |

No fade between themes: all at once.

## 2. Tokens: a role or a look

| Named for | Tokens |
|---|---|
| A role, good as is | `BACKGROUND`, `TEXT`, `MUTED`, `BORDER*`, `SCROLL_THUMB*`, `SELECTED`, `SELECTION`, `ERROR`, `RECORDING`, `ARMED`, `MERGED` |
| A place, also a role | `RAISED`, `WELL`: in a light theme "raised" may be darker than the ground. The name can stay, meaning "chrome" |
| A mode, but used for more, until slice 2 | `SNEAK` was needs you, warnings, meetings and a function's name. `PICK` was done, added lines and strings. `PRIMARY` was the primary button, running, network calls and JSON keys. `VISUAL`, `INSPECT`, `APP`, `MARK` also colour code |

The third row is what blocked theming: one value cannot be both Dracula's accent and "running". Split,
each new token starting at today's value, so nothing changes on screen:

| New token | From | Its uses |
|---|---|---|
| `AGENT_SEE` | `PRIMARY` | an agent's level: never the colour of `AGENT_ACT` |
| `SpeakerThem`, `SpeakerMe` | `PRIMARY`, `PICK` | a transcript's two voices |
| `NEEDS_YOU` | `SNEAK` | `task`, `pulse`, `AGENT_ACT` |
| `WARNING` | `SNEAK` | notices, `level` |
| `MEETING`, `MEETING_FOCUS` | `SNEAK`, `PICK` | the band; amber and green stay ours |
| `RUNNING` | `PRIMARY` | `task`, `pulse` |
| `STATION_*` | six mode tokens, `PRIMARY`, `PICK` | the dial: each its own hue, as `agent-dial.md` asks |
| `MODE_NORMAL` | `PRIMARY` | normal mode's line: a theme's accent may be amber, which is needs you |
| `PRIMARY`, its name kept | itself | the accent alone: the primary button, links, what is picked |
| `theme::notice(level)`: `ERROR`, `WARNING`, `MEETING`, `Info` | the same | a toast's left edge and glyph; its card is `RAISED`, its words `TEXT` |
| `DONE` | `PICK`, `finish::DONE` | `task`, Done's seal. `finish::DONE` is `#34c38f`: kept as its own token, `Seal`: ours in every theme |
| `ADDED`, `REMOVED`, `MODIFIED` | `PICK`, `ERROR`, `review.rs` | diffs; the city keeps its brighter ones |
| `SYNTAX_*`, one per `highlight::Token` | as `highlight::colour` | code alone |
| `ON_ACCENT` | `BACKGROUND` | words on a filled button: the ground: each such fill is read on it, so it is read on the fill, in light too |
| `SHADOW`, `VEIL`, `SHEEN` | `black()`, `white()` | a dialog's shadow, its dim, the light on its top edge. As built (8b): `look::veil()`, black at 0.35 of its strength under a light theme, and `look::sheen()`; no tokens |

Mode names stay for the mode's own accent. `SHEEN` matters in light: white at 7 % shows nothing there.

**Light.** `Theme::LIGHT` is made by hand, as `DARK` was. Beside values it needs: shadows softer (`look::veil`),
hover darkening where it lightens now, alpha tints (162 `opacity` calls) looked at one by one in
`ui_gallery`, and the window's `NSAppearance` set to match (8b) so AppKit's menus and sheets agree.

## 3. Mapping a VS Code theme

### Reading it

- JSON with comments and trailing commas: a small stripper in the core, then `serde_json`.
- `include` names another file, one after another (Dark Modern → Dark+ → Dark). The shell reads them,
  the core merges.
- Refused, with the reason said: a `.tmTheme` (XML), as the theme or as its `tokenColors`, and the two
  high-contrast kinds (`hc-black`, `hc-light`), which draw by borders we do not have.
- Light or dark comes from its ground's luminance, whatever `uiTheme` in the extension's `package.json`
  says: that only tells a high-contrast one.
- A colour is `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`; one with alpha is laid over the ground at load.

**A missing key is common.** Dark Modern names 152 colours but no `terminal.ansi*` and no selection:
VS Code fills those from defaults in its code. So the 16 ANSI defaults, dark and light, are copied from
VS Code (MIT, credited); every other gap is derived from the theme's ground and text.

### `colors` to tokens

First key that is present and passes; else derived. "Mix n %" is n % text over ground.

| Token | Keys, in order | Rule | Else |
|---|---|---|---|
| `BACKGROUND` | `editor.background` | opaque | the theme is refused |
| `TEXT` | `foreground`, `editor.foreground` | 5.5:1 on the ground, so a selected row has room (up to 7:1 where that leaves none: Solarized Light) | ours for its kind |
| `RAISED` | `sideBar.background`, `editorWidget.background` | `TEXT` 4.5:1 on it; our colours hold on it (section 4) | mix 5 % |
| `WELL` | none: halfway from `RAISED` to `BACKGROUND`, as now | | |
| `SELECTED` | `list.inactiveSelectionBackground`, `list.hoverBackground`, `list.activeSelectionBackground` | `TEXT` 4.5:1 on it; 1.08:1 or more from ground and `RAISED`; our colours hold on it | mix 12 %, else the nearest that passes |
| `SELECTION` | `terminal.selectionBackground`, `editor.selectionBackground` | `TEXT` 4.5:1 on it; 1.08:1 or more from ground | mix 25 % |
| `BORDER` | `sideBar.border`, `panel.border`, `editorGroup.border` | under 2:1 | mix 12 % |
| `BORDER_STRONG` | `input.border`, `dropdown.border`, `editorWidget.border` | under 2:1; `TEXT` 4.5:1 on it, a hovered button's fill; 1.2:1 or more from ground and `RAISED`, if any is | mix 25 % |
| `MUTED` | `descriptionForeground`, `sideBar.foreground`, `tab.inactiveForeground` | words | mix 65 % |
| `PRIMARY` | `textLink.foreground`, `focusBorder`, `button.background` | words; apart from needs you and error | ours |
| Terminal ground, text | none: `BACKGROUND`, `TEXT`, so words drawn there are checked once | | |

*Words*: 4.5:1 on `BACKGROUND`, `RAISED`, `WELL` and `SELECTED`, all four. A colour that falls short
moves in lightness (OKLCH), its hue kept, until it passes. Some sets of grounds allow no such colour (a
near-black editor with a white sidebar), so the grounds settle first: one that `TEXT` cannot be read on
is derived, and if words still have no answer all are. `ERROR` is not in the table: VS Code's own
Solarized Dark sets `errorForeground` to a near-white, and a theme could set it to done's green.

`list.activeSelectionBackground` is last on purpose: many themes make it a loud fill with its own text
colour, and ours sits under ordinary text.

### Tried on three themes

Run with a throwaway script on the published files: VS Code 1.151.1's Dark Modern, Dracula 2.25.1,
GitHub Light Default 6.8.0. Contrast with the ground in brackets.

| Token | Dark Modern | Dracula | GitHub Light |
|---|---|---|---|
| `BACKGROUND` | `#1f1f1f` | `#282a36` | `#ffffff` |
| `TEXT` | `#cccccc` (10.3) | `#f8f8f2` (13.4) | `#1f2328` (15.8) |
| `RAISED` | `#181818` | `#21222c` | `#f6f8fa` |
| `WELL` derived | `#1b1b1b` | `#242631` | `#fafbfc` |
| `SELECTED` | `#343434` derived | `#353747` | `#eceef0` from alpha |
| `BORDER` | `#2b2b2b` | `#41434d` derived: its `#bd93f9` is 5.9:1 | `#dfe4e9` from alpha |
| `BORDER_STRONG` | `#3c3c3c` | derived: its `#191a21` hides on `RAISED` | `#d1d9e0` |
| `MUTED` | `#9d9d9d` (6.1) | `#8e9fd4` (5.5), moved from `#6272a4` (3.0) | `#59636e` (6.1) |
| `PRIMARY` | `#4daafc` (6.7) | `#8e9fd4` (5.5), moved from the same `#6272a4` | `#0667d8` (5.3), moved from `#0969da` |
| `ON_ACCENT` | the ground (6.7) | the ground (5.5) | white (5.3) |
| `SELECTION` | `#4a4a4a` derived | `#44475a` | `#bbdfff` from alpha |
| ANSI | 0 of 16: VS Code's | 16 | 16 |

What it taught:

- **Loud lines.** Dracula's panel border is bright purple. VS Code draws one; we draw dozens. Hence the
  2:1 ceiling.
- **`MUTED` is our most used colour** (370 uses) and themes are weakest there. Moved to
  pass on the ground alone, Dracula's was still 3.7:1 on `SELECTED`: hence the rule to test on all four.
- **An input's ground is no well.** Dark Modern's `input.background` is lighter than its sidebar, so an
  open group would bulge and hide its selected row. Hence `WELL` is derived.
- **Dracula's accent is dull**, and the same as `MUTED`: the purple people know it by is under no key we
  read. Fine for a first version; a theme's "accent" is not a thing VS Code has.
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

A code colour under 2:1 on the ground moves in lightness to 2:1: a file cannot hide code. Else it is the
author's.

Diffs stay ours: Dark Modern's `markup.inserted` is its number colour and `markup.deleted` its string's,
so red and green would be lost.

**What will not match VS Code.** Our grammars say less than TextMate: `if` and `fn` are both `keyword`
(VS Code's Dark Modern has `if` purple, `fn` blue), and variables and operators are plain, where it
colours variables `#9cdcfe`. `Token::Variable` and `Token::Operator` are a later slice; `if` apart from
`fn` needs queries of our own. `semanticTokenColors` is ignored: we run no language server. Bold and
italic (`fontStyle`) are ignored at first.

## 4. What VS Code has no word for

Task state, errors, notices, task identity, modes, dial stations, meetings and the city's kinds. They are ottospace's
language: "amber needs you" must not change with a theme. So they come from ours, by kind, dark or
light, and a theme cannot set them.

**On dark themes they hold.** Against Dark Modern and Dracula every state colour passes 4.5:1 but the
two meant to recede (captured 3.4 and 3.0, on hold 2.1 and 1.8). Identity colours: 4.8:1 at worst.

**On white they fail.** Amber 1.7:1, done 1.9, running 2.4, error 2.4; all eight identity colours are
under 3:1. Moving lightness alone rescues contrast but costs difference: at 4.5:1 amber is a brown
(`#9a6e04`), and the closest pair, running and done, goes from 0.152 apart (OKLab) to 0.104.

So a light set (`Theme::LIGHT`, slice 8a), found by search: hues near the dark ones, each read on every ground, the
states and the eight identity colours as far apart as they go (0.1, OKLab; a test holds it). Needs you is a brown amber,
orange a brown, lime an olive. Colour is still never the only sign: each state keeps its glyph or word.

**Holding on any ground.** At load, each of our colours is checked on the same four grounds and moved in
lightness if short (needs you and error on GitHub Light's selected row, 4.3 and 4.2, move a little): 4.5:1 for words, 3:1 for dots, lines and
badges. What recedes keeps a floor of 2:1 (captured, on hold, sleeping, `SUBTLE`: ours are no higher). Lightened enough, every colour
is white: a fill on which two states or identities would keep less than half their distance (OKLab) is
derived instead. On a ground lighter than about `#363636` only the states are held to that (a red task nears an error
there: its name tells); a dark theme whose ground fails even them is refused. A property test: random theme files, and after the
grounds settle every pair the UI draws passes and the states stay a least distance apart.
Over a city behind a see-through pane the ground is not one colour: `code-city/behind-panes.md`'s 0.6 floor
assumed near-black, so with a lighter dark ground the floor is measured again.

## 5. The other surfaces

**The conversation page.** Its stylesheets already use variables. Three steps:
1. **Done (slice 3).** Every literal is a variable or a `color-mix` of one, e.g.
   `color-mix(in srgb, var(--brand-hi) 28%, transparent)`; veils, shadows and the wins' neon stay.
   `chat_page::theme_vars` writes the variables into the document from the `Theme`. `--run` is apart
   from the accent. The page's own cyan, green, amber and red became the app's.
2. **Done (slice 6a).** The page names tokens, never values: `chat_page::css` gives `var(--t-Done)`, rows and
   task colours too, so a switch sends no rows. `window.chatTheme` sets every `--t-…` by `style.setProperty`, which
   its policy allows (its nonce guards `<style>`), as a page loads and at each switch, an idle one too. Values are
   made from parsed `u32`s: no text of a theme file reaches the page.

**Reports.** Done for dark themes (slice 6b). A marked report is drawn clear over the pane. The app already puts a
sheet of its own before a marked report's (`web.rs`, `open_local`); that sheet gains the report's variables
(`--fg`, `--line`, `--link`, `--ok-bg` and the rest, not the conversation's), each `!important`, or the report's own
later `:root` wins; `color-scheme` joins them under a light theme (8b). Old reports are covered; an open
one is loaded again on a switch. An agent is still told the dark values. Unmarked pages are never touched.

**The code city.** Done for dark themes (slice 6b): its greys were picked against our ground, so each stands
as far from the theme's (`palette::on_ground`), fog and the grid's cyan with them; folder hues stay. A picture's key
holds the theme (`look::id`), so a switch draws it again; an inspected roof's lines are read again. Synthwave keeps
its lights, its black ground moves the same way, or it is a black hole in a lighter theme. Under a light
theme (slice 10) each box's colour, picked for a dark ground, is turned over: its hue kept, as dark as it was light
(`palette::by_day`), so buildings are pale with dark edges and a lit one is deep, not bright. Sides are shaded less,
the commits behind it are ink, not light, and there is no synthwave: its lights add to black. Names, icons and beams are
the theme's. Behind a see-through pane the city stays off in light: the floor in `behind-panes.md` was measured on dark.

**Terminals.** The 16 colours are the `Theme`'s (`Theme::ansi`), text and ground its `TEXT` and `BACKGROUND`.
The cube and the grey ramp stay xterm's. Done in slice 4:
- A cell paints no ground when its ground is the default by name, looked at after inverse has swapped the two, or
  a 24-bit colour equal to it (a program that asked OSC 11 and fills with it stays see-through).
- A phone's terminal gets a word for each colour. A named colour or index 0 to 15 gives its word by name
  (`remote::ansi_tone`); the cube, the ramp and 24-bit ones by hue and lightness (`remote::tone`), as before.
- An OSC 10, 11, 12 or 4 is answered from the theme in use when it is asked (`look::theme`).
- **Programs pinned to dark** (slice 8c). Claude Code set to `"theme": "dark"` prints near-white 24-bit text:
  1.04:1 on white. In a light terminal text moves in lightness, its hue kept, to 4.5:1 on what is under it
  (`palette::readable`), as VS Code does (`terminal.integrated.minimumContrastRatio`, its default); faint text
  to half that. So does our text on a program's black fill, and coloured text on a selection. Lines, blocks
  and powerline separators keep their colour. Dark themes draw what was printed.
- OSC 11 answers with our ground, so programs that ask are right at their next start. A running one is not
  told of a switch: `alacritty_terminal` 0.26 has no mode 2031. Out of scope.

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
{ "theme": "Dracula" }                                  // bundled, by name
{ "theme": "dracula-theme.theme-dracula/Dracula" }      // installed: extension/theme id
{ "theme": { "file": "~/themes/mine.json" } }
{ "theme": { "dark": "Dracula", "light": "GitHub Light" } }        // as macOS is
```

The list (slice 7a) shows each theme as the highlight moves and puts the old one back on Esc. Preview is drawn,
never written; ↵ writes the setting. A client's request to choose or preview is refused,
as for features (`Origin::Socket`); an edit of `settings.json` is read as any other setting's is. An agent may propose it like other settings.

Folders read: `~/.vscode/extensions/*/package.json` for `contributes.themes`, and VS Code's own in
its app. The user's folder has an `extensions.json` that says which are current: an old version's folder
stays a while. VS Code's own names are placeholders (`%darkModernThemeLabel%`), looked up in `package.nls.json`
beside it. Two extensions may use one name, so the setting keeps the ids; the list shows names. Only when the list opens or the setting names one, never at start for its own sake.
An agent that asks for the settings is told the extension alone: a theme's name is its author's words.
Cursor and Insiders are one more path each, when asked for. Nothing is fetched from a marketplace.

**A theme file is untrusted data.** Anyone can publish one.
- Parsed in the core as data: no code, no URL followed, `$schema` ignored.
- At most 1 MB a file (the largest tried is 40 KB), 4 `include`s, 2,000 rules, 64 levels of JSON.
- `include` and `path` must stay inside the extension's folder (for a picked file: its own folder). Checked
  on the file once open (macOS: `F_GETPATH`), not on its path before, so a link swapped in between gains
  nothing. A regular file only. The manifest and `package.nls.json` the same.
- Only `#` colours are taken. A theme's name is drawn as data: one line, control characters out, cut.
- It cannot hide what matters: needs you, errors, notices and permission cards are not its to set, and
  every word passes 4.5:1 on what it is drawn on, a dialog's well and a selection too. A wrong value drops that key; a broken file keeps the theme in use and says why.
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
| 1 | `Token` and `Theme::DARK`; the shell's `look::rgb`; constants change type; the core's number users read `DARK`; value tests move to `Theme` | nothing | `ui-gallery`, `ui-dialogs`, home and city pictures unchanged; `scripts/bench` |
| 2 | Split `SNEAK`, `PICK`, `PRIMARY`, notices and `SYNTAX_*` by role; a test that counts colours written by value per file and only goes down, as `OWN_CLOCKS`; each literal becomes a token in the slice that themes it | nothing | the same |
| 3 | The conversation page's literals to variables, made by the core | the page's cyan may become the app's | `chat-page` pictures |
| 4 | The palette in `Theme`; the terminal's reader answers from `look::theme`; a cell's default ground by name; `tone` by index | a phone's ANSI green says green, not cyan | unit tests (an inverse cell, a made-up palette asked by OSC 4) |
| 5 | `theme_vscode::File`, pure, with fixtures of made-up themes; contrast rules; the property test. Not wired | nothing | `cargo test` |
| 6a | The `theme` setting, dark only, behind a `themes` flag: a file or a bundled one, switched live: views, terminals, the conversation page. A light file is refused until 9 | dark themes | pictures of two themes; e2e: change the setting, read the ground in the state |
| 6b | The city's ground, an inspected roof, reports. Done's seal stays ours: it says done | these follow too | city and report pictures |
| 7a | Color Theme…, with preview: ours, those bundled, the file the settings name | the list | e2e: highlight, Esc, choose |
| 7b | Installed VS Code themes in it, light ones left out until 9a | more rows, each with its extension; one that cannot be used says so | e2e with made-up folders |
| 8a | `Theme::LIGHT`'s values. Not wired | nothing | `cargo test` |
| 8b | It in Color Theme…; shadows and tints; `NSAppearance`; the city pinned to dark | light | the whole gallery in light |
| 8c | Least contrast in light terminals | words of programs set to dark, on their own fills and a selection too | a program's near-white text, before and after |
| 9a | Light VS Code themes, made on `Theme::LIGHT` by their ground, whatever their extension says; GitHub Light bundled | light ones in the list | property test on light grounds; a picture |
| 9b | Follow the system: a theme for dark, one for light. Color Theme… changes the one in use | `theme` with both follows macOS | a run in both |
| 10 | The city in light, but behind panes | a pale city | city pictures |
| Later | `Variable`, `Operator`, `fontStyle`, selectors with a space | | |

Slices 1 and 2 touch most of the shell: each lands in a day or it rots. Slices 3, 4 and 5 can go side by
side after 2. `docs/ai/ui.md` gains the token table with slice 2, and the rule "a colour is a token named
for its role"; its "filled cyan" and "cyan is the primary's alone" become the accent. The weekly audit's UX pass then has a rule to check against, and the literal count does
part of its work.

## Decided by Bryan, 2026-12-23

1. **A theme may not change what colours mean**: needs you, running, done, errors, task identity, modes.
   It sets grounds, text, lines, accent, code and terminal. Amber stays "needs you" in every theme.
2. **Dark first** (slices 1 to 7), light after.
3. **Few bundled**: ours as the default, Dark Modern and Dracula; GitHub Light Default with slice 9. The
   rest come from installed VS Code.
4. **Contrast over the author's colours** for UI words, at 4.5:1. Code and the 16 terminal colours stay as
   the author chose, but for code under 2:1 and the least contrast in light terminals. Solarized's UI text then differs from
   VS Code's.
5. **Installed VS Code extensions' folders are read**, read-only: `package.json`, `package.nls.json` and
   theme files alone, only when the list is opened or one of theirs is chosen.
6. **The theme of the person's VS Code is not followed by itself**: that reads another app's settings and
   changes ottospace unasked. Color Theme… can mark the one used there, later.
