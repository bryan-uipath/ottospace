//! A task's agent's recording of a terminal of its own workspace, or of a web pane of it at See or
//! more (`pane_record_start`): one a task, at most `MOST_MS`, marked on the pane while it runs. The agent, the user (the mark's ■) or
//! its cap stops it; it stops by itself once the task can no longer reach the pane.

use serde::{Deserialize, Serialize};

use super::{Action, Effect, Kind, Model, PaneId};
use crate::agent_mode::Level;
use crate::tasks::{Caller, TaskId};

/// A recording's cap when the agent names none, and the most it may name.
pub const DEFAULT_MS: u64 = 60_000;
pub const MOST_MS: u64 = 300_000;
/// Why a client's stop of the user's kind, or a stop of another's, is refused.
pub const STOPS: &str =
    "a task's agent starts a recording; it stops its own, the user by the mark, ottospace at the cap";

/// One running: whose, and when its cap stops it (ms since 1970).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Recording {
    pub task: TaskId,
    pub until: u64,
}

/// Why a recording stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stopped {
    /// Its agent's `pane_record_stop`.
    Agent,
    /// The user's ■ on the mark.
    User,
    /// Its time was up.
    Cap,
    /// The pane closed, left the task's workspace, or its task went.
    Gone,
}

/// Why `origin` may not send `action`. The user may: a test's start, the mark's ■. A client starts
/// one and stops it as its agent; the shell stops one at its cap or once it is gone.
pub(super) fn refusal(action: &Action, origin: crate::Origin) -> Option<&'static str> {
    use crate::Origin;
    let refused = match (action, origin) {
        (_, Origin::User) => false,
        (Action::PaneRecordStart { .. }, origin) => origin != Origin::Socket,
        (Action::PaneRecordStop { why, .. }, Origin::Socket) => *why != Stopped::Agent,
        (Action::PaneRecordStop { why, .. }, _) => matches!(why, Stopped::Agent | Stopped::User),
        _ => false,
    };
    refused.then_some(STOPS)
}

impl Model {
    /// Whether `task` may start recording `pane`: a terminal of its own workspace, or a web pane of it
    /// at See or more (`app_look`'s), neither recording.
    pub fn pane_record_check(&self, pane: PaneId, task: TaskId) -> Result<(), String> {
        self.recordable(pane, task)?;
        if let Some((at, _)) = self.recordings.iter().find(|(_, r)| r.task == task) {
            return Err(format!("task {task} records pane {at} already: pane_record_stop it first"));
        }
        if self.recordings.contains_key(&pane) {
            return Err(format!("pane {pane} is being recorded already"));
        }
        Ok(())
    }

    /// `task` may film `pane` now: its own workspace's terminal, or web page at See or more.
    fn recordable(&self, pane: PaneId, task: TaskId) -> Result<(), String> {
        self.pane_access(pane, Caller::Task(task))?;
        match self.pane(pane).map(|p| &p.kind) {
            Some(Kind::Terminal) => Ok(()),
            Some(Kind::Web { .. }) => {
                if self.agent.panes.get(&pane).is_none_or(|grant| grant.level < Level::See) {
                    return Err(format!(
                        "agent mode is off on pane {pane}: ask the user to choose See in its header (the robot, or ⌘⌃V)"
                    ));
                }
                if self.shows_no_web_page(pane) {
                    return Err(format!("pane {pane} {}", super::web::FILES_USERS));
                }
                Ok(())
            }
            _ => Err(format!("pane {pane} is not a terminal or a web pane: only those are recorded for now")),
        }
    }

    pub(super) fn pane_record_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        match action {
            Action::PaneRecordStart { pane, task, ms } => {
                if self.pane_record_check(pane, task).is_err() {
                    return;
                }
                let until = self.now.saturating_add(ms.unwrap_or(DEFAULT_MS).clamp(1, MOST_MS));
                self.recordings.insert(pane, Recording { task, until });
                effects.push(Effect::PaneRecord { pane, task });
            }
            // An agent's stop ends its own task's recording alone.
            Action::PaneRecordStop { pane, why: Stopped::Agent, task } => {
                if task.is_some() && self.recordings.get(&pane).map(|r| r.task) == task {
                    self.record_stop(pane, Stopped::Agent, effects);
                }
            }
            Action::PaneRecordStop { pane, why, .. } => self.record_stop(pane, why, effects),
            _ => {}
        }
    }

    /// Each step: a recording past its cap, or of a pane its task no longer reaches, stops.
    pub(super) fn settle_recordings(&mut self, effects: &mut Vec<Effect>) {
        let now = self.now;
        let ended: Vec<(PaneId, Stopped)> = self
            .recordings
            .iter()
            .filter_map(|(pane, r)| {
                let reaches = self.recordable(*pane, r.task).is_ok();
                match () {
                    _ if !reaches => Some((*pane, Stopped::Gone)),
                    _ if r.until <= now => Some((*pane, Stopped::Cap)),
                    _ => None,
                }
            })
            .collect();
        for (pane, why) in ended {
            self.record_stop(pane, why, effects);
        }
    }

    fn record_stop(&mut self, pane: PaneId, why: Stopped, effects: &mut Vec<Effect>) {
        if let Some(recording) = self.recordings.remove(&pane) {
            effects.push(Effect::PaneRecordEnd { pane, task: recording.task, why });
        }
    }

    /// The soonest a recording's cap comes.
    pub(super) fn record_ends(&self) -> Option<u64> {
        self.recordings.values().map(|r| r.until).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Axis::Right;
    use crate::{Origin, model::Envelope};

    /// A task, a terminal of its workspace, and a terminal of another workspace.
    fn with_task_terminal() -> (Model, TaskId, PaneId, PaneId) {
        let mut m = Model::default();
        m.update(Action::OpenCompose { text: "record the demo".into() });
        m.update(Action::ComposeEnter);
        let task = m.tasks.list[0].id;
        m.update(Action::Split { axis: Right, kind: Kind::Terminal });
        let pane = m.focused.unwrap_or_default();
        m.update(Action::WorkbookNew { uid: "00000000000000ee".into() });
        m.update(Action::Split { axis: Right, kind: Kind::Terminal });
        let other = m.focused.unwrap_or_default();
        assert_eq!(m.pane_access(pane, Caller::Task(task)), Ok(()), "its own terminal");
        (m, task, pane, other)
    }

    fn ended(effects: &[Effect]) -> Vec<(PaneId, Stopped)> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::PaneRecordEnd { pane, why, .. } => Some((*pane, *why)),
                _ => None,
            })
            .collect()
    }

    /// A task records a terminal of its own workspace, one at a time, until its cap; another task's
    /// pane, a second recording, or a non-terminal is refused.
    #[test]
    fn a_task_records_one_terminal_of_its_own_until_its_cap() {
        let (mut m, task, pane, other) = with_task_terminal();
        m.update(Action::Tick { now: 1_000 });
        let start = |ms| Action::PaneRecordStart { pane, task, ms }.sent_by(Origin::Socket);
        let effects = m.update(start(Some(10_000_000)));
        assert!(effects.contains(&Effect::PaneRecord { pane, task }), "{effects:?}");
        assert_eq!(m.recordings[&pane], Recording { task, until: 1_000 + MOST_MS }, "capped at the most");
        assert!(m.pane_record_check(pane, task).unwrap_err().contains("already"));
        assert!(m.pane_record_check(other, task).unwrap_err().contains("not in task"));
        assert!(m.due(1_000 + MOST_MS) && !m.due(1_000));
        let effects = m.update(Action::Tick { now: 1_000 + MOST_MS });
        assert_eq!(ended(&effects), [(pane, Stopped::Cap)]);
        assert!(m.recordings.is_empty());
    }

    /// A client starts one and stops its own task's as its agent, never another's or as the user; the shell at its cap.
    #[test]
    fn who_starts_and_stops_a_recording() {
        let (mut m, task, pane, _) = with_task_terminal();
        let start = Action::PaneRecordStart { pane, task, ms: None };
        assert!(m.refusal(&start, Origin::System).is_some());
        m.update(start.clone().sent_by(Origin::Socket));
        let stop = |why| Action::PaneRecordStop { pane, why, task: None };
        assert!(m.refusal(&stop(Stopped::User), Origin::Socket).is_some(), "a client is not the user");
        assert!(m.refusal(&stop(Stopped::Cap), Origin::Socket).is_some());
        assert!(m.refusal(&stop(Stopped::Agent), Origin::System).is_some());
        assert_eq!(m.refusal(&stop(Stopped::Cap), Origin::System), None);
        // Another task's agent stops nothing; its own does.
        let agent =
            |task| Action::PaneRecordStop { pane, why: Stopped::Agent, task: Some(task) }.sent_by(Origin::Socket);
        assert!(ended(&m.update(agent(task + 1))).is_empty(), "another task's stop");
        assert!(ended(&m.update(stop(Stopped::Agent).sent_by(Origin::Socket))).is_empty(), "no task named");
        assert_eq!(ended(&m.update(agent(task))), [(pane, Stopped::Agent)]);
        m.update(start.sent_by(Origin::Socket));
        let effects = m.update(Envelope { action: stop(Stopped::User), origin: Origin::User });
        assert_eq!(ended(&effects), [(pane, Stopped::User)]);
    }

    /// Closing the pane stops its recording.
    /// A web pane of its own workspace records at See or more; at Off it is refused, and lowered to
    /// Off while it records, it stops.
    #[test]
    fn a_web_pane_records_at_see_and_stops_at_off() {
        use crate::agent_mode::Level;
        let mut m = Model::default();
        m.update(Action::OpenCompose { text: "record the page".into() });
        m.update(Action::ComposeEnter);
        let task = m.tasks.list[0].id;
        m.update(Action::LinkOpen { url: "https://example.com/a".into(), pane: None, browser: false });
        let pane = m.panes.iter().find(|p| matches!(p.kind, Kind::Web { .. })).map(|p| p.id).unwrap_or_default();
        assert_eq!(m.pane_access(pane, Caller::Task(task)), Ok(()), "its own page");
        m.update(Action::AgentLevel { pane: Some(pane), level: Level::Off });
        assert!(m.pane_record_check(pane, task).unwrap_err().contains("agent mode is off"));
        m.update(Action::AgentLevel { pane: Some(pane), level: Level::See });
        assert_eq!(m.pane_record_check(pane, task), Ok(()));
        m.update(Action::PaneRecordStart { pane, task, ms: None }.sent_by(Origin::Socket));
        assert!(m.recordings.contains_key(&pane), "started");
        let effects = m.update(Action::AgentLevel { pane: Some(pane), level: Level::Off });
        assert_eq!(ended(&effects), [(pane, Stopped::Gone)]);
    }

    #[test]
    fn a_closed_pane_stops_its_recording() {
        let (mut m, task, pane, _) = with_task_terminal();
        m.update(Action::PaneRecordStart { pane, task, ms: None }.sent_by(Origin::Socket));
        let effects = m.update(Action::Close { pane: Some(pane) }.sent_by(Origin::Socket));
        assert_eq!(ended(&effects), [(pane, Stopped::Gone)]);
    }
}
