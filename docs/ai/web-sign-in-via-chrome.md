# Web panes: sign in through Chrome (design note, 2026-12-02)

Status: proposed. Nothing built.

## The problem

Some sites refuse to sign in inside a web pane ("unable to verify device", Google's "this browser
or app may not be secure"). They detect an embedded Chromium (CEF): no Google API keys, no Chrome
brand in the client hints, automation signals. The same sign-in works in Google Chrome.

## Options

| Option | Verdict |
|---|---|
| Point CEF at Chrome's own profile folder | No. Chrome locks it while running; Chrome and CEF are different Chromium versions, and either may migrate the profile so the other breaks; cookies are encrypted with a Keychain key ("Chrome Safe Storage") CEF does not use (`use-mock-keychain`). |
| Import cookies from the user's Chrome profile | No. It takes every login the user has, not the one asked for, and needs the Keychain key. |
| **Sign in through Chrome in a fresh, throwaway profile, then move that profile's cookies to the pane's profile** (the owner's idea) | Proposed. One site's sign-in, the user's own act, nothing of the user's Chrome read. |
| Make CEF look like Chrome (user agent and client hints) | Try first: an hour's spike. Cheap if it works; Google tends to block it again. |

## The flow

1. The user, on a web pane: **Sign in with Chrome…** (the header's ↗ menu, the palette). The
   user's act only: the core refuses it from any other origin; no socket request starts it.
2. ottospace makes `<home>/web/signin-<n>` (mode 0700) and starts Google Chrome on it, a fixed argv:
   `--user-data-dir=<dir> --remote-debugging-pipe --no-first-run --no-default-browser-check <the pane's address>`.
   A pipe, not a port: no other process can attach. Chrome refuses remote debugging on its
   default folder (136+), and allows it on a folder of its own like this one.
3. The user signs in in Chrome. ottospace shows one toast: "Sign in in Chrome, then Done" with
   Done and Cancel. Done is the user's word that they have finished: ottospace never guesses
   from the page.
4. On Done, ottospace asks Chrome over the pipe for the profile's cookies
   (`Storage.getCookies`). Chrome decrypts them itself, so ottospace needs no Keychain access.
   The fresh profile holds only this sign-in. The toast names the sites (domains only) before
   anything is copied: Import, or Cancel.
5. Import writes them into the pane's profile (CEF's cookie manager, `set_cookie`), keeping
   `httpOnly`, `secure`, `sameSite`, expiry and partition key. The pane reloads.
6. Chrome is closed (`Browser.close`), and once it has exited the folder is deleted. Cancel, a
   failure, or quitting ottospace does the same. At start, ottospace deletes any `signin-*` folder
   left over from a crash.

## Limits

- **Device-bound sessions (DBSC).** Chrome binds some Google session cookies to a key it keeps
  for that profile. Copied cookies may work only until their next refresh. Test Google first: if
  they expire within minutes, this option fails for Google and the spike above is the only one.
- Sites that tie a session to the user agent, IP address or TLS fingerprint may reject the
  copied cookies.
- Cookies only. A single-page app that keeps its token in `localStorage` or IndexedDB stays
  signed out. `DOMStorage` over the same pipe could follow; not in the first slice.
- Passkeys and WebAuthn inside CEF are a separate question.

## Safety

- Cookies are never in the state, the event log, a reply or a toast: the toast shows domains only.
- ottospace never reads the user's own Chrome folder or the Keychain, and never starts Chrome on
  its default folder.
- The folder is the user's alone (0700) and lives only as long as the sign-in.
- **Agent mode.** Since #590 every task's agent may act on any web pane at the default level (Act). A
  profile holding an imported sign-in is a logged-in account: the open decision below is whether
  such a pane starts lower.

## Tests

- `OTTOSPACE_CHROME` (read only under `OTTOSPACE_E2E`) stands for Chrome: a stand-in that speaks
  the DevTools protocol over the pipe and returns made-up cookies. A test run that names none
  starts no Chrome, never the user's.
- Core: the flow as `Action`s and `Effect`s (start, Done, Import, Cancel, Chrome exited); only the
  user's origin starts or imports; a quit or cancel always ends with the folder's removal.
- e2e: the stand-in's cookies reach the pane's profile; Cancel copies none; the folder is gone after each.

## Slices

1. Spike: Chrome's user agent and client hints in CEF. Done if Google signs in.
2. Core: the flow, its refusals, a property-test maker for each new action.
3. Shell: Chrome over the pipe, `Storage.getCookies`, CEF's `set_cookie`, the sweep at start.
4. Docs (`reference.md`, `site/docs.html`, cheat sheet), behind `web_panes`.

## Open decisions

1. Agent mode on a profile with an imported sign-in: the default (Act) like every pane, or See
   until the user picks Act? Recommended: See.
2. Which Chrome: only `/Applications/Google Chrome.app`, or also Chrome Beta, Canary and
   Chromium if present? Recommended: Google Chrome only at first.
3. Whether to also copy `localStorage` for the signed-in site (slice 3 or later).
