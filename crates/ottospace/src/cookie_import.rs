//! Chrome's cookies read for an import (`cookie_import` flag, `docs/ai/web-sign-in-via-chrome.md`)
//! on a thread of their own: its profiles listed, one's cookie file and WAL copied into a 0700
//! folder of ottospace's (Chrome's live file is never opened), its sites listed, and on the user's
//! Import the ticked sites' rows decrypted with the Keychain's key. Values stay here, by row, for
//! the write; the core gets rows without them. What is written, skipped or said is the core's.

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::{Context, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, SharedString, Styled, Window, div};
use gpui::{StatefulInteractiveElement, prelude::FluentBuilder, px, rgb};
use ottospace_core::cookie_import::{Browser, CHROME, Dialog, Failure, Row, SameSite, SourceProfile, Stage, Write};
use ottospace_core::{Action, Kind, Origin, theme};
use rusqlite::{Connection, OpenFlags};
use sha2::{Digest, Sha256};

use crate::web::CookieOut;
use crate::{Workspace, ui};

/// A copy's folder in the browser's (`<home>/web`): `cookie-import-<pid>-<id>`.
const FOLDER: &str = "cookie-import-";
/// Seconds from 1601 (Chromium's epoch) to 1970.
pub(crate) const EPOCH_1601: u64 = 11_644_473_600;
/// From this cookie schema on, a value starts with the SHA-256 of its host.
const HOST_HASH_SCHEMA: i64 = 24;
/// Copies of a file that changes while copied, at most.
const SNAPSHOT_TRIES: usize = 5;

/// What a read found, for the core.
pub enum News {
    Listed {
        id: u64,
        sources: Vec<SourceProfile>,
        source: usize,
        sites: Vec<String>,
        pane_site: Option<String>,
        /// The copy, none if it could not be made.
        copy: Option<PathBuf>,
    },
    Rows {
        id: u64,
        rows: Vec<Row>,
        values: Vec<String>,
    },
    Failed {
        id: u64,
        failed: Failure,
    },
    Written {
        id: u64,
        written: crate::web::Written,
    },
}

/// The import's copy and the rows read from it with their values, until it ends.
struct Held {
    id: u64,
    copy: PathBuf,
    rows: Vec<Row>,
    values: Vec<String>,
}

/// The reads on their way, and what the last one keeps.
pub struct Reader {
    news_in: Sender<News>,
    news: Receiver<News>,
    held: Option<Held>,
}

impl Reader {
    /// A reader; a copy a run no longer alive left is removed (another live one's stays).
    pub fn new() -> Self {
        if let Some(web) = web_folder() {
            for entry in fs::read_dir(web).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let pid = name.strip_prefix(FOLDER).and_then(|rest| rest.split_once('-')).and_then(|(pid, id)| {
                    id.parse::<u64>().ok()?;
                    pid.parse::<u32>().ok()
                });
                if pid.is_some_and(|pid| !crate::running::alive(pid)) {
                    let _ = fs::remove_dir_all(entry.path());
                }
            }
        }
        let (news_in, news) = channel();
        Self { news_in, news, held: None }
    }

    /// Chrome's profiles; `source` (none: the last used) copied and its sites listed.
    pub fn list(&mut self, id: u64, source: Option<String>, pane_site: Option<String>) {
        self.end();
        let news = self.news_in.clone();
        std::thread::spawn(move || {
            let browser = &CHROME;
            let root = browser_root(browser);
            let (sources, last) = root.as_deref().map(profiles).unwrap_or_default();
            let chosen = chosen(&sources, source.as_deref(), last.as_deref());
            let copied = match (root, chosen.and_then(|i| sources.get(i)), web_folder()) {
                (Some(root), Some(profile), Some(web)) => {
                    copy_and_list(&root.join(&profile.dir), &web.join(format!("{FOLDER}{}-{id}", std::process::id())))
                }
                _ => None,
            };
            let (sites, copy) = copied.map_or((Vec::new(), None), |(sites, copy)| (sites, Some(copy)));
            let source = chosen.unwrap_or(0);
            let _ = news.send(News::Listed { id, sources, source, sites, pane_site, copy });
        });
    }

    /// The ticked `sites`' rows of import `id`'s copy, with the Keychain's key (macOS asks).
    pub fn read(&self, id: u64, sites: Vec<String>) {
        let news = self.news_in.clone();
        let Some(copy) = self.held.as_ref().filter(|held| held.id == id).map(|held| held.copy.clone()) else {
            let _ = news.send(News::Failed { id, failed: Failure::Unreadable });
            return;
        };
        std::thread::spawn(move || {
            let reply = match key(&CHROME) {
                None => News::Failed { id, failed: Failure::KeyDenied },
                Some(key) => match rows(&copy, &sites, &key) {
                    Ok((rows, values)) => News::Rows { id, rows, values },
                    Err(_) => News::Failed { id, failed: Failure::Unreadable },
                },
            };
            let _ = news.send(reply);
        });
    }

    /// The import ended: its copy removed, its values dropped.
    pub fn end(&mut self) {
        if let Some(held) = self.held.take()
            && let Some(folder) = held.copy.parent()
        {
            let _ = fs::remove_dir_all(folder);
        }
    }
}

/// `<home>/web`, if there is a home: a test run that names none copies nothing.
fn web_folder() -> Option<PathBuf> {
    crate::config::get().home.as_ref().map(|home| home.join("web"))
}

/// The browser's folder: under `~/Library/Application Support`; in a test run only the made-up
/// one `OTTOSPACE_CHROME_HOME` names, never the user's.
fn browser_root(browser: &Browser) -> Option<PathBuf> {
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        return std::env::var_os("OTTOSPACE_CHROME_HOME").map(PathBuf::from);
    }
    let home = crate::config::user_home();
    Some(Path::new(&home).join("Library/Application Support").join(browser.folder))
}

/// The browser's key: its Safe Storage password through PBKDF2. In a test run only the made-up
/// password `OTTOSPACE_CHROME_KEY` gives, never the Keychain.
fn key(browser: &Browser) -> Option<[u8; 16]> {
    let password = if std::env::var_os("OTTOSPACE_E2E").is_some() {
        std::env::var("OTTOSPACE_CHROME_KEY").ok()?.into_bytes()
    } else {
        ottospace_mac::safe_storage::password(browser.keychain_service, browser.keychain_account).ok()?
    };
    ottospace_mac::safe_storage::pbkdf2_sha1(&password, b"saltysalt", 1003)
}

/// The profile to copy: the one the user chose, none if it is gone (never another account's);
/// else the last used, else the first.
fn chosen(sources: &[SourceProfile], source: Option<&str>, last: Option<&str>) -> Option<usize> {
    let at = |dir: &str| sources.iter().position(|s| s.dir == dir);
    match source {
        Some(dir) => at(dir),
        None => Some(last.and_then(at).unwrap_or(0)),
    }
}

/// The profiles `Local State` lists (`profile.info_cache`), by folder and name, and the last used.
fn profiles(root: &Path) -> (Vec<SourceProfile>, Option<String>) {
    let Some(state) = fs::read_to_string(root.join("Local State"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
    else {
        return (Vec::new(), None);
    };
    let profile = &state["profile"];
    let mut sources: Vec<SourceProfile> = profile["info_cache"]
        .as_object()
        .into_iter()
        .flatten()
        // A folder name only: never a path out of Chrome's folder.
        .filter(|(dir, _)| !dir.is_empty() && !dir.contains('/') && *dir != "." && *dir != "..")
        .map(|(dir, info)| SourceProfile { dir: dir.clone(), name: info["name"].as_str().unwrap_or(dir).to_string() })
        .collect();
    sources.sort_by(|a, b| a.dir.cmp(&b.dir));
    (sources, profile["last_used"].as_str().map(str::to_string))
}

/// A profile's cookie file: `Network/Cookies` (Chromium 96 on), else `Cookies` at its top.
fn cookie_file(profile: &Path) -> Option<PathBuf> {
    [profile.join("Network/Cookies"), profile.join("Cookies")].into_iter().find(|path| path.is_file())
}

/// A file's size, change time and inode, none if absent: the same before and after a copy, it
/// held still.
fn stat(path: &Path) -> Option<(u64, i64, i64, u64)> {
    fs::metadata(path).ok().map(|m| (m.len(), m.mtime(), m.mtime_nsec(), m.ino()))
}

/// The profile's cookie file and its WAL copied into `folder` (made 0700), together, again until
/// neither changed meanwhile and no rollback journal holds a transaction. The copy's path.
fn snapshot(profile: &Path, folder: &Path) -> io::Result<PathBuf> {
    let file = cookie_file(profile).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let wal = file.with_file_name("Cookies-wal");
    let journal = file.with_file_name("Cookies-journal");
    fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    let copy = folder.join("Cookies");
    let copy_wal = folder.join("Cookies-wal");
    for _ in 0..SNAPSHOT_TRIES {
        let before = (stat(&file), stat(&wal), stat(&journal));
        let _ = fs::remove_file(&copy_wal);
        fs::copy(&file, &copy)?;
        // A WAL checkpointed away mid-copy: try again.
        if before.1.is_some() && fs::copy(&wal, &copy_wal).is_err() {
            continue;
        }
        // A journal with bytes in it: a transaction in flight, its pages maybe in the file.
        let settled = before.2.is_none_or(|(len, ..)| len == 0);
        if settled && (stat(&file), stat(&wal), stat(&journal)) == before {
            return Ok(copy);
        }
    }
    Err(io::Error::other("Chrome's cookie file kept changing"))
}

/// The profile copied into `folder` and its sites listed; a failure leaves no folder.
fn copy_and_list(profile: &Path, folder: &Path) -> Option<(Vec<String>, PathBuf)> {
    let listed = snapshot(profile, folder).and_then(|copy| Ok((sites(&copy).map_err(io::Error::other)?, copy)));
    if listed.is_err() {
        let _ = fs::remove_dir_all(folder);
    }
    listed.ok()
}

/// The copy opened read-only. Its folder is ottospace's, so SQLite may write its `-shm` there.
fn open(copy: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
}

/// A cookie host's site: its registrable domain (`www.github.com` → `github.com`), an IP or an
/// unlisted name as itself, none for a public suffix alone (`co.uk`).
pub fn site_of(host: &str) -> Option<String> {
    let host = host.trim_start_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    if host.parse::<std::net::IpAddr>().is_ok() {
        return Some(host);
    }
    if let Some(domain) = psl::domain_str(&host) {
        return Some(domain.to_string());
    }
    let listed = psl::suffix(host.as_bytes()).is_some_and(|suffix| suffix.is_known());
    (!listed).then_some(host)
}

/// The host of a pane's address (`https://www.github.com:443/x` → `www.github.com`); none
/// without one (`about:blank`).
fn host_of(url: &str) -> Option<&str> {
    Some(crate::remote::host(url)).filter(|host| url.contains("://") && !host.is_empty())
}

/// The sites the copy holds a cookie for, sorted.
fn sites(copy: &Path) -> rusqlite::Result<Vec<String>> {
    let db = open(copy)?;
    let mut query = db.prepare("SELECT DISTINCT host_key FROM cookies")?;
    let hosts = query.query_map([], |row| row.get::<_, String>(0))?;
    let mut sites: Vec<String> = hosts.flatten().filter_map(|host| site_of(&host)).collect();
    sites.sort();
    sites.dedup();
    Ok(sites)
}

/// The copy's rows of `sites`, each with its value decrypted (or `decrypted: false`), and the
/// values in the same order. Rows of other sites are never decrypted.
fn rows(copy: &Path, sites: &[String], key: &[u8; 16]) -> rusqlite::Result<(Vec<Row>, Vec<String>)> {
    let db = open(copy)?;
    let schema: i64 = db
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| r.get::<_, String>(0))?
        .parse()
        .unwrap_or(0);
    let columns: Vec<String> =
        db.prepare("SELECT name FROM pragma_table_info('cookies')")?.query_map([], |r| r.get(0))?.flatten().collect();
    let has = |name: &str| columns.iter().any(|c| c == name);
    let persistent = if has("is_persistent") { "is_persistent" } else { "1" };
    let partition = if has("top_frame_site_key") { "top_frame_site_key" } else { "''" };
    let sql = format!(
        "SELECT host_key, name, path, is_secure, is_httponly, samesite, expires_utc, {persistent}, {partition}, \
         encrypted_value, value FROM cookies"
    );
    let mut query = db.prepare(&sql)?;
    let mut found = query.query([])?;
    let (mut rows, mut values) = (Vec::new(), Vec::new());
    while let Some(r) = found.next()? {
        let host: String = r.get(0)?;
        let site = site_of(&host);
        if !site.as_ref().is_some_and(|site| sites.contains(site)) {
            continue;
        }
        let expires_utc: i64 = r.get(6)?;
        let persistent: i64 = r.get(7)?;
        // Read as bytes, BLOB or TEXT: a migrated profile may hold ciphertext as TEXT.
        let sealed = r.get_ref(9)?.as_bytes()?;
        let value = if sealed.is_empty() {
            String::from_utf8(r.get_ref(10)?.as_bytes()?.to_vec()).ok()
        } else {
            unseal(sealed, &host, key, schema)
        };
        rows.push(Row {
            name: r.get(1)?,
            path: r.get(2)?,
            secure: r.get::<_, i64>(3)? != 0,
            http_only: r.get::<_, i64>(4)? != 0,
            same_site: SameSite::from_chromium(r.get(5)?),
            expires: (persistent != 0 && expires_utc > 0)
                .then(|| (expires_utc as u64 / 1_000_000).saturating_sub(EPOCH_1601)),
            partitioned: !r.get_ref(8)?.as_bytes().unwrap_or(b"-").is_empty(),
            decrypted: value.is_some(),
            site,
            host,
        });
        values.push(value.unwrap_or_default());
    }
    Ok((rows, values))
}

/// A `v10` value decrypted: AES-128-CBC, IV 16 spaces; from schema 24 its first 32 bytes are
/// its host's SHA-256, checked (it also proves the key) and dropped. None: another version, a
/// wrong key, or not text.
fn unseal(sealed: &[u8], host: &str, key: &[u8; 16], schema: i64) -> Option<String> {
    let body = sealed.strip_prefix(b"v10")?;
    let plain = ottospace_mac::safe_storage::aes128_cbc_decrypt(key, &[b' '; 16], body)?;
    let plain = if schema >= HOST_HASH_SCHEMA {
        let (hash, rest) = plain.split_at_checked(32)?;
        (hash == Sha256::digest(host.as_bytes()).as_slice()).then_some(rest)?.to_vec()
    } else {
        plain
    };
    String::from_utf8(plain).ok()
}

/// Whether a request could send cookies `a` and `b` (name, domain as kept, path) together: one's
/// domain covers the other's host, and one's path is the other's or above it.
// Used by Chromium's side, a build with `--features web`, alone.
#[cfg_attr(not(feature = "web"), allow(dead_code))]
pub(crate) fn overlap(a: &(String, String, String), b: &(String, String, String)) -> bool {
    // `.github.com` covers github.com and its subdomains; a host-only `github.com` itself alone.
    let covers = |domain: &str, host: &str| match domain.strip_prefix('.') {
        Some(d) => host == d || host.ends_with(&format!(".{d}")),
        None => host == domain,
    };
    let host = |domain: &str| domain.trim_start_matches('.').to_string();
    let above = |p: &str, q: &str| q == p || (q.starts_with(p) && (p.ends_with('/') || q[p.len()..].starts_with('/')));
    (covers(&a.1, &host(&b.1)) || covers(&b.1, &host(&a.1))) && (above(&a.2, &b.2) || above(&b.2, &a.2))
}

/// Seconds since 1970, for the core's plan.
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Workspace {
    /// Import Sign-in's listing: Chrome's profiles, and the pane's own site to tick.
    pub(crate) fn cookie_sources(&mut self, id: u64, source: Option<String>) {
        // No browser to write into: Chrome is not read, so the Keychain is never asked.
        if !self.web.running() {
            let _ = self.cookie_reader.news_in.send(News::Failed { id, failed: Failure::NoBrowser });
            return;
        }
        let pane_site = self.cookie_pane_site();
        self.cookie_reader.list(id, source, pane_site);
    }

    /// The dialog's pane's site, from its address.
    fn cookie_pane_site(&self) -> Option<String> {
        let pane = self.model.cookie_import.as_ref().map(|dialog| dialog.pane)?;
        match &self.model.pane(pane)?.kind {
            Kind::Web { url, .. } => host_of(url).and_then(site_of),
            _ => None,
        }
    }

    /// The core's writes into the pane's profile, each with its row's value; the reply comes as news.
    pub(crate) fn cookie_write(&mut self, id: u64, profile: Option<&str>, writes: &[Write]) {
        let Some(held) = self.cookie_reader.held.as_ref().filter(|held| held.id == id) else { return };
        let cookies: Vec<CookieOut> = writes
            .iter()
            .filter_map(|write| {
                let (row, value) = (held.rows.get(write.row)?, held.values.get(write.row)?);
                Some(CookieOut {
                    url: write.url.clone(),
                    name: row.name.clone(),
                    value: value.clone(),
                    domain: write.domain.clone(),
                    path: row.path.clone(),
                    secure: row.secure,
                    http_only: row.http_only,
                    same_site: write.same_site,
                    expires: row.expires,
                    kept_as: row.host.clone(),
                })
            })
            .collect();
        let news = self.cookie_reader.news_in.clone();
        let done = Box::new(move |written| drop(news.send(News::Written { id, written })));
        self.web.write_cookies(profile, cookies, done);
    }

    /// A key while the dialog is open: Esc closes it, ↵ imports; the rest edit the sites' filter.
    pub(crate) fn cookie_import_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let action = match event.keystroke.key.as_str() {
            "escape" => Action::CookieImportClose,
            "enter" => Action::CookieImportGo,
            _ => {
                if self.field_key(event, window, cx) {
                    cx.stop_propagation();
                }
                return;
            }
        };
        self.dispatch(action, self.input, window, cx);
        cx.stop_propagation();
    }

    /// The dialog: Chrome's profiles, one chosen; the sites of its cookies, the ticked first;
    /// Cancel and Import. While it reads or writes it says so, and only Cancel (or Esc) acts.
    pub(crate) fn render_cookie_import(&self, dialog: &Dialog, cx: &mut Context<Self>) -> impl IntoElement {
        let picking = dialog.stage == Stage::Picking;
        let typing = self.model.field().is_some_and(|(of, _)| of == "cookie");
        let field = ui::dialog::text_box(typing).child(self.render_field_of("cookie", "Filter: github, uipath…", cx));
        let send = |action: Action| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window: &mut Window, cx: &mut Context<Self>| {
                drop(this.dispatch(action.clone(), this.input, window, cx))
            })
        };
        let state = |on: bool| if on { ui::State::Rest } else { ui::State::Disabled };
        let label = |text: &'static str| div().text_xs().text_color(rgb(theme::MUTED)).child(text);
        let sources = dialog.sources.iter().enumerate().map(|(i, source)| {
            let id = format!("cookie:source:{i}");
            ui::dialog::choice_row(
                SharedString::from(id.clone()),
                true,
                i == dialog.source,
                source.name.clone(),
                None,
                state(picking),
            )
            .child(self.controls.mark(id))
            .when(picking, |d| d.on_click(send(Action::CookieImportSource { index: i })))
            .into_any_element()
        });
        // The filter's sites, the pane's own first, the rest in order: a tick never moves a row under the pointer.
        let own = self.cookie_pane_site();
        let mut shown: Vec<(usize, &String)> =
            dialog.sites.iter().enumerate().filter(|(_, site)| dialog.shown().contains(site)).collect();
        shown.sort_by_key(|(_, site)| own.as_ref() != Some(*site));
        let all_ticked = !shown.is_empty() && shown.iter().all(|(_, site)| dialog.ticked.contains(*site));
        let tick_label = match all_ticked {
            true => format!("Untick {}", shown.len()),
            false => format!("Tick {}", shown.len()),
        };
        let tick_shown = ui::dialog::action(
            "cookie:tick-shown",
            ui::Button::Secondary(tick_label.into()),
            &[],
            state(picking && !shown.is_empty()),
        )
        .child(self.controls.mark("cookie:tick-shown".to_string()))
        .when(picking && !shown.is_empty(), |d| d.on_click(send(Action::CookieImportTickShown)));
        let filter = div().flex().items_center().gap_2().child(field).child(tick_shown);
        let sites = shown.into_iter().map(|(i, site)| {
            let site = site.clone();
            let id = format!("cookie:site:{i}");
            let on = dialog.ticked.contains(&site);
            ui::dialog::choice_row(SharedString::from(id.clone()), false, on, site.clone(), None, state(picking))
                .child(self.controls.mark(id))
                .when(picking, |d| d.on_click(send(Action::CookieImportTick { site: site.clone() })))
                .into_any_element()
        });
        let list = div().id("cookie-sites").flex().flex_col().max_h(px(220.)).overflow_y_scroll().children(sites);
        let body = div()
            .when(!dialog.sources.is_empty(), |d| {
                let list = div().id("cookie-sources").flex().flex_col().max_h(px(120.)).overflow_y_scroll();
                d.child(label("Chrome profile")).child(list.children(sources))
            })
            .when(!dialog.sites.is_empty(), |d| d.child(label("Sites")).child(filter).child(list))
            .children(dialog.said.clone().map(|said| div().text_xs().text_color(rgb(theme::ERROR)).child(said)));
        let status = match dialog.stage {
            Stage::Listing => "Reading Chrome's profile…".to_string(),
            Stage::Reading => "Waiting for the Keychain…".to_string(),
            Stage::Writing => "Importing…".to_string(),
            Stage::Picking => match dialog.ticked.len() {
                1 => "1 site".to_string(),
                n => format!("{n} sites"),
            },
        };
        let cancel =
            ui::dialog::action("cookie:cancel", ui::Button::Secondary("Cancel".into()), &["esc"], ui::State::Rest)
                .child(self.controls.mark("cookie:cancel".to_string()))
                .on_click(send(Action::CookieImportClose));
        let go = picking && !dialog.ticked.is_empty();
        let import = ui::dialog::action("cookie:import", ui::Button::Primary("Import".into()), &["↵"], state(go))
            .child(self.controls.mark("cookie:import".to_string()))
            .when(go, |d| d.on_click(send(Action::CookieImportGo)));
        let close = ui::dialog::close("cookie:close", ui::State::Rest)
            .child(self.controls.mark("cookie:close".to_string()))
            .on_click(send(Action::CookieImportClose));
        let panel = ui::dialog::frame(
            ui::dialog::FORM,
            "Import sign-in from Chrome",
            Some("The ticked sites' cookies, from a Chrome profile into this pane's profile.".into()),
            close,
            Some(body),
            ui::dialog::actions(None, Some(status.into()), vec![cancel.into_any_element(), import.into_any_element()]),
        );
        crate::dialog::backdrop("cookie-backdrop", ui::dialog::DIM, Action::CookieImportClose, cx)
            .flex()
            .items_center()
            .justify_center()
            .child(panel)
    }

    /// The dialog in counts, for a test run's state: its sites are the user's data.
    pub(crate) fn cookie_import_json(&self) -> serde_json::Value {
        let Some(dialog) = &self.model.cookie_import else { return serde_json::Value::Null };
        let stage = match dialog.stage {
            Stage::Listing => "listing",
            Stage::Picking => "picking",
            Stage::Reading => "reading",
            Stage::Writing => "writing",
        };
        serde_json::json!({
            "stage": stage, "sources": dialog.sources.len(), "source": dialog.source,
            "sites": dialog.sites.len(), "shown": dialog.shown().len(), "ticked": dialog.ticked.len(),
            "said": dialog.said,
        })
    }

    /// What the reads found, to the core as the shell's.
    pub(crate) fn take_cookie_news(&mut self, window: &Window, cx: &mut Context<Self>) {
        let news: Vec<News> = self.cookie_reader.news.try_iter().collect();
        for news in news {
            let actions = match news {
                News::Listed { id, sources, source, sites, pane_site, copy } => {
                    let failed = copy.is_none() && !sources.is_empty();
                    // Kept only while the core still lists for this import; else removed at once.
                    let listing =
                        self.model.cookie_import.as_ref().is_some_and(|d| d.id == id && d.stage == Stage::Listing);
                    if let Some(copy) = copy {
                        if listing {
                            self.cookie_reader.end();
                            self.cookie_reader.held = Some(Held { id, copy, rows: Vec::new(), values: Vec::new() });
                        } else if let Some(folder) = copy.parent() {
                            let _ = fs::remove_dir_all(folder);
                        }
                    }
                    let listed = Action::CookieImportListed { id, sources, source, sites, pane_site };
                    let failed = failed.then_some(Action::CookieImportFailed { id, failed: Failure::Unreadable });
                    [Some(listed), failed]
                }
                News::Rows { id, rows, values } => {
                    if let Some(held) = self.cookie_reader.held.as_mut().filter(|held| held.id == id) {
                        (held.rows, held.values) = (rows.clone(), values);
                    }
                    [Some(Action::CookieImportRows { id, rows, now: now() }), None]
                }
                News::Failed { id, failed } => [Some(Action::CookieImportFailed { id, failed }), None],
                News::Written { id, written: crate::web::Written { written, refused, fatal } } => {
                    [Some(Action::CookieImportWritten { id, written, refused, fatal }), None]
                }
            };
            for action in actions.into_iter().flatten() {
                drop(self.dispatch(action, Origin::System, window, cx));
            }
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    const PASSWORD: &[u8] = b"made-up-password";

    /// A value as Chrome stores it from schema 24: `v10`, then its host's hash and it, encrypted.
    fn seal(host: &str, value: &str) -> Vec<u8> {
        let key = ottospace_mac::safe_storage::pbkdf2_sha1(PASSWORD, b"saltysalt", 1003).unwrap();
        let mut plain = Sha256::digest(host.as_bytes()).to_vec();
        plain.extend_from_slice(value.as_bytes());
        let mut sealed = b"v10".to_vec();
        sealed.extend(encrypt(&key, &plain));
        sealed
    }

    /// AES-128-CBC, IV 16 spaces, PKCS#7, by `openssl enc`: the test's encryption is not the
    /// code under test.
    fn encrypt(key: &[u8; 16], plain: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        let mut child = std::process::Command::new("openssl")
            .args(["enc", "-aes-128-cbc", "-K", &hex, "-iv", "20202020202020202020202020202020"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("openssl");
        child.stdin.take().unwrap().write_all(plain).unwrap();
        child.wait_with_output().unwrap().stdout
    }

    /// A made-up Chrome folder: `Local State` with two profiles, and Default's cookie file
    /// (schema 24) holding github.com's session, a cookie of example.com, and one of co.uk alone.
    fn chrome(dir: &Path) {
        let state = r#"{"profile":{"last_used":"Default","info_cache":{"Default":{"name":"Work"},"Profile 1":{"name":"Home"},"../x":{"name":"evil"}}}}"#;
        fs::write(dir.join("Local State"), state).unwrap();
        let network = dir.join("Default/Network");
        fs::create_dir_all(&network).unwrap();
        let db = Connection::open(network.join("Cookies")).unwrap();
        db.execute_batch(
            "CREATE TABLE meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR);
             INSERT INTO meta VALUES('version','24');
             CREATE TABLE cookies(creation_utc INTEGER NOT NULL, host_key TEXT NOT NULL, top_frame_site_key TEXT NOT NULL,
               name TEXT NOT NULL, value TEXT NOT NULL, encrypted_value BLOB NOT NULL, path TEXT NOT NULL,
               expires_utc INTEGER NOT NULL, is_secure INTEGER NOT NULL, is_httponly INTEGER NOT NULL,
               last_access_utc INTEGER NOT NULL, has_expires INTEGER NOT NULL, is_persistent INTEGER NOT NULL,
               priority INTEGER NOT NULL, samesite INTEGER NOT NULL);",
        )
        .unwrap();
        // 2030-01-01 in Chromium's microseconds since 1601.
        let expires = (1_893_456_000 + EPOCH_1601) * 1_000_000;
        let insert = |host: &str, top: &str, name: &str, plain: &str, sealed: Vec<u8>, persistent: i64| {
            db.execute(
                "INSERT INTO cookies VALUES(0, ?1, ?2, ?3, ?4, ?5, '/', ?6, 1, 1, 0, ?7, ?7, 1, 1)",
                rusqlite::params![
                    host,
                    top,
                    name,
                    plain,
                    sealed,
                    if persistent == 1 { expires as i64 } else { 0 },
                    persistent
                ],
            )
            .unwrap();
        };
        insert(".github.com", "", "user_session", "", seal(".github.com", "s3cret"), 1);
        insert("github.com", "", "tz", "Europe/Paris", Vec::new(), 0);
        insert("www.example.com", "", "id", "", seal("www.example.com", "other"), 1);
        insert(".example.com", "https://news.com", "chips", "", seal(".example.com", "p"), 1);
        insert("co.uk", "", "bare", "x", Vec::new(), 1);
    }

    fn scratch(name: &str) -> Scratch {
        Scratch::dir(&format!("ottospace-cookie-import-{name}-{}", std::process::id()))
    }

    #[test]
    fn profiles_come_from_local_state_by_folder_never_a_path() {
        let dir = scratch("profiles");
        chrome(&dir);
        let (sources, last) = profiles(&dir);
        let names: Vec<_> = sources.iter().map(|s| (s.dir.as_str(), s.name.as_str())).collect();
        assert_eq!(names, [("Default", "Work"), ("Profile 1", "Home")]);
        assert_eq!(last.as_deref(), Some("Default"));
        assert_eq!(profiles(&dir.join("none")), (Vec::new(), None));
    }

    #[test]
    fn a_copy_is_made_0700_and_lists_registrable_sites_never_a_bare_suffix() {
        let dir = scratch("sites");
        chrome(&dir);
        let folder = dir.join("copy");
        let copy = snapshot(&dir.join("Default"), &folder).unwrap();
        assert_eq!(fs::metadata(&folder).unwrap().mode() & 0o777, 0o700);
        assert_eq!(sites(&copy).unwrap(), ["example.com", "github.com"]);
        assert!(snapshot(&dir.join("Profile 1"), &dir.join("copy2")).is_err(), "no cookie file");
    }

    #[test]
    fn the_ticked_sites_rows_are_decrypted_and_others_are_not_read() {
        let dir = scratch("rows");
        chrome(&dir);
        let copy = snapshot(&dir.join("Default"), &dir.join("copy")).unwrap();
        let key = ottospace_mac::safe_storage::pbkdf2_sha1(PASSWORD, b"saltysalt", 1003).unwrap();
        let (rows, values) = rows(&copy, &["github.com".into()], &key).unwrap();
        let got: Vec<_> = rows.iter().map(|r| (r.host.as_str(), r.name.as_str(), r.decrypted, r.expires)).collect();
        assert_eq!(got, [(".github.com", "user_session", true, Some(1_893_456_000)), ("github.com", "tz", true, None)]);
        assert_eq!(values, ["s3cret", "Europe/Paris"]);
        assert!(
            rows.iter().all(|r| r.site.as_deref() == Some("github.com") && r.secure && r.same_site == SameSite::Lax)
        );
        let (rows, _) = super::rows(&copy, &["example.com".into()], &key).unwrap();
        assert_eq!(rows.iter().map(|r| r.partitioned).collect::<Vec<_>>(), [false, true]);
    }

    #[test]
    fn a_wrong_key_decrypts_nothing_and_a_hash_of_another_host_is_refused() {
        let dir = scratch("wrong");
        chrome(&dir);
        let copy = snapshot(&dir.join("Default"), &dir.join("copy")).unwrap();
        let wrong = ottospace_mac::safe_storage::pbkdf2_sha1(b"another", b"saltysalt", 1003).unwrap();
        let (rows, values) = rows(&copy, &["github.com".into()], &wrong).unwrap();
        assert_eq!(rows.iter().map(|r| r.decrypted).collect::<Vec<_>>(), [false, true], "the plain one needs no key");
        assert_eq!(values[0], "");
        let key = ottospace_mac::safe_storage::pbkdf2_sha1(PASSWORD, b"saltysalt", 1003).unwrap();
        assert_eq!(unseal(&seal("github.com", "x"), "evil.com", &key, 24), None);
        assert_eq!(unseal(&seal("github.com", "x"), "github.com", &key, 24).as_deref(), Some("x"));
        assert_eq!(unseal(b"v20abc", "github.com", &key, 24), None);
    }

    #[test]
    fn a_wal_only_cookie_is_in_the_copy() {
        let dir = scratch("wal");
        chrome(&dir);
        let file = dir.join("Default/Network/Cookies");
        let live = Connection::open(&file).unwrap();
        live.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;").unwrap();
        live.execute("INSERT INTO cookies VALUES(0, 'late.dev', '', 'n', 'v', x'', '/', 0, 0, 0, 0, 0, 0, 1, -1)", [])
            .unwrap();
        assert!(file.with_file_name("Cookies-wal").metadata().unwrap().len() > 0);
        let copy = snapshot(&dir.join("Default"), &dir.join("copy")).unwrap();
        assert!(sites(&copy).unwrap().contains(&"late.dev".to_string()));
        drop(live);
    }

    #[test]
    fn a_profile_the_user_chose_that_is_gone_copies_none() {
        let dir = scratch("chosen");
        chrome(&dir);
        let (sources, last) = profiles(&dir);
        assert_eq!(chosen(&sources, Some("Profile 1"), last.as_deref()), Some(1));
        assert_eq!(chosen(&sources, Some("Profile 9"), last.as_deref()), None);
        assert_eq!(chosen(&sources, None, Some("Profile 9")), Some(0));
    }

    #[test]
    fn a_journal_with_a_transaction_in_it_is_never_copied() {
        let dir = scratch("journal");
        chrome(&dir);
        let journal = dir.join("Default/Network/Cookies-journal");
        fs::write(&journal, b"hot").unwrap();
        assert!(snapshot(&dir.join("Default"), &dir.join("copy")).is_err());
        fs::write(&journal, b"").unwrap();
        assert!(snapshot(&dir.join("Default"), &dir.join("copy")).is_ok(), "an empty one: none in flight");
    }

    #[test]
    fn ciphertext_stored_as_text_is_decrypted() {
        let dir = scratch("text");
        chrome(&dir);
        let file = dir.join("Default/Network/Cookies");
        let db = Connection::open(&file).unwrap();
        // The ciphertext's bytes as TEXT, as a migrated profile may hold it.
        db.execute(
            "INSERT INTO cookies VALUES(0, 'text.dev', '', 'n', '', CAST(?1 AS TEXT), '/', 0, 0, 0, 0, 0, 0, 1, -1)",
            [seal("text.dev", "v")],
        )
        .unwrap();
        let kind: String = db
            .query_row("SELECT typeof(encrypted_value) FROM cookies WHERE host_key = 'text.dev'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kind, "text");
        drop(db);
        let copy = snapshot(&dir.join("Default"), &dir.join("copy")).unwrap();
        let key = ottospace_mac::safe_storage::pbkdf2_sha1(PASSWORD, b"saltysalt", 1003).unwrap();
        let (rows, _) = rows(&copy, &["text.dev".into()], &key).unwrap();
        assert_eq!(rows.iter().map(|r| r.decrypted).collect::<Vec<_>>(), [true]);
    }

    #[test]
    fn a_shadow_is_a_cookie_a_request_sends_with_the_landed_one() {
        let c = |domain: &str, path: &str| ("sid".to_string(), domain.to_string(), path.to_string());
        assert!(overlap(&c("app.example.com", "/"), &c("app.example.com", "/x")), "a deeper path");
        assert!(overlap(&c("app.example.com", "/"), &c(".example.com", "/")), "a domain cookie over its host");
        assert!(overlap(&c(".example.com", "/"), &c("app.example.com", "/")), "either way");
        assert!(!overlap(&c("app.example.com", "/"), &c("admin.example.com", "/")), "a sibling host");
        assert!(!overlap(&c("app.example.com", "/a"), &c("app.example.com", "/b")), "disjoint paths");
        assert!(!overlap(&c("app.example.com", "/a"), &c("app.example.com", "/ab")), "not a path segment");
    }

    #[test]
    fn a_site_is_its_registrable_domain() {
        assert_eq!(site_of(".www.github.com").as_deref(), Some("github.com"));
        assert_eq!(site_of("a.b.co.uk").as_deref(), Some("b.co.uk"));
        assert_eq!(site_of("foo.github.io").as_deref(), Some("foo.github.io"), "a private suffix's tenant");
        assert_eq!(site_of("co.uk"), None);
        assert_eq!(site_of("localhost").as_deref(), Some("localhost"));
        assert_eq!(site_of("127.0.0.1").as_deref(), Some("127.0.0.1"));
        assert_eq!(host_of("https://user@www.github.com:443/login?x#y"), Some("www.github.com"));
        assert_eq!(host_of("about:blank"), None);
        assert_eq!(host_of("http://[::1]:8080/").and_then(site_of).as_deref(), Some("::1"));
    }
}
