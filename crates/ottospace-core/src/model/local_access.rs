//! A web page asking to load from this Mac or the local network (Chromium's Local Network Access):
//! a card over its pane, answered by the user alone. Chromium keeps Allow and Block, per profile and
//! site; an ask unanswered for `ASK_MS`, or put off, fails the page's request and is asked again.

use serde::{Deserialize, Serialize};

use super::{Effect, Kind, Model, PaneId};
use crate::agent_mode::WebReach;

/// Why a client's answer is refused: it would give a site this Mac's servers.
pub(crate) const USERS_ALONE: &str = "only the user lets a site load from this Mac or the local network";
/// Why a client's word of what a page asked is refused.
pub(crate) const SHELLS_ALONE: &str = "only the page asks to load from this Mac";

/// How long a card waits: past it the request fails, never pending for good.
pub const ASK_MS: u64 = 60_000;

/// Where a page asks to load from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalTarget {
    /// `localhost`, `127.x`, `::1`.
    ThisMac,
    /// `10.x`, `192.168.x`, a `.local` host.
    Network,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalAnswer {
    /// Kept for the site in the pane's profile.
    Allow,
    /// Kept too.
    Block,
    /// Fails this time; nothing kept.
    NotNow,
}

/// A page's ask, on its card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalAsk {
    pub pane: PaneId,
    /// Chromium's number for it.
    pub id: u64,
    /// The site's origin: `https://app.example`.
    pub site: String,
    pub target: LocalTarget,
    pub until: u64,
}

impl LocalAsk {
    pub fn title(&self) -> String {
        match self.target {
            LocalTarget::ThisMac => format!("{} wants to load from this Mac", self.site),
            LocalTarget::Network => format!("{} wants to load from your local network", self.site),
        }
    }

    /// All that Allow gives: Chromium's permission is the whole target's, not one port's.
    pub fn consequence(&self) -> &'static str {
        match self.target {
            LocalTarget::ThisMac => "Allow lets it reach any server on localhost, from now on.",
            LocalTarget::Network => "Allow lets it reach any device on your network, from now on.",
        }
    }
}

impl Model {
    /// Page `pane` asks. One a task holds (`users` false: not where the user took it) is held to its
    /// profile's reach: past it, refused unasked, as `came_from` would leave the page after an Allow.
    pub(crate) fn local_ask(&mut self, ask: LocalAsk, users: bool, effects: &mut Vec<Effect>) {
        let within = match (self.web_guard(ask.pane).filter(|_| !users), ask.target) {
            (None, _) => true,
            (Some(reach), LocalTarget::ThisMac) => reach >= WebReach::Local,
            (Some(reach), LocalTarget::Network) => reach >= WebReach::Network,
        };
        let web = matches!(self.pane(ask.pane).map(|p| &p.kind), Some(Kind::Web { .. }));
        if !web || !within {
            effects.push(Effect::LocalAnswer { pane: ask.pane, id: ask.id, answer: LocalAnswer::NotNow });
            return;
        }
        self.local_asks.push(ask);
    }

    pub(crate) fn local_answer(&mut self, pane: PaneId, id: u64, answer: LocalAnswer, effects: &mut Vec<Effect>) {
        let Some(at) = self.local_asks.iter().position(|a| a.pane == pane && a.id == id) else { return };
        self.local_asks.remove(at);
        effects.push(Effect::LocalAnswer { pane, id, answer });
    }

    /// Chromium withdrew it: the page went elsewhere.
    pub(crate) fn local_gone(&mut self, pane: PaneId, id: u64) {
        self.local_asks.retain(|a| (a.pane, a.id) != (pane, id));
    }

    /// Whether `pane`'s site has an answer kept, as the shell read it: its ⋯ offers to ask again.
    pub(crate) fn local_kept(&mut self, pane: PaneId, kept: bool) {
        match kept && self.pane(pane).is_some() {
            true => _ = self.local_kept.insert(pane),
            false => _ = self.local_kept.remove(&pane),
        }
    }

    pub(crate) fn local_forget(&mut self, pane: PaneId, effects: &mut Vec<Effect>) {
        if self.local_kept.remove(&pane) {
            effects.push(Effect::LocalForget { pane });
            effects.push(Effect::Told {
                text: "This site asks again before it loads from this Mac or your network".into(),
            });
        }
    }

    /// Each step: a card whose pane is gone goes; one past its time is put off.
    pub(super) fn settle_local(&mut self, effects: &mut Vec<Effect>) {
        let panes = &self.panes;
        let web = |id: PaneId| panes.iter().any(|p| p.id == id && matches!(p.kind, Kind::Web { .. }));
        self.local_kept.retain(|pane| web(*pane));
        self.local_asks.retain(|a| web(a.pane));
        let now = self.now;
        let over: Vec<(PaneId, u64)> =
            self.local_asks.iter().filter(|a| a.until <= now).map(|a| (a.pane, a.id)).collect();
        for (pane, id) in over {
            self.local_answer(pane, id, LocalAnswer::NotNow, effects);
        }
    }

    /// The soonest a card's time is over.
    pub(super) fn local_ends(&self) -> Option<u64> {
        self.local_asks.iter().map(|a| a.until).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Origin;
    use crate::model::Action;

    const ALLOW: LocalAnswer = LocalAnswer::Allow;

    fn ask(pane: PaneId, id: u64, target: LocalTarget, users: bool) -> crate::model::Envelope {
        Action::LocalAsk { pane, id, site: "https://app.example".into(), target, users, now: 1_000 }
            .sent_by(Origin::System)
    }

    fn page(reach: &str) -> (Model, PaneId) {
        let mut m = Model::default();
        let settings = format!(r#"{{"web_profiles": {{"default": {{"reach": "{reach}"}}}}}}"#);
        m.update(Action::SettingsRead { text: settings, written: false }.sent_by(Origin::System));
        m.update(Action::LinkOpen { url: "https://app.example/a".into(), pane: None, browser: false });
        let pane = m.panes.iter().find(|p| matches!(p.kind, Kind::Web { .. })).map(|p| p.id).unwrap_or_default();
        (m, pane)
    }

    fn answers(effects: &[Effect]) -> Vec<LocalAnswer> {
        effects
            .iter()
            .filter_map(|e| if let Effect::LocalAnswer { answer, .. } = e { Some(*answer) } else { None })
            .collect()
    }

    #[test]
    fn the_user_alone_answers() {
        let (mut m, pane) = page("local");
        m.update(ask(pane, 1, LocalTarget::ThisMac, true));
        let answer = Action::LocalAnswer { pane, id: 1, answer: ALLOW };
        for origin in [Origin::Socket, Origin::System] {
            assert_eq!(m.refusal(&answer, origin), Some(USERS_ALONE));
            assert_eq!(answers(&m.update(answer.clone().sent_by(origin))), []);
        }
        assert_eq!(m.local_asks.len(), 1, "still asked");
        assert_eq!(answers(&m.update(answer.sent_by(Origin::User))), [ALLOW]);
        assert!(m.local_asks.is_empty());
    }

    #[test]
    fn unanswered_for_a_minute_it_fails() {
        let (mut m, pane) = page("local");
        m.update(ask(pane, 1, LocalTarget::ThisMac, true));
        assert!(!m.due(ASK_MS) && m.due(1_000 + ASK_MS));
        assert_eq!(m.next_due(), Some(1_000 + ASK_MS));
        m.now = 1_000 + ASK_MS;
        assert_eq!(
            answers(&m.update(Action::LocalGone { pane, id: 7 }.sent_by(Origin::System))),
            [LocalAnswer::NotNow]
        );
        assert!(m.local_asks.is_empty());
    }

    #[test]
    fn a_page_a_task_holds_asks_within_its_reach_alone() {
        use LocalTarget::{Network, ThisMac};
        for (reach, target, asked) in [
            ("public", ThisMac, false),
            ("local", ThisMac, true),
            ("local", Network, false),
            ("network", Network, true),
        ] {
            let (mut m, pane) = page(reach);
            assert!(m.web_guard(pane).is_some(), "held");
            let refused = answers(&m.update(ask(pane, 1, target, false)));
            assert_eq!((m.local_asks.len() == 1, refused.is_empty()), (asked, asked), "{reach} {target:?}");
            // Where the user took it, they are asked at any reach.
            assert_eq!(answers(&m.update(ask(pane, 2, target, true))), []);
        }
    }

    #[test]
    fn a_kept_answer_is_forgotten_from_the_menu() {
        let (mut m, pane) = page("local");
        let forget = Action::LocalForget { pane };
        assert_eq!(m.update(forget.clone().sent_by(Origin::User)), [], "nothing kept");
        m.update(Action::LocalKept { pane, kept: true }.sent_by(Origin::System));
        assert_eq!(m.refusal(&forget, Origin::Socket), Some(USERS_ALONE));
        assert!(m.update(forget.sent_by(Origin::User)).contains(&Effect::LocalForget { pane }));
        assert!(m.local_kept.is_empty());
    }
}
