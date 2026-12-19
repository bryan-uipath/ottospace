//! A sign-in imported from Chrome into a web pane's profile (`cookie_import` flag,
//! `docs/ai/web-sign-in-via-chrome.md`): the browsers read, what of a cookie row is written,
//! skipped or refused. Rows come without their values: values stay in the shell, by index.

use std::collections::BTreeSet;

use crate::edit::Field;
use crate::model::{MAX_FILTER, PaneId};

/// Why a client's request opens, ticks in, imports from or closes no import dialog.
pub const USERS_ALONE: &str = "only the user imports a sign-in";
/// Why a client says nothing of what Chrome holds or how a write went.
pub const SHELLS_ALONE: &str = "only ottospace says what Chrome holds";
/// Why a second import waits.
pub const ONE_AT_A_TIME: &str = "An import is running: wait for it";
/// Why Import with nothing ticked imports nothing.
pub const NONE_TICKED: &str = "Tick a site to import";
/// Why the dialog stays while cookies are written.
pub const WRITING: &str = "Importing: wait for it to end";

/// A browser to import from: its folder under `~/Library/Application Support` and its
/// Keychain item. Another browser is another row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Browser {
    pub name: &'static str,
    pub folder: &'static str,
    pub keychain_service: &'static str,
    pub keychain_account: &'static str,
}

pub const CHROME: Browser = Browser {
    name: "Google Chrome",
    folder: "Google/Chrome",
    keychain_service: "Chrome Safe Storage",
    keychain_account: "Chrome",
};

/// Chrome's device-bound Google integrity cookies: useless away from the profile that made them.
const DEVICE_BOUND: [&str; 5] = ["SIDCC", "__Secure-1PSIDCC", "__Secure-3PSIDCC", "__Secure-STRP", "AEC"];

/// One of the browser's profiles: its folder (`Default`, `Profile 1`) and the name it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceProfile {
    pub dir: String,
    pub name: String,
}

/// A cookie's `SameSite`, as Chromium stores it (-1, 0, 1, 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SameSite {
    Unspecified,
    None,
    Lax,
    Strict,
}

impl SameSite {
    pub fn from_chromium(value: i64) -> SameSite {
        match value {
            0 => SameSite::None,
            1 => SameSite::Lax,
            2 => SameSite::Strict,
            _ => SameSite::Unspecified,
        }
    }
}

/// A row of the browser's cookie file, without its value. `host` as stored: a leading `.` is a
/// domain cookie. `site`: its registrable domain, as the reader found it (none: a bare public
/// suffix). `expires`: Unix seconds, none for a session cookie. `decrypted`: its value was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub host: String,
    pub name: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: SameSite,
    pub expires: Option<u64>,
    pub partitioned: bool,
    pub decrypted: bool,
    pub site: Option<String>,
}

/// Row `row` written: at `url`, with `domain` (none: host-only) and `same_site` as given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Write {
    pub row: usize,
    pub url: String,
    pub domain: Option<String>,
    pub same_site: SameSite,
}

/// Rows not written, by why.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Skipped {
    pub expired: usize,
    pub device_bound: usize,
    pub partitioned: usize,
    pub unreadable: usize,
    pub invalid: usize,
}

impl Skipped {
    pub fn total(&self) -> usize {
        self.expired + self.device_bound + self.partitioned + self.unreadable + self.invalid
    }
}

/// What an import writes, and what it skips.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub writes: Vec<Write>,
    pub skipped: Skipped,
}

/// The writes for the rows of the ticked `sites`, at `now` (Unix seconds). Rows of other sites
/// are left out, uncounted: the reader decrypts none of them.
pub fn plan(rows: &[Row], sites: &BTreeSet<String>, now: u64) -> Plan {
    let mut plan = Plan::default();
    for (index, row) in rows.iter().enumerate() {
        if !row.site.as_ref().is_some_and(|site| sites.contains(site)) {
            continue;
        }
        let host = row.host.strip_prefix('.');
        let bare = host.unwrap_or(&row.host);
        let skip = &mut plan.skipped;
        if !valid_host(bare) || !row.path.starts_with('/') {
            skip.invalid += 1;
        } else if !row.decrypted {
            skip.unreadable += 1;
        } else if row.partitioned {
            // CEF's cookie has no partition key.
            skip.partitioned += 1;
        } else if row.expires.is_some_and(|at| at <= now) {
            skip.expired += 1;
        } else if DEVICE_BOUND.contains(&row.name.as_str()) && (bare == "google.com" || bare.ends_with(".google.com")) {
            skip.device_bound += 1;
        } else {
            // Chromium refuses `SameSite=None` without `secure`; unspecified is what it would apply.
            let same_site = match row.same_site {
                SameSite::None if !row.secure => SameSite::Unspecified,
                same_site => same_site,
            };
            let scheme = if row.secure { "https" } else { "http" };
            plan.writes.push(Write {
                row: index,
                url: format!("{scheme}://{bare}/"),
                domain: host.map(|_| row.host.clone()),
                same_site,
            });
        }
    }
    plan
}

/// A host to put in a URL: lowercase letters, digits, `-` and `.`, no empty label.
fn valid_host(host: &str) -> bool {
    let ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.';
    (1..=253).contains(&host.len()) && host.chars().all(ok) && !host.split('.').any(str::is_empty)
}

/// Why an import ended with nothing written. Its words name no site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// No Chrome profile on this Mac (or, in a test run, none made up).
    NoChrome,
    /// The cookie file could not be copied or read.
    Unreadable,
    /// The Keychain refused Chrome's key.
    KeyDenied,
    /// The pane's profile ended while its cookies were written.
    ProfileGone,
    /// The pane closed, or moved to another profile, before its cookies were written.
    PaneChanged,
    /// No browser runs to write into (a build without one): Chrome is never read.
    NoBrowser,
}

impl Failure {
    pub fn text(self) -> &'static str {
        match self {
            Failure::NoChrome => "Google Chrome has no profile on this Mac",
            Failure::Unreadable => "Could not read Chrome's cookies: nothing imported",
            Failure::KeyDenied => "The Keychain refused Chrome's key: nothing imported",
            Failure::ProfileGone => "The pane's profile closed during the import",
            Failure::PaneChanged => "The pane closed or changed profile: nothing imported",
            Failure::NoBrowser => "This build has no browser to import into: Chrome was not read",
        }
    }
}

/// Where the dialog is: Chrome's profiles being listed, the user ticking sites, ticked rows
/// being read, or written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Listing,
    Picking,
    Reading,
    Writing,
}

/// The dialog, while open. Never in the state: its sites are the user's data.
#[derive(Clone, Debug, PartialEq)]
pub struct Dialog {
    /// This import's own: the shell's replies name it, so a cancelled one's go unheard.
    pub id: u64,
    pub pane: PaneId,
    /// The pane's profile when opened: the writes go there.
    pub profile: Option<String>,
    pub sources: Vec<SourceProfile>,
    pub source: usize,
    pub sites: Vec<String>,
    pub ticked: BTreeSet<String>,
    /// The sites' filter: words, by spaces or commas; a site any of them is in shows.
    pub filter: Field,
    pub stage: Stage,
    /// A failure or refusal, in the dialog.
    pub said: Option<String>,
    /// While writing: sites ticked, rows skipped.
    pub planned: (usize, usize),
}

impl Dialog {
    pub fn new(id: u64, pane: PaneId, profile: Option<String>) -> Dialog {
        Dialog {
            id,
            pane,
            profile,
            sources: Vec::new(),
            source: 0,
            sites: Vec::new(),
            ticked: BTreeSet::new(),
            filter: Field::new("", MAX_FILTER),
            stage: Stage::Listing,
            said: None,
            planned: (0, 0),
        }
    }
}

impl Dialog {
    /// The sites the filter shows, with their indexes, in order: all with no words. `git, uipath` shows both's.
    pub fn shown(&self) -> Vec<(usize, &String)> {
        let filter = self.filter.text().to_lowercase();
        let words: Vec<&str> =
            filter.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).collect();
        let shows = |site: &String| words.is_empty() || words.iter().any(|w| site.contains(w));
        self.sites.iter().enumerate().filter(|(_, site)| shows(site)).collect()
    }
}

/// The toast once written: counts alone, never a site.
pub fn told(sites: usize, written: usize, skipped: usize) -> String {
    let plural = |n: usize, one: &str| if n == 1 { format!("{n} {one}") } else { format!("{n} {one}s") };
    let mut text = format!("Imported {} for {}", plural(written, "cookie"), plural(sites, "site"));
    if skipped > 0 {
        text.push_str(&format!("; {skipped} skipped"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn row(host: &str, name: &str) -> Row {
        Row {
            host: host.into(),
            name: name.into(),
            path: "/".into(),
            secure: true,
            http_only: true,
            same_site: SameSite::Lax,
            expires: Some(NOW + 3600),
            partitioned: false,
            decrypted: true,
            site: Some(host.trim_start_matches('.').trim_start_matches("www.").into()),
        }
    }

    fn sites(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_domain_cookie_keeps_its_domain_and_a_host_only_one_has_none() {
        let plan =
            plan(&[row(".github.com", "_gh_sess"), row("github.com", "user_session")], &sites(&["github.com"]), NOW);
        assert_eq!(
            plan.writes,
            [
                Write {
                    row: 0,
                    url: "https://github.com/".into(),
                    domain: Some(".github.com".into()),
                    same_site: SameSite::Lax
                },
                Write { row: 1, url: "https://github.com/".into(), domain: None, same_site: SameSite::Lax },
            ]
        );
        assert_eq!(plan.skipped.total(), 0);
    }

    #[test]
    fn only_ticked_sites_are_written_and_others_go_uncounted() {
        let rows = [row("github.com", "a"), row("example.com", "b"), Row { site: None, ..row("co.uk", "c") }];
        let plan = plan(&rows, &sites(&["github.com"]), NOW);
        assert_eq!(plan.writes.iter().map(|w| w.row).collect::<Vec<_>>(), [0]);
        assert_eq!(plan.skipped, Skipped::default());
    }

    #[test]
    fn each_row_that_cannot_be_written_is_counted_by_why() {
        let rows = [
            Row { expires: Some(NOW), ..row("x.com", "old") },
            Row { decrypted: false, ..row("x.com", "locked") },
            Row { partitioned: true, ..row("x.com", "chips") },
            Row { path: "relative".into(), ..row("x.com", "path") },
            Row { host: "X.com".into(), ..row("x.com", "upper") },
            Row { host: "x..com".into(), ..row("x.com", "empty-label") },
            Row { expires: None, ..row("x.com", "session") },
        ];
        let plan = plan(&rows, &sites(&["x.com"]), NOW);
        assert_eq!(plan.skipped, Skipped { expired: 1, device_bound: 0, partitioned: 1, unreadable: 1, invalid: 3 });
        assert_eq!(plan.writes.iter().map(|w| w.row).collect::<Vec<_>>(), [6], "a session cookie is written");
    }

    #[test]
    fn google_device_bound_cookies_are_skipped_but_its_session_is_not() {
        let rows = [row(".google.com", "SIDCC"), row("accounts.google.com", "AEC"), row(".google.com", "SID")];
        let rows = rows.map(|r| Row { site: Some("google.com".into()), ..r });
        let plan = plan(&rows, &sites(&["google.com"]), NOW);
        assert_eq!(plan.skipped.device_bound, 2);
        assert_eq!(plan.writes.iter().map(|w| w.row).collect::<Vec<_>>(), [2]);
        // The same name elsewhere is no Google integrity cookie.
        let plan = super::plan(&[row("example.com", "SIDCC")], &sites(&["example.com"]), NOW);
        assert_eq!(plan.writes.len(), 1);
    }

    #[test]
    fn same_site_none_without_secure_becomes_unspecified_on_http() {
        let rows = [Row { secure: false, same_site: SameSite::None, ..row("intranet.test", "a") }];
        let plan = plan(&rows, &sites(&["intranet.test"]), NOW);
        assert_eq!(plan.writes[0].same_site, SameSite::Unspecified);
        assert_eq!(plan.writes[0].url, "http://intranet.test/");
        assert_eq!(SameSite::from_chromium(-1), SameSite::Unspecified);
        assert_eq!(SameSite::from_chromium(2), SameSite::Strict);
    }

    #[test]
    fn the_filter_shows_sites_any_of_its_words_is_in() {
        let mut dialog = Dialog::new(1, 1, None);
        dialog.sites = ["github.com", "login.microsoftonline.com", "uipath.com"].map(String::from).to_vec();
        assert_eq!(dialog.shown().len(), 3, "no words: all");
        dialog.filter = Field::new("Git, uipath", 0);
        assert_eq!(dialog.shown().into_iter().map(|(i, _)| i).collect::<Vec<_>>(), [0, 2]);
        dialog.filter = Field::new(" , ", 0);
        assert_eq!(dialog.shown().len(), 3);
    }

    #[test]
    fn the_toast_counts_and_names_nothing() {
        assert_eq!(told(1, 1, 0), "Imported 1 cookie for 1 site");
        assert_eq!(told(2, 14, 3), "Imported 14 cookies for 2 sites; 3 skipped");
    }
}
