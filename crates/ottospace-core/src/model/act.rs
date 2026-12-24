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
            Action::ActStarted { pane, act: id, task, what: kind, target, typed, status, at }
                if kind.acts() && self.acts_on(pane) =>
            {
                let last = self.acts.get(&pane);
                // An older act told late (its box asked after a newer one's) replaces nothing.
                if last.is_some_and(|last| last.id > id) {
                    return;
                }
                // From where its task's cursor is: a quick run of acts is one path, never back to the robot.
                let last = last.filter(|last| last.task == task);
                let (from, shows) = last.map_or_else(|| (vec![(act::Place::Robot, 1.)], 1.), |last| last.onward(at));
                // A reaction still floating floats on, and a status not said again holds.
                let floats = last.map(|last| last.floats.clone()).unwrap_or_default();
                let said = match status {
                    Some(status) => act::status_line(&status).map(|status| (status, at)),
                    None => last.and_then(|last| last.said.clone()),
                };
                let (target, typed) = (act::aimable(target), typed.as_deref().and_then(act::typed_line));
                let (used, ended) = (at, None);
                let mut act = Act { id, task, kind, target, at, from, shows, used, ended, typed, said, floats };
                if self.acts_met.insert((pane, task)) {
                    act.react(act::Float::Hello, at);
                }
                self.acts.insert(pane, act);
            }
            Action::ActEnded { pane, act: id, ok, at } => {
                if let Some(act) = self.acts.get_mut(&pane).filter(|act| act.id == id && act.ended.is_none()) {
                    act.end(ok, at);
                }
            }
            Action::ActKept { pane, task, at } => {
                if let Some(act) = self.acts.get_mut(&pane).filter(|act| act.task == task) {
                    act.touch(at);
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

    /// `task`'s agent as its cursor shows it: its saved agent's own `icon:`, if any, and its runner.
    pub fn act_face(&self, task: crate::tasks::TaskId) -> (Option<&str>, Option<crate::runner::RunnerId>) {
        let who = self.tasks.get(task).and_then(|task| task.who()).unwrap_or(self.default_agent());
        // A file named as a runner or a model is no saved agent's (`is_saved`).
        let saved = self.saved_agents.iter().find(|saved| saved.name.eq_ignore_ascii_case(who));
        let saved = saved.filter(|_| self.is_saved(who));
        (saved.and_then(|saved| saved.icon.as_deref()), self.runner_of(&crate::talk::Subject::Task(task)))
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
        let mut met = std::mem::take(&mut self.acts_met);
        met.retain(|(pane, _)| self.pane(*pane).is_some());
        self.acts_met = met;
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
        Action::ActStarted {
            pane,
            act: at,
            task: 1,
            what: AppUse::Click,
            target: Some(BOX),
            typed: None,
            status: None,
            at,
        }
    }

    #[test]
    fn it_says_hello_once_a_task_and_pane_and_shows_what_was_typed() {
        let (mut m, pane) = page();
        m.update(started(pane, 100).sent_by(Origin::System));
        let hello = m.acts[&pane].floats.clone();
        assert_eq!(hello.first().map(|(float, _)| *float), Some(Float::Hello));
        let typed = Some("Lisbon".to_string());
        let (what, target) = (AppUse::Type, Some(BOX));
        m.update(
            Action::ActStarted { pane, act: 200, task: 1, what, target, typed, status: None, at: 200 }
                .sent_by(Origin::System),
        );
        assert_eq!((&m.acts[&pane].floats, m.acts[&pane].typed.as_deref()), (&hello, Some("Lisbon")), "it floats on");
        // Off and on again: met already.
        for level in [Level::See, Level::Act] {
            m.update(Action::AgentLevel { pane: Some(pane), level });
        }
        m.update(
            Action::ActStarted { pane, act: 300, task: 2, what, target, typed: None, status: None, at: 300 }
                .sent_by(Origin::System),
        );
        m.update(started(pane, 5_000).sent_by(Origin::System));
        assert_eq!(m.acts[&pane].floats, []);
        // Its turn ended well: cheers; another task's end is nothing to it.
        m.update(Action::ActEnded { pane, act: 5_000, ok: true, at: 5_010 }.sent_by(Origin::System));
        m.acts_cheer(2, 5_400);
        assert_eq!(m.acts[&pane].floats, []);
        m.acts_cheer(1, 5_400);
        assert_eq!(m.acts[&pane].floats, [(Float::Cheers, 5_400)]);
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
    fn its_agents_status_holds_over_its_next_acts_and_a_use_keeps_the_cursor() {
        let (mut m, pane) = page();
        let act = |task, at, status: Option<&str>| {
            let (what, status) = (AppUse::Click, status.map(str::to_string));
            Action::ActStarted { pane, act: at, task, what, target: Some(BOX), typed: None, status, at }
                .sent_by(Origin::System)
        };
        // Said once, it holds; empty, no more. Another task's cursor says its own.
        for (task, at, status, words) in [
            (1, 100, Some("Filling the form"), "Filling the form"),
            (1, 110, None, "Filling the form"),
            (1, 120, Some(""), "clicked"),
            (1, 130, Some("Sending it"), "Sending it"),
            (2, 140, None, "clicked"),
        ] {
            m.update(act(task, at, status));
            assert_eq!(m.acts[&pane].words(at), words, "task {task} at {at}");
        }
        m.update(Action::ActEnded { pane, act: 140, ok: true, at: 150 }.sent_by(Origin::System));
        let kept = |task, at| Action::ActKept { pane, task, at };
        assert_eq!(m.refusal(&kept(2, 200), Origin::Socket), Some(crate::act::SHELLS_ALONE));
        for (task, at, used) in [(1, 3_000, 140), (2, 3_000, 3_000), (2, 3_000 + LINGER_MS, 3_000)] {
            m.update(kept(task, at).sent_by(Origin::System));
            assert_eq!(m.acts[&pane].used, used, "task {task} at {at}");
        }
        let read = Action::AppUsed { task: 2, pane, what: AppUse::Read, refused: None, at: 4_000 };
        m.update(read.sent_by(Origin::System));
        assert_eq!(m.acts[&pane].used, 4_000, "a read too");
    }

    /// Its runner is its session's, though the default changed since; a file named as a runner gives no icon.
    #[test]
    fn its_face_is_the_agent_that_runs() {
        let mut m = Model::default();
        let saved = |name: &str| crate::agents::Saved {
            icon: Some("🦊".into()),
            ..crate::agents::Saved::new(name.into(), Some("codex"), None, "")
        };
        m.saved_agents = vec![saved("claude"), saved("ana")];
        for agent in ["claude", "ana"] {
            let assign = crate::tasks::Assign { agent: Some(agent.into()), ..Default::default() };
            m.update(Action::TaskAdd {
                title: agent.into(),
                priority: 3,
                state: crate::tasks::State::Running,
                tab: None,
                assign,
            });
        }
        use crate::runner::RunnerId;
        assert_eq!(m.act_face(1), (None, Some(RunnerId::Claude)));
        assert_eq!(m.act_face(2), (Some("🦊"), Some(RunnerId::Codex)));
    }

    #[test]
    fn only_the_shell_shows_an_act_and_only_on_a_pane_at_act() {
        let (mut m, pane) = page();
        assert_eq!(m.refusal(&started(pane, 1), Origin::Socket), Some(crate::act::SHELLS_ALONE));
        m.update(started(pane, 1));
        assert!(m.acts.is_empty(), "the user's hand shows none");
        m.update(
            Action::ActStarted {
                pane,
                act: 9,
                task: 1,
                what: AppUse::Read,
                target: None,
                typed: None,
                status: None,
                at: 1,
            }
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
