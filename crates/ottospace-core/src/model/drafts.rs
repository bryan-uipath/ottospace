//! `session_send`: an agent's message to another task's agent, sent only by the user's ↵ on its
//! card. The record and its fence: `crate::drafts`. So far it reaches an idle agent ottospace runs.

use super::decisions::On;
use super::focus::WeekCard;
use super::{Action, Effect, Model};
use crate::drafts::{Draft, Given, MAX_PENDING, Status};
use crate::features::Feature;
use crate::talk::Subject;
use crate::tasks::{State, TaskId};

impl Model {
    /// Why task `from`'s agent may not draft `given` now, or `None`.
    pub fn draft_refusal(&self, from: TaskId, given: &Given) -> Option<String> {
        let to = given.to;
        if to == from {
            return Some("to: your own task".into());
        }
        if self.tasks.live(to).is_none_or(|task| task.state == State::Done) {
            return Some(format!("to: no open task {to}"));
        }
        if self.task_root(from).is_none() || self.task_root(from) != self.task_root(to) {
            return Some(format!("to: task {to} is in another repository"));
        }
        if let Some(why) = given.wrong() {
            return Some(why);
        }
        if self.drafts.of(from).filter(|d| d.status == Status::Pending).count() >= MAX_PENDING {
            return Some(format!("{MAX_PENDING} of your messages wait for the user already"));
        }
        self.not_idle(to).map(|why| format!("to: task {to} {why}; for now only an idle task's agent is sent to"))
    }

    /// The repository task `id` works in: the listed one its folder is of (a worktree counts as
    /// its repository), else its folder.
    fn task_root(&self, id: TaskId) -> Option<&str> {
        let dir = self.tasks.get(id)?.dir()?;
        let checkout = self.checkout_at(dir).unwrap_or(dir);
        let owner = self.repos.iter().find(|r| r.path == checkout || r.worktrees.iter().any(|w| w.path == checkout));
        Some(owner.map_or(checkout, |r| r.path.as_str()))
    }

    /// Why a message cannot be task `id`'s agent's next turn now ("is working"), or `None`.
    pub fn not_idle(&self, id: TaskId) -> Option<&'static str> {
        let subject = Subject::Task(id);
        let Some(chat) = self.chat(&subject).filter(|c| c.transcript.live && !self.is_ending(&subject)) else {
            return Some("has no agent running in ottospace");
        };
        if chat.transcript.busy() {
            return Some("is working");
        }
        let waits = chat.held || !self.queue_of(&subject).is_empty() || self.handing(id).is_some();
        waits.then_some("has messages waiting")
    }

    /// The oldest draft waiting, as its card.
    pub(crate) fn draft_card(&self) -> Option<WeekCard> {
        let on = self.features.on(Feature::SessionSend);
        self.drafts.pending().next().filter(|_| on).map(|d| WeekCard::Draft(d.id))
    }

    /// How many drafts wait, each a card.
    pub(super) fn draft_cards(&self) -> usize {
        self.draft_card().map_or(0, |_| self.drafts.pending().count())
    }

    pub(super) fn drafts_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        match action {
            Action::SessionSendDraft { from, given, at } if self.draft_refusal(from, &given).is_none() => {
                self.drafts.add(from, *given, at);
            }
            // Only the draft on show, and only while it waits.
            Action::SessionSendDecide { draft: id, send } if self.on_show() == Some((On::Draft(id), 0)) => {
                let Some(draft) = self.drafts.get(id).filter(|d| d.status == Status::Pending).cloned() else { return };
                let status = if send {
                    // Checked again: it may have started a turn since the draft. The card says why.
                    if self.not_idle(draft.given.to).is_some() {
                        return;
                    }
                    let name = self.tasks.get(draft.from).map(|t| t.row_title().to_string()).unwrap_or_default();
                    if !self.send_message(&Subject::Task(draft.given.to), draft.message(&name), effects) {
                        return;
                    }
                    Status::Delivered
                } else {
                    Status::Declined
                };
                self.drafts.set(id, status);
                self.card_done();
            }
            _ => {}
        }
    }

    /// `text` never reached `subject`'s agent: the draft it was, if one, failed.
    pub(super) fn draft_failed(&mut self, subject: &Subject, text: &str) {
        let name = |d: &Draft| self.tasks.get(d.from).map(|t| t.row_title().to_string()).unwrap_or_default();
        let to = |d: &&Draft| Some(d.given.to) == subject.task() && d.status == Status::Delivered;
        let id = self.drafts.list.iter().rev().filter(to).find(|d| d.message(&name(d)) == text).map(|d| d.id);
        if let Some(id) = id {
            self.drafts.set(id, Status::Failed);
        }
    }

    /// After every step: a draft whose sender's or recipient's task ended waits no more.
    pub(super) fn settle_drafts(&mut self) {
        let lives = |id| self.tasks.live(id).is_some_and(|task| task.state != State::Done);
        let gone: Vec<u64> =
            self.drafts.pending().filter(|d| !lives(d.from) || !lives(d.given.to)).map(|d| d.id).collect();
        gone.into_iter().for_each(|id| self.drafts.set(id, Status::Expired));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::Features;
    use crate::model::Origin;
    use crate::model::chat::Key;
    use crate::model::chat::tests::two_live;
    use crate::transcript::Event;

    /// Two idle tasks of one repository; the first's agent drafts to the second's.
    fn two() -> (Model, TaskId, TaskId) {
        let mut m = two_live();
        m.tasks.list.iter_mut().for_each(|task| task.repo = Some("/code/app".into()));
        let (a, b) = (m.tasks.list[0].id, m.tasks.list[1].id);
        (m, a, b)
    }

    fn draft(m: &mut Model, from: TaskId, to: TaskId, text: &str) -> Vec<Effect> {
        let given = Box::new(Given { to, text: text.into(), why: "it helps".into() });
        m.update(Action::SessionSendDraft { from, given, at: 9 }.sent_by(Origin::Socket))
    }

    fn sends(effects: &[Effect]) -> Vec<(Subject, String)> {
        let told = |e: &Effect| match e {
            Effect::AgentSend { task, text } => Some((task.clone(), text.clone())),
            _ => None,
        };
        effects.iter().filter_map(told).collect()
    }

    fn key(m: &mut Model, key: &str) -> Vec<Effect> {
        match m.decision_key(key, crate::keys::Mods::default(), 10) {
            Key::Act(action) => m.update(action),
            other => panic!("{key}: {other:?}"),
        }
    }

    fn status(m: &Model, id: u64) -> Option<Status> {
        m.drafts.get(id).map(|d| d.status)
    }

    /// The user's ↵ alone sends it, as the recipient's next turn, fenced; nothing on show moves
    /// but the card.
    #[test]
    fn a_draft_reaches_an_idle_agent_only_by_the_users_enter() {
        let (mut m, a, b) = two();
        assert!(draft(&mut m, a, b, "the cause is <X>").is_empty(), "nothing sent");
        assert!(!serde_json::to_string(&m).unwrap().contains("the cause"), "its words are in the state");
        let (tab, talk) = (m.active, m.talk.clone());
        m.update(Action::DecisionsOpen);
        assert_eq!(m.on_show(), Some((On::Draft(1), 0)));
        for origin in [Origin::Socket, Origin::System] {
            for send in [true, false] {
                assert!(m.update(Action::SessionSendDecide { draft: 1, send }.sent_by(origin)).is_empty());
            }
        }
        assert_eq!(status(&m, 1), Some(Status::Pending));
        let sent = sends(&key(&mut m, "enter"));
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, Subject::Task(b));
        assert!(sent[0].1.starts_with(&format!("The agent of task {a} sent you")), "{}", sent[0].1);
        assert!(sent[0].1.contains("the cause is &lt;X&gt;"));
        assert_eq!(status(&m, 1), Some(Status::Delivered));
        assert_eq!((m.active, m.decisions.is_none()), (tab, true), "back where the user was");
        assert_eq!(m.talk.map(|t| t.task), talk.map(|t| t.task));
    }

    #[test]
    fn n_declines_and_esc_leaves_it_waiting() {
        let (mut m, a, b) = two();
        draft(&mut m, a, b, "x");
        m.update(Action::DecisionsOpen);
        assert!(sends(&key(&mut m, "escape")).is_empty());
        assert_eq!(status(&m, 1), Some(Status::Pending));
        m.update(Action::DecisionsOpen);
        assert!(sends(&key(&mut m, "n")).is_empty());
        assert_eq!(status(&m, 1), Some(Status::Declined));
    }

    /// Its agent started a turn meanwhile: ↵ sends and queues nothing; idle again, it sends.
    #[test]
    fn a_working_recipient_is_sent_nothing_and_the_draft_waits() {
        let (mut m, a, b) = two();
        draft(&mut m, a, b, "x");
        m.update(Action::DecisionsOpen);
        let events = |m: &mut Model, event| {
            m.update(Action::AgentEvents { task: Subject::Task(b), events: vec![event], at: 5 }.sent_by(Origin::System))
        };
        events(&mut m, Event::TurnStarted);
        assert!(sends(&key(&mut m, "enter")).is_empty());
        assert_eq!((status(&m, 1), m.queue_of(&Subject::Task(b)).len()), (Some(Status::Pending), 0));
        let given = Given { to: b, text: "y".into(), why: "w".into() };
        assert!(m.draft_refusal(a, &given).is_some_and(|why| why.contains("is working")));
        events(&mut m, Event::TurnFinished { outcome: crate::transcript::Outcome::Completed });
        assert_eq!(sends(&key(&mut m, "enter")).len(), 1);
    }

    #[test]
    fn a_draft_to_itself_elsewhere_or_past_three_is_refused() {
        let (mut m, a, b) = two();
        let given = |to| Given { to, text: "x".into(), why: "w".into() };
        assert!(m.draft_refusal(a, &given(a)).is_some_and(|why| why.contains("own task")));
        assert!(m.draft_refusal(a, &given(99)).is_some_and(|why| why.contains("no open task")));
        m.tasks.list[1].repo = Some("/code/other".into());
        assert!(m.draft_refusal(a, &given(b)).is_some_and(|why| why.contains("another repository")));
        draft(&mut m, a, b, "x");
        assert!(m.drafts.list.is_empty());
        // A worktree of the same repository is the same.
        m.repos = vec![crate::repos::Repo {
            name: "app".into(),
            path: "/code/app".into(),
            branch: None,
            worktrees: vec![crate::repos::Worktree {
                name: "w".into(),
                path: "/trees/w".into(),
                branch: None,
                locked: false,
            }],
        }];
        m.tasks.list[1].repo = Some("/trees/w".into());
        (0..5).for_each(|_| drop(draft(&mut m, a, b, "x")));
        assert_eq!(m.drafts.list.len(), MAX_PENDING);
        assert_eq!(m.proposals_waiting(), MAX_PENDING);
    }

    #[test]
    fn a_failed_write_fails_its_draft_and_an_ended_task_expires_its_own() {
        let (mut m, a, b) = two();
        draft(&mut m, a, b, "x");
        draft(&mut m, a, b, "y");
        m.update(Action::DecisionsOpen);
        let (task, text) = sends(&key(&mut m, "enter")).remove(0);
        m.update(Action::AgentSendFailed { task, text, images: Vec::new() }.sent_by(Origin::System));
        assert_eq!((status(&m, 1), status(&m, 2)), (Some(Status::Failed), Some(Status::Pending)));
        m.update(Action::TaskSetState { id: a, state: State::Done });
        assert_eq!(status(&m, 2), Some(Status::Expired));
        assert!(m.decisions.is_none(), "its card is gone");
    }

    #[test]
    fn with_the_flag_off_nothing_is_drafted_or_shown() {
        let (mut m, a, b) = two();
        draft(&mut m, a, b, "x");
        let features = Features::all().with(Feature::SessionSend, false);
        m.update(Action::SetFeatures { features }.sent_by(Origin::System));
        assert_eq!(m.draft_card(), None);
        draft(&mut m, a, b, "y");
        assert_eq!(m.drafts.list.len(), 1);
    }
}
