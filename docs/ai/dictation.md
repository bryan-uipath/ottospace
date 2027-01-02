# Dictation: hold a key, talk, the words go where the keyboard is

The owner, 2026-11-29: a hotkey to dictate "in a terminal, in the new task box, or a task reply",
"an experience like ChatGPT or Claude's web UI have, with a speaker icon and clear information
about when it is listening", and for a terminal, a step "to dictate instructions that are then
translated via an agent to commands". Decided in the same conversation: Right Option as the key;
an agent CLI translates, its model a setting ("sonnet/haiku", "or gpt luna"); a shell prompt is
always translated; a spoken "send" is held off. Built: see "As built" below.

## Rules

1. **Only the user opens the mic.** `DictateStart` is `Origin::User` only, as `ListenStart` and
   `CaptureStart` are. A socket client's key or click opens no microphone.
2. **The audio never leaves the Mac.** Apple's on-device recogniser, Whisper's (`whisper` flag, transcripts' §3a) or Parakeet's (§3b), as transcripts' rule 2. What
   goes to an agent CLI is the words, not the sound, and only at a shell prompt (§4).
3. **Always shown while on.** The target's red ring, the live strip, the status bar's line (§2).
4. **Release inserts, never sends.** ↵ is the user's. Nothing dictation inserts in a terminal runs
   until the user presses ↵.
5. **The words are never in the state while heard.** `dictation: { status, target, ms }` only.
   The words heard are drawn in the box at the cursor, never in its text, until they are kept. Once
   inserted they are the user's text, as typed (a field's text, a terminal's lines).
6. **A translated command is untrusted text.** Shown and inserted, never run by ottospace.

## 1. The key

**Right Option** (⌥ right of the space bar, key code 61), held alone. Read by a local
`flagsChanged` monitor in ottospace's window, by key code: ⌘⌘'s monitor (`ottospace-mac`'s
`modifiers.rs`) is global, for other apps, and folds both Options and ⇧ into one `others`, so it
cannot tell right ⌥ alone. The local monitor also hands ⌘'s changes to `modifiers`, so ⌘⌘ (say
anything, `ask`: dictation into Ask, `Target::Ask`) is heard in ottospace's own window too.

| Gesture | Means |
|---|---|
| Hold over 300 ms | Push-to-talk: release inserts |
| Tap (under 300 ms) | Hands-free: a second tap, or ↵, stops and inserts |
| ⇧ held as it starts | As said: no translation (§4) |
| Esc | Stop, insert nothing |
| Another key while held | Cancels, nothing kept, and the key goes on as it was pressed: ⌥B in a terminal (Meta) or ⌥E for an accent work as before. The mic opens as the key goes down, so its dot may flash; nothing heard is kept |
| ⌥ click in a file while held | Cancels too: it adds a cursor |

A setting, `dictate_key` (`"right_option"`, `"off"`), for keyboards without one in reach. Each box
also has a mic button that does the same by mouse. Rejected: 🌐 fn (macOS claims it for emoji,
input source and its own Dictation); ⌘⌃D (a chord cannot be held, so toggle only).

## 2. What it looks like

- **Target**: fixed when the key goes down, where the keyboard is then: the new-task box, a task's
  reply, a terminal pane, or a file's editor (also ⌃G's, on a message). With the keyboard in none of
  them, an open task's reply, which has the keyboard once the words are kept (↵ sends). Focus moving
  later does not move it.
- **The target's ring** in `theme::RECORDING` while the mic is open.
- **The live strip** in the box's bottom row, where its buttons were: a dot, `Listening`, the time,
  a level meter (five bars: what says it hears you), esc and ✓. A reply's floats at its right.
- **Words as they come**: unsure ones dim and italic, settled ones plain, the latest in view. In a
  box its page draws them at the cursor (`Draft::said`), where they will land, underlined in red;
  the draft has them only once kept: a selection stays until then, and Esc leaves the field as it was. In a terminal they go into a chip floating over the pane, never into the
  pty: what a shell is sent cannot be taken back.
- **A short word is heard whole**: the mic hears 150 ms past the release; dictation's Parakeet also gets
  speech under the silence level when it stands out of the room's noise (`whisper::speech_level`).
- **Nothing heard is said**: words kept with none heard show a notice, never silence.
- **The target closing ends it**, keeping nothing: the box closed (a new box is a new target),
  the conversation shown changed, the pane closed.
- **In an editor** the words go in at the caret when kept, as ⌘V puts them there (a selection
  replaced, one undo step); in vim's Normal mode after the caret's character, as `a`. The chip
  floats over the pane's foot, in place of the mode's pill.
- **The status bar**: `● Listening · terminal 2`, so it shows when the chip is out of sight.
- No menu bar item of our own: macOS's orange microphone dot is there, and dictation lasts
  seconds.
- Hands-free: 8 s of silence stops and keeps the words. Losing the window's focus stops too.
- Reduce Motion: the dot and meter hold still; the level shows as a fixed bar.

## 3. Engine

Apple's `SpeechAnalyzer` with a `DictationTranscriber` (macOS 26), through the Swift shim
transcripts built (`ottospace-mac/src/speech.rs`, `swift/listen`). The mic through
`AVAudioEngine`, not ScreenCaptureKit: faster to start, and only the Microphone permission.

As built (slice 1's mic): the transcripts' `SpeechTranscriber` (`timeIndexedProgressiveTranscription`)
through the same shim, not yet `DictationTranscriber`: one recogniser to keep, its model already
installed for transcripts. A final line is settled words, a volatile one the guess. The model
missing: the system is asked to download it and that start fails saying so.

Read in the SDK's `Speech.swiftinterface` (Xcode SDK 27.2), not yet run:

- `DictationTranscriber` presets `shortDictation`, `progressiveShortDictation`,
  `progressiveLongDictation`; content hint `shortForm`; options `punctuation`, `volatileResults`,
  `frequentFinalization`, `alternativeTranscriptions`.
- `SpeechAnalyzer.setContext(AnalysisContext)`, whose `contextualStrings` (tag `general`) biases
  the words: the target folder's vocabulary (§5).
- `ContentHint.customizedLanguage(modelConfiguration:)`: a custom language model, if contextual
  strings are not enough.

| | Apple `SpeechAnalyzer` (chosen) | whisper.cpp | macOS Dictation |
|---|---|---|---|
| In ottospace | Shim exists | New dependency | Through `NSTextInputClient` (§slice 0) |
| Model | The system's | 75 MB to 1.5 GB, ours to fetch | The system's |
| Streaming | Volatile results | Chunked | Yes |
| Vocabulary | `contextualStrings` | Initial prompt | None |
| Our indicator, targets, terminal | Yes | Yes | No |

whisper.cpp is added only if slice 3's measured misses say so, its model downloaded by the
user, not by ottospace; a trait between engines comes with it, not before.

## 4. In a terminal

Chosen by what runs in the pane, with ⇧ as the one way out:

| Pane | Without ⇧ | With ⇧ |
|---|---|---|
| A shell at its prompt (positive evidence, below) | Translated: a command card | As said, through the spoken-symbol table |
| `claude` or `codex` (a session's runner) | Prose: one bracketed paste | Same |
| Anything else running | The chip keeps the words: ↵ on it pastes them | Same |

- **At its prompt** needs positive evidence: the shell's prompt marks (OSC 133) say a prompt is
  drawn and no command runs. The shell in front (`front_pid` is none) is not enough: a shell in
  `read -s` is in front too, reading a secret. Without marks, the chip offers Translate as an
  explicit choice. Checked again when the card's ↵ inserts.
- **A paste only into a program that asked for brackets** (`?2004h`): without them a line break is
  a ↵ (`clip.rs`, `a_multi_line_paste_without_brackets_goes_as_typed`), and a modal program (Vim in
  Normal mode) takes letters as commands. Line breaks and control characters are taken out of
  dictated words and of every card.

As built (slice 2, as said): the pane focused takes the words; while heard they are in a chip
over its foot and the pane is ringed. Kept, they are pasted only if the program asked for
brackets, else nothing is typed and the status bar says so. The shell in front (`Terminal::at_shell`)
takes a command line through the spoken-symbol table; any program, prose, one line
(`dictation::typed_for`). Translation, ⇧ and the OSC 133 evidence come with the command card.

The spoken-symbol table is in the core, unit-tested: "dash dash" `--`, "dash p" `-p`, "pipe" `|`,
"slash" `/`, "tilde" `~`, "dot" `.`, "quote … end quote" `"…"`, and so on.

**The command card**, after release at a shell prompt:

- What was heard, the one command, a one-line why, and a risk badge: green reads only, amber
  changes files, red deletes or pushes.
- ↵ inserts it at the prompt, where it can be edited; Esc drops it.
- A red command is inserted commented out (`# git push --force`): a stray ↵ runs nothing until the
  user takes the `#` off.
- A plain command said as itself needs no translator and no question (`spoken::plain`): "ls" (heard
  as "LS" or "L. S."), "cd src", "git status", "LS dash LA" are typed at the prompt at once,
  translation on, off or not asked yet. An allow-list of forms harmless as typed, never `floor`'s
  word: anything else gets the card. As said (⇧, "no", ↵ on a failed card), words are never rewritten.
- Before the first translation, never after: a one-time question says what leaves the Mac (the
  words, the folder's path, the shell and the OS, to the user's own agent CLI; not the
  scrollback) and asks to go on. Declined, the shell prompt takes words as said.

As built (slice 4): the card shows after words kept at the shell in front (`Terminal::at_shell`: the
pane started as a shell, also behind macOS's `login`, where `front_pid` names the shell, and not a program it became by `exec`; OSC 133 marks are not read yet, so a builtin `read` looks the same: the
card shows, nothing is typed until ↵). A red command is inserted on a second ↵, as it is: a `#`
does not make it inert (zsh's prompt takes no comments by default, and `# a; rm b` still runs
`rm`). The command's own words can only raise its risk (`dictation::floor`: `rm`, `sudo`, `push`,
`--force`, `reset --hard` are red; `;`, `|`, `$(`, a redirect at least amber). `⇧` + Right ⌥ types
as said. Codex translates too, held to its job floor (`ottospace-agents`' `thread.rs`); a yes is one
runner's (`translate_for`): given to Claude, Codex's first card asks again.
The translator runs from an empty folder of its own with `--setting-sources user`: no repository's
hooks or `CLAUDE.md` load. Its answer must be exactly one JSON object (a code fence round it is
allowed); its command is kept as given, refused if it holds a line break. Green only for a known
reader with nothing joined; anything unknown is amber. The card takes ↵ and Esc only while its
terminal has the keyboard and no dictation is on; any other key drops it; a held ↵'s repeats reach
nothing; a program in front of the shell gets no command.

**The translator**: one call of an agent CLI through `ottospace-agents`, a fixed argv, with tools:
Claude Code under the user's permission rules, as a task's agent (`translate.rs`); Codex, when
`dispatcher.md` says `runner: codex`, in a sandbox (`thread.rs`). The card asks once per runner
(`translate_for`). The model goes to the runner's wire, which encodes it as that runner takes it.

```json
"dictation": {
  "translate_runner": "claude",
  "translate_model": "haiku"
}
```

Haiku by default: the card about a second after release. `sonnet`, or a `dispatcher.md` on Codex,
when it is not good enough. `translate_runner` takes only `claude`, its default.

## 5. Vocabulary

At each start the shell passes `contextualStrings` from the target's folder: top-level file and
folder names, git branches, `package.json` scripts, `Cargo.toml` package names, the commands in
recent shell history. So "ottospace core" comes back as `ottospace-core`. The boxes take the
task's checkout's.

## 5a. What plays meanwhile

`dictation.pause_media` (`true`; off by default): what plays is paused while the mic is open, then
played again (`dictate_media.rs`).

| Way | Permission | Why (not) |
|---|---|---|
| **MediaRemote, by `osascript`** (chosen) | None | Any app that shows in Now Playing. Says whether it plays, and has a pause apart from play. Private; since macOS 15.4 it answers only Apple's own programs, so `osascript` asks |
| The media key | Accessibility | A toggle: it starts music that was not playing |
| Scripts for Music and Spotify | Automation, asked per app | Two apps only |

- Paused 300 ms after the mic opens: Right ⌥ in a chord opens it for a moment.
- Played again only if ottospace paused it, and the same app is still the one, still paused.
- One helper a dictation, waiting on its stdin: ottospace quitting or crashing plays it again too.
- One helper at a time: a quick second dictation waits for the first to play again, then pauses.
- You pausing by hand while dictating, after playing it again by hand, is not told apart: it plays again.
- MediaRemote names one app, the last to play: a second one playing goes on.

## 6. Model

```
Action::DictateKey { down, id, at }       // User: Right ⌥ alone; the core tells hold from tap
Action::DictateToggle { id, at }          // User: the mic button, ✓
Action::DictateCancel                     // User: Esc, another key while held
Action::DictateHeard { id, settled, volatile }  // System
Action::DictateEnded { id, why }          // System: silence, focus lost, failed; words kept
Action::DictateClosed { id }              // System: the mic of `id` closed, its last words came
Action::CommandProposed { id, command, why, risk } // System: the translator's answer

Effect::MicOpen { id, locale, context: Vec<String> }
Effect::MicClose { id }
Effect::Insert { target, text }                    // a bracketed paste into a terminal
Effect::Translate { id, words, cwd, shell }

enum Target { Compose, Reply(Subject), Terminal(PaneId), Editor(PaneId) }
```

- One at a time; a key while one is closing does nothing.
- Every result names its dictation: a kept one is inserted only at its own `DictateClosed`, so
  the last words of one never land in the next.
- The target closing ends it, keeping nothing.
- Its feature flag, `dictation`, names each action in `Action::feature`; makers in the property
  test's `MAKERS`; a refusal test for every origin but `User`.

## 7. Tests

- Core: the state machine, the refusals, the spoken-symbol table, the card's keys.
- E2E: `OTTOSPACE_DICTATE_FIXTURE` (read only under `OTTOSPACE_E2E`): timed words, as
  `OTTOSPACE_LISTEN_FIXTURE`. A test run never opens the mic. The key by a request that carries
  its key code, down or up, ⇧, and keys between: `modifier_flags` folds them. `OTTOSPACE_TRANSLATE` stands for the translator: a stand-in program with a fixed
  answer, as `OTTOSPACE_GH` stands for `gh`; a test run that names none translates nothing.

## Slices

0. **Baseline: macOS's own Dictation.** Read in the code: every ottospace text field implements
   `EntityInputHandler` (`field.rs`, "The input method (IME, dead keys, the accent menu,
   dictation) talks to the open field"), so 🌐 🌐 should already write into the new-task box and
   the reply box. A terminal pane registers no input handler, so it is expected to get nothing.
   To confirm by hand; the result goes here.
1. **Boxes**: the model, the key, the mic button, the strip, the ring, the status line, the
   fixture, E2E.
2. **Terminal, as said**: the chip, bracketed paste, prose under an agent, ⇧, the spoken-symbol
   table.
3. **Vocabulary**: `contextualStrings`; misses on 30 phrases the owner says, before and after.
4. **The command card**: the one-time question, the translator with tools off,
   `dictation.translate_*`, prompt marks, the risk badge, ↵ / Esc.
5. **whisper.cpp**, only if slice 3's numbers say so.

## Later

- A spoken "send" (held off by the owner, 2026-11-29).
- The scrollback as context for the translator, by an explicit choice.

Mock-up: <https://claude.ai/artifact/HUtM49TXCLs6FVWymvyKPx>
