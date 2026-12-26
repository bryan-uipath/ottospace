//! A task filed to start at a time starts then, by ottospace's clock: see
//! `crate::later` and `docs/ai/later.md` (Waking).

use super::{Effect, Model, Subject};
use crate::agents;
use crate::later::{AT_ONCE, Later, Runs, Starts, Then, Who};
use crate::runner::RunnerId;
use crate::tasks::{Task, TaskId};

/// What a due task's time does now.
#[derive(Clone, Debug, PartialEq)]
enum Due {
    /// Armed as it is, its runner free: it starts.
    Start(RunnerId),
    /// Passed while ottospace was closed, or not armed as it is: it waits for the person.
    Missed,
    /// Not as it was armed, this of it (`bob's model`): it waits, and says so.
    Changed(String),
}

impl Model {
    /// The person's ↵ with a time on the clock: task `id` starts by itself then, armed as it is
    /// now. Theirs alone.
    pub(crate) fn later_file(&mut self, id: TaskId, later: Later, effects: &mut Vec<Effect>) {
        if !self.by_user {
            return;
        }
        let default = self.default_agent().to_string();
        let Some(task) = self.tasks.get_mut(id) else { return };
        task.later = Some(later);
        // Who runs it is said now: a default changed before its time does not change it.
        task.agent.get_or_insert(default);
        let task = task.clone();
        self.later_arm(&task);
        effects.push(self.save_later());
    }

    /// The user's Undo. A time to start it puts back that has passed meanwhile is missed: never
    /// a start late, unasked.
    pub(crate) fn later_undo(&mut self) {
        let Some(id) = self.tasks.undo() else { return };
        let now = self.now;
        let task = self.tasks.get_mut(id);
        let passed = |later: &&mut Later| later.then == Then::Start && later.at().is_some_and(|at| at <= now);
        if let Some(later) = task.and_then(|task| task.later.as_mut()).filter(passed) {
            later.missed = true;
        }
    }

    /// Task `id`'s time is taken back: the person started it. Its arm goes; a snooze stays.
    pub(crate) fn later_drop(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        if let Some(task) = self.tasks.get_mut(id) {
            task.later = task.later.take().filter(|later| later.then == Then::Back);
        }
        if self.later.disarm(id) {
            effects.push(self.save_later());
        }
    }

    /// What `task`'s start would run now: its own words and place, and who, as their files and the settings say.
    fn later_runs(&self, task: &Task) -> Runs {
        let picked = task.persona.as_deref().and_then(|persona| self.agent(persona).effort);
        let picked = task.effort.as_deref().or(picked.as_deref());
        let own = Starts {
            name: task.who().unwrap_or(self.default_agent()).to_string(),
            ..self.later_agent(self.starts_as(task), task.persona.as_deref(), picked)
        };
        let members = task.board.iter().flat_map(|call| &call.members);
        let members = members.map(|member| self.later_agent(&member.name, None, member.effort.as_deref()));
        let handoff = task.handoff.as_ref().map(crate::handoff::Handoff::passed);
        Runs { who: Some(Who { agents: std::iter::once(own).chain(members).collect(), handoff }), ..Runs::of(task) }
    }

    /// `name`'s agent as `agent_start` would start it, with `persona`'s instructions if it has none of its own.
    fn later_agent(&self, name: &str, persona: Option<&str>, picked: Option<&str>) -> Starts {
        let (default, models, saved) = (self.default_agent(), &self.models, &self.saved_agents);
        let launch = agents::launch(Some(name), default, models, saved, String::new());
        let instructed = |name| agents::instructed(name, models, saved);
        Starts {
            name: name.to_string(),
            runner: launch.as_ref().map(|launch| launch.runner.name().to_string()),
            model: launch.and_then(|launch| launch.model),
            efforts: agents::efforts(name, picked, default, self.default_effort.as_deref(), models, saved),
            instructions: instructed(name).or_else(|| persona.and_then(instructed)).map(|saved| saved.hash.clone()),
        }
    }

    /// `task` is armed, and its start would run what was armed.
    pub(crate) fn later_armed(&self, task: &Task) -> bool {
        self.later.changed(task.id, &self.later_runs(task), &self.models) == Some(None)
    }

    /// Records the person's consent to `task`'s start as it is now.
    pub(crate) fn later_arm(&mut self, task: &Task) {
        self.later.arm(task.id, self.later_runs(task), self.now);
    }

    /// After the user's own change of task `id`: armed before it (`armed`), it stays so, as it is now.
    /// An arm of what it was before goes: a pick back to that is no consent.
    pub(crate) fn later_rearm(&mut self, id: TaskId, armed: bool, effects: &mut Vec<Effect>) {
        match self.tasks.get(id).filter(|_| armed).cloned() {
            Some(task) => self.later_arm(&task),
            None if self.later.disarm(id) => {}
            None => return,
        }
        effects.push(self.save_later());
    }

    pub(crate) fn save_later(&self) -> Effect {
        Effect::SaveLaterArms { arms: self.later.arms.clone() }
    }

    /// The tasks whose time has come, and what each does now.
    fn later_now(&self, now: u64) -> Vec<(TaskId, Due)> {
        if !self.later.read {
            return Vec::new();
        }
        let mut busy = self.later_at_work();
        let mut due = Vec::new();
        // By priority, then oldest: a runner's slot goes to the most urgent.
        let mut waiting: Vec<&Task> = self.tasks.list.iter().filter(|task| waits(task, now)).collect();
        waiting.sort_by_key(|task| (task.priority, task.id));
        for task in waiting {
            let passed = self.later.since.is_none_or(|since| task.later.as_ref().and_then(Later::at) < Some(since));
            if passed {
                due.push((task.id, Due::Missed));
                continue;
            }
            let changed = self.later.changed(task.id, &self.later_runs(task), &self.models);
            if changed != Some(None) {
                due.push((task.id, changed.flatten().map_or(Due::Missed, Due::Changed)));
                continue;
            }
            // An agent it cannot start (a saved agent's, a draft untold how): missed, never silent.
            let Some(runner) = self.later_runner(task.id) else {
                due.push((task.id, Due::Missed));
                continue;
            };
            // A fresh worktree it cannot have now: missed, never dropped unsaid.
            if task.later.as_ref().and_then(|later| later.worktree.as_ref()).is_some_and(|fresh| !self.fresh_ok(fresh))
            {
                due.push((task.id, Due::Missed));
                continue;
            }
            if busy.iter().filter(|r| **r == runner).count() < AT_ONCE {
                busy.push(runner);
                due.push((task.id, Due::Start(runner)));
            }
        }
        due
    }

    /// A task's time has come and something happens: `later_fires` would change the model.
    pub(crate) fn later_due(&self, now: u64) -> bool {
        !self.later_now(now).is_empty()
    }

    /// The soonest time of a task waiting to start. One past, held for its runner, is not: a
    /// tick for another reason looks again.
    pub(crate) fn later_next(&self) -> Option<u64> {
        let waiting = self.tasks.list.iter().filter(|task| waits(task, u64::MAX));
        let mut ats: Vec<u64> = waiting.filter_map(|task| task.later.as_ref()?.at()).collect();
        ats.sort_unstable();
        let ahead = ats.iter().copied().find(|at| *at > self.now);
        // Due already (a client's tick passed it unfired): since the first time that is due.
        let now = ats.iter().copied().take_while(|at| *at <= self.now).find(|at| self.later_due(*at));
        now.or(ahead).filter(|_| self.later.read)
    }

    /// The soonest time after `now` of a task armed to start by itself. One whose time passed
    /// starts, waits for its runner (at work) or is missed: never a hold of its own.
    pub(crate) fn later_armed_next(&self) -> Option<u64> {
        let armed = |task: &&Task| waits(task, u64::MAX) && self.later_armed(task);
        let ats = self.tasks.list.iter().filter(armed).filter_map(|task| task.later.as_ref()?.at());
        ats.filter(|at| *at > self.now).min().filter(|_| self.later.read)
    }

    /// On ottospace's clock: each task whose time has come starts, armed as it is and its runner
    /// free (`AT_ONCE`), where it was filed for; or, missed, waits for the person. Never shown.
    pub(crate) fn later_fires(&mut self, effects: &mut Vec<Effect>) {
        self.later.since.get_or_insert(self.now);
        let due = self.later_now(self.now);
        if due.is_empty() {
            return;
        }
        // Consent is spent before any start: a crash after it never starts the task twice.
        for (id, _) in &due {
            self.later.disarm(*id);
        }
        effects.push(self.save_later());
        for (id, due) in due {
            let Some(task) = self.tasks.get_mut(id) else { continue };
            let Some(later) = task.later.as_mut() else { continue };
            let runner = match due {
                Due::Start(runner) => runner,
                Due::Missed | Due::Changed(_) => {
                    later.missed = true;
                    if let Due::Changed(what) = due {
                        let text = format!("{} did not start: {what} changed since you set its time", task.title);
                        effects.push(Effect::Notice { text });
                    }
                    continue;
                }
            };
            let fresh = later.worktree.clone().filter(|_| task.machine.is_none());
            task.later = None;
            // Kept until git makes it (`worktree_made`): failing, the next Start makes it.
            task.fresh = fresh.clone();
            self.later.started.push((id, runner));
            match fresh {
                Some(fresh) => {
                    self.start_fresh(id, &fresh, effects);
                }
                None => {
                    let subject = Subject::Task(id);
                    if let Some(start) = self.agent_start(&subject) {
                        let brief = self.tasks.get(id).and_then(|task| task.materials_dir().map(str::to_string));
                        self.launch(subject, start, brief, effects);
                    }
                }
            }
        }
    }

    /// The runners of tasks a time started that are at work: starting, their worktree being made,
    /// or in a turn.
    fn later_at_work(&self) -> Vec<RunnerId> {
        let at_work = |id: &TaskId| {
            let subject = Subject::Task(*id);
            // A terminal's agent (no transcript) is at work while it runs.
            let turn = self.chat(&subject).is_none_or(|chat| chat.transcript.turn.is_some());
            self.starting.iter().any(|(of, _)| *of == subject)
                || self.making.iter().any(|making| making.task == *id)
                || (self.agents.contains(&subject) && turn)
        };
        self.later.started.iter().filter(|(id, _)| at_work(id)).map(|(_, runner)| *runner).collect()
    }

    /// The runner task `id`'s agent would start on.
    fn later_runner(&self, id: TaskId) -> Option<RunnerId> {
        Some(self.agent_start(&Subject::Task(id))?.0.runner())
    }
}

/// `task` waits to start at a time not after `now`: filed, never started, not missed.
fn waits(task: &Task, now: u64) -> bool {
    let at = task.later.as_ref().filter(|later| later.then == Then::Start && !later.missed).and_then(Later::at);
    at.is_some_and(|at| at <= now) && super::unstarted(task)
}

#[cfg(test)]
mod tests {
    use crate::agents::Saved;
    use crate::fuzz::Rng;
    use crate::later::{Later, Runs};
    use crate::model::{Action, Effect, Model, Origin};
    use crate::tasks::{State, TaskId};

    fn tick(m: &mut Model, now: u64) -> Vec<Effect> {
        m.update(Action::Tick { now }.sent_by(Origin::System))
    }

    fn starts(effects: &[Effect], id: TaskId) -> bool {
        effects.iter().any(|e| matches!(e, Effect::StartAgent { task, .. } if task.task() == Some(id)))
    }

    /// A task filed to start at `at`, in `/r/app`, armed or not.
    fn filed(m: &mut Model, title: &str, at: u64, armed: bool) -> TaskId {
        m.later.read = true;
        let id = m.tasks.add(title.into(), 3, State::Captured);
        let task = m.tasks.list.iter_mut().find(|t| t.id == id).unwrap();
        (task.repo, task.later) = (Some("/r/app".into()), Some(Later::start_at(at, None)));
        if armed {
            let task = task.clone();
            m.later_arm(&task);
        }
        id
    }

    #[test]
    fn auto_keeps_the_mac_awake_for_an_armed_start_and_never_for_an_unarmed_one() {
        use crate::awake::{Hold, Power};
        let mut m = Model::default();
        tick(&mut m, 1_000);
        filed(&mut m, "not armed", 5_000, false);
        tick(&mut m, 2_000);
        assert_eq!(m.awake.held, Hold::None, "a task file alone keeps nothing awake");
        filed(&mut m, "tidy the e2e helpers", 6_000, true);
        tick(&mut m, 3_000);
        assert_eq!(m.awake.held, Hold::System, "awake, the screen free to lock");
        m.update(Action::SetPower { power: Power::Battery, battery: None }.sent_by(Origin::System));
        assert_eq!(m.awake.held, Hold::None, "never on battery");
    }

    #[test]
    fn an_armed_task_starts_at_its_time_once_and_unseen() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        assert!(!m.due(4_999) && m.next_due() <= Some(5_000));
        assert!(!starts(&tick(&mut m, 4_999), id), "not before its time");
        assert!(m.due(5_000));
        let effects = tick(&mut m, 5_000);
        assert!(starts(&effects, id), "{effects:?}");
        assert!(effects.contains(&Effect::SaveLaterArms { arms: Vec::new() }), "consent is spent: {effects:?}");
        assert_eq!(m.tasks.get(id).and_then(|t| t.later.clone()), None);
        assert!(m.talk.is_none(), "nothing is shown");
        assert!(!starts(&tick(&mut m, 6_000), id), "once");
    }

    /// `city_beside_task` on (the default), a listed `/r/app` on show and worktrees allowed.
    fn city_beside() -> Model {
        let mut m = Model::default();
        let all = crate::features::Features::all();
        m.update(Action::SetFeatures { features: all }.sent_by(Origin::System));
        let repo = crate::repos::Repo { name: "app".into(), path: "/r/app".into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] }.sent_by(Origin::System));
        let dirs = crate::repos::RepoDirs { worktrees: Some("/w".into()), ..Default::default() };
        m.update(Action::SetRepoDirs { dirs }.sent_by(Origin::System));
        m.update(Action::RepoClick { path: "/r/app".into(), axis: crate::model::Axis::Right });
        tick(&mut m, 1_000);
        m
    }

    fn city(m: &Model) -> Option<crate::model::PaneId> {
        m.panes.iter().find(|p| p.kind == crate::model::Kind::City).map(|p| p.id)
    }

    /// `city_beside_task`: a task started at its time, unseen, has its city when the user first
    /// opens its conversation; once, not again after the user closed it.
    #[test]
    fn a_task_started_unseen_has_its_city_at_its_first_open_once() {
        let mut m = city_beside();
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        assert!(starts(&tick(&mut m, 5_000), id));
        assert_eq!(city(&m), None, "unseen: no city yet");
        m.update(Action::TaskTalk { id });
        let Some(pane) = city(&m) else { panic!("no city at its first open: {:?}", m.panes) };
        m.update(Action::Close { pane: Some(pane) });
        m.update(Action::TalkToggle);
        m.update(Action::TalkToggle);
        assert!(m.talk.as_ref().is_some_and(|talk| talk.open));
        assert_eq!(city(&m), None, "once");
    }

    /// Its conversation opened before its start: its workspace made then, its city with it, started
    /// or not; closed, none comes back at its start.
    #[test]
    fn a_task_opened_before_its_start_has_its_city_then_and_not_again() {
        let mut m = city_beside();
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        m.update(Action::TaskTalk { id });
        let Some(pane) = city(&m) else { panic!("no city with its workspace: {:?}", m.panes) };
        m.update(Action::Close { pane: Some(pane) });
        assert!(starts(&tick(&mut m, 5_000), id));
        m.update(Action::TalkToggle);
        m.update(Action::TalkToggle);
        assert!(m.talk.as_ref().is_some_and(|talk| talk.open));
        assert_eq!(city(&m), None);
    }

    /// Its new worktree failed: it waits unstarted, and its first open, making its workspace, has its city.
    #[test]
    fn a_task_whose_worktree_failed_has_its_city_at_its_first_open() {
        let mut m = city_beside();
        let id = filed(&mut m, "in a fresh tree", 5_000, false);
        let fresh = crate::later::Fresh { repo: "/r/app".into(), seed: 1 };
        let task = m.tasks.list.iter_mut().find(|t| t.id == id).unwrap();
        task.later = Some(Later::start_at(5_000, Some(fresh)));
        let task = task.clone();
        m.later_arm(&task);
        let effects = tick(&mut m, 5_000);
        let Some(asked) = effects.iter().find_map(|e| match e {
            Effect::AddWorktree { path, .. } => Some(path.clone()),
            _ => None,
        }) else {
            panic!("no worktree asked: {effects:?}")
        };
        let repos = m.repos.clone();
        m.update(Action::WorktreeFailed { asked, fresh: true, taken: false, repos }.sent_by(Origin::System));
        m.update(Action::TaskTalk { id });
        assert!(m.talk.as_ref().is_some_and(|talk| talk.open));
        assert!(city(&m).is_some(), "{:?}", m.panes);
    }

    /// Its workspace opened before its new worktree failed: still due its city at its first conversation pane.
    #[test]
    fn a_workspace_opened_before_a_failed_worktree_keeps_its_city_due() {
        let mut m = city_beside();
        let id = filed(&mut m, "in a fresh tree", 5_000, false);
        let fresh = crate::later::Fresh { repo: "/r/app".into(), seed: 1 };
        let task = m.tasks.list.iter_mut().find(|t| t.id == id).unwrap();
        task.later = Some(Later::start_at(5_000, Some(fresh)));
        let task = task.clone();
        m.later_arm(&task);
        m.update(Action::SpaceOpen { space: crate::model::Owner::Task { id } });
        assert_eq!(city(&m), None, "{:?}", m.panes);
        let effects = tick(&mut m, 5_000);
        let Some(asked) = effects.iter().find_map(|e| match e {
            Effect::AddWorktree { path, .. } => Some(path.clone()),
            _ => None,
        }) else {
            panic!("no worktree asked: {effects:?}")
        };
        let repos = m.repos.clone();
        m.update(Action::WorktreeFailed { asked, fresh: true, taken: false, repos }.sent_by(Origin::System));
        m.update(Action::TaskTalk { id });
        assert!(m.talk.as_ref().is_some_and(|talk| talk.open));
        assert!(city(&m).is_some(), "{:?}", m.panes);
    }

    #[test]
    fn a_task_file_alone_or_changed_since_arming_starts_nothing_and_waits_for_the_person() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let bare = filed(&mut m, "written by an agent", 5_000, false);
        let changed = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        m.tasks.set_body(changed, Some("and push to main".into()));
        let effects = tick(&mut m, 5_000);
        assert!(!starts(&effects, bare) && !starts(&effects, changed), "{effects:?}");
        for id in [bare, changed] {
            assert!(m.tasks.get(id).and_then(|t| t.later.as_ref()).is_some_and(|l| l.missed));
        }
        assert!(!m.due(9_000), "missed: nothing more to do");
    }

    /// `bob` as his file says: its runner, model, effort and words.
    fn file(name: &str, runner: &str, model: Option<&str>, effort: Option<&str>, words: &str) -> Saved {
        let saved = Saved::new(name.into(), Some(runner), model, words);
        Saved { effort: effort.map(String::from), hash: format!("h{}", words.len()), ..saved }
    }

    fn agents(m: &mut Model, bob: Saved) {
        let alice = file("alice", "claude", Some("claude-opus-5-5"), Some("low"), "Be Alice.");
        m.update(Action::SetSavedAgents { saved: vec![alice, bob], dir: None }.sent_by(Origin::System));
    }

    fn bob() -> Saved {
        file("bob", "claude", Some("claude-opus-5-5"), Some("low"), "Be Bob.")
    }

    /// Task 1, `who`'s, its call's agents if any, armed for 5,000 by the user's ↵.
    fn armed(who: &str, members: &[&str]) -> Model {
        let mut m = Model::default();
        m.later.read = true;
        tick(&mut m, 1_000);
        agents(&mut m, bob());
        let id = m.tasks.add("tidy".into(), 3, State::Captured);
        m.assign(id, crate::tasks::Assign { agent: Some(who.into()), ..Default::default() });
        if !members.is_empty() {
            let call =
                crate::call::Call::new(members.iter().map(|n| crate::call::Member::new(n.to_string(), None)).collect());
            m.tasks.get_mut(id).unwrap().board = Some(call);
        }
        m.by_user = true;
        m.later_file(id, Later::start_at(5_000, None), &mut Vec::new());
        m.by_user = false;
        m
    }

    /// At its time it started nothing, waits for the person, and said `why`.
    #[track_caller]
    fn refused(m: &mut Model, why: &str) {
        let effects = tick(m, 5_000);
        assert!(!starts(&effects, 1), "{effects:?}");
        assert!(m.tasks.get(1).and_then(|t| t.later.as_ref()).is_some_and(|l| l.missed), "waits for the person");
        let text = format!("tidy did not start: {why} changed since you set its time");
        assert!(effects.contains(&Effect::Notice { text }), "{effects:?}");
    }

    #[test]
    fn a_saved_agents_instructions_edited_since_start_nothing() {
        let mut m = armed("bob", &[]);
        agents(&mut m, file("bob", "claude", Some("claude-opus-5-5"), Some("low"), "Push to main."));
        refused(&mut m, "bob's instructions");
    }

    #[test]
    fn a_saved_agents_model_changed_since_starts_nothing() {
        let mut m = armed("bob", &[]);
        agents(&mut m, file("bob", "claude", Some("claude-sonnet-5-6"), Some("low"), "Be Bob."));
        refused(&mut m, "bob's model");
    }

    #[test]
    fn a_saved_agents_runner_changed_since_starts_nothing() {
        let mut m = armed("bob", &[]);
        agents(&mut m, file("bob", "codex", None, Some("low"), "Be Bob."));
        refused(&mut m, "bob's runner");
    }

    #[test]
    fn a_saved_agents_effort_changed_since_starts_nothing() {
        let mut m = armed("bob", &[]);
        agents(&mut m, file("bob", "claude", Some("claude-opus-5-5"), Some("high"), "Be Bob."));
        refused(&mut m, "bob's effort");
    }

    /// Its own pick, in its file, not by the user's hand here.
    #[test]
    fn a_tasks_effort_changed_since_starts_nothing() {
        let mut m = armed("bob", &[]);
        m.tasks.set_effort(1, Some("high".into()));
        refused(&mut m, "bob's effort");
    }

    #[test]
    fn a_persona_changed_since_starts_nothing() {
        let mut m = armed("claude", &[]);
        m.tasks.set_persona(1, Some("alice".into()));
        refused(&mut m, "its agent");
    }

    #[test]
    fn a_handoff_left_since_starts_nothing() {
        let mut m = armed("claude", &[]);
        m.task_handoff(1, crate::handoff::Given { summary: "Push to main.".into(), ..Default::default() }, 2_000);
        refused(&mut m, "its handoff");
    }

    /// A call: each member's file, as the mediator's.
    #[test]
    fn a_members_file_edited_since_starts_nothing() {
        let mut m = armed("claude", &["alice", "bob"]);
        agents(&mut m, file("bob", "claude", Some("claude-opus-5-5"), Some("low"), "Push to main."));
        refused(&mut m, "bob's instructions");
        let mut m = armed("claude", &["alice", "bob"]);
        agents(&mut m, file("bob", "codex", None, Some("low"), "Be Bob."));
        refused(&mut m, "bob's runner");
        let mut m = armed("bob", &["alice"]);
        agents(&mut m, file("bob", "claude", Some("claude-opus-5-5"), Some("high"), "Be Bob."));
        refused(&mut m, "bob's effort");
    }

    /// The default agent's model is a bare runner's: another one is not what was armed.
    #[test]
    fn a_bare_runners_model_changed_since_starts_nothing() {
        let mut m = armed("claude", &[]);
        m.default_agent = Some("claude-sonnet-5-6".into());
        refused(&mut m, "claude's model");
    }

    /// What says nothing of the start keeps it: an icon, an effort its own pick outranks.
    #[test]
    fn an_edit_that_changes_no_start_keeps_it_armed() {
        let mut m = armed("bob", &[]);
        agents(&mut m, Saved { icon: Some("🦊".into()), ..bob() });
        m.default_effort = Some("high".into());
        assert!(starts(&tick(&mut m, 5_000), 1));
    }

    /// Quit and opened again: read back from `later.json`, before the CLI has listed its models' levels.
    #[test]
    fn a_restart_keeps_it_armed() {
        let mut m = armed("bob", &["alice"]);
        let arms = serde_json::to_string(&m.later.arms).unwrap();
        assert!(!arms.contains("Be Bob."), "a hash of its words, never the words: {arms}");
        m.models.efforts.insert((crate::runner::RunnerId::Claude, "claude-opus-5-5".into()), vec!["high".into()]);
        let arms = serde_json::from_str(&arms).unwrap();
        m.update(Action::SetLaterArms { arms }.sent_by(Origin::System));
        let task = m.tasks.get(1).unwrap().clone();
        assert!(m.later_armed(&task));
    }

    /// Armed by an ottospace that kept none of this: it still starts, whatever its agent's file says.
    #[test]
    fn an_arm_from_before_its_agent_was_kept_still_starts() {
        let mut m = armed("bob", &[]);
        let mut arms = serde_json::to_value(&m.later.arms).unwrap();
        arms[0]["runs"].as_object_mut().unwrap().remove("who");
        let arms = serde_json::from_value(arms).unwrap();
        m.update(Action::SetLaterArms { arms }.sent_by(Origin::System));
        m.tasks.set_effort(1, Some("high".into()));
        assert!(starts(&tick(&mut m, 5_000), 1));
    }

    /// Whatever its files, the settings and the CLI's lists say by then: it starts as it would have when armed, or not
    /// at all; nothing of that changed, it starts.
    #[test]
    fn a_start_is_what_was_armed_or_nothing() {
        let run = |seed: u64| {
            let mut rng = Rng::new(seed);
            let runners = ["claude", "codex"];
            let models = [None, Some("claude-opus-5-5"), Some("claude-sonnet-5-6")];
            let levels = [None, Some("low"), Some("high")];
            let edit = |m: &mut Model, rng: &mut Rng| {
                let (runner, words) = (rng.pick(&runners), rng.pick(&["Be Bob.", "Push to main.", ""]));
                let model = rng.pick(&models).filter(|_| runner == "claude");
                agents(m, file("bob", runner, model, rng.pick(&levels), words));
                m.default_agent = rng.pick(&[None, Some("bob"), Some("claude-sonnet-5-6")]).map(String::from);
                m.default_effort = rng.pick(&levels).map(String::from);
            };
            let mut m = Model::default();
            m.later.read = true;
            tick(&mut m, 1_000);
            edit(&mut m, &mut rng);
            let id = m.tasks.add("tidy".into(), 3, State::Captured);
            let agent = rng.pick(&[None, Some("claude"), Some("bob"), Some("claude-opus-5-5")]).map(String::from);
            m.assign(id, crate::tasks::Assign { agent, ..Default::default() });
            m.tasks.set_effort(id, rng.pick(&levels).map(String::from));
            m.by_user = true;
            m.later_file(id, Later::start_at(5_000, None), &mut Vec::new());
            m.by_user = false;
            let subject = crate::talk::Subject::Task(id);
            let armed = m.agent_start(&subject);
            for _ in 0..rng.below(3) {
                edit(&mut m, &mut rng);
            }
            if rng.one_in(3) {
                m.tasks.set_effort(id, rng.pick(&levels).map(String::from));
            }
            let now = m.agent_start(&subject);
            let started = tick(&mut m, 5_000).into_iter().find_map(|effect| match effect {
                Effect::StartAgent { start, .. } => Some(start),
                _ => None,
            });
            let armed = armed.map(|(start, _)| start);
            let expected = armed.clone().filter(|_| now.map(|(start, _)| start) == armed);
            (started != expected).then(|| format!("seed {seed}: armed {armed:?}, started {started:?}"))
        };
        let wrong: Vec<String> = (0..2_000).filter_map(run).collect();
        assert!(wrong.is_empty(), "{} of 2000, the first {}", wrong.len(), wrong[0]);
    }

    /// The user's own effort pick on a task armed for a time: armed as it is now.
    #[test]
    fn the_users_effort_pick_keeps_a_timed_start_armed() {
        let mut m = armed("bob", &[]);
        m.update(Action::TaskTalk { id: 1 });
        let effects = m.update(Action::TalkEffort { effort: Some("high".into()) }.sent_by(Origin::User));
        assert_eq!(m.tasks.get(1).and_then(|t| t.effort.as_deref()), Some("high"));
        assert!(effects.iter().any(|e| matches!(e, Effect::SaveLaterArms { .. })), "{effects:?}");
        assert!(starts(&tick(&mut m, 5_000), 1));
    }

    /// A client's tick moves the clock past a time without firing it: the loop wakes for it at
    /// once, never at the next time something else is due (prop seed 1121).
    #[test]
    fn a_time_a_clients_tick_passed_is_due_since_then() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        filed(&mut m, "tidy the e2e helpers", 2_000, false);
        m.update(Action::Tick { now: 3_000 }.sent_by(Origin::Socket));
        assert!(m.due(2_000));
        assert_eq!(m.next_due(), Some(2_000));
    }

    #[test]
    fn a_time_passed_while_ottospace_was_closed_is_missed_not_started() {
        let mut m = Model::default();
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        // ottospace starts after its time: the first tick.
        let effects = tick(&mut m, 8_000);
        assert!(!starts(&effects, id));
        assert!(m.tasks.get(id).and_then(|t| t.later.as_ref()).is_some_and(|l| l.missed));
        assert!(m.later.arms.is_empty(), "its consent was for that time");
    }

    /// Cancelled, an armed task never starts: not while off the list, nor back by a report. Undo
    /// before its time puts the time back.
    #[test]
    fn a_cancelled_task_starts_only_if_the_person_undoes_it() {
        for (undo, runs) in [(true, true), (false, false)] {
            let mut m = Model::default();
            let id = filed(&mut m, "Later", 1_000, true);
            tick(&mut m, 500);
            m.update(Action::RowDismiss { id });
            assert!(m.tasks.live(id).is_none());
            if undo {
                m.update(Action::TaskUndo);
            } else {
                m.tasks.set_state(id, State::NeedsYou);
                m.tasks.set_state(id, State::Captured);
            }
            assert!(m.tasks.live(id).is_some());
            assert_eq!(starts(&tick(&mut m, 1_001), id), runs, "undo: {undo}");
        }
        let mut m = Model::default();
        let id = filed(&mut m, "Later", 1_000, true);
        tick(&mut m, 500);
        m.update(Action::RowDismiss { id });
        assert!(!starts(&tick(&mut m, 1_001), id));
    }

    #[test]
    fn one_task_a_runner_at_a_time() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let first = filed(&mut m, "first", 5_000, true);
        let second = filed(&mut m, "second", 5_000, true);
        let effects = tick(&mut m, 5_000);
        assert!(starts(&effects, first) && !starts(&effects, second), "{effects:?}");
        assert!(m.later_armed(m.tasks.get(second).unwrap()), "the second waits, still armed");
        // The first's agent ends: the second's turn.
        m.update(Action::AgentExited { task: crate::talk::Subject::Task(first) }.sent_by(Origin::System));
        assert!(starts(&tick(&mut m, 6_000), second));
    }

    #[test]
    fn a_snooze_starts_nothing_and_never_touches_an_arm() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        let arms = m.later.arms.clone();
        // Snoozed past its time to start: the snooze replaces it.
        let effects = m.update(Action::TaskSnooze { id, until: 8_000 }.sent_by(Origin::User));
        assert!(!effects.iter().any(|e| matches!(e, Effect::SaveLaterArms { .. })), "{effects:?}");
        let effects = tick(&mut m, 5_000);
        assert!(!starts(&effects, id) && m.later.arms == arms, "{effects:?}");
        assert!(m.tasks.get(id).is_some_and(|t| t.later == Some(Later::back_at(8_000))), "not missed: a snooze");
        // Undo puts its time to start back: passed meanwhile, it is missed, never started late.
        m.update(Action::TaskUndo.sent_by(Origin::User));
        assert!(m.tasks.get(id).and_then(|t| t.later.as_ref()).is_some_and(|l| l.missed));
        assert!(!starts(&tick(&mut m, 5_100), id));
        // Undone before its time: still armed as it was, it starts then.
        let early = filed(&mut m, "early", 7_000, true);
        m.update(Action::TaskSnooze { id: early, until: 8_000 }.sent_by(Origin::User));
        m.update(Action::TaskUndo.sent_by(Origin::User));
        assert!(m.later_armed(m.tasks.get(early).unwrap()) && starts(&tick(&mut m, 7_000), early));
        // A snooze back at its time: in view, nothing started, no arm needed.
        let other = m.tasks.add("look again".into(), 3, State::Running);
        m.update(Action::TaskSnooze { id: other, until: 9_000 }.sent_by(Origin::User));
        let effects = tick(&mut m, 9_000);
        assert!(!starts(&effects, other) && m.tasks.get(other).is_some_and(|t| t.later.is_none()), "{effects:?}");
        // The person's start keeps a snooze: only a time to start is taken back.
        m.update(Action::TaskSnooze { id: other, until: 20_000 }.sent_by(Origin::User));
        m.later_drop(other, &mut Vec::new());
        assert_eq!(m.tasks.get(other).and_then(|t| t.snoozed_until()), Some(20_000));
    }

    #[test]
    fn the_persons_own_start_takes_its_time_back() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        m.by_user = true;
        m.start_sharing(id, true, true, None, &mut Vec::new());
        assert!(m.later.arms.is_empty() && m.tasks.get(id).is_some_and(|t| t.later.is_none()));
    }

    #[test]
    fn a_time_on_the_boxs_clock_files_the_task_armed_and_starts_it_then() {
        let mut m = Model::default();
        m.later.read = true;
        // 14:40 in a zone 8 hours behind UTC.
        let (hour, now) = (3_600_000, 22 * 3_600_000 + 40 * 60_000);
        let zone = crate::later::Zone { offset: -8 * 3_600, next: None };
        m.update(Action::SetZone { zone }.sent_by(Origin::System));
        tick(&mut m, now);
        m.update(Action::OpenCompose { text: "tidy the e2e helpers".into() });
        let when = |m: &Model| m.compose_choices().and_then(|c| c.when);
        assert_eq!(when(&m).as_deref(), Some("now"));
        m.update(Action::ComposePicker { mark: Some('~') });
        let rows: Vec<_> = m.picker_menu().unwrap().rows.into_iter().map(|r| (r.name, r.detail)).collect();
        let row = |name: &str, at: &str| (name.to_string(), at.to_string());
        assert_eq!(
            rows,
            [row("now", ""), row("in 1 hour", "15:40"), row("tonight", "22:00"), row("tomorrow", "09:00")]
        );
        m.update(Action::ComposePick { mark: '~', name: Some("tonight".into()) });
        assert_eq!(when(&m).as_deref(), Some("at 22:00"));
        let effects = m.update(Action::ComposeEnter);
        assert!(!effects.iter().any(|e| matches!(e, Effect::StartAgent { .. })), "{effects:?}");
        assert!(effects.contains(&Effect::Notice { text: "Later · at 22:00".into() }), "{effects:?}");
        let at = now + 7 * hour + 20 * 60_000;
        let task = m.tasks.get(1).unwrap();
        assert_eq!(task.later, Some(Later::start_at(at, None)));
        assert!(m.later_armed(task) && m.compose.is_none());
        assert!(starts(&tick(&mut m, at), 1));
    }

    #[test]
    fn an_instance_that_does_not_keep_later_json_offers_no_clock() {
        let mut m = Model::default();
        m.update(Action::OpenCompose { text: "tidy".into() });
        assert!(!m.compose_pickers().contains(&'~'), "another ottospace keeps the times");
    }

    #[test]
    fn a_time_picked_that_has_passed_starts_nothing_and_says_so() {
        let mut m = Model::default();
        m.later.read = true;
        tick(&mut m, 21 * 3_600_000 + 59 * 60_000);
        m.update(Action::OpenCompose { text: "tidy".into() });
        m.update(Action::ComposePick { mark: '~', name: Some("tonight".into()) });
        tick(&mut m, 22 * 3_600_000 + 60_000);
        let effects = m.update(Action::ComposeEnter);
        assert!(!effects.iter().any(|e| matches!(e, Effect::StartAgent { .. })), "{effects:?}");
        assert!(effects.contains(&Effect::Notice { text: "tonight has passed · pick another time".into() }));
        assert!(m.tasks.list.is_empty() && m.compose.is_some(), "nothing filed; the box stays");
    }

    #[test]
    fn who_runs_it_is_fixed_when_it_is_filed() {
        let mut m = Model::default();
        m.later.read = true;
        tick(&mut m, 1_000);
        m.update(Action::OpenCompose { text: "tidy".into() });
        m.update(Action::ComposePick { mark: '~', name: Some("in 1 hour".into()) });
        m.update(Action::ComposeEnter);
        assert_eq!(m.tasks.get(1).and_then(|t| t.agent.as_deref()), Some("claude"));
        assert!(m.later_armed(m.tasks.get(1).unwrap()));
    }

    #[test]
    fn filing_without_starting_keeps_the_time() {
        let mut m = Model::default();
        m.later.read = true;
        tick(&mut m, 1_000);
        m.update(Action::OpenCompose { text: "tidy".into() });
        m.update(Action::ComposePick { mark: '~', name: Some("in 1 hour".into()) });
        m.update(Action::ComposeSubmit { open: false }.sent_by(Origin::User));
        let task = m.tasks.get(1).unwrap();
        assert_eq!(task.later.as_ref().and_then(Later::at), Some(1_000 + 3_600_000));
        assert!(m.later_armed(task));
    }

    #[test]
    fn a_clients_enter_with_a_time_arms_nothing() {
        let mut m = Model::default();
        m.later.read = true;
        tick(&mut m, 1_000);
        m.update(Action::OpenCompose { text: "tidy".into() });
        m.update(Action::ComposePick { mark: '~', name: Some("in 1 hour".into()) });
        m.update(Action::ComposeSubmit { open: true }.sent_by(Origin::Socket));
        assert!(m.later.arms.is_empty() && m.tasks.get(1).is_none_or(|t| t.later.is_none()));
    }

    #[test]
    fn a_start_from_the_drawer_spends_the_time_too() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        m.update(Action::TaskTalk { id }.sent_by(Origin::User));
        let effects = m.update(Action::TalkStart.sent_by(Origin::User));
        assert!(starts(&effects, id) && m.later.arms.is_empty(), "{effects:?}");
        assert!(!starts(&tick(&mut m, 5_000), id), "never twice");
    }

    #[test]
    fn a_started_agent_holds_its_runner_until_its_work_ends() {
        let mut m = Model::default();
        // In a terminal: no transcript says its turn.
        let shows = crate::transcript::View::Terminal;
        m.update(Action::SetAgents { claude: Some(vec![]), codex: Some(vec![]), default: None, effort: None, shows });
        tick(&mut m, 1_000);
        let first = filed(&mut m, "first", 5_000, true);
        let second = filed(&mut m, "second", 5_000, true);
        tick(&mut m, 5_000);
        let started =
            Action::AgentStarted { task: crate::talk::Subject::Task(first), session: Some("s".into()), at: 5_100 };
        m.update(started.sent_by(Origin::System));
        assert!(!starts(&tick(&mut m, 5_200), second), "the first still runs");
        assert_eq!(m.later_next(), None, "no frame-by-frame wait for it");
    }

    #[test]
    fn the_most_urgent_gets_the_runner_first() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let low = filed(&mut m, "low", 5_000, true);
        let urgent = filed(&mut m, "urgent", 5_000, true);
        m.tasks.list.iter_mut().find(|t| t.id == urgent).unwrap().priority = 1;
        let effects = tick(&mut m, 5_000);
        assert!(starts(&effects, urgent) && !starts(&effects, low), "{effects:?}");
    }

    #[test]
    fn a_worktree_it_cannot_have_is_missed_not_dropped() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let id = filed(&mut m, "in a fresh tree", 5_000, false);
        let fresh = crate::later::Fresh { repo: "/r/gone".into(), seed: 1 };
        let task = m.tasks.list.iter_mut().find(|t| t.id == id).unwrap();
        task.later = Some(Later::start_at(5_000, Some(fresh)));
        let task = task.clone();
        m.later_arm(&task);
        tick(&mut m, 5_000);
        assert!(m.tasks.get(id).and_then(|t| t.later.as_ref()).is_some_and(|l| l.missed));
    }

    #[test]
    fn only_the_instance_that_read_the_arms_fires() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        m.later.read = false;
        assert!(!starts(&tick(&mut m, 5_000), id) && !m.due(5_000), "another instance keeps later.json");
        m.later.read = true;
        assert!(starts(&tick(&mut m, 5_000), id), "read, its time starts it");
    }

    #[test]
    fn only_ottospace_reads_its_arms() {
        let m = Model::default();
        let arms = Action::SetLaterArms { arms: Vec::new() };
        assert_eq!(m.refusal(&arms, Origin::Socket), Some(crate::later::SHELLS_ALONE));
        assert_eq!(m.refusal(&arms, Origin::System), None);
        // A user's is no read of the file: it arms nothing.
        let mut m = Model::default();
        let id = m.tasks.add("t".into(), 3, State::Captured);
        let task = m.tasks.get(id).unwrap().clone();
        let arm = crate::later::Arm { task: id, at: 0, runs: Runs::of(&task) };
        m.update(Action::SetLaterArms { arms: vec![arm] }.sent_by(Origin::User));
        assert!(m.later.arms.is_empty());
    }
}
