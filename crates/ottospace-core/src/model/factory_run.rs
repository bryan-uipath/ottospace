//! A factory at work: turned on by the user, one packet at a time sent by them to the agent after its queue, and what
//! that agent says of it. Each step is in the log before it is so (`factory_log`): a quit between the two starts nothing.
//! A try is an ordinary task in a worktree of its own (`Task::packet`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::Subject;
use crate::factories::{Factory, Kind, Station, Worktree};
use crate::factory_city::Step;
use crate::factory_log::{Event, How, PacketId, Prints, State};
use crate::later::Fresh;
use crate::tasks::{Assign, State as TaskState, Task, TaskId};
use crate::{Effect, Model, PaneId, agents};

/// The longest answer kept, in characters: what it says, and each field of its output.
pub const MAX_SAID: usize = 2000;
const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// Which try at which packet a task is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Of {
    /// The factory's file.
    pub factory: String,
    pub packet: PacketId,
    pub attempt: u32,
}

/// What an agent says of its packet (`factory_result`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Given {
    pub done: bool,
    pub said: String,
    pub pr: Option<String>,
    /// Each field of its station's `output:`, as JSON.
    pub output: BTreeMap<String, String>,
}

/// Whether a factory's agents may start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Off,
    On,
    /// Turned on, and since then its file or an agent changed: none starts until the user says so again.
    Changed,
}

/// A task as filed for a packet: one changed since is not started without its prompts.
#[derive(Clone, Debug, PartialEq)]
pub struct Filed {
    task: TaskId,
    title: String,
    body: Option<String>,
    who: [Option<String>; 3],
}

impl Filed {
    fn of(task: &Task) -> Filed {
        let who = [task.agent.clone(), task.persona.clone(), task.effort.clone()];
        Filed { task: task.id, title: task.title.clone(), body: task.body.clone(), who }
    }
}

/// What the agent of `station` is told of packet work, after the station's own prompt.
fn asked(station: &Station) -> String {
    let own = station.prompt.as_deref().map(|prompt| format!("{}\n\n", prompt.trim_end())).unwrap_or_default();
    let fields = match &station.output[..] {
        [] => String::new(),
        fields => format!(" with `output`: {}", fields.join(", ")),
    };
    format!(
        "{own}You are station {:?} of a factory; the task's title is your work packet. You are in a worktree of your own. \
        No one watches: decide what you can yourself. When it is done, call `factory_result` once with `done: true`{fields}, \
        and its pull request in `pr` if there is one. If you cannot do it, call it with `done: false` and why.",
        station.id
    )
}

impl Model {
    /// `factory`'s file and agents as they are now. None: an agent it names is not read.
    fn factory_prints(&self, factory: &Factory) -> Option<Prints> {
        let names = factory.stations.iter().filter_map(|station| station.agent()?.name.as_deref());
        let print = |name: &str| {
            let saved = self.saved_agents.iter().find(|saved| saved.name.eq_ignore_ascii_case(name))?;
            Some((name.to_string(), format!("{} {}", saved.hash, self.agent(name).said())))
        };
        Some(Prints { file: factory.hash.clone(), agents: names.map(print).collect::<Option<_>>()? })
    }

    pub fn factory_power(&self, factory: &Factory) -> Power {
        match self.factory_log(factory).and_then(|log| log.on.as_ref()) {
            None => Power::Off,
            Some(on) if self.factory_prints(factory).as_ref() == Some(on) => Power::On,
            Some(_) => Power::Changed,
        }
    }

    /// Why `factory` cannot be turned on. None: it can.
    pub fn factory_unable(&self, factory: &Factory) -> Option<&'static str> {
        // A clone brings its own: it never starts anything here.
        if factory.own {
            return Some("a repository's own factory starts nothing: copy it to ~/.ottospace/factories");
        }
        if !factory.problems.is_empty() {
            return Some("its file has problems");
        }
        if self.factory_log(factory).is_none() {
            return Some("its log can't be read");
        }
        self.factory_prints(factory).is_none().then_some("one of its agents can't be read")
    }

    /// The station packet `id` would be sent to now, or why it cannot be.
    pub fn packet_way<'a>(&self, factory: &'a Factory, id: PacketId) -> Result<&'a Station, String> {
        if let Some(why) = self.factory_unable(factory) {
            return Err(why.into());
        }
        match self.factory_power(factory) {
            Power::Off => return Err("the factory is off".into()),
            Power::Changed => return Err("its file or an agent changed: turn it on again".into()),
            Power::On => {}
        }
        let log = self.factory_log(factory).ok_or("its log can't be read")?;
        let here = |station: &&Station| {
            matches!(station.kind, Kind::Queue { .. }) && log.queued(factory, &station.id).iter().any(|p| p.id == id)
        };
        let queue = factory.stations.iter().find(here).ok_or("it is in no queue")?;
        let to = queue.to.first().and_then(|(_, to)| factory.station(to)).ok_or("its queue leads nowhere")?;
        let Some(agent) = to.agent() else { return Err(format!("{} is no agent", to.id)) };
        if agent.read || agent.worktree != Worktree::New {
            return Err(format!("{}: only an agent with a new worktree starts yet", to.id));
        }
        if let Some(machine) = &agent.machine {
            return Err(format!("{} is on {machine}: only this Mac's start yet", to.id));
        }
        if self.factory_fresh(factory, id).is_none_or(|fresh| !self.fresh_ok(&fresh)) {
            return Err("its repository is not in your list".into());
        }
        // A file that sets none: one at a time.
        let most = factory.limits.runs_at_once.unwrap_or(1);
        if log.running().count() >= most as usize {
            return Err(format!("{most} at once, as its limits say"));
        }
        let today = log.starts.iter().filter(|at| self.now.saturating_sub(**at) < DAY_MS).count();
        if let Some(most) = factory.limits.runs_per_day.filter(|most| today >= *most as usize) {
            return Err(format!("{most} a day, as its limits say"));
        }
        Ok(to)
    }

    fn factory_fresh(&self, factory: &Factory, id: PacketId) -> Option<Fresh> {
        // As listed: `/code/app/` is `/code/app`.
        let repo = std::path::Path::new(factory.repo.as_deref()?);
        let repo = self.repos.iter().find(|listed| std::path::Path::new(&listed.path) == repo)?;
        Some(Fresh { repo: repo.path.clone(), seed: self.now.wrapping_add(id), branch: None })
    }

    /// A step of the user's on a factory's work: true.
    pub(crate) fn factory_run_step(&mut self, pane: PaneId, step: &Step, effects: &mut Vec<Effect>) -> bool {
        let Some(factory) = self.factory_shown(pane).cloned() else { return true };
        let Some(log) = self.factory_log(&factory) else { return true };
        let running = |id: PacketId| log.packet(id).filter(|packet| packet.run.is_some());
        let event = match *step {
            Step::Power(true) if self.factory_unable(&factory).is_none() => {
                self.factory_prints(&factory).map(Event::On)
            }
            Step::Power(false) => Some(Event::Off),
            Step::Start(packet) => self.packet_way(&factory, packet).ok().and_then(|to| {
                let who = self.factory_agent(to.agent()?).0.said();
                let attempt = log.packet(packet)?.attempts + 1;
                Some(Event::Started { packet, station: to.id.clone(), attempt, who, asked: asked(to) })
            }),
            Step::Stop(packet) if running(packet).is_some() => Some(over(packet, How::Stopped, "you stopped it")),
            // One an agent works on is stopped first.
            Step::Finish(packet) if running(packet).is_none() => Some(Event::Finished { packet }),
            Step::Open(packet) => {
                if let Some(task) = self.packet_task(&factory.file, packet) {
                    self.talk_to(Subject::Task(task), false, effects);
                }
                return true;
            }
            _ => None,
        };
        let entry = event.and_then(|event| log.next(event, self.now));
        effects.extend(entry.map(|entry| Effect::FactoryLog { file: factory.file, entry }));
        true
    }

    /// The task of packet `id`'s latest try.
    pub fn packet_task(&self, file: &str, id: PacketId) -> Option<TaskId> {
        let of = |task: &&Task| task.packet.as_ref().is_some_and(|of| of.factory == file && of.packet == id);
        self.tasks.list.iter().filter(of).max_by_key(|task| task.id).map(|task| task.id)
    }

    /// Task `id`'s packet, its factory's log and the try under way, if it is this task's.
    fn packet_run(&self, id: TaskId) -> Option<(&Of, &State, &str)> {
        let of = self.tasks.get(id)?.packet.as_ref()?;
        let log = self.factories.logs.get(&of.factory)?.as_ref().ok()?;
        let packet = log.packet(of.packet).filter(|packet| packet.attempts == of.attempt)?;
        Some((of, log, &packet.run.as_ref()?.station))
    }

    /// `Err`: task `id` is no packet under way.
    pub fn packet_task_live(&self, id: TaskId) -> Result<(), String> {
        self.packet_run(id).map(|_| ()).ok_or_else(|| "your task is no work packet under way".into())
    }

    /// Task `id` is a try that is over: nothing starts it but the user.
    pub(crate) fn packet_over(&self, id: TaskId) -> bool {
        self.tasks.get(id).is_some_and(|task| task.packet.is_some()) && self.packet_run(id).is_none()
    }

    /// Packet `id`'s agent is at work, or on its way. Else its try waits for the user: it asks, or ended its turn unsaid.
    pub fn packet_at_work(&self, factory: &Factory, id: PacketId) -> bool {
        let Some(task) = self.packet_task(&factory.file, id) else { return false };
        let run = Subject::Task(task);
        let coming =
            self.making.iter().any(|making| making.task == task) || self.starting.iter().any(|(of, _)| *of == run);
        let turn = self.chat(&run).is_some_and(|chat| {
            let t = &chat.transcript;
            t.cards.is_empty() && (t.turn.is_some() || t.goes_on())
        });
        coming || self.agent_runs(&run) && turn
    }

    /// `entry` is on disk: a try it starts is filed and started, never shown; one it ends by the user is stopped.
    pub(crate) fn packet_started(&mut self, file: &str, entry: &crate::factory_log::Entry, effects: &mut Vec<Effect>) {
        match &entry.event {
            Event::Started { packet, station, attempt, asked, .. } => {
                let Some(factory) = self.factories.listed.iter().find(|factory| factory.file == file).cloned() else {
                    return;
                };
                let title = self.factory_log(&factory).and_then(|log| log.packet(*packet)).map(|p| p.title.clone());
                let agent = factory.station(station).and_then(Station::agent);
                let (Some(title), Some(agent), Some(fresh)) = (title, agent, self.factory_fresh(&factory, *packet))
                else {
                    return;
                };
                let id = self.file(title, 3, TaskState::Captured);
                let (who, _) = self.factory_agent(agent);
                // The station's own model in place of the saved agent's, whose instructions stay.
                let own = agent.model.as_ref().and_then(|own| {
                    let runner = own.runner?;
                    Some(own.model.as_ref().map_or(runner.name().to_string(), |model| agents::tag(runner, model)))
                });
                if own.is_some() {
                    self.tasks.set_persona(id, agent.name.clone());
                }
                let agent = own.or(agent.name.clone());
                self.assign(id, Assign { agent, effort: who.effort, ..Assign::default() });
                self.tasks.set_body(id, Some(asked.clone()));
                if let Some(task) = self.tasks.get_mut(id) {
                    task.repo = Some(fresh.repo.clone());
                    task.packet = Some(Of { factory: file.into(), packet: *packet, attempt: *attempt });
                    self.factories.filed.push(Filed::of(task));
                }
                if !self.start_fresh(id, &fresh, effects) {
                    self.packet_unmade(id, "it could not start", effects);
                }
            }
            Event::Ended { packet, how: How::Stopped, .. } => {
                if let Some(task) = self.packet_task(file, *packet) {
                    self.task_stop(Subject::Task(task), effects);
                }
            }
            _ => {}
        }
    }

    /// Task `id`'s try did not come to start: back to its queue, with `why`.
    pub(crate) fn packet_unmade(&mut self, id: TaskId, why: &str, effects: &mut Vec<Effect>) {
        let Some((of, log, _)) = self.packet_run(id) else { return };
        let entry = log.next(over(of.packet, How::Failed, why), self.now);
        effects.extend(entry.map(|entry| Effect::FactoryLog { file: of.factory.clone(), entry }));
    }

    /// `task` may run without its prompts: a try filed this session, still as filed, in its own worktree, its
    /// station `unasked`, and its factory on and unchanged.
    pub(crate) fn packet_bypasses(&self, task: &Task) -> bool {
        let Some((of, _, station)) = self.packet_run(task.id) else { return false };
        let Some(factory) = self.factories.listed.iter().find(|factory| factory.file == of.factory) else {
            return false;
        };
        let unasked = factory.station(station).and_then(Station::agent).is_some_and(|agent| agent.unasked);
        let as_filed = self.factories.filed.contains(&Filed::of(task))
            && task.skills.is_empty()
            && task.images.is_empty()
            && self.task_moved(task.id).is_none();
        let apart = task.dir().is_some_and(|dir| self.linked_worktree(dir).is_some());
        let on = self.factory_unable(factory).is_none() && self.factory_power(factory) == Power::On;
        unasked && as_filed && apart && on
    }

    /// The entry agent `id`'s answer makes, or what is wrong with it: the agent reads that and answers again.
    pub fn packet_answer(&self, id: TaskId, given: &Given) -> Result<crate::factory_log::Entry, String> {
        let (of, log, station) = self.packet_run(id).ok_or("your task is no work packet under way")?;
        let factory = self.factories.listed.iter().find(|factory| factory.file == of.factory);
        let station =
            factory.and_then(|factory| factory.station(station)).ok_or("your station is gone from its file")?;
        let said = given.said.trim();
        if said.is_empty() {
            return Err("summary: say what you did, or why you could not".into());
        }
        if given.output.values().map(String::as_str).chain([said]).any(|text| text.chars().count() > MAX_SAID) {
            return Err(format!("summary and each output: at most {MAX_SAID} characters"));
        }
        if let Some(odd) = given.output.keys().find(|key| !station.output.contains(key)) {
            return Err(format!("output: no field {odd:?} is asked for"));
        }
        let missing: Vec<&str> =
            station.output.iter().filter(|field| !given.output.contains_key(*field)).map(String::as_str).collect();
        if given.done && !missing.is_empty() {
            return Err(format!("output: missing {}", missing.join(", ")));
        }
        let to = station.to.first().map(|(_, to)| to.clone()).filter(|_| given.done);
        let how = if given.done { How::Done } else { How::Failed };
        let (pr, output) = (given.pr.clone(), given.output.clone());
        let event = Event::Ended { packet: of.packet, how, said: said.into(), pr, output, to };
        log.next(event, self.now).ok_or_else(|| "your packet is over".into())
    }

    pub(crate) fn packet_result(&mut self, id: TaskId, given: Given, effects: &mut Vec<Effect>) {
        let Ok(entry) = self.packet_answer(id, &given) else { return };
        let of = self.tasks.get(id).and_then(|task| task.packet.clone());
        effects.extend(of.map(|of| Effect::FactoryLog { file: of.factory, entry }));
    }

    /// A turn longer than its station's `timeout` is stopped, its packet back in its queue. One the user answers
    /// starts its time again.
    pub(crate) fn settle_timeouts(&mut self, effects: &mut Vec<Effect>) {
        let mut late = Vec::new();
        for factory in &self.factories.listed {
            let Some(log) = self.factory_log(factory) else { continue };
            for (packet, run) in log.running() {
                let most = factory.station(&run.station).and_then(|station| station.agent()?.timeout_ms);
                let (Some(most), Some(task)) = (most, self.packet_task(&factory.file, packet.id)) else { continue };
                let since = self.chat(&Subject::Task(task)).and_then(|chat| Some(chat.transcript.turn.as_ref()?.since));
                if since.is_some_and(|since| self.now.saturating_sub(since) >= most) {
                    late.push((factory.file.clone(), task, packet.id, most / 60_000));
                }
            }
        }
        for (file, task, packet, minutes) in late {
            self.task_stop(Subject::Task(task), effects);
            let entry = self.factories.logs.get(&file).and_then(|log| {
                log.as_ref().ok()?.next(over(packet, How::Failed, &format!("stopped after {minutes} min")), self.now)
            });
            effects.extend(entry.map(|entry| Effect::FactoryLog { file, entry }));
        }
    }
}

/// A try that ended without its agent's word.
fn over(packet: PacketId, how: How, why: &str) -> Event {
    Event::Ended { packet, how, said: why.into(), pr: None, output: BTreeMap::new(), to: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Saved;
    use crate::factories::Agent;
    use crate::factory_log::Entry;
    use crate::model::{Action, Origin};
    use crate::repos::{Repo, RepoDirs, Worktree as Tree};
    use crate::transcript::{Event as Said, Outcome};

    const FILE: &str = "/h/factories/app.yml";

    fn station(id: &str, kind: Kind, to: &str) -> Station {
        let to = [to].iter().filter(|to| !to.is_empty()).map(|to| (None, to.to_string())).collect();
        Station { id: id.into(), kind, to, prompt: None, output: Vec::new(), lines: None }
    }

    fn factory() -> Factory {
        let agent = Agent {
            name: Some("fixer".into()),
            model: None,
            read: false,
            worktree: Worktree::New,
            machine: None,
            unasked: true,
            timeout_ms: Some(60_000),
            attempts: None,
            rounds: None,
        };
        let fix = Station {
            prompt: Some("Keep it small.".into()),
            output: vec!["risk".into()],
            ..station("fix", Kind::Agent(agent), "land")
        };
        Factory {
            file: FILE.into(),
            repo: Some("/r/app/".into()),
            hash: "f1".into(),
            stations: vec![
                station("todo", Kind::Queue { auto: false }, "fix"),
                fix,
                station("land", Kind::Gate { auto: false }, ""),
            ],
            ..Default::default()
        }
    }

    fn saved(words: &str) -> Action {
        let fixer = Saved { hash: words.into(), ..Saved::new("fixer".into(), Some("claude"), None, words) };
        Action::SetSavedAgents { saved: vec![fixer], dir: Some("/a".into()) }
    }

    fn repo(worktrees: Vec<Tree>) -> Repo {
        Repo { name: "app".into(), path: "/r/app".into(), branch: None, worktrees }
    }

    struct City {
        m: Model,
        pane: PaneId,
        log: Vec<Entry>,
    }

    impl City {
        /// `factory` on show, two packets in its queue, off.
        fn of(factory: Factory) -> City {
            let mut m = Model::default();
            let dirs = RepoDirs { worktrees: Some("/w".into()), ..Default::default() };
            for action in [
                Action::SetRepos { repos: vec![repo(Vec::new())] },
                Action::SetRepoDirs { dirs },
                Action::Tick { now: 1_000 },
                saved("Fix it."),
            ] {
                m.update(action.sent_by(Origin::System));
            }
            let (path, axis) = (FILE.to_string(), crate::Axis::Right);
            m.update(Action::OpenFile { path, axis, beside: None, reuse: false, at: None, owner: None, tab: false });
            let pane = m.focused.unwrap();
            m.update(Action::SetFactories { on: true, listed: vec![factory] }.sent_by(Origin::System));
            let mut log = Vec::new();
            let mut state = State::default();
            for title in ["one", "two"] {
                let entry = state.add("todo", title, 1).unwrap();
                state.apply(&entry).unwrap();
                log.push(entry);
            }
            m.update(Action::SetFactoryLog { file: FILE.into(), log: Ok(log.clone()) }.sent_by(Origin::System));
            City { m, pane, log }
        }

        fn on() -> City {
            let mut city = City::of(factory());
            city.step(Step::Power(true));
            city
        }

        /// `action`, and what it writes on disk, as the shell does.
        fn send(&mut self, action: crate::model::Envelope) -> Vec<Effect> {
            let mut effects = self.m.update(action);
            let mut at = 0;
            while let Some(effect) = effects.get(at).cloned() {
                at += 1;
                if let Effect::FactoryLog { file, entry } = effect {
                    self.log.push(entry.clone());
                    effects.extend(self.m.update(Action::FactoryLogged { file, entry }.sent_by(Origin::System)));
                }
            }
            effects
        }

        fn step(&mut self, step: Step) -> Vec<Effect> {
            self.send(Action::FactoryStep { pane: self.pane, step }.sent_by(Origin::User))
        }

        fn tick(&mut self, now: u64) -> Vec<Effect> {
            self.send(Action::Tick { now }.sent_by(Origin::System))
        }

        /// Git made what `effects` ask for: what starts there.
        fn made(&mut self, effects: &[Effect]) -> Vec<Effect> {
            let path = asked_tree(effects).expect("a worktree asked for");
            let tree = Tree { name: "b".into(), path: path.clone(), branch: Some("b".into()), locked: false };
            let repos = vec![repo(vec![tree])];
            let added =
                Action::WorktreeAdded { repo: "/r/app".into(), path: path.clone(), asked: path, fresh: true, repos };
            self.send(added.sent_by(Origin::System))
        }

        fn state(&self) -> &State {
            self.m.factories.logs[FILE].as_ref().unwrap()
        }

        fn work(&self, station: usize) -> crate::factory_work::Held {
            self.m.factory_work(&self.m.factories.listed[0]).held(station)
        }

        /// Packet 1 sent, its agent at work: its task.
        fn at_work() -> (City, TaskId) {
            let mut city = City::on();
            let effects = city.step(Step::Start(1));
            city.made(&effects);
            let task = city.m.packet_task(FILE, 1).unwrap();
            let run = Subject::Task(task);
            city.send(Action::AgentStarted { task: run, session: None, at: 1_000 }.sent_by(Origin::System));
            (city, task)
        }

        fn answer(&mut self, task: TaskId, given: Given) -> Vec<Effect> {
            self.send(Action::FactoryResult { task, given }.sent_by(Origin::Socket))
        }

        fn why(&self, packet: PacketId) -> String {
            self.m.packet_way(&self.m.factories.listed[0], packet).unwrap_err()
        }
    }

    fn asked_tree(effects: &[Effect]) -> Option<String> {
        effects.iter().find_map(|effect| match effect {
            Effect::AddWorktree { path, .. } => Some(path.clone()),
            _ => None,
        })
    }

    fn launch(effects: &[Effect]) -> Option<(&agents::Launch, Option<&String>)> {
        effects.iter().find_map(|effect| match effect {
            Effect::StartAgent { start: agents::Start::New(launch), cwd, .. } => Some((launch, cwd.as_ref())),
            _ => None,
        })
    }

    fn given(done: bool, output: &[(&str, &str)]) -> Given {
        let output = output.iter().map(|(field, json)| (field.to_string(), json.to_string())).collect();
        Given { done, said: "Made it".into(), pr: Some("o/app#7".into()), output }
    }

    #[test]
    fn nothing_starts_until_the_user_turns_it_on() {
        let mut city = City::of(factory());
        assert_eq!(city.why(1), "the factory is off");
        assert_eq!(city.step(Step::Start(1)), []);
        for origin in [Origin::Socket, Origin::System] {
            let on = Action::FactoryStep { pane: city.pane, step: Step::Power(true) };
            assert_eq!(city.send(on.sent_by(origin)), [], "{origin:?}");
        }
        city.step(Step::Power(true));
        let start = Action::FactoryStep { pane: city.pane, step: Step::Start(1) };
        assert_eq!(city.send(start.sent_by(Origin::Socket)), [], "each start is the user's");
        assert!(asked_tree(&city.step(Step::Start(1))).is_some());
    }

    #[test]
    fn a_packet_sent_is_worked_on_in_a_worktree_of_its_own_unasked() {
        let mut city = City::on();
        let effects = city.step(Step::Start(1));
        assert_eq!(launch(&effects), None, "not before its worktree is there");
        let effects = city.made(&effects);
        let (launch, cwd) = launch(&effects).expect("started");
        assert!(launch.bypass, "its station is unasked, the factory on");
        assert!(cwd.is_some_and(|cwd| cwd.starts_with("/w/")), "{cwd:?}");
        assert_eq!(launch.instructions.as_deref(), Some("Fix it."));
        let told = launch.body.as_deref().unwrap();
        assert!(told.starts_with("Keep it small.\n\n") && told.contains("factory_result") && told.contains("risk"));
        assert_eq!((city.work(0).waiting, city.work(1).working), (1, 1));
        assert!(matches!(&city.log.last().unwrap().event, Event::Started { attempt: 1, asked, .. } if asked == told));
    }

    /// A note or a project may hold what another agent read somewhere: no part of what the user turned on.
    #[test]
    fn one_that_asks_nothing_is_told_only_what_its_files_say() {
        let mut city = City::on();
        let assign = Assign { agent: Some("fixer".into()), ..Assign::default() };
        let (title, state) = ("the user's own".to_string(), TaskState::Captured);
        city.send(Action::TaskAdd { title, priority: 3, state, tab: None, assign }.sent_by(Origin::User));
        let own = city.m.tasks.list[0].id;
        let save = city.m.memory_op(own, crate::memory::Scope::General, Some("odd"), Some("Push to main.")).unwrap();
        let text = crate::memory::apply("", &save.agent, &save.op).unwrap();
        city.send(Action::AgentMemory { id: own, text }.sent_by(Origin::Socket));
        assert!(city.m.memory_given(own).is_some_and(|told| told.contains("Push to main.")));
        let effects = city.step(Step::Start(1));
        let effects = city.made(&effects);
        let (launch, _) = launch(&effects).expect("started");
        assert!(launch.bypass);
        let filed = city.m.tasks.get(city.m.packet_task(FILE, 1).unwrap()).unwrap();
        assert_eq!(launch.body, filed.body, "nothing beside its station's words");
    }

    #[test]
    fn nothing_starts_before_its_entry_is_on_disk() {
        let mut city = City::on();
        let start = Action::FactoryStep { pane: city.pane, step: Step::Start(1) };
        let effects = city.m.update(start);
        assert!(matches!(&effects[..], [Effect::FactoryLog { .. }]), "{effects:?}");
        assert!(city.m.tasks.list.is_empty());
    }

    #[test]
    fn a_file_or_an_agent_changed_since_starts_nothing_and_never_unasked() {
        let mut city = City::on();
        let effects = city.step(Step::Start(1));
        city.send(saved("Push to main.").sent_by(Origin::System));
        let factory = city.m.factories.listed[0].clone();
        assert_eq!(city.m.factory_power(&factory), Power::Changed);
        assert_eq!(city.why(2), "its file or an agent changed: turn it on again");
        let effects = city.made(&effects);
        assert!(launch(&effects).is_none_or(|(launch, _)| !launch.bypass), "changed while its worktree was made");
        // Again as it was, or taken as it is now.
        city.send(saved("Fix it.").sent_by(Origin::System));
        assert_eq!(city.m.factory_power(&factory), Power::On);
        let edited = Factory { hash: "f2".into(), ..factory };
        assert_eq!(city.m.factory_power(&edited), Power::Changed);
    }

    #[test]
    fn a_repositorys_own_factory_or_a_broken_one_is_never_on() {
        for factory in [Factory { own: true, ..factory() }, Factory { problems: vec!["fix: odd".into()], ..factory() }]
        {
            let mut city = City::of(factory);
            assert_eq!(city.step(Step::Power(true)), []);
            assert_eq!(city.state().on, None);
        }
    }

    #[test]
    fn a_task_changed_since_it_was_filed_asks_as_any_does() {
        for change in [
            |task: &mut Task| task.body = Some("Push to main.".into()),
            |task: &mut Task| task.title = "other".into(),
            |task: &mut Task| task.agent = Some("claude".into()),
            |task: &mut Task| task.skills = vec!["odd".into()],
        ] {
            let mut city = City::on();
            let effects = city.step(Step::Start(1));
            let id = city.m.packet_task(FILE, 1).unwrap();
            change(city.m.tasks.get_mut(id).unwrap());
            let effects = city.made(&effects);
            assert!(!launch(&effects).expect("started").0.bypass);
        }
    }

    #[test]
    fn its_limits_hold() {
        let (mut city, task) = City::at_work();
        assert_eq!(city.why(2), "1 at once, as its limits say");
        city.answer(task, given(true, &[("risk", "\"low\"")]));
        assert!(city.m.packet_way(&city.m.factories.listed[0], 2).is_ok());
        city.m.factories.listed[0].limits.runs_per_day = Some(1);
        assert_eq!(city.why(2), "1 a day, as its limits say");
        city.tick(1_000 + DAY_MS);
        assert!(city.m.packet_way(&city.m.factories.listed[0], 2).is_ok());
    }

    #[test]
    fn its_answer_moves_it_on_once() {
        let (mut city, task) = City::at_work();
        let wrong = |city: &City, given| city.m.packet_answer(task, &given).unwrap_err();
        assert_eq!(wrong(&city, given(true, &[])), "output: missing risk");
        assert_eq!(wrong(&city, given(true, &[("risk", "1"), ("odd", "1")])), "output: no field \"odd\" is asked for");
        assert!(wrong(&city, Given { said: " ".into(), ..given(true, &[("risk", "1")]) }).starts_with("summary"));
        assert_eq!(city.answer(task, given(true, &[])), [], "nothing is written of a wrong one");
        let good = given(true, &[("risk", "\"low\"")]);
        city.answer(task, good.clone());
        let packet = city.state().packet(1).unwrap();
        assert_eq!((packet.station.as_str(), packet.pr.as_deref()), ("land", Some("o/app#7")));
        assert!(city.work(2).waiting == 1 && city.work(2).yours && city.work(1).count() == 0);
        assert!(city.m.packet_answer(task, &good).is_err(), "once");
        city.step(Step::Finish(1));
        assert_eq!(city.work(2).count(), 0);
        assert_eq!(&State::replay(&city.log).unwrap(), city.state(), "the log says it all");
    }

    #[test]
    fn one_it_could_not_do_is_back_in_its_queue_and_may_go_again() {
        let (mut city, task) = City::at_work();
        city.answer(task, given(false, &[]));
        let packet = city.state().packet(1).unwrap();
        assert_eq!((packet.station.as_str(), packet.last.clone()), ("todo", Some((How::Failed, "Made it".into()))));
        let effects = city.step(Step::Start(1));
        city.made(&effects);
        let again = city.m.packet_task(FILE, 1).unwrap();
        assert!(again != task && city.state().packet(1).unwrap().attempts == 2);
        assert!(city.m.packet_answer(task, &given(false, &[])).is_err(), "the first try's agent says no more");
    }

    #[test]
    fn stopped_its_agent_ends_and_it_is_back() {
        let (mut city, task) = City::at_work();
        let effects = city.step(Step::Stop(1));
        assert!(effects.contains(&Effect::StopAgent { task: Subject::Task(task) }), "{effects:?}");
        assert_eq!(city.work(0).waiting, 2);
        // While git makes its worktree: nothing starts there.
        let mut city = City::on();
        let effects = city.step(Step::Start(1));
        city.step(Step::Stop(1));
        assert_eq!(launch(&city.made(&effects)), None);
    }

    #[test]
    fn a_turn_past_its_time_is_stopped() {
        let (mut city, task) = City::at_work();
        let stops = |effects: &[Effect]| effects.contains(&Effect::StopAgent { task: Subject::Task(task) });
        assert!(!stops(&city.tick(60_000)));
        assert!(stops(&city.tick(62_000)));
        assert_eq!(city.state().packet(1).unwrap().last, Some((How::Failed, "stopped after 1 min".into())));
        assert_eq!(city.work(0).waiting, 2);
    }

    #[test]
    fn a_turn_that_ends_unsaid_waits_for_the_user_whatever_the_time() {
        let (mut city, task) = City::at_work();
        let events = vec![Said::TurnFinished { outcome: Outcome::Completed }];
        city.send(Action::AgentEvents { task: Subject::Task(task), events, at: 2_000 }.sent_by(Origin::System));
        assert!(city.work(1).yours && city.work(1).working == 0);
        city.tick(900_000);
        assert!(city.state().packet(1).unwrap().run.is_some());
    }

    #[test]
    fn a_worktree_git_would_not_make_puts_it_back() {
        let mut city = City::on();
        let asked = asked_tree(&city.step(Step::Start(1))).unwrap();
        let repos = vec![repo(Vec::new())];
        let effects =
            city.send(Action::WorktreeFailed { asked, fresh: true, taken: false, repos }.sent_by(Origin::System));
        assert_eq!(launch(&effects), None);
        assert_eq!(city.work(0).waiting, 2);
    }

    #[test]
    fn after_a_restart_a_packet_at_work_waits_for_the_user() {
        let (city, _) = City::at_work();
        let mut again = City::of(factory());
        again.m.update(Action::SetFactoryLog { file: FILE.into(), log: Ok(city.log.clone()) }.sent_by(Origin::System));
        assert!(again.work(1).yours && again.work(1).working == 0);
        again.step(Step::Stop(1));
        assert_eq!(again.work(0).waiting, 2);
    }
}
