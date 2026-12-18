//! The model's side of the ghost cursor (`crate::act`): each pane's last act, from the shell.

use super::{Action, Model};
use crate::act::{self, Act};
use crate::agent_mode::Level;
use crate::features::Feature;

impl Model {
    /// The shell's news of an act; anyone else's is ignored. An act only on a pane at See and act.
    pub(super) fn act_act(&mut self, action: Action) {
        if self.by_user {
            return;
        }
        match action {
            Action::ActStarted { pane, task, what: kind, target, at } if act::replays(kind) && self.acts_on(pane) => {
                // From where the last act's cursor is bound: a quick run of acts goes to the latest.
                let from = self.acts.get(&pane).map_or(act::Place::Robot, |last| last.place_at(at));
                let target = act::aimable(target);
                self.acts.insert(pane, Act { task, kind, target, at, from, ended: None });
            }
            Action::ActEnded { pane, started, ok, at } => {
                if let Some(act) = self.acts.get_mut(&pane).filter(|act| act.at == started && act.ended.is_none()) {
                    act.ended = Some((ok, at));
                }
            }
            _ => {}
        }
    }

    /// Whether a task may act on `pane` now, so its cursor shows there.
    fn acts_on(&self, pane: super::PaneId) -> bool {
        self.agent.panes.get(&pane).is_some_and(|grant| grant.level == Level::Act)
    }

    /// After every step: an act lasts while its pane is at See and act and the flag is on.
    pub(super) fn settle_acts(&mut self) {
        let on = self.features.on(Feature::GhostCursor);
        let acts = std::mem::take(&mut self.acts);
        self.acts = acts.into_iter().filter(|(pane, _)| on && self.acts_on(*pane)).collect();
    }
}

#[cfg(test)]
mod tests {
    use crate::Rect;
    use crate::act::{Mark, Place};
    use crate::agent_mode::{AppUse, Level};
    use crate::features::Feature;
    use crate::model::{Action, Kind, Model, Origin};

    const BOX: Rect = Rect { x: 1., y: 2., w: 3., h: 4. };

    /// A web page at See and act, its pane.
    fn page() -> (Model, u32) {
        let mut m = Model::default();
        m.update(Action::LinkOpen { url: "https://example.com/a".into(), pane: None, browser: false });
        let pane = m.panes.iter().find(|p| matches!(p.kind, Kind::Web { .. })).map(|p| p.id).unwrap_or_default();
        assert_eq!(m.agent.panes.get(&pane).map(|g| g.level), Some(Level::Act), "at the default");
        (m, pane)
    }

    fn started(pane: u32, at: u64) -> Action {
        Action::ActStarted { pane, task: 1, what: AppUse::Click, target: Some(BOX), at }
    }

    #[test]
    fn the_shells_act_is_kept_a_newer_one_replaces_it_and_its_end_ends_only_it() {
        let (mut m, pane) = page();
        m.update(started(pane, 100).sent_by(Origin::System));
        m.update(started(pane, 200).sent_by(Origin::System));
        let act = &m.acts[&pane];
        assert_eq!((act.at, act.from), (200, Place::Target(BOX)), "from where the last was bound");
        // The older act's end: not this one's.
        m.update(Action::ActEnded { pane, started: 100, ok: false, at: 210 }.sent_by(Origin::System));
        assert_eq!(m.acts[&pane].ended, None);
        m.update(Action::ActEnded { pane, started: 200, ok: false, at: 220 }.sent_by(Origin::System));
        assert_eq!(m.acts[&pane].ended, Some((false, 220)));
        let spots =
            crate::act::Spots { robot: crate::act::Point { x: 0., y: 0. }, header: crate::act::Point { x: 0., y: 0. } };
        assert_eq!(crate::act::ghost(&m.acts[&pane], 600, false, spots).and_then(|g| g.mark), Some(Mark::Cross));
    }

    #[test]
    fn only_the_shell_shows_an_act_and_only_on_a_pane_at_act() {
        let (mut m, pane) = page();
        assert_eq!(m.refusal(&started(pane, 1), Origin::Socket), Some(crate::act::SHELLS_ALONE));
        m.update(started(pane, 1));
        assert!(m.acts.is_empty(), "the user's hand shows none");
        m.update(Action::ActStarted { pane, task: 1, what: AppUse::Read, target: None, at: 1 }.sent_by(Origin::System));
        assert!(m.acts.is_empty(), "a read is no act");
        m.update(started(pane, 1).sent_by(Origin::System));
        assert!(m.acts.contains_key(&pane));
        // See only: its act goes.
        m.update(Action::AgentLevel { pane: Some(pane), level: Level::See });
        assert!(m.acts.is_empty());
        m.update(Action::AgentLevel { pane: Some(pane), level: Level::Act });
        m.update(started(pane, 2).sent_by(Origin::System));
        // The flag off: gone, and none comes.
        m.update(Action::SetFeatures { features: m.features.clone().with(Feature::GhostCursor, false) });
        assert!(m.acts.is_empty());
        m.update(started(pane, 3).sent_by(Origin::System));
        assert!(m.acts.is_empty());
    }
}
