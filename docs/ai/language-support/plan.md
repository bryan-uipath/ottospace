# Language support, and extensions from Open VSX

2026-12-28. Direction agreed. Bryan: "explore support for open-vsx"; "basic hover/completion".
Reverses "Not building: LSP, plugins" in [editor/plan.md](../editor/plan.md).

## Decided by Bryan, 2026-12-28

1. **Language features first**, then more of VS Code's API: custom webviews, debug adapters, perhaps sidebar views and commands.
2. **Order:** hover, go to definition, completion, then code lenses, document highlights and the like.
3. **TypeScript ships first, then Rust.** 2026-12-29: Rust waits; TypeScript is polished first, in diffs too, for reviews.
4. **The extensions to aim for: TypeScript, Rust, UiPath Maestro.** Maestro is **much later**: C and B wait until asked
   for again. Its first milestone then is a `.flow` edited and saved (C3).
5. **About 4 GB of memory** for ottospace's own Rust is fine.
6. **TypeScript 7 comes from a path in settings** until S2.

## Where this leads: a reflective ottospace

Bryan, 2026-12-28: "the more interesting case i have for extensions is essentially make ottospace reflective - the
'apps', the 'extension' are all building up to have a fully agent-customizable environment". To explore, not planned.

- The pieces so far: apps (`docs/ai/apps`), `config.ts` (rules), and here the host (C). They may be one API with three
  ways in, not three. Decide that before C1, since C1 would fix a second one.
- `vscode`'s API is for editors. Ours would name what ottospace has: tasks, panes, the city, comments. So C may be our own
  extension API first, with `vscode` as a layer on it for Maestro.
- The question it turns on: an agent writes the change, the person turns it on. Today each piece records what was turned
  on by its hash; a way to see, try and undo a change made to the app itself is missing.

## What the three need

Read from their manifests and code, 2026-12-28.

| | What it is | What we need |
|---|---|---|
| Rust | A server in the VSIX; its code adds Run lenses, two trees, tests | Track A, with Run as a known lens. **No host** |
| TypeScript | VS Code's own is a client of the older `tsserver`; Open VSX's copy is 1.95.3 | Track A with TypeScript 7's server. **No host** |
| UiPath Maestro | 8 custom editors, 11 views (8 webviews, 3 trees), 87 commands, 3 debuggers; on Open VSX, 1.208.38 | **The host**, web panes, and B for its debuggers |

So the host has one target, whose code Bryan can change. Its source (487 files, webviews apart) names 63 distinct `vscode`
functions and events; types and the extension's context come on top. What shapes C:

- **Editors of all three kinds**: over a text document (plan, entity), over a document of its own (`.flow`), read-only (`.uis`).
- **Debuggers are inline** (`DebugAdapterInlineImplementation`): code in the extension, no program to start. No recipe
  reaches them; they need the host and B's views.
- **Webviews use the network, frames and workers** by their own policy, and ask to be kept while hidden.
- **It signs in by itself** and keeps tokens in `context.secrets`: ours is the Keychain, by `keychain::call`. No `getSession`.
- **It starts with VS Code** (`onStartupFinished`). Here it starts when one of its files or views is opened.
- **It runs the `uip` CLI** and other programs, so it needs the user's `PATH`.

## The answer

Three tracks. A and B speak to a program over pipes and need no extension host; C is the host.

| Track | Gives | Needs |
|---|---|---|
| A. Language servers (LSP) | Hover, definition, completion, lenses, highlights, errors | No JS runtime for Rust, Go, TypeScript 7 |
| B. Debug adapters (DAP) | Breakpoints, stepping, variables | The same process code as A; its own views |
| C. Extension host | Commands, sidebar views, webviews, custom editors | Node, and a `vscode` API of our own |

Open VSX feeds all three: servers and adapters by recipe, then whole extensions. A is the work now;
B and C are much later.

## Measured, 2026-12-28

Tiny projects, one Mac, a throwaway LSP client. Real repositories will be slower and larger.

| Server | From | Runs on | Hover, from start | Completion | Memory |
|---|---|---|---|---|---|
| TypeScript 7.1.2 (`tsc --lsp --stdio`) | npm | itself | 0.3 s | yes | 47 MB |
| rust-analyzer 0.4.3171 | its VSIX, used as unpacked | itself | 6 to 18 s | yes, once indexed | 545 MB |
| basedpyright 1.40.3 | its VSIX, `dist/server.js` | Node 26 | 0.6 to 1.4 s | yes, 461 items | about 320 MB |
| the same | the same | **bun 1.3.10 and 1.5.0** | 1.7 to 3.2 s | **no answer in 25 s or more, 4 of 4 runs** | not read |

- A VSIX is a zip. The two servers above ran with none of their extension's code.
- Not all carry one: Go's (788 KB) has no `gopls`; its code finds or installs it.
- Open VSX's API gives each version's download, SHA-256, signature, licence and platform. The three SHA-256s checked
  matched. Pylance and TypeScript's native preview are not there.
- Of this Mac's installed extensions, most that are not language support bring views, debuggers or editors: track C.
- What the 56 installed extensions with code name in their main file (a rough text search:
  a bundled library counts, code in other files does not): `registerCommand` 46, `showQuickPick` 28, `createStatusBarItem` 24, `createTerminal` 18,
  `createTreeView` 12, `getSession` (sign-in) 11, `createWebviewPanel` 10, `registerWebviewViewProvider` 7,
  `registerCustomEditorProvider` 4.
- Of the 8 that declare a debugger, only Go's manifest says how its adapter starts. The rest need a recipe or the host.

## A0: real repositories, 2026-12-28

Throwaway client; load average 60 to 70 on 14 cores, servers held to 4 threads, so times read high. One run each.
Rust: copies of ottospace, build scripts and proc macros off. TypeScript: two checkouts of a large repository.

| Server | First hover | Definition, completion after it | Once warm (median) | Resident | Footprint |
|---|---|---|---|---|---|
| TypeScript 7, two checkouts at once | 5.9 s each | 2 ms, 0.25 s | about 1 ms | 1.1 to 1.2 GB each | 1.1 to 1.2 GB each |
| rust-analyzer, `ottospace-core`, two copies at once | 10 to 13 s | 5 ms, 0.14 s | 5 ms or less | 1.2 GB each | 0.8 GB each |
| rust-analyzer, `ottospace` (GPUI) | **45 s** | 3 ms, 0.8 s | 1 to 16 ms | **3.7 GB** | 2.8 GB |
| One rust-analyzer for two copies, `ottospace` | 79 s, then 18 s in the second | 4 ms, 0.4 s | 1 to 21 ms | 4.3 GB | 4.7 GB |
| rust-analyzer as it comes (indexes everything first), `ottospace-core` | 23 s | 2 ms, 0.9 s | not reached | 3.5 GB, still indexing at 110 s | not read |

What follows:

- **Go on with A.** Warm answers are instant; the cost is the start and the memory.
- **Indexing ahead (`cachePriming`) off.** A third of the memory in the core, and a sooner first hover. Hover, definition
  and completion worked without it.
- **One rust-analyzer for all worktrees of a repository**, not one each: a second root adds about 1.9 GB of footprint
  where a second server adds 2.8, and answers in 18 s, not 45.
- **Start before the first question**: 45 s is too long to wait on a key. Start when a file is opened to edit or read in
  a repository turned on, and say "rust-analyzer is reading" while it is.
- **Build scripts and proc macros off** still answers, and wrote no `target`. What is missing (derived methods, code a
  macro makes) was not measured: with them on it would compile most of the app.
- **TypeScript 7 has no source yet.** TypeScript 6 has no such server, and Open VSX lacks it. It
  comes from npm: a pinned `@typescript/typescript-<platform>`, or a path in settings. A repository on 6 is then read by 7.

## The runtime

**bun for `config.ts`, Node for language servers.** They look like one need and are not:

- `config.ts` is our contract: a small API we choose. bun fits (runs TypeScript, 58 MB), as its plan says (`docs/ai/config-ts/plan.md`).
- Extensions are written and tested for Node. bun already fails on the first one tried. The cause is not known.
- Node is 141 MB. Do not bundle it: use the one on `PATH`, else say which server needs it. Later, fetch a pinned one
  the first time something needs it, if people lack it. C needs Node for certain, so decide by C1.

What the two can share is the launcher: a child on pipes, killed when late, restarted a few times, then stopped.

## How it fits

- **Core** (`model/language.rs`): which server a file gets, what is asked, what is shown. A request carries the
  buffer's `version()`; an answer to an older one is dropped. Accepting a completion is one `replace_all`, so one undo.
- **New crate `ottospace-lsp`**: framing, JSON-RPC, positions, child processes. It keeps the text it last sent and sends the one
  span that changed. Positions must do UTF-16: basedpyright offers no UTF-8.
- **Shell**: draws the popup; carries out `Effect::Lsp…`.
- **Colours stay tree-sitter's.** No TextMate grammars.

**Attention.** Nothing covers the text unasked, but A4d's list: hover is a key (`K` in vim's Normal, one more for everyone) or ⌘ held
over a word. Completion is ⌃Space, and as you type (the user asked, 2026-12-30), a setting: `editor.suggest_as_you_type`, on. (⌃Space may be macOS's input-source key; ⌃N is
the editor's own.)

**Memory** (A0). One server a repository and language, its worktrees as folders of it, only those with a file open. It starts
when a file there is opened, stops after some minutes with none, and at most two run, the least used stopped first.

**Trust.** A server runs as you, and may run the repository's code (rust-analyzer: build scripts and proc macros,
off by default here; `cargo` and rust-analyzer still
read the repository's own config, which can name programs). So a
server starts only in a repository you turned it on for, asked once, never by an agent. A pull request's checkout of
someone else's asks again.

A2 is not done without it: the core starts no server, and gives it no folder, that the user did not turn on (a test
for each `Origin`).

## Roadmap

Each ships alone, behind a `language` flag (A), `debug` (B) or `extensions` (C).

**A. Language features**

| # | What | Proof |
|---|---|---|
| A0 | Done: the spike above | |
| A1 | `ottospace-lsp`: start, sync, stop. Several folders to one server. Built | a fake server: late, crashed, wrong, UTF-16 |
| A2 | **Hover, for TypeScript**: the server's path in settings, trust, the memory limit. Built: ⌘Y and `K`; ⌘ held over a word is not | e2e with the fake; pictures |
| A3 | **Go to definition**: F12, `gd`, ⌘-click; back by ⌃- and ⌃O. Built. No way forward again. Underlined as the caret rests on it (asked with its uses), with a count where several are named, which F12 lists | e2e with the fake; pictures |
| A3b | **Rust**, on the same: one server for a repository's worktrees | memory with two worktrees |
| A4 | **Completion** on ⌃Space or ⌥Esc: filter, accept, undo. Built, for TypeScript | core property test; typing latency unchanged |
| A4b | **Status bar**: the focused file's server, off, starting, working, ready or stopped. Built | core test; e2e |
| A4c | **In a diff**: the hover (`gh`, `K`, ⌘Y) on a line that is in the file as it is now, in a pane and the code view. The file is read, or its editor's text taken, and the row found in it by its number and its words. Go to definition from one: the file itself opens among the panes, ⌃- and ⌃O come back to the diff, the code view too. Built | core test; e2e |
| A4d | **Completion as you type**: asked as a word is begun, or after a `.`, of a server that is ready, and shown only with something to offer. ↵ is a line break until part of a word is typed that it would finish; vim's Esc leaves Insert at once. Closed, it stays so until the next word | core tests; e2e |
| A4e | **Imports**: an offer of another file or package is listed after those in scope. Taken, the word is typed at once and its import asked for (`completionItem/resolve`, of the text as it is then; asked again if that changed), then added away from the caret: one undo with the word, the rows on show where they were. Built | core tests; real TypeScript 7; e2e |
| A4f | **Snippets**: what TypeScript 7 sends with `snippetSupport` and its settings answered (`workspace/configuration`: `suggest.classMemberSnippets`, `suggest.objectLiteralMethodSnippets`, `preferences.jsxAttributeCompletionStyle`): a class's or an object's methods, a `switch`'s cases, a JSX attribute's value. TypeScript 7.0 sends the last two alone. ⇥ ⇧⇥ go between its places, each marked, until the last, Esc, or the caret is elsewhere; what a method's types import is added with it, one undo. Left out: one number's places filled in together, variables. Built | core tests; real TypeScript 7.0 and 7.1; e2e |
| A5 | **Document highlights**: the word's other places in its file, once the caret has rested on it for 150 ms, in files and diffs. Asked only of a server that is ready: it starts none and shows no card. One place alone is not lit | e2e; no frames at rest |
| A6 | **Code lenses**, in the insets comments use, off until turned on: they add rows | e2e; layout still while they load |
| A7a | **Errors and warnings** underlined in the files on show, diffs too: pulled (`textDocument/diagnostic`) once a text has rested for 400 ms, and again when another open file changes or the server says files on disk did (`workspace/diagnostic/refresh`; it watches them itself). F8, `]d`; the status bar's count | e2e; no frames at rest |
| A7b | **References**: ⇧F12, `gr`, in the palette: narrowed by typing, each gone to as a definition, so ⌃- comes back; from the code view's diff too. The shell reads the lines, an open file's as it is there. TypeScript searches the projects it has loaded: another package's uses may be missing, a library's name is found in the file asked in and the library's types alone (7.0.2 and 7.1.2). Built | core tests; real TypeScript 7; e2e |
| A7c | **Rename**: F2, the name typed over in the card (`prepareRename`), then every place changed (`rename`). All or none: each place must still be the name, in this checkout, not in `node_modules`. Open files change as typed text and are saved if they were; the shell writes the others, each only as it was read. The server takes any text as a name, so the core refuses what is none. Of an import it changes that file alone (`tide as swell`), so the shell asks again where the name is defined, and takes that if it has the word asked of. Left out: a preview, one undo over all files, files moved. Built | core tests; real TypeScript 7.1; e2e |
| A7d | **Signature help**: a card over the line as `(` or `,` is typed, or ⇧⌘Space (`textDocument/signatureHelp`): the parameter at the caret lit, its comment. One question at a time, asked again of where the caret is now; gone at the first answer of no call. Across the line from the completion list. Left out: going through overloads by key (the server picks one by the arguments). Built | core tests; real TypeScript 7.1; e2e |

A lens is often a command the *extension* carries out, not the server (rust-analyzer's Run). A6 does the few we know
(show references, run in a terminal) and hides the rest until C.

**Where servers come from**, beside A from A4 on

| # | What | Proof |
|---|---|---|
| S1 | Inside VS Code's installed extensions, found as themes are | made-up folders |
| S2 | **Open VSX**: search, install, update, remove; themes first (data alone), then servers by recipe | fixture registry; a bad hash, a path out of the folder, a zip bomb refused |

**C. The host, for Maestro**, much later; it can be loaded from a folder before S2

| # | What | Proof |
|---|---|---|
| C0 | Spike: Maestro's `activate()` on a stub `vscode` in Node, each missing call logged | it activates; the list of calls, in order |
| C1 | The host: a Node child, started on demand, stopped when it hangs. Commands in the palette, quick picks, messages, settings, secrets | a fixture extension; a loop, a crash |
| C2 | **Webviews, and the text editors**: `.entity` and plan files open in Maestro's editor, saved by our buffer | fixture; Maestro by hand |
| C3 | **`.flow`**: a document of the extension's own, with its dirty dot, save, undo and backup | the same |
| C4 | **Sidebar**: the solution explorer's trees, then webview views, under one Extensions section | the same |
| C5 | **Maestro's debuggers**, in B's views | the same |

C3 is the milestone: a flow opened, edited and saved in ottospace. A call we lack fails by name, and the extension's row says which.

**B. Debugging**, before C5, much later too

| # | What | Proof |
|---|---|---|
| B1 | Launch, breakpoints in the gutter, stop, step | a fake adapter |
| B2 | Stack and variables, in a pane of their own | e2e; pictures |
| B3 | Adapters by recipe, for Rust (CodeLLDB) and TypeScript (js-debug); `launch.json` read | each run once by hand |

A **recipe** is data: extension id, server's path, arguments, runtime, languages. e.g. `detachhead.basedpyright`:
`dist/server.js --stdio`, Node, Python. It is needed because a manifest does not say how its server starts. We ship a
few; settings add more. Until C, an extension with no recipe says "themes only" or "not supported", never half works.

**Installing** (S2) is a new use of the network: started by the user only, `https:`, SHA-256 checked, unpacked into
`~/.ottospace/extensions`, no install script run, versions pinned, no silent update. The hash and signature say the file
is the registry's, not that it is safe. Pylance is out: its licence is for Microsoft's products.

## The extension host

| Way | For | Against |
|---|---|---|
| Our own `vscode` module on Node | Small; grows by need; every call passes our rules | Each extension finds the next missing call |
| Theia's plugin host, reused | Wide API, made to run VS Code extensions | Its other half is Theia's services, which we would write; EPL-2.0 or GPL-2.0 with the classpath exception, to be checked |
| VS Code's own host | The real API | An internal protocol, free to change each release; the most services to write |

**Our own**: one target, 63 calls named, and code we can change where a call is not worth building.

**An extension is not the user.** Its acts get an `Origin::Extension`: it may add what the user opens; it may not take
the keyboard, open a pane or show a notice unless answering the user's own act. Status bar items and messages go to its
row, not over the work. This will make some extensions quieter than in VS Code.

**It is not contained either.** It runs as you, with your files and network. So: installed only by the user, turned on
per extension, the code's hash recorded, never installed or turned on by an agent. Webviews are a page kind of their
own: an ottospace app's page has no network, and many webviews expect it.

**Out**, unless asked for: notebooks, test explorer, source control providers, remote and Live Share, and Microsoft's
extensions whose licence allows only its own products (Pylance, the C# debugger).
