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
| **Sign in through Chrome in a fresh, throwaway profile, then move the site's cookies to the pane's profile** (the owner's idea) | Proposed. One site's sign-in, the user's own act, nothing of the user's Chrome read. |
| Make CEF look like Chrome (user agent and client hints) | Not for Google: its OAuth policy forbids embedded user agents whatever they claim to be. Perhaps for other sites. |

## The flow

1. The user, on a web pane: **Sign in with Chrome…** (the header's ↗ menu, the palette). The
   user's act only: the core refuses it from any other origin; no socket request starts it.
2. ottospace makes `<home>/web/signin-<n>` (mode 0700) and starts Google Chrome on it with a fixed
   argv and a blank page: `--user-data-dir=<dir> --remote-debugging-pipe --disable-sync
   --no-first-run --no-default-browser-check about:blank`. The pane's address goes over the pipe
   (`Page.navigate`), `http`/`https` only, never in the argv, where another process could read a
   token in it. The pipe has no listening port, so nothing else can attach to the debugging
   connection. Chrome refuses remote debugging on its default folder (136+), and allows it on a
   folder of its own like this one. `--disable-sync`: signing in to Chrome itself syncs nothing.
3. The user signs in in Chrome. ottospace shows one toast: "Sign in in Chrome, then Done. Keep
   Chrome open" with Done and Cancel. Done is the user's word that they have finished: ottospace
   never guesses from the page. If Chrome exits first, the pipe is gone and the cookies with it
   (on disk they are under the Keychain key ottospace does not read): "Chrome closed before Done:
   nothing imported", and the folder is removed.
4. On Done, ottospace asks Chrome over the pipe for the profile's cookies (`Storage.getCookies`).
   Chrome decrypts them itself: ottospace needs no Keychain access. The profile holds more than
   the sign-in (trackers, CDNs, the identity provider's own session), so a dialog lists the sites
   to import, the pane's site ticked and the others not: importing the site's session need not
   import the user's Google account. The dialog is no notice: the sites are never in the state
   (a toast's text is in every reply).
5. Import writes the ticked sites' cookies into the pane's profile (CEF's cookie manager,
   `set_cookie`):
   - A domain cookie (CDP's domain starts with `.`) keeps its domain. A host-only one gets an
     empty domain and the URL `https://<host><path>`, so it is not widened to subdomains and a
     `__Host-` cookie stays valid.
   - `httpOnly`, `secure`, `sameSite` and expiry are kept. A partitioned (CHIPS) cookie is
     skipped and counted: CEF's cookie has no partition key.
   - A session cookie (no expiry) lasts until ottospace quits unless the profile's context sets
     `persist_session_cookies`; the profile's context does, from its first import on.
   - Every write's callback is awaited. Any failure deletes the cookies this import already
     wrote, and says so; the pane reloads only after all of them succeeded.
6. Chrome is closed (`Browser.close`), and once it has exited the folder is deleted. Cancel, a
   failure, or quitting ottospace does the same. At start, ottospace deletes a leftover
   `signin-*` folder, but only once the Chrome in its `SingletonLock` is gone (ottospace started
   it, so it may kill that pid alone).

## Limits

- **Device-bound sessions (DBSC).** Chrome binds some Google session cookies to a key it keeps
  for that profile. Copied cookies may work only until their next refresh.
- **The automation flag.** `--remote-debugging-pipe` makes `navigator.webdriver` true; a site that
  refuses automation refuses this Chrome too. The first check is a sign-in by hand in Chrome
  started with exactly this argv: if the site refuses it, nothing below helps.
- Sites that tie a session to the user agent, IP address or TLS fingerprint may reject the
  copied cookies.
- Cookies only. A single-page app that keeps its token in `localStorage` or IndexedDB stays
  signed out.
- Passkeys and WebAuthn inside CEF are a separate question.

## Safety

- **The cookie file is weaker than Chrome's.** CEF runs with `use-mock-keychain`: it encrypts a
  profile's cookie file with a fixed, public key, so any process of the user (an agent's
  terminal included) can read a session imported there, whatever the pane's agent mode level.
  True of every web pane's logins today; an import makes it matter more. Either the browser gets a
  real Keychain key for profiles that hold an import (one Keychain prompt), or the user accepts
  this: decision 1.
- Cookies are never in the state, the event log or a reply; the sites imported neither.
- ottospace never reads the user's own Chrome folder or the Keychain, and never starts Chrome on
  its default folder.
- **Agent mode.** Since #590 every task's agent acts on any web pane at the default level (Act),
  and a grant is the pane's, while cookies are the profile's: every pane on that profile gets the
  account. A limit therefore applies to the profile: every pane on a profile that holds an import,
  now and later. Decision 2.

## Tests

- `OTTOSPACE_CHROME` (read only under `OTTOSPACE_E2E`) stands for Chrome: a stand-in that speaks
  the DevTools protocol over the pipe and returns made-up cookies. A test run that names none
  starts no Chrome, never the user's.
- Core: the flow as `Action`s and `Effect`s (start, Done, Import, Cancel, Chrome exited, a write
  failed); only the user's origin starts or imports; every end removes the folder.
- e2e, under `OTTOSPACE_E2E_WEB` (the web bundle: a real CEF): the stand-in's cookies reach the
  pane's profile; Cancel and a failed write leave none. The state's `counts.cookies_imported`,
  `cookies_skipped` and `cookies_failed` (test runs only, null outside one) say so; never a
  cookie or a site.

## Slices

1. By hand: the site signs in in Chrome started with the argv above. If not, stop.
2. Core: the flow, its refusals, its feature (`web_panes`, `Action::feature`), a property-test
   maker for each new action.
3. Shell: Chrome over the pipe, `Storage.getCookies`, the sites dialog, CEF's `set_cookie`, the sweep
   at start.
4. Docs (`reference.md`, `site/docs.html`, cheat sheet).

## Open decisions

1. The cookie file: a real Keychain key for profiles with an import, or accept the mock key's
   weakness? Recommended: the Keychain key.
2. Agent mode on a profile with an import: the default (Act) like every pane, or See on every
   pane of that profile until the user picks Act? Recommended: See.
3. Which Chrome: only `/Applications/Google Chrome.app`, or also Beta, Canary and Chromium?
   Recommended: Google Chrome only at first.
