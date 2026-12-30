//! What apps do, into ottospace's log (`event_log`) by `ottospace_core::applets::log`'s rules; and an error's words into
//! the app's own file, beside what it keeps.

use std::collections::HashMap;

use ottospace_core::PaneId;
use ottospace_core::applets::log::{FILE, Failure, Log, MAX_FILE, READY_MS, Said, Who};
use ottospace_core::model::{Kind, web::Page};

use super::Work;
use crate::{Workspace, config, event_log, now_ms};

#[derive(Default)]
pub(super) struct Told {
    log: Log,
    /// Each app that shows and has not said it drew: since when, and whether that is told.
    waits: HashMap<PaneId, (u64, bool)>,
}

impl Told {
    /// Another document is in `pane`: its time starts again.
    pub(super) fn opened(&mut self, pane: PaneId) {
        self.waits.remove(&pane);
    }
}

impl Workspace {
    /// The app in `pane`.
    pub(super) fn applet_in(&self, pane: PaneId) -> Option<String> {
        match self.model.pane(pane).map(|p| &p.kind) {
            Some(Kind::Page { page: Page::App { id } }) => Some(id.clone()),
            _ => None,
        }
    }

    /// App `id` as the log names it, in `pane` perhaps its draft. Its id's hash: `printf %s wheel | shasum -a 256`.
    pub(super) fn applet_who(&self, id: &str, pane: Option<PaneId>) -> Who {
        let app = ottospace_routines::hash(id)[..8].to_string();
        let draft = pane.is_some_and(|pane| self.applet_draft_in(pane));
        Who { app, draft, repo: ottospace_core::applets::is_repo_id(id) }
    }

    /// Into the log, within its limits. Whether this one is written, not counted.
    pub(super) fn applet_said(&mut self, who: &Who, said: &Said) -> bool {
        let (lines, first) = self.applets.log.log.hear(who, said, now_ms());
        lines.into_iter().for_each(|(event, fields)| event_log::event(event, fields));
        first
    }

    /// A page's error: its words to the app's own file, once for each written.
    pub(super) fn applet_erred(&mut self, id: &str, who: &Who, failure: &Failure) {
        let place = self.applet_place(id);
        if self.applet_said(who, &Said::Error(failure.clone()))
            && let Some(place) = place
        {
            let (dir, failure, draft) = (place.data, failure.clone(), who.draft);
            // On the thread that deletes what an app keeps: never after that.
            let write = move || {
                let before = crate::collect::read_plain(&dir.join(FILE), MAX_FILE as u64).unwrap_or_default();
                let text = failure.kept(&String::from_utf8_lossy(&before), &event_log::now(), draft);
                let _ = config::write_private(&dir, FILE, text.as_bytes());
            };
            let _ = self.applets.calls.send(Work::Then(Box::new(write)));
        }
    }

    /// `pane`'s app showed for `ms` and has not said it drew.
    pub(super) fn applet_late(&mut self, pane: PaneId, ms: u64) {
        if let Some(id) = self.applet_in(pane) {
            self.applet_said(&self.applet_who(&id, Some(pane)), &Said::NotReady { ms });
        }
    }

    /// Each tick: the hours that are over, and apps that show and never drew. `quits`: every hour.
    pub(crate) fn applets_logged(&mut self, quits: bool) {
        let now = now_ms();
        let over = self.applets.log.log.over(now, quits);
        over.into_iter().for_each(|(event, fields)| event_log::event(event, fields));
        // Not one whose page stopped (`page_stopped`), that waits for the user's answer, or Design's (`design_due`).
        let waits = |pane: &PaneId| {
            self.applet_in(*pane).is_some()
                && !self.applets.ready.contains(pane)
                && !self.applet_draft_in(*pane)
                && self.web.served(*pane).is_some()
                && self.web.stopped(*pane).is_none()
                && !self.model.applets.cards.iter().any(|card| card.pane == *pane)
        };
        let waiting: Vec<PaneId> = self.model.drawn_panes().into_iter().filter(waits).collect();
        self.applets.log.waits.retain(|pane, _| waiting.contains(pane));
        for pane in waiting {
            let (since, told) = self.applets.log.waits.entry(pane).or_insert((now, false));
            let ms = now.saturating_sub(*since);
            if ms >= READY_MS && !std::mem::replace(told, *told || ms >= READY_MS) {
                self.applet_late(pane, ms);
            }
        }
    }
}
