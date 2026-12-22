//! The import dialog of a web pane's ⋯ menu (`cookie_import` flag): the shell lists Chrome's
//! profiles and their sites, the user ticks sites, the shell reads their rows, the core plans the
//! writes (`cookie_import::plan`), the shell writes them into the pane's profile. Each of the
//! shell's replies names the import (`id`): one cancelled or replaced is unheard.

use super::web::WebStep;
use super::{Effect, Kind, Model, PaneId};
use crate::cookie_import::{self, Dialog, Failure, Row, SourceProfile, Stage};

impl Model {
    /// The dialog of import `id`, if it is open and at one of `stages`.
    fn cookie_import_at(&mut self, id: u64, stages: &[Stage]) -> Option<&mut Dialog> {
        self.cookie_import.as_mut().filter(|d| d.id == id && stages.contains(&d.stage))
    }

    /// Web pane `pane`'s profile, if it is still a web pane.
    fn web_profile_of(&self, pane: PaneId) -> Option<Option<String>> {
        match self.pane(pane).map(|p| &p.kind) {
            Some(Kind::Web { profile, .. }) => Some(profile.clone()),
            _ => None,
        }
    }

    /// Import Sign-in from Chrome…: the dialog, Chrome's profiles being listed. A web pane only;
    /// one import at a time.
    pub(crate) fn cookie_import_open(&mut self, pane: PaneId, effects: &mut Vec<Effect>) {
        let Some(profile) = self.web_profile_of(pane) else { return };
        if self.cookie_import.as_ref().is_some_and(|d| matches!(d.stage, Stage::Reading | Stage::Writing)) {
            effects.push(Effect::Notice { text: cookie_import::ONE_AT_A_TIME.into() });
            return;
        }
        if self.cookie_import.is_some() {
            effects.push(Effect::CookieImportEnd);
        }
        self.cookie_import_asks += 1;
        let id = self.cookie_import_asks;
        self.cookie_import = Some(Dialog::new(id, pane, profile));
        effects.push(Effect::CookieSources { id, source: None });
    }

    /// What Chrome holds: its profiles, the one listed, its sites. The pane's site comes ticked.
    pub(super) fn cookie_import_listed(
        &mut self,
        id: u64,
        sources: Vec<SourceProfile>,
        source: usize,
        sites: Vec<String>,
        pane_site: Option<String>,
    ) {
        let Some(dialog) = self.cookie_import_at(id, &[Stage::Listing]) else { return };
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
        effects.push(Effect::CookieSources { id: dialog.id, source: Some(source.dir.clone()) });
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

    /// Tick all shown: every site the filter shows ticked; all already ticked, none of them.
    pub(super) fn cookie_import_tick_shown(&mut self) {
        let Some(dialog) = self.cookie_import.as_mut().filter(|d| d.stage == Stage::Picking) else { return };
        let shown: Vec<String> = dialog.shown().into_iter().map(|(_, site)| site.clone()).collect();
        if shown.iter().all(|site| dialog.ticked.contains(site)) {
            shown.iter().for_each(|site| _ = dialog.ticked.remove(site));
        } else {
            dialog.ticked.extend(shown);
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
        let sites = dialog.ticked.iter().cloned().collect();
        effects.push(Effect::CookieRead { id: dialog.id, source: source.dir.clone(), sites });
        dialog.said = None;
        dialog.stage = Stage::Reading;
    }

    /// The ticked sites' rows, read at `now`: the writes planned and sent into the pane's
    /// profile, if the pane is still on the one the dialog opened with. None to write: done.
    pub(super) fn cookie_import_rows(&mut self, id: u64, rows: Vec<Row>, now: u64, effects: &mut Vec<Effect>) {
        let Some(dialog) = self.cookie_import_at(id, &[Stage::Reading]) else { return };
        let (pane, profile) = (dialog.pane, dialog.profile.clone());
        if self.web_profile_of(pane) != Some(profile.clone()) {
            self.cookie_import = None;
            effects.push(Effect::CookieImportEnd);
            effects.push(Effect::Failed { text: Failure::PaneChanged.text().into() });
            return;
        }
        let Some(dialog) = self.cookie_import.as_mut() else { return };
        let plan = cookie_import::plan(&rows, &dialog.ticked, now);
        dialog.planned = (dialog.ticked.len(), plan.skipped.total());
        if plan.writes.is_empty() {
            return self.cookie_import_end(0, 0, false, effects);
        }
        dialog.stage = Stage::Writing;
        effects.push(Effect::CookieWrite { id, pane, profile, writes: plan.writes });
    }

    /// Import `id`'s writes ended: `written` landed, `refused` CEF refused (counted as skipped),
    /// `fatal` the profile ended first.
    pub(super) fn cookie_import_written(
        &mut self,
        id: u64,
        written: usize,
        refused: usize,
        fatal: bool,
        effects: &mut Vec<Effect>,
    ) {
        if self.cookie_import_at(id, &[Stage::Writing]).is_some() {
            self.cookie_import_end(written, refused, fatal, effects);
        }
    }

    /// The dialog closes, the toast counts (how far it got, after a fatal end), and the page
    /// reloads if any landed and it is still on the profile written.
    fn cookie_import_end(&mut self, written: usize, refused: usize, fatal: bool, effects: &mut Vec<Effect>) {
        let Some(dialog) = self.cookie_import.take() else { return };
        effects.push(Effect::CookieImportEnd);
        let (sites, skipped) = dialog.planned;
        let counts = cookie_import::told(sites, written, skipped + refused);
        if fatal {
            effects.push(Effect::Failed { text: format!("{}: {counts}", Failure::ProfileGone.text()) });
        } else {
            effects.push(Effect::Told { text: counts });
        }
        if written > 0 && self.web_profile_of(dialog.pane) == Some(dialog.profile) {
            effects.push(Effect::WebGo { pane: dialog.pane, step: WebStep::Reload, user: true });
        }
    }

    /// Nothing could be listed or read: said in the dialog, which stays for another profile or
    /// another try. A profile's sites that failed to list are gone.
    pub(super) fn cookie_import_failed(&mut self, id: u64, failed: Failure) {
        let Some(dialog) = self.cookie_import_at(id, &[Stage::Listing, Stage::Picking, Stage::Reading]) else {
            return;
        };
        if dialog.stage == Stage::Listing {
            dialog.sites.clear();
            dialog.ticked.clear();
        }
        dialog.said = Some(failed.text().into());
        dialog.stage = Stage::Picking;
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

    /// The flag turned off: the dialog goes and Chrome's copy with it. A write under way still
    /// lands; its end is unheard.
    pub(super) fn cookie_import_off(&mut self, effects: &mut Vec<Effect>) {
        if self.cookie_import.take().is_some() {
            effects.push(Effect::CookieImportEnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::web::WebStep;
    use super::super::{Action, Effect, Kind, Model, Origin, PaneId};
    use crate::cookie_import::{self, Failure, Row, SameSite, SourceProfile, Stage, Write};
    use crate::features::{Feature, Features};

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

    fn listed_as(sources: Vec<SourceProfile>, id: u64) -> Action {
        let sites = vec!["example.com".into(), "github.com".into()];
        Action::CookieImportListed { id, sources, source: 0, sites, pane_site: Some("github.com".into()) }
    }

    /// A model with a web pane, its dialog open and listed: github.com ticked. Its import's id.
    fn listed() -> (Model, PaneId, u64) {
        let mut m = Model::default();
        let pane = web(&mut m);
        assert_eq!(m.update(Action::CookieImportOpen { pane }), [Effect::CookieSources { id: 1, source: None }]);
        m.update(listed_as(vec![source("Default"), source("Profile 1")], 1));
        (m, pane, 1)
    }

    #[test]
    fn a_web_panes_dots_offer_the_import_while_its_flag_is_on() {
        use crate::row_menu::{Item, MenuOf};
        let mut m = Model::default();
        let pane = web(&mut m);
        assert_eq!(m.menu_items(&MenuOf::Pane(pane)), [Item::CookieImport]);
        m.update(Action::RowMenu { row: MenuOf::Pane(pane), dots: None, keys: true });
        let effects = m.update(Action::RowMenuChoose { index: None });
        assert!(effects.contains(&Effect::CookieSources { id: 1, source: None }), "{effects:?}");
        assert!(m.cookie_import.as_ref().is_some_and(|d| d.pane == pane));
        m.update(Action::SetFeatures { features: Features::default() });
        assert!(m.menu_items(&MenuOf::Pane(pane)).is_empty(), "flag off: no item");
    }

    /// `listed`, then Import and one row read.
    fn writing() -> (Model, PaneId, u64) {
        let (mut m, pane, id) = listed();
        m.update(Action::CookieImportGo);
        m.update(Action::CookieImportRows { id, rows: vec![row("github.com")], now: 0 });
        (m, pane, id)
    }

    #[test]
    fn the_panes_site_comes_ticked_and_import_reads_the_ticked_sites() {
        let (mut m, _, id) = listed();
        let dialog = m.cookie_import.as_ref().unwrap();
        assert_eq!(dialog.stage, Stage::Picking);
        assert_eq!(dialog.ticked.iter().collect::<Vec<_>>(), ["github.com"]);
        m.update(Action::CookieImportTick { site: "example.com".into() });
        let sites = vec!["example.com".into(), "github.com".into()];
        assert_eq!(m.update(Action::CookieImportGo), [Effect::CookieRead { id, source: "Default".into(), sites }]);
        assert_eq!(m.cookie_import.as_ref().unwrap().stage, Stage::Reading);
    }

    #[test]
    fn a_tick_of_a_site_not_listed_does_nothing_and_none_ticked_imports_nothing() {
        let (mut m, ..) = listed();
        m.update(Action::CookieImportTick { site: "evil.com".into() });
        m.update(Action::CookieImportTick { site: "github.com".into() });
        assert!(m.cookie_import.as_ref().unwrap().ticked.is_empty());
        assert!(m.update(Action::CookieImportGo).is_empty());
        assert_eq!(m.cookie_import.as_ref().unwrap().said.as_deref(), Some(cookie_import::NONE_TICKED));
    }

    #[test]
    fn rows_become_writes_into_the_panes_profile_then_a_toast_and_a_reload() {
        let (mut m, pane, id) = listed();
        m.update(Action::CookieImportGo);
        let rows = vec![row("github.com"), Row { decrypted: false, ..row("github.com") }];
        let write = Write { row: 0, url: "https://github.com/".into(), domain: None, same_site: SameSite::Lax };
        assert_eq!(
            m.update(Action::CookieImportRows { id, rows, now: 0 }),
            [Effect::CookieWrite { id, pane, profile: None, writes: vec![write] }]
        );
        assert_eq!(
            m.update(Action::CookieImportWritten { id, written: 1, refused: 0, fatal: false }),
            [
                Effect::CookieImportEnd,
                Effect::Told { text: "Imported 1 cookie for 1 site; 1 skipped".into() },
                Effect::WebGo { pane, step: WebStep::Reload, user: true },
            ]
        );
        assert!(m.cookie_import.is_none());
    }

    #[test]
    fn refused_writes_are_skipped_and_none_written_reloads_nothing() {
        let (mut m, _, id) = writing();
        assert_eq!(
            m.update(Action::CookieImportWritten { id, written: 0, refused: 1, fatal: false }),
            [Effect::CookieImportEnd, Effect::Told { text: "Imported 0 cookies for 1 site; 1 skipped".into() }]
        );
    }

    #[test]
    fn a_fatal_end_says_how_far_it_got() {
        let (mut m, pane, id) = writing();
        let text = format!("{}: Imported 1 cookie for 1 site", Failure::ProfileGone.text());
        assert_eq!(
            m.update(Action::CookieImportWritten { id, written: 1, refused: 0, fatal: true }),
            [
                Effect::CookieImportEnd,
                Effect::Failed { text },
                Effect::WebGo { pane, step: WebStep::Reload, user: true }
            ]
        );
    }

    #[test]
    fn tick_all_shown_ticks_the_filtered_sites_then_unticks_them_and_keeps_hidden_ticks() {
        use crate::edit::Edit;
        let (mut m, ..) = listed();
        m.update(Action::FieldEdit { edit: Edit::Insert("example".into()) });
        assert_eq!(m.cookie_import.as_ref().unwrap().shown(), [(0, &"example.com".to_string())]);
        m.update(Action::CookieImportTickShown);
        let ticked = |m: &Model| m.cookie_import.as_ref().unwrap().ticked.iter().cloned().collect::<Vec<_>>();
        assert_eq!(ticked(&m), ["example.com", "github.com"], "the hidden github.com stays ticked");
        m.update(Action::CookieImportTickShown);
        assert_eq!(ticked(&m), ["github.com"]);
        m.update(Action::FieldEdit { edit: Edit::SelectAll });
        m.update(Action::FieldEdit { edit: Edit::Insert("nothing".into()) });
        m.update(Action::CookieImportTickShown);
        assert_eq!(ticked(&m), ["github.com"], "none shown: nothing changes");
    }

    #[test]
    fn the_filter_has_the_keys_over_the_editor_and_its_words_are_never_in_the_state() {
        let mut m = Model::default();
        let pane = web(&mut m);
        m.update(Action::OpenCompose { text: "fix".into() });
        m.update(Action::EditorOpen);
        assert!(m.editor_keys());
        m.update(Action::CookieImportOpen { pane });
        assert!(!m.editor_keys(), "the editor keeps no keys under the dialog");
        assert_eq!(m.field().map(|(of, _)| of), Some("cookie"));
        assert!(m.field_hidden(), "a site typed in the filter is the user's data");
    }

    #[test]
    fn a_failed_read_says_why_and_the_dialog_stays_to_try_again() {
        let (mut m, _, id) = listed();
        m.update(Action::CookieImportGo);
        m.update(Action::CookieImportFailed { id, failed: Failure::KeyDenied });
        let dialog = m.cookie_import.as_ref().unwrap();
        assert_eq!((dialog.stage, dialog.said.as_deref()), (Stage::Picking, Some(Failure::KeyDenied.text())));
        assert_eq!(dialog.ticked.len(), 1, "the ticks stay for another try");
    }

    #[test]
    fn a_profile_that_fails_to_list_leaves_the_others_to_pick() {
        let (mut m, _, id) = listed();
        m.update(Action::CookieImportSource { index: 1 });
        m.update(Action::CookieImportFailed { id, failed: Failure::Unreadable });
        let dialog = m.cookie_import.as_ref().unwrap();
        assert_eq!((dialog.stage, dialog.sites.len(), dialog.ticked.len()), (Stage::Picking, 0, 0));
        let effects = m.update(Action::CookieImportSource { index: 0 });
        assert_eq!(effects, [Effect::CookieSources { id, source: Some("Default".into()) }]);
    }

    #[test]
    fn no_chrome_profile_is_said() {
        let mut m = Model::default();
        let pane = web(&mut m);
        m.update(Action::CookieImportOpen { pane });
        m.update(listed_as(vec![], 1));
        assert_eq!(m.cookie_import.as_ref().unwrap().said.as_deref(), Some(Failure::NoChrome.text()));
    }

    #[test]
    fn a_cancelled_imports_replies_are_unheard_by_the_next() {
        let (mut m, pane, first) = listed();
        m.update(Action::CookieImportGo);
        m.update(Action::CookieImportClose);
        m.update(Action::CookieImportOpen { pane });
        let second = m.cookie_import.as_ref().unwrap().id;
        assert_ne!(first, second);
        m.update(listed_as(vec![source("Default")], second));
        m.update(Action::CookieImportGo);
        assert!(m.update(Action::CookieImportRows { id: first, rows: vec![row("github.com")], now: 0 }).is_empty());
        assert_eq!(m.cookie_import.as_ref().unwrap().stage, Stage::Reading);
    }

    #[test]
    fn a_pane_closed_or_moved_to_another_profile_gets_no_writes() {
        for moved in [false, true] {
            let (mut m, pane, id) = listed();
            m.update(Action::CookieImportGo);
            if moved {
                m.update(Action::WebProfile { pane, profile: Some("work".into()) });
            } else {
                m.update(Action::Close { pane: Some(pane) });
            }
            assert_eq!(
                m.update(Action::CookieImportRows { id, rows: vec![row("github.com")], now: 0 }),
                [Effect::CookieImportEnd, Effect::Failed { text: Failure::PaneChanged.text().into() }],
                "moved: {moved}"
            );
            assert!(m.cookie_import.is_none());
        }
    }

    #[test]
    fn another_chrome_profile_is_listed_again() {
        let (mut m, _, id) = listed();
        assert_eq!(
            m.update(Action::CookieImportSource { index: 1 }),
            [Effect::CookieSources { id, source: Some("Profile 1".into()) }]
        );
        assert_eq!(m.cookie_import.as_ref().unwrap().stage, Stage::Listing);
        assert!(m.update(Action::CookieImportSource { index: 9 }).is_empty());
    }

    #[test]
    fn a_written_before_writing_is_unheard() {
        let (mut m, _, id) = listed();
        assert!(m.update(Action::CookieImportWritten { id, written: 0, refused: 0, fatal: false }).is_empty());
        assert!(m.cookie_import.is_some());
    }

    #[test]
    fn esc_closes_and_drops_chromes_copy_but_not_while_writing() {
        let (mut m, _, id) = writing();
        assert_eq!(m.update(Action::CookieImportClose), [Effect::Notice { text: cookie_import::WRITING.into() }]);
        m.update(Action::CookieImportWritten { id, written: 1, refused: 0, fatal: false });
        let (mut m, ..) = listed();
        assert_eq!(m.update(Action::CookieImportClose), [Effect::CookieImportEnd]);
        assert!(m.cookie_import.is_none());
    }

    #[test]
    fn the_flag_turned_off_ends_the_import_and_a_new_one_opens_after() {
        let (mut m, pane, id) = writing();
        let effects = m.update(Action::SetFeatures { features: Features::all().with(Feature::CookieImport, false) });
        assert!(effects.contains(&Effect::CookieImportEnd), "{effects:?}");
        assert!(m.cookie_import.is_none());
        m.update(Action::SetFeatures { features: Features::all() });
        assert!(m.update(Action::CookieImportWritten { id, written: 1, refused: 0, fatal: false }).is_empty());
        assert_eq!(m.update(Action::CookieImportOpen { pane }), [Effect::CookieSources { id: id + 1, source: None }]);
    }

    #[test]
    fn only_a_web_pane_opens_one_and_only_the_user_opens_ticks_or_imports() {
        let mut m = Model::default();
        assert!(m.update(Action::CookieImportOpen { pane: 999 }).is_empty(), "no such pane");
        let (m, pane, id) = listed();
        for action in [
            Action::CookieImportOpen { pane },
            Action::CookieImportSource { index: 0 },
            Action::CookieImportTick { site: "github.com".into() },
            Action::CookieImportTickShown,
            Action::CookieImportGo,
            Action::CookieImportClose,
            Action::FieldEdit { edit: crate::edit::Edit::Insert("git".into()) },
        ] {
            for origin in [Origin::Socket, Origin::System] {
                assert_eq!(m.refusal(&action, origin), Some(cookie_import::USERS_ALONE), "{action:?} {origin:?}");
            }
        }
        for action in [
            listed_as(vec![], id),
            Action::CookieImportRows { id, rows: vec![], now: 0 },
            Action::CookieImportWritten { id, written: 0, refused: 0, fatal: false },
            Action::CookieImportFailed { id, failed: Failure::Unreadable },
        ] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(cookie_import::SHELLS_ALONE), "{action:?}");
            assert_eq!(m.refusal(&action, Origin::System), None, "{action:?}");
        }
    }
}
