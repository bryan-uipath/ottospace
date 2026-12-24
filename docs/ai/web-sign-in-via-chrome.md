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
sites, and only their values are decrypted.

## How orca does it

1. A table of browsers: each one's cookie file and Keychain service (`Chrome Safe Storage`).
2. A snapshot: the profile's `Network/Cookies` (Chromium 96 on; else `Cookies` at its top) and its
   `-wal` copied together, again until both files' stats hold
   still (recent cookies may be only in the WAL), opened read-only; `meta.version` read.
3. Every row is read (`SELECT * FROM cookies`); the scope (all sites, this site, chosen sites)
   filters them before any is decrypted.
4. The key: `security find-generic-password -s "Chrome Safe Storage" -a Chrome -w` (a Keychain
   prompt, unless the user chose Always Allow before), then PBKDF2-SHA1, salt `saltysalt`, 1003 rounds, 16 bytes.
5. `v10` values: AES-128-CBC, IV 16 spaces. From schema 24 the plaintext starts with
   `sha256(host_key)`, checked and stripped (it also proves the key). `v20` (Windows'
   app-bound encryption) is skipped and counted.
6. Skipped: Google's device-bound integrity cookies (`SIDCC`, `__Secure-1PSIDCC`,
   `__Secure-3PSIDCC`, `__Secure-STRP`, `AEC`), expired rows, rows whose partition is unreadable.
7. Written under a lock on the target session, a merge: each imported cookie overwrites the one of
   its name, domain and path, and a same-name cookie that would shadow it is removed; the site's
   other cookies stay, and so do other sites'. A row it cannot decrypt keeps the target's cookie in
   that slot. Flags kept; the store flushed.
8. A record per site: the source profile, and for each cookie written its name, domain, path,
   expiry and a short hash of its value. Refresh compares it with the jar: a site whose cookies
   changed in Orca (a sign-in there) is kept unless the user asks to overwrite it.
9. Later: an offer on a sign-in page when another browser has a newer login for its site, and an
   agent's request (`orca cookie import --domain`), which the person approves on the page.

## The flow

1. The user, on a web pane: **Import Sign-in from Chrome…** (the pane header's ⋯ menu, the
   palette). ↗ stays one click to open the page in the browser; the ⋯ app and slot panes already
   have (`slot_panes.rs`, `MenuOf::Pane`) shows on web panes too, with this and Refresh. The user's
   act only: the core refuses it from any other origin; no socket request starts it. Into the
   pane's profile, the default one too (CEF's global context, on disk in `<home>/web/Default`).
2. Opening the dialog is the user's act of reading Chrome. ottospace lists Google Chrome's profiles
   (the keys of `Local State`'s `profile.info_cache`, names from it), snapshots the chosen one's
   cookie file (`Network/Cookies`, else `Cookies`) and its `-wal` into a 0700 folder of its own
   (never opening Chrome's live file, which Chrome holds and SQLite would write a `-shm` beside),
   and lists the sites the snapshot holds (`host_key`s, unencrypted). The dialog: the profile, and
   the sites, the pane's site (its registrable domain) ticked, the others not. A filter over them
   (words by spaces or commas, a site any is in shows; its keys the user's alone) and Tick N, which
   ticks every site shown (Untick N once all are), ticks many at once. The sites are never
   in the state or the event log (a toast's text is in every reply).
3. Import is the consent; ottospace then asks the Keychain for `Chrome Safe Storage` (macOS
   prompts unless the user chose Always Allow before; an ad hoc signed build is a new app to the
   Keychain after each update, so it prompts again), off the main thread: the read waits while the
   prompt is up. The key is held only for the import, never written.
   One read may show two prompts: macOS's `securityd` checks the item's trusted apps, then its
   partition list (`SecurityServerAcl::validate`), and asks for each. Allow answers one check and is
   not kept; Always Allow on the first answers both. The partition of a build with no Developer ID is
   its own hash (`cdhash:`), so each update is asked again; a Developer ID's (`teamid:`) would last.
   The log's `keychain` line says each read, its `why` and how long it waited.
4. Only ticked sites' rows are decrypted. They are planned in the core, given the time in the
   action that carries them (`now`): skipped as above, a partitioned (CHIPS) cookie too (CEF's
   cookie has no partition key), each skip counted. `SameSite=None` without `secure` becomes
   unspecified, as orca does (Chromium refuses it as it is).
5. Written into the pane's profile (CEF's cookie manager, `set_cookie`), orca's merge:
   - A domain cookie (`host_key` starts with `.`) keeps its domain, its URL
     `<scheme>://<domain without the dot>/`. A host-only one gets an empty domain and the URL
     `<scheme>://<host>/`, so it is not widened to subdomains and a `__Host-` cookie stays valid.
     The scheme is `https` for a secure cookie, `http` for one that is not, as orca's: Chromium
     binds a cookie to the scheme it was set from. The path is the cookie's own field.
   - `httpOnly`, `secure`, `sameSite` and expiry are kept.
   - Each imported cookie overwrites the profile's one of its name, domain and path; the site's
     other cookies and other sites' stay.
   - A write CEF refuses (`set_cookie` returns false at once, no callback comes; or its callback
     says it failed) is counted and skipped, the others go on, as orca does: the profile's cookie in
     that slot stays as it was. No undo: one refused row would otherwise block its site for good,
     and an undo could overwrite a login another pane of the profile made meanwhile. Only a fatal
     error (the context gone) stops the import, and the toast says how far it got.
   - Then shadows go, as orca's: the profile's cookies of the ticked sites are read
     (`visit_all_cookies`, filtered by site: `visit_url_cookies` misses subdomains and deeper
     paths), and one of a landed cookie's name that a request would send with it (another domain
     spelling or path) is deleted, so a stale `sid` is not sent first.
   - The pane reloads after the writes. The store is flushed.
   - With the setting `web_session_cookies` on (default off), every profile's context, the global
     one too (`Settings`), sets `persist_session_cookies`, so an imported session cookie outlives a
     quit. A side effect: any session login outlives a quit, as in Chrome with "Continue where you
     left off". Off, persistent cookies are kept and session ones end with a quit.
6. The snapshot folder is deleted when the dialog closes, on success, failure or cancel. At start,
   ottospace deletes a leftover one.
7. The profile keeps a record (`<home>/web/profile-<name>.imports.json`, the default's
   `default.imports.json`), orca's: the source profile, and per site every cookie the profile then
   holds for it (read as above, not only those written): name, domain, path, expiry, `httpOnly`
   and a short hash of its value, never a value. **Refresh from Chrome** (the same ⋯ menu) imports those sites again; a
   site whose cookies changed in the pane since (a sign-in there) is unticked, so Refresh never
   replaces a newer login unasked.

A toast says the outcome in counts: "Imported 14 cookies for 2 sites; 3 skipped". Never a site.

## Where it lives

| Piece | Crate |
|---|---|
| Chrome's spec (folder, Keychain service): one entry, a table so another browser is a row | `ottospace-core` |
| The plan: rows (domain, name, path, flags, expiry, partition) and ticked sites in, writes and counted skips out | `ottospace-core`, unit tests |
| Actions `CookieImportStart`, `CookieImportPick`, `CookieImportDone`, `CookieImportFailed`, `CookieRefresh`; refusals by origin; a new feature `cookie_import` (`web_panes` is retired); a property-test maker each | `ottospace-core` |
| The Keychain key (Security.framework) | `ottospace-mac` |
| Snapshot, SQLite read, decrypt | the shell's `cookie_import.rs`, read-only; tested on a fixture database encrypted with a known key |
| `set_cookie`, `visit_all_cookies`, the dialog, reload | the shell (`web.rs`) |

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
  there. Decided: the browser gets a real Keychain key, an item of ottospace's own. The switch is
  the browser's, not a profile's, so every profile changes at once. A test run keeps
  `use-mock-keychain` (`OTTOSPACE_E2E`): it never touches the Keychain. To check before building:
  how CEF names its Keychain item and whether its settings let ottospace name it; whether logins kept under the mock key are lost once (likely: the user signs in again); and
  whether an ad hoc signed build (each update a new signature) asks again after every update.
- ottospace reads Chrome's folder only when the user opens the dialog or Refresh, and its
  Keychain item only on Import or Refresh; it decrypts only ticked sites' rows and never writes
  there. The Keychain prompt is no consent of its own (Always Allow skips it): the user's Import is.
- Cookies are never in the state, the event log or a reply; the sites imported neither.
- **Agent mode.** Decided: no limit of its own. An import changes no pane's level: each keeps the
  one agent mode gives it (Act by default; Off after a profile switch today, `model/web.rs`), and
  an agent at Act acts on every account imported there. Anything in ottospace is the agents'; the
  user imports knowing that.

## Tests

- `OTTOSPACE_CHROME_HOME` (read only under `OTTOSPACE_E2E`) stands for Chrome's folder: a made-up
  profile with a fixture `Cookies` file, and `OTTOSPACE_CHROME_KEY` its made-up key in place of the
  Keychain. A test run that names none lists no profile, never the user's Chrome or Keychain.
- Core: the plan (scope, skips, host-only vs domain, replacement); only the user's origin starts,
  imports or refreshes.
- Reader: the fixture decrypted, a wrong key refused by the host hash, a WAL-only row found.
- e2e, under `OTTOSPACE_E2E_WEB`: the fixture's cookies reach the pane's profile; Cancel leaves
  none; a refused write is counted and leaves that slot's cookie as it was; a stale same-name
  cookie on a subdomain or deeper path is removed; an import survives a restart; Refresh imports
  again and keeps a site changed in the pane. The state's `counts.cookies_imported`,
  `cookies_skipped` and `cookies_failed` (test runs only) say so; never a cookie or a site.

## Slices

1. By hand: GitHub, Jira and Google cookies decrypted from Chrome, set in a CEF profile, the
   session holds, a session cookie survives a quit with `persist_session_cookies`, and whether the
   Keychain's Always Allow lasts over an update. If the session does not hold, stop.
2. Core: the spec, the plan, the actions and refusals, tests.
3. Reader: snapshot and decrypt, the fixture test.
4. Shell: the Keychain, the dialog, `set_cookie`, reload, the e2e test.
5. The real Keychain key for CEF, its migration.
6. Refresh.
7. Later: an offer chip on a sign-in page when Chrome holds a login for its site (an offer, never
   a notice), only once the user turns it on in Settings: knowing needs a read of Chrome's folder
   the user did not start each time; an agent's request naming sites, approved by the person in place, no value ever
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
