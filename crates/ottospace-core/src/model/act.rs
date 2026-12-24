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
            Action::ActStarted { pane, act: id, task, what: kind, target, typed, at }
                if kind.acts() && self.acts_on(pane) =>
            {
                // An older act told late (its box asked after a newer one's) replaces nothing.
                if self.acts.get(&pane).is_some_and(|last| last.id > id) {
                    return;
                }
                // From where the cursor is: a quick run of acts is one path, never back to the robot.
                let first = || (vec![(act::Place::Robot, 1.)], false);
                let (from, unseen) = self.acts.get(&pane).map_or_else(first, |last| last.onward(task, at));
                let (target, typed) = (act::aimable(target), typed.as_deref().and_then(act::typed_line));
                // A reaction still floating floats on over the task's next act.
                let float = self.acts.get(&pane).filter(|last| last.task == task).and_then(|last| last.float);
                let mut act = Act { id, task, kind, target, at, from, unseen, used: at, ended: None, typed, float };
                if self.acts_met.insert((pane, task)) {
                    act.react(act::Float::Hello, at);
                }
                self.acts.insert(pane, act);
            }
            Action::ActEnded { pane, act: id, ok, at } => {
                if let Some(act) = self.acts.get_mut(&pane).filter(|act| act.id == id && act.ended.is_none()) {
                    act.ended = Some((ok, at));
                }
            }
            // Kept before its act too: the act is told only once it was sent.
            Action::ActSaid { pane, task, status, at } if self.acts_on(pane) => {
                match act::Said::new(task, &status, at) {
                    Some(said) => drop(self.acts_said.insert(pane, said)),
                    None => drop(self.acts_said.remove(&pane)),
                }
            }
            _ => {}
        }
    }

    /// `task`'s turn ended well at `at`: its cursor cheers on the pane it last acted on.
    pub(super) fn acts_cheer(&mut self, task: crate::tasks::TaskId, at: u64) {
        if let Some(act) = self.acts.values_mut().filter(|act| act.task == task).max_by_key(|act| act.used) {
            act.cheer(at);
        }
    }

    /// What `task`'s cursor on `pane` says at `now`: its agent's status, else its act's words.
    pub fn act_words(&self, pane: super::PaneId, act: &Act, now: u64) -> String {
        let said = self.acts_said.get(&pane).filter(|said| said.holds(act.task, now));
        said.map_or_else(|| act::words(act.kind).to_string(), |said| said.text.clone())
    }

    /// `task`'s agent as its cursor shows it: its saved agent's own `icon:`, if any, and its runner.
    pub fn act_face(&self, task: crate::tasks::TaskId) -> (Option<&str>, Option<crate::runner::RunnerId>) {
        let task = self.tasks.get(task);
        let name = |name: Option<&str>| name.unwrap_or(self.default_agent()).to_string();
        let who = name(task.and_then(|task| task.who()));
        let saved = self.saved_agents.iter().find(|saved| saved.name.eq_ignore_ascii_case(&who));
        // A model picked since runs on that model's runner: `agent`, not the saved agent's file.
        let runner = self.agent(&name(task.and_then(|task| task.agent.as_deref()))).runner;
        (saved.and_then(|saved| saved.icon.as_deref()), runner)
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
        let said = std::mem::take(&mut self.acts_said);
        self.acts_said = said.into_iter().filter(|(pane, _)| on && self.acts_on(*pane)).collect();
        if !self.acts_met.is_empty() {
            let mut met = std::mem::take(&mut self.acts_met);
            met.retain(|(pane, _)| self.pane(*pane).is_some());
            self.acts_met = met;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::Rect;
    use crate::act::{Float, LINGER_MS, Mark};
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

    /// Act number `at` (its time too).
    fn started(pane: u32, at: u64) -> Action {
        Action::ActStarted { pane, act: at, task: 1, what: AppUse::Click, target: Some(BOX), typed: None, at }
    }

    #[test]
    fn it_says_hello_once_a_task_and_pane_and_shows_what_was_typed() {
        let (mut m, pane) = page();
        m.update(started(pane, 100).sent_by(Origin::System));
        let hello = m.acts[&pane].float;
        assert_eq!(hello.map(|(float, _)| float), Some(Float::Hello));
        let typed = Some("Lisbon".to_string());
        let (what, target) = (AppUse::Type, Some(BOX));
        m.update(Action::ActStarted { pane, act: 200, task: 1, what, target, typed, at: 200 }.sent_by(Origin::System));
        assert_eq!((m.acts[&pane].float, m.acts[&pane].typed.as_deref()), (hello, Some("Lisbon")), "it floats on");
        // Off and on again: met already.
        for level in [Level::See, Level::Act] {
            m.update(Action::AgentLevel { pane: Some(pane), level });
        }
        m.update(started(pane, 300).sent_by(Origin::System));
        assert_eq!(m.acts[&pane].float, None);
        // Its turn ended well: cheers; another task's end is nothing to it.
        m.update(Action::ActEnded { pane, act: 300, ok: true, at: 310 }.sent_by(Origin::System));
        m.acts_cheer(2, 400);
        assert_eq!(m.acts[&pane].float, None);
        m.acts_cheer(1, 400);
        assert_eq!(m.acts[&pane].float.map(|(float, _)| float), Some(Float::Cheers));
        m.update(Action::Close { pane: Some(pane) });
        assert!(m.acts_met.is_empty());
    }

    #[test]
    fn the_shells_act_is_kept_a_newer_one_replaces_it_and_its_end_ends_only_it() {
        let (mut m, pane) = page();
        m.update(started(pane, 100).sent_by(Origin::System));
        m.update(started(pane, 200).sent_by(Origin::System));
        let act = &m.acts[&pane];
        assert_eq!((act.at, act.from.len()), (200, 2), "from where the last was, on its way");
        // The older act told late replaces nothing; its end is not this one's.
        m.update(started(pane, 100).sent_by(Origin::System));
        assert_eq!(m.acts[&pane].at, 200);
        m.update(Action::ActEnded { pane, act: 100, ok: false, at: 210 }.sent_by(Origin::System));
        assert_eq!(m.acts[&pane].ended, None);
        m.update(Action::ActEnded { pane, act: 200, ok: false, at: 220 }.sent_by(Origin::System));
        assert_eq!(m.acts[&pane].ended, Some((false, 220)));
        let spots =
            crate::act::Spots { robot: crate::act::Point { x: 0., y: 0. }, header: crate::act::Point { x: 0., y: 0. } };
        assert_eq!(crate::act::ghost(&m.acts[&pane], 600, false, spots).and_then(|g| g.mark), Some(Mark::Cross));
    }

    #[test]
    fn its_agents_status_is_said_over_the_acts_words_and_a_read_keeps_the_cursor() {
        let (mut m, pane) = page();
        let said = |status: &str, at| Action::ActSaid { pane, task: 1, status: status.into(), at };
        assert_eq!(m.refusal(&said("x", 1), Origin::Socket), Some(crate::act::SHELLS_ALONE));
        m.update(said("Filling the form", 90).sent_by(Origin::System));
        m.update(started(pane, 100).sent_by(Origin::System));
        assert_eq!(m.act_words(pane, &m.acts[&pane], 100), "Filling the form");
        m.update(said("", 110).sent_by(Origin::System));
        assert_eq!(m.act_words(pane, &m.acts[&pane], 110), "clicked");
        m.update(Action::ActEnded { pane, act: 100, ok: true, at: 110 }.sent_by(Origin::System));
        for (task, used) in [(2, 100), (1, 3_000)] {
            let read = Action::AppUsed { task, pane, what: AppUse::Read, refused: None, at: 3_000 };
            m.update(read.sent_by(Origin::System));
            assert_eq!(m.acts[&pane].used, used, "task {task}'s read; it waits {LINGER_MS} from then");
        }
        m.update(said("Filling the form", 3_000).sent_by(Origin::System));
        m.update(Action::AgentLevel { pane: Some(pane), level: Level::See });
        assert!(m.acts_said.is_empty());
    }

    #[test]
    fn only_the_shell_shows_an_act_and_only_on_a_pane_at_act() {
        let (mut m, pane) = page();
        assert_eq!(m.refusal(&started(pane, 1), Origin::Socket), Some(crate::act::SHELLS_ALONE));
        m.update(started(pane, 1));
        assert!(m.acts.is_empty(), "the user's hand shows none");
        m.update(
            Action::ActStarted { pane, act: 9, task: 1, what: AppUse::Read, target: None, typed: None, at: 1 }
                .sent_by(Origin::System),
        );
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
