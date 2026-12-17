//! The import dialog of a web pane's ⋯ menu (`cookie_import` flag): the shell lists Chrome's
//! profiles and their sites, the user ticks sites, the shell reads their rows, the core plans the
//! writes (`cookie_import::plan`), the shell writes them into the pane's profile.

use super::web::WebStep;
use super::{Effect, Kind, Model, PaneId};
use crate::cookie_import::{self, Dialog, Failure, Row, SourceProfile, Stage};

impl Model {
    /// Import Sign-in from Chrome…: the dialog, Chrome's profiles being listed. A web pane only;
    /// one import at a time.
    pub(super) fn cookie_import_open(&mut self, pane: PaneId, effects: &mut Vec<Effect>) {
        let Some(Kind::Web { profile, .. }) = self.pane(pane).map(|p| &p.kind) else { return };
        let profile = profile.clone();
        if self.cookie_import.as_ref().is_some_and(|d| matches!(d.stage, Stage::Reading | Stage::Writing)) {
            effects.push(Effect::Notice { text: cookie_import::ONE_AT_A_TIME.into() });
            return;
        }
        self.cookie_import = Some(Dialog::new(pane, profile));
        effects.push(Effect::CookieSources { source: None });
    }

    /// What Chrome holds: its profiles, the one listed, its sites. The pane's site comes ticked.
    pub(super) fn cookie_import_listed(
        &mut self,
        pane: PaneId,
        sources: Vec<SourceProfile>,
        source: usize,
        sites: Vec<String>,
        pane_site: Option<String>,
    ) {
        let Some(dialog) = self.cookie_import.as_mut().filter(|d| d.pane == pane && d.stage == Stage::Listing) else {
            return;
        };
        dialog.said = sources.is_empty().then(|| Failure::NoChrome.text().into());
        dialog.source = source.min(sources.len().saturating_sub(1));
        dialog.sources = sources;
        dialog.ticked = pane_site.into_iter().filter(|site| sites.contains(site)).collect();
        dialog.sites = sites;
        dialog.stage = Stage::Picking;
    }

    /// Another of Chrome's profiles: listed again, nothing ticked.
    pub(super) fn cookie_import_source(&mut self, index: usize, effects: &mut Vec<Effect>) {
        let Some(dialog) = self.cookie_import.as_mut().filter(|d| d.stage == Stage::Picking) else { return };
        let Some(source) = dialog.sources.get(index) else { return };
        effects.push(Effect::CookieSources { source: Some(source.dir.clone()) });
        dialog.source = index;
        dialog.stage = Stage::Listing;
    }

    /// A site's tick, on or off.
    pub(super) fn cookie_import_tick(&mut self, site: String) {
        let Some(dialog) = self.cookie_import.as_mut().filter(|d| d.stage == Stage::Picking) else { return };
        if !dialog.sites.contains(&site) {
            return;
        }
        if !dialog.ticked.remove(&site) {
            dialog.ticked.insert(site);
        }
        dialog.said = None;
    }

    /// Import: the ticked sites' rows read (the Keychain asked for Chrome's key).
    pub(super) fn cookie_import_go(&mut self, effects: &mut Vec<Effect>) {
        let Some(dialog) = self.cookie_import.as_mut().filter(|d| d.stage == Stage::Picking) else { return };
        let Some(source) = dialog.sources.get(dialog.source) else { return };
        if dialog.ticked.is_empty() {
            dialog.said = Some(cookie_import::NONE_TICKED.into());
            return;
        }
        effects.push(Effect::CookieRead { source: source.dir.clone(), sites: dialog.ticked.iter().cloned().collect() });
        dialog.said = None;
        dialog.stage = Stage::Reading;
    }

    /// The ticked sites' rows, read at `now`: the writes planned and sent. None to write: done.
    pub(super) fn cookie_import_rows(&mut self, pane: PaneId, rows: Vec<Row>, now: u64, effects: &mut Vec<Effect>) {
        let Some(dialog) = self.cookie_import.as_mut().filter(|d| d.pane == pane && d.stage == Stage::Reading) else {
            return;
        };
        let plan = cookie_import::plan(&rows, &dialog.ticked, now);
        dialog.planned = (dialog.ticked.len(), plan.writes.len(), plan.skipped.total());
        if plan.writes.is_empty() {
            return self.cookie_import_written(pane, 0, false, effects);
        }
        dialog.stage = Stage::Writing;
        effects.push(Effect::CookieWrite { pane, profile: dialog.profile.clone(), writes: plan.writes });
    }

    /// The writes ended: `refused` of them CEF refused (counted as skipped), `fatal` the profile
    /// ended first. The dialog closes, the toast counts, the page reloads.
    pub(super) fn cookie_import_written(
        &mut self,
        pane: PaneId,
        refused: usize,
        fatal: bool,
        effects: &mut Vec<Effect>,
    ) {
        let Some(dialog) = self.cookie_import.take_if(|d| d.pane == pane && d.stage != Stage::Picking) else {
            return;
        };
        effects.push(Effect::CookieImportEnd);
        if fatal {
            effects.push(Effect::Failed { text: Failure::ProfileGone.text().into() });
            return;
        }
        let (sites, planned, skipped) = dialog.planned;
        let written = planned.saturating_sub(refused);
        effects.push(Effect::Told { text: cookie_import::told(sites, written, skipped + refused) });
        if written > 0 && self.pane(pane).is_some() {
            effects.push(Effect::WebGo { pane, step: WebStep::Reload });
        }
    }

    /// Nothing could be read: said in the dialog, which stays for another try.
    pub(super) fn cookie_import_failed(&mut self, pane: PaneId, failed: Failure) {
        let Some(dialog) = self.cookie_import.as_mut().filter(|d| d.pane == pane && d.stage != Stage::Writing) else {
            return;
        };
        dialog.said = Some(failed.text().into());
        if dialog.stage == Stage::Reading {
            dialog.stage = Stage::Picking;
        }
    }

    /// Esc or Cancel: closed, Chrome's copy dropped. Not while writing.
    pub(super) fn cookie_import_close(&mut self, effects: &mut Vec<Effect>) {
        match &self.cookie_import {
            None => {}
            Some(dialog) if dialog.stage == Stage::Writing => {
                effects.push(Effect::Notice { text: cookie_import::WRITING.into() })
            }
            Some(_) => {
                self.cookie_import = None;
                effects.push(Effect::CookieImportEnd);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::web::WebStep;
    use super::super::{Action, Effect, Kind, Model, Origin, PaneId};
    use crate::cookie_import::{self, Failure, Row, SameSite, SourceProfile, Stage, Write};

    /// A web pane, opened as a link opens one.
    fn web(m: &mut Model) -> PaneId {
        m.update(Action::LinkOpen { url: "https://github.com/login".into(), pane: None, browser: false });
        m.panes.iter().find(|p| matches!(p.kind, Kind::Web { .. })).map(|p| p.id).unwrap_or_default()
    }

    fn source(dir: &str) -> SourceProfile {
        SourceProfile { dir: dir.into(), name: dir.into() }
    }

    fn row(site: &str) -> Row {
        Row {
            host: site.into(),
            name: "sid".into(),
            path: "/".into(),
            secure: true,
            http_only: true,
            same_site: SameSite::Lax,
            expires: None,
            partitioned: false,
            decrypted: true,
            site: Some(site.into()),
        }
    }

    /// A model with a web pane, its dialog open and listed: github.com ticked.
    fn listed() -> (Model, PaneId) {
        let mut m = Model::default();
        let pane = web(&mut m);
        assert_eq!(m.update(Action::CookieImportOpen { pane }), [Effect::CookieSources { source: None }]);
        m.update(Action::CookieImportListed {
            pane,
            sources: vec![source("Default"), source("Profile 1")],
            source: 0,
            sites: vec!["example.com".into(), "github.com".into()],
            pane_site: Some("github.com".into()),
        });
        (m, pane)
    }

    #[test]
    fn the_panes_site_comes_ticked_and_import_reads_the_ticked_sites() {
        let (mut m, _) = listed();
        let dialog = m.cookie_import.as_ref().unwrap();
        assert_eq!(dialog.stage, Stage::Picking);
        assert_eq!(dialog.ticked.iter().collect::<Vec<_>>(), ["github.com"]);
        m.update(Action::CookieImportTick { site: "example.com".into() });
        assert_eq!(
            m.update(Action::CookieImportGo),
            [Effect::CookieRead { source: "Default".into(), sites: vec!["example.com".into(), "github.com".into()] }]
        );
        assert_eq!(m.cookie_import.as_ref().unwrap().stage, Stage::Reading);
    }

    #[test]
    fn a_tick_of_a_site_not_listed_does_nothing_and_none_ticked_imports_nothing() {
        let (mut m, _) = listed();
        m.update(Action::CookieImportTick { site: "evil.com".into() });
        m.update(Action::CookieImportTick { site: "github.com".into() });
        assert!(m.cookie_import.as_ref().unwrap().ticked.is_empty());
        assert!(m.update(Action::CookieImportGo).is_empty());
        assert_eq!(m.cookie_import.as_ref().unwrap().said.as_deref(), Some(cookie_import::NONE_TICKED));
    }

    #[test]
    fn rows_become_writes_into_the_panes_profile_then_a_toast_and_a_reload() {
        let (mut m, pane) = listed();
        m.update(Action::CookieImportGo);
        let effects = m.update(Action::CookieImportRows {
            pane,
            rows: vec![row("github.com"), Row { decrypted: false, ..row("github.com") }],
            now: 0,
        });
        assert_eq!(
            effects,
            [Effect::CookieWrite {
                pane,
                profile: None,
                writes: vec![Write {
                    row: 0,
                    url: "https://github.com/".into(),
                    domain: None,
                    same_site: SameSite::Lax
                }],
            }]
        );
        let effects = m.update(Action::CookieImportWritten { pane, refused: 0, fatal: false });
        assert_eq!(
            effects,
            [
                Effect::CookieImportEnd,
                Effect::Told { text: "Imported 1 cookie for 1 site; 1 skipped".into() },
                Effect::WebGo { pane, step: WebStep::Reload },
            ]
        );
        assert!(m.cookie_import.is_none());
    }

    #[test]
    fn refused_writes_are_skipped_and_none_written_reloads_nothing() {
        let (mut m, pane) = listed();
        m.update(Action::CookieImportGo);
        m.update(Action::CookieImportRows { pane, rows: vec![row("github.com")], now: 0 });
        let effects = m.update(Action::CookieImportWritten { pane, refused: 1, fatal: false });
        assert_eq!(
            effects,
            [Effect::CookieImportEnd, Effect::Told { text: "Imported 0 cookies for 1 site; 1 skipped".into() }]
        );
    }

    #[test]
    fn a_failed_read_says_why_and_the_dialog_stays_to_try_again() {
        let (mut m, pane) = listed();
        m.update(Action::CookieImportGo);
        m.update(Action::CookieImportFailed { pane, failed: Failure::KeyDenied });
        let dialog = m.cookie_import.as_ref().unwrap();
        assert_eq!((dialog.stage, dialog.said.as_deref()), (Stage::Picking, Some(Failure::KeyDenied.text())));
    }

    #[test]
    fn no_chrome_profile_is_said() {
        let mut m = Model::default();
        let pane = web(&mut m);
        m.update(Action::CookieImportOpen { pane });
        m.update(Action::CookieImportListed { pane, sources: vec![], source: 0, sites: vec![], pane_site: None });
        assert_eq!(m.cookie_import.as_ref().unwrap().said.as_deref(), Some(Failure::NoChrome.text()));
    }

    #[test]
    fn another_chrome_profile_is_listed_again() {
        let (mut m, _) = listed();
        assert_eq!(
            m.update(Action::CookieImportSource { index: 1 }),
            [Effect::CookieSources { source: Some("Profile 1".into()) }]
        );
        assert_eq!(m.cookie_import.as_ref().unwrap().stage, Stage::Listing);
        assert!(m.update(Action::CookieImportSource { index: 9 }).is_empty());
    }

    #[test]
    fn esc_closes_and_drops_chromes_copy_but_not_while_writing() {
        let (mut m, pane) = listed();
        m.update(Action::CookieImportGo);
        m.update(Action::CookieImportRows { pane, rows: vec![row("github.com")], now: 0 });
        assert_eq!(m.update(Action::CookieImportClose), [Effect::Notice { text: cookie_import::WRITING.into() }]);
        m.update(Action::CookieImportWritten { pane, refused: 0, fatal: false });
        let (mut m, _) = listed();
        assert_eq!(m.update(Action::CookieImportClose), [Effect::CookieImportEnd]);
        assert!(m.cookie_import.is_none());
    }

    #[test]
    fn only_a_web_pane_opens_one_and_only_the_user_opens_ticks_or_imports() {
        let mut m = Model::default();
        assert!(m.update(Action::CookieImportOpen { pane: 999 }).is_empty(), "no such pane");
        assert!(m.cookie_import.is_none());
        let (m, pane) = listed();
        for action in [
            Action::CookieImportOpen { pane },
            Action::CookieImportSource { index: 0 },
            Action::CookieImportTick { site: "github.com".into() },
            Action::CookieImportGo,
            Action::CookieImportClose,
        ] {
            for origin in [Origin::Socket, Origin::System] {
                assert_eq!(m.refusal(&action, origin), Some(cookie_import::USERS_ALONE), "{action:?} {origin:?}");
            }
        }
        for action in [
            Action::CookieImportListed { pane, sources: vec![], source: 0, sites: vec![], pane_site: None },
            Action::CookieImportRows { pane, rows: vec![], now: 0 },
            Action::CookieImportWritten { pane, refused: 0, fatal: false },
            Action::CookieImportFailed { pane, failed: Failure::Unreadable },
        ] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(cookie_import::SHELLS_ALONE), "{action:?}");
            assert_eq!(m.refusal(&action, Origin::System), None, "{action:?}");
        }
    }
}
