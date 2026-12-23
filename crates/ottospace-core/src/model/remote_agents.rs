//! Agent presence for remote devices (`GET agents`; `docs/ai/remote-devices/plan.md`, "Dev
//! transport"): each live agent session the app knows, what it does now, as the code city's icons
//! say it. Pure: the shell serves it.

use serde::Serialize;

use super::Model;
use super::city::Who;
use crate::activity::{Level, Pulse, Station};
use crate::sessions::{Found, WaitsFor};
use crate::talk::Subject;
use crate::tasks::{State, TaskId};
use crate::transcript::{Mood, Transcript};

/// One agent session: a task's, or one no task has (`task` null).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AgentRow {
    pub task: Option<TaskId>,
    /// The runner's id for the session, once known.
    pub session: Option<String>,
    /// `claude`, `codex`.
    pub runner: Option<String>,
    pub model: Option<String>,
    pub state: Presence,
    /// Why it waits, while it does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waits_for: Option<WaitsFor>,
    /// Where its running call goes: `shell`, `files`, `network`, ...
    pub station: Option<Station>,
    /// The file its running call is at: the last two parts of its path (`src/main.rs`), as the
    /// city names a building. The model holds no more of it.
    pub file: Option<String>,
    /// Between calls: `thinking`, `talking`, `sent`.
    pub mood: Option<Mood>,
    pub subagents: Subagents,
    /// The share of its context window used, two places.
    pub context: Option<f64>,
    pub context_level: Option<Level>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Presence {
    Working,
    /// Until its own wake: nothing runs, and it needs nobody.
    Sleeping,
    Waiting,
    Ended,
}

/// The sub-agents it runs now, and each one's station as known (a session read from its file
/// knows only those at a file).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Subagents {
    pub count: usize,
    pub stations: Vec<Option<Station>>,
}

fn context(used: Option<(f32, Level)>) -> (Option<f64>, Option<Level>) {
    // 0.82, not 0.8199999928.
    let share = used.map(|(share, _)| (f64::from(share) * 100.).round() / 100.);
    (share, used.map(|(_, level)| level))
}

impl Model {
    /// The agents the app knows: each task's conversation that runs, or ran and its task is
    /// open (`ended`); then the sessions read from their files that run (a task's whose agent
    /// runs in a terminal, then those no task has, as listed). Hidden sessions are left out.
    pub fn remote_agents(&self) -> Vec<AgentRow> {
        let mut rows: Vec<AgentRow> = Vec::new();
        for chat in &self.chats {
            let Some(task) = chat.subject.task() else { continue };
            let open = self.tasks.get(task).is_some_and(|t| t.state != State::Done && t.member_of.is_none());
            let t = &chat.transcript;
            if open && (t.live || t.session.is_some()) && !t.watched {
                rows.push(self.chat_row(task, t, chat.form().is_some()));
            }
        }
        let chatted = |task: TaskId| self.chat(&Subject::Task(task)).is_some_and(|chat| chat.transcript.live);
        let live = (self.found.iter())
            .filter(|s| (Self::found_runs(s) || s.works()) && !self.is_hidden(&s.runner, &s.id))
            .map(|s| (self.tasks.adopter(&s.runner, &s.id), s))
            .filter(|(task, _)| task.is_none_or(|task| task.member_of.is_none()))
            .map(|(task, s)| (task.map(|task| task.id), s))
            .filter(|(task, _)| !task.is_some_and(chatted));
        let sessions: Vec<AgentRow> = live.map(|(task, s)| self.session_row(task, s)).collect();
        // One row a session: a conversation that ended gives way to its session running in a terminal.
        let runs = |row: &AgentRow| sessions.iter().any(|s| s.session == row.session && s.runner == row.runner);
        rows.retain(|row| row.state != Presence::Ended || !runs(row));
        rows.extend(sessions);
        rows.sort_by_key(|row| (row.task.is_none(), row.task));
        rows
    }

    /// A task's conversation: `asking` its question card's form waits (else a card is a permission).
    fn chat_row(&self, task: TaskId, t: &Transcript, asking: bool) -> AgentRow {
        let (state, waits_for) = match t.pulse() {
            Pulse::Running => (Presence::Working, None),
            Pulse::NeedsYou => {
                (Presence::Waiting, Some(if asking { WaitsFor::Question } else { WaitsFor::Permission }))
            }
            Pulse::Idle if t.sleeps_long().is_some() => (Presence::Sleeping, None),
            // It goes on by itself: a background task it started runs, or it wakes in a few minutes.
            Pulse::Idle if t.goes_on() => (Presence::Working, None),
            Pulse::Idle => (Presence::Waiting, Some(WaitsFor::Turn)),
            // A turn that failed: its process runs on, the next turn the user's.
            Pulse::Error if t.live => (Presence::Waiting, Some(WaitsFor::Turn)),
            Pulse::Ended | Pulse::Error => (Presence::Ended, None),
        };
        let subs = t.sub_agents(self.now);
        // Its sub-agents' calls are their own: with any, it goes by its own alone, as the city's icon.
        let (station, file) = if subs.is_empty() {
            (t.calling_station(), t.file_at())
        } else {
            let own = t.own_call();
            (own.map(|(station, ..)| station), own.filter(|(s, ..)| *s == Station::Files).map(|(_, label, _)| label))
        };
        let (context, context_level) = context(t.context_used());
        AgentRow {
            task: Some(task),
            session: t.session.clone(),
            runner: self.runner_of(&Subject::Task(task)).map(|runner| runner.name().to_string()),
            model: t.model.clone(),
            state,
            waits_for,
            station,
            // Only while a call at it runs: the city holds a file a while after.
            file: file.filter(|_| station == Some(Station::Files)).map(str::to_string),
            mood: t.mood(self.now),
            subagents: Subagents { count: subs.len(), stations: subs.iter().map(|sub| sub.station).collect() },
            context,
            context_level,
        }
    }

    /// A session read from its file (as the city draws one: its file followed while a city
    /// shows it, else its last reading).
    fn session_row(&self, task: Option<TaskId>, s: &Found) -> AgentRow {
        let who = Who::Session { runner: &s.runner, id: &s.id, title: None };
        let agent = self.session_agent(s, who, None, &s.repo);
        let (state, waits_for) = match self.needs_now(&s.runner, &s.id).0 {
            Some(why) => (Presence::Waiting, Some(why)),
            None if s.works() => (Presence::Working, None),
            None => (Presence::Waiting, Some(WaitsFor::Turn)),
        };
        let (context, context_level) = context(agent.context);
        // Its last reading's call, not one that runs, once it is quiet.
        let (station, file) = if s.works() { (agent.station, agent.at) } else { (None, None) };
        AgentRow {
            task,
            session: Some(s.id.clone()),
            runner: Some(s.runner.clone()),
            model: s.model.clone(),
            state,
            waits_for,
            station,
            // Only while a call at it runs, as a task's: a followed session holds a file a while after.
            file: file.filter(|_| station == Some(Station::Files)).map(str::to_string),
            mood: agent.mood,
            subagents: Subagents {
                count: agent.subagents,
                stations: agent.subs.iter().map(|sub| sub.station).collect(),
            },
            context,
            context_level,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::Features;
    use crate::model::{Action, Origin};
    use crate::transcript::{Event, Text};

    /// Task 1 started in `/code/app`, its native agent live.
    fn task_in_app() -> Model {
        crate::city_replay::Replay::new("/code/app", Features::all()).into_model()
    }

    fn events(m: &mut Model, events: Vec<Event>) {
        m.update(Action::AgentEvents { task: Subject::Task(1), events, at: 5 }.sent_by(Origin::System));
    }

    fn call(id: &str, station: Station, label: &str) -> Event {
        let (id, tool, label) = (id.into(), "Read".into(), label.into());
        Event::ToolStart { id, parent: None, tool, station, label, detail: Text::default(), diff: None, gist: None }
    }

    fn found(id: &str, active: bool, station: &str, label: &str) -> Found {
        Found {
            runner: "claude".into(),
            id: id.into(),
            cwd: "/code/app".into(),
            repo: "/code/app".into(),
            started: Some(1),
            len: None,
            last_activity: Some(2),
            active,
            station: Some(station.into()),
            label: Some(label.into()),
            title: Some("made-up title".into()),
            model: Some("opus-4.7".into()),
            held: true,
            subagents: 0,
            sub_files: Vec::new(),
        }
    }

    #[test]
    fn a_tasks_agent_says_its_call_its_file_and_its_context() {
        let mut m = task_in_app();
        m.update(Action::Tick { now: 10_000 }.sent_by(Origin::System));
        let usage = Event::Usage { context: Some(164), window: Some(200), cost_micro_usd: None, output: None };
        events(&mut m, vec![Event::TurnStarted, usage, call("r", Station::Files, "src/main.rs")]);
        let rows = m.remote_agents();
        assert_eq!(rows.len(), 1, "{rows:?}");
        let row = &rows[0];
        assert_eq!((row.task, row.state, row.waits_for), (Some(1), Presence::Working, None));
        assert_eq!((row.station, row.file.as_deref(), row.mood), (Some(Station::Files), Some("src/main.rs"), None));
        assert_eq!((row.context, row.context_level), (Some(0.82), Some(Level::Amber)));
        let json = serde_json::to_value(row).unwrap();
        assert_eq!(
            (&json["state"], &json["station"], &json["context"]),
            (&"working".into(), &"files".into(), &0.82.into())
        );
        assert!(json.get("waits_for").is_none(), "{json}");
        // Its call ends: thinking, at no file.
        events(&mut m, vec![Event::ToolEnd { id: "r".into(), failed: false, output: None }]);
        let row = &m.remote_agents()[0];
        assert_eq!((row.station, row.file.as_deref(), row.mood), (None, None, Some(Mood::Thinking)));
        // Its turn ends: its turn is the user's.
        events(&mut m, vec![Event::TurnFinished { outcome: crate::transcript::Outcome::Completed }]);
        let row = &m.remote_agents()[0];
        assert_eq!((row.state, row.waits_for, row.mood), (Presence::Waiting, Some(WaitsFor::Turn), None));
    }

    #[test]
    fn sub_agents_are_counted_each_with_its_station() {
        let mut m = task_in_app();
        let agent = Event::ToolStart {
            id: "a".into(),
            parent: None,
            tool: "Agent".into(),
            station: Station::Agents,
            label: "explore".into(),
            detail: Text::default(),
            diff: None,
            gist: None,
        };
        let inner = Event::ToolStart {
            id: "b".into(),
            parent: Some("a".into()),
            tool: "Bash".into(),
            station: Station::Shell,
            label: "cargo test".into(),
            detail: Text::default(),
            diff: None,
            gist: None,
        };
        events(&mut m, vec![Event::TurnStarted, agent, inner]);
        let row = &m.remote_agents()[0];
        assert_eq!(row.subagents.count, m.chat(&Subject::Task(1)).unwrap().transcript.subagents());
        assert_eq!(row.subagents.stations.len(), row.subagents.count);
    }

    #[test]
    fn a_session_no_task_has_is_a_row_while_it_runs() {
        let mut m = task_in_app();
        m.update(Action::SetSessions { found: vec![found("s1", true, "shell", "cargo test")], day: 0 });
        let rows = m.remote_agents();
        let free: Vec<&AgentRow> = rows.iter().filter(|row| row.task.is_none()).collect();
        assert_eq!(free.len(), 1, "{rows:?}");
        let row = free[0];
        assert_eq!(
            (row.session.as_deref(), row.runner.as_deref(), row.model.as_deref()),
            (Some("s1"), Some("claude"), Some("opus-4.7"))
        );
        assert_eq!((row.state, row.station), (Presence::Working, Some(Station::Shell)));
        assert_eq!(rows.last(), Some(row), "after the tasks'");
        // Idle, held: its turn is the user's. Not held, not at work: gone.
        m.update(Action::SetSessions { found: vec![found("s1", false, "shell", "cargo test")], day: 0 });
        let row = m.remote_agents().into_iter().find(|row| row.task.is_none()).unwrap();
        assert_eq!((row.state, row.waits_for, row.station), (Presence::Waiting, Some(WaitsFor::Turn), None));
        let gone = Found { held: false, ..found("s1", false, "shell", "cargo test") };
        m.update(Action::SetSessions { found: vec![gone], day: 0 });
        assert!(m.remote_agents().iter().all(|row| row.task.is_some()));
    }

    #[test]
    fn the_agents_topic_moves_with_a_row_not_with_time() {
        let mut m = task_in_app();
        events(&mut m, vec![Event::TurnStarted, call("r", Station::Shell, "cargo test")]);
        let topic = |m: &Model| m.remote_digest().into_iter().find(|(topic, _)| topic == "agents").map(|(_, v)| v);
        let before = topic(&m);
        m.update(Action::Tick { now: 60_000 }.sent_by(Origin::System));
        assert_eq!(topic(&m), before, "a minute passed, nothing else");
        events(&mut m, vec![Event::ToolEnd { id: "r".into(), failed: false, output: None }]);
        assert_ne!(topic(&m), before);
    }

    #[test]
    fn a_failed_turn_waits_and_an_ended_conversation_gives_way_to_its_session_in_a_terminal() {
        let mut m = task_in_app();
        let failed = crate::transcript::Outcome::Failed { kind: "made-up".into() };
        events(&mut m, vec![Event::TurnStarted, Event::TurnFinished { outcome: failed }]);
        let row = &m.remote_agents()[0];
        assert_eq!((row.state, row.waits_for), (Presence::Waiting, Some(WaitsFor::Turn)));
        // Its process ended, its session known; the same session then runs in a terminal: one row.
        let t = &mut m.chats[0].transcript;
        (t.live, t.session) = (false, Some("s1".into()));
        assert_eq!(m.remote_agents()[0].state, Presence::Ended);
        m.update(Action::SetSessions { found: vec![found("s1", true, "shell", "src/a.rs")], day: 0 });
        let rows: Vec<AgentRow> =
            m.remote_agents().into_iter().filter(|row| row.session.as_deref() == Some("s1")).collect();
        assert_eq!(rows.len(), 1, "{rows:?}");
        // At the shell: no file, whatever its label.
        assert_eq!((rows[0].state, rows[0].station, &rows[0].file), (Presence::Working, Some(Station::Shell), &None));
    }
}
