# Web panes: a sign-in from Chrome (design note, 2026-12-02; revised 2026-12-16)

Status: proposed. Nothing built.

## The problem

A web pane starts signed out of everything the user is signed in to in Chrome, and some sites
refuse to sign in inside one at all ("unable to verify device", Google's "this browser or app may
not be secure"): they detect an embedded Chromium (CEF).

## Options

| Option | Verdict |
|---|---|
| Point CEF at Chrome's own profile folder | No. Chrome locks it while running; Chrome and CEF are different Chromium versions, and either may migrate the profile so the other breaks. |
| **Import chosen sites' cookies from the user's Chrome profile** (orca's model) | **Proposed, the main path.** No new sign-in: the user is usually signed in already. Scoped to the sites the user ticks; rows of other sites are never decrypted. |
| Sign in through Chrome in a throwaway profile, then move the site's cookies over | The fallback, later: for a user who will not let ottospace read Chrome. Needs a fresh sign-in, and `--remote-debugging-pipe` sets `navigator.webdriver`, which some sites refuse. See "Fallback". |
| Make CEF look like Chrome (user agent and client hints) | Not for Google: its OAuth policy forbids embedded user agents whatever they claim to be. |

The first version of this note refused the import because "it takes every login the user has".
Orca (stablyai/orca, `src/main/browser/cookies/`) shows the scope answers that: the user picks
sites, and only their rows are read.

## How orca does it

1. A table of browsers: each one's cookie file and Keychain service (`Chrome Safe Storage`).
2. A snapshot: `Cookies` and `Cookies-wal` copied together, again until both files' stats hold
   still (recent cookies may be only in the WAL), opened read-only; `meta.version` read.
3. The scope (all sites, this site, chosen sites) filters rows before any is decrypted.
4. The key: `security find-generic-password -s "Chrome Safe Storage" -a Chrome -w` (a Keychain
   prompt), then PBKDF2-SHA1, salt `saltysalt`, 1003 rounds, 16 bytes.
5. `v10` values: AES-128-CBC, IV 16 spaces. From schema 24 the plaintext starts with
   `sha256(host_key)`, checked and stripped (it also proves the key). `v20` (Windows'
   app-bound encryption) is skipped and counted.
6. Skipped: Google's device-bound integrity cookies (`SIDCC`, `__Secure-1PSIDCC`,
   `__Secure-3PSIDCC`, `__Secure-STRP`, `AEC`), expired rows, rows whose partition is unreadable.
7. Written under a lock on the target session: only the imported domains' cookies are replaced,
   other logins stay; flags kept; the store flushed.
8. A record of the source and sites (never values) makes Refresh possible.
9. Later: an offer on a sign-in page when another browser has a newer login for its site, and an
   agent's request (`orca cookie import --domain`), which the person approves on the page.

## The flow

1. The user, on a web pane: **Import Sign-in from Chrome…** (the pane header's ⋯ menu, the
   palette). ↗ stays one click to open the page in the browser; the ⋯ app and slot panes already
   have (`slot_panes.rs`, `MenuOf::Pane`) shows on web panes too, with this and Refresh. The user's
   act only: the core refuses it from any other origin; no socket request starts it.
2. ottospace lists Google Chrome's profiles (`~/Library/Application Support/Google/Chrome/*`,
   names from its `Local State`) and the sites each holds (`host_key`s, unencrypted). A dialog:
   the profile, and the sites, the pane's site (its registrable domain) ticked, the others not.
   The sites are never in the state or the event log (a toast's text is in every reply).
3. On Import, ottospace snapshots the profile's `Cookies` and `Cookies-wal` into a 0700 folder of
   its own, and asks the Keychain for `Chrome Safe Storage` (macOS shows its prompt: the user's
   consent). The key is held only for the import, never written.
4. Only ticked sites' rows are decrypted. Rows are planned in the core: skipped as above, a
   partitioned (CHIPS) cookie too (CEF's cookie has no partition key), each skip counted.
5. Written into the pane's profile (CEF's cookie manager, `set_cookie`):
   - A domain cookie (`host_key` starts with `.`) keeps its domain. A host-only one gets an empty
     domain and the URL `https://<host><path>`, so it is not widened to subdomains and a `__Host-`
     cookie stays valid.
   - `httpOnly`, `secure`, `sameSite` and expiry are kept.
   - The ticked sites' existing cookies in the profile are replaced; others stay.
   - The profile's context sets `persist_session_cookies`, so a session cookie outlives a quit.
   - Every write's callback is awaited. A failure deletes what this import wrote and says so; the
     pane reloads only after all succeeded. The store is flushed.
6. The snapshot folder is deleted, on success, failure or cancel. At start, ottospace deletes a
   leftover one.
7. The profile keeps a record, `<home>/web/profile-<name>.imports.json`: the source profile and
   the sites, never a value. **Refresh from Chrome** (the same ⋯ menu) imports those sites again.

A toast says the outcome in counts: "Imported 14 cookies for 2 sites; 3 skipped". Never a site.

## Where it lives

| Piece | Crate |
|---|---|
| Chrome's spec (folder, Keychain service): one entry, a table so another browser is a row | `ottospace-core` |
| The plan: rows (domain, name, path, flags, expiry, partition) and ticked sites in, writes and counted skips out | `ottospace-core`, unit tests |
| Actions `CookieImportStart`, `CookieImportPick`, `CookieImportDone`, `CookieImportFailed`, `CookieRefresh`; refusals by origin; feature `web_panes`; a property-test maker each | `ottospace-core` |
| The Keychain key (Security.framework) | `ottospace-mac` |
| Snapshot, SQLite read, decrypt | the shell's `cookie_import.rs`, read-only; tested on a fixture database encrypted with a known key |
| `set_cookie`, the dialog, reload | the shell (`web.rs`) |

## Limits

- **Device-bound sessions (DBSC).** Chrome binds some Google session cookies to a key it keeps
  for that profile. Copied cookies may work only until their next refresh; then the user signs in
  in the pane.
- Sites that tie a session to the user agent, IP address or TLS fingerprint may reject the
  copied cookies.
- Cookies only. A single-page app that keeps its token in `localStorage` or IndexedDB stays
  signed out.
- Passkeys and WebAuthn inside CEF are a separate question.

## Safety

- **The cookie file.** CEF runs with `use-mock-keychain` (`web.rs`): it encrypts every profile's
  cookie file with a fixed, public key, so any process of the user can read a session imported
  there. Decided: the browser gets a real Keychain key. The switch is the browser's, not a
  profile's, so every profile changes at once. To check before building: the Keychain item CEF
  uses; whether logins kept under the mock key are lost once (likely: the user signs in again); and
  whether an ad hoc signed build (each update a new signature) asks again after every update.
- ottospace reads Chrome's folder and its Keychain item only on the user's Import or Refresh, and
  decrypts only ticked sites' rows. It never writes there.
- Cookies are never in the state, the event log or a reply; the sites imported neither.
- **Agent mode.** Decided: no limit of its own. A profile with an import is like any other: every
  task's agent acts on its panes at the default level (Act), and so on every account imported
  there. Anything in ottospace is the agents'; the user imports knowing that.

## Tests

- `OTTOSPACE_CHROME_HOME` (read only under `OTTOSPACE_E2E`) stands for Chrome's folder: a made-up
  profile with a fixture `Cookies` file, and `OTTOSPACE_CHROME_KEY` its made-up key in place of the
  Keychain. A test run that names none lists no profile, never the user's Chrome or Keychain.
- Core: the plan (scope, skips, host-only vs domain, replacement); only the user's origin starts,
  imports or refreshes.
- Reader: the fixture decrypted, a wrong key refused by the host hash, a WAL-only row found.
- e2e, under `OTTOSPACE_E2E_WEB`: the fixture's cookies reach the pane's profile; Cancel and a
  failed write leave none; Refresh imports again. The state's `counts.cookies_imported`,
  `cookies_skipped` and `cookies_failed` (test runs only) say so; never a cookie or a site.

## Slices

1. By hand: GitHub, Jira and Google cookies decrypted from Chrome, set in a CEF profile, the
   session holds. If not, stop.
2. Core: the spec, the plan, the actions and refusals, tests.
3. Reader: snapshot and decrypt, the fixture test.
4. Shell: the Keychain, the dialog, `set_cookie`, reload, the e2e test.
5. The real Keychain key for CEF, its migration.
6. Refresh.
7. Later: an offer chip on a sign-in page when Chrome holds a login for its site (an offer, never
   a notice); an agent's request naming sites, approved by the person in place, no value ever
   returned.
8. Docs (`reference.md`, `site/docs.html`, cheat sheet).

## Fallback: sign in through a throwaway Chrome

For a user who will not let ottospace read Chrome. ottospace starts Google Chrome on
`<home>/web/signin-<n>` (0700) with `--user-data-dir=<dir> --remote-debugging-pipe --disable-sync
--no-first-run --no-default-browser-check about:blank`, sends the pane's address over the pipe, and
on the user's Done reads the profile's cookies with `Storage.getCookies` (Chrome decrypts them: no
Keychain). The same sites dialog and write follow; then `Browser.close` and the folder removed.
`--remote-debugging-pipe` sets `navigator.webdriver`, so a site that refuses automation refuses it.

## Decided

1. Import from Chrome is the main path; the throwaway Chrome is the fallback.
2. The browser gets a real Keychain key in place of `use-mock-keychain`.
3. Agent mode: no limit for a profile with an import (Act, as every pane).
4. Google Chrome only at first.
