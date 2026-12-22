//! `session_send`: an agent's message to another task's agent, sent only by the user's ↵ on its
//! card. The record and its fence: `crate::drafts`. So far it reaches an idle agent ottospace runs.

use super::decisions::On;
use super::focus::WeekCard;
use super::{Action, Effect, Model};
use crate::drafts::{Draft, Given, MAX_PENDING, Status};
use crate::features::Feature;
use crate::talk::Subject;
use crate::tasks::TaskId;

impl Model {
    /// Why task `from`'s agent may not draft `given` now, or `None`. `dirs`: the two tasks' folders,
    /// if the shell found them to be of one repository.
    pub fn draft_refusal(&self, from: TaskId, given: &Given, dirs: Option<&[String; 2]>) -> Option<String> {
        let to = given.to;
        if to == from {
            return Some("to: your own task".into());
        }
        if !self.undone(to) {
            return Some(format!("to: no open task {to}"));
        }
        if dirs.is_none_or(|dirs| self.draft_dirs(from, to).as_ref() != Some(dirs)) {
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

    /// The folders of a draft's two tasks, for the shell to say whether one repository holds both.
    pub fn draft_dirs(&self, from: TaskId, to: TaskId) -> Option<[String; 2]> {
        let dir = |id| self.tasks.get(id)?.dir().cloned();
        Some([dir(from)?, dir(to)?])
    }

    fn undone(&self, id: TaskId) -> bool {
        self.tasks.get(id).is_some_and(crate::tasks::Task::undone)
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
        // Its agent is being replaced: the one that runs reads nothing more.
        if self.handover_holds(&subject) {
            return Some("is handed to another agent");
        }
        let waits = chat.held || !self.queue_of(&subject).is_empty() || self.handing(id).is_some();
        waits.then_some("has messages waiting")
    }

    /// The draft to show, as its card: the one on show while it waits, else the oldest that can be
    /// sent now. One whose recipient works waits out of the way: its card would only be in it.
    pub(crate) fn draft_card(&self) -> Option<WeekCard> {
        self.drafts_ready().first().map(|id| WeekCard::Draft(*id))
    }

    /// How many drafts have a card, each its own.
    pub(super) fn draft_cards(&self) -> usize {
        self.drafts_ready().len()
    }

    fn drafts_ready(&self) -> Vec<u64> {
        if !self.features.on(Feature::SessionSend) {
            return Vec::new();
        }
        let shown = |d: &&Draft| self.decisions.as_ref().is_some_and(|run| run.week == Some(WeekCard::Draft(d.id)));
        let rest = self.drafts.pending().filter(|d| !shown(d) && self.not_idle(d.given.to).is_none());
        self.drafts.pending().filter(shown).chain(rest).map(|d| d.id).collect()
    }

    pub(super) fn drafts_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        match action {
            Action::SessionSendDraft { from, given, dirs, at } => {
                if let Some(dirs) = dirs.filter(|dirs| self.draft_refusal(from, &given, Some(dirs)).is_none()) {
                    // As the card shows it whole: one short line, each character one that shows.
                    let name = crate::capture::plain(&self.row_named(&Subject::Task(from)), crate::tasks::NAME_MOST);
                    self.drafts.add(from, name, dirs, *given, at);
                }
            }
            // Only the draft on show, and only while it waits.
            Action::SessionSendDecide { draft: id, send } if self.on_show() == Some((On::Draft(id), 0)) => {
                let Some(draft) = self.drafts.get(id).filter(|d| d.status == Status::Pending).cloned() else { return };
                let status = if send {
                    // Checked again: it may have started a turn since the draft. The card says why.
                    if self.not_idle(draft.given.to).is_some() {
                        return;
                    }
                    if !self.send_message(&Subject::Task(draft.given.to), draft.message(), effects) {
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
        let to = |d: &&Draft| Some(d.given.to) == subject.task() && d.status == Status::Delivered;
        let id = self.drafts.list.iter().rev().filter(to).find(|d| d.message() == text).map(|d| d.id);
        if let Some(id) = id {
            self.drafts.set(id, Status::Failed);
        }
    }

    /// After every step: a draft waits no more once its sender's or its recipient's task ended, or
    /// moved to a folder the shell did not check.
    pub(super) fn settle_drafts(&mut self) {
        let stands = |d: &&Draft| {
            let there = self.draft_dirs(d.from, d.given.to).as_ref() == Some(&d.dirs);
            there && self.undone(d.from) && self.undone(d.given.to)
        };
        let gone: Vec<u64> = self.drafts.pending().filter(|d| !stands(d)).map(|d| d.id).collect();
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
    use crate::tasks::State;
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
        let dirs = m.draft_dirs(from, to);
        m.update(Action::SessionSendDraft { from, given, dirs, at: 9 }.sent_by(Origin::Socket))
    }

    fn refusal(m: &Model, from: TaskId, given: &Given) -> Option<String> {
        m.draft_refusal(from, given, m.draft_dirs(from, given.to).as_ref())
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
        assert!(refusal(&m, a, &given).is_some_and(|why| why.contains("is working")));
        events(&mut m, Event::TurnFinished { outcome: crate::transcript::Outcome::Completed });
        assert_eq!(sends(&key(&mut m, "enter")).len(), 1);
    }

    /// The shell's word that one repository holds both is for those two folders alone.
    #[test]
    fn a_draft_to_itself_elsewhere_or_past_three_is_refused() {
        let (mut m, a, b) = two();
        let given = |to| Given { to, text: "x".into(), why: "w".into() };
        assert!(refusal(&m, a, &given(a)).is_some_and(|why| why.contains("own task")));
        assert!(refusal(&m, a, &given(99)).is_some_and(|why| why.contains("no open task")));
        assert!(m.draft_refusal(a, &given(b), None).is_some_and(|why| why.contains("another repository")));
        let dirs = m.draft_dirs(a, b);
        m.tasks.list[1].repo = Some("/code/other".into());
        assert!(m.draft_refusal(a, &given(b), dirs.as_ref()).is_some_and(|why| why.contains("another repository")));
        (0..5).for_each(|_| drop(draft(&mut m, a, b, "x")));
        assert_eq!((m.drafts.list.len(), m.proposals_waiting()), (MAX_PENDING, MAX_PENDING));
        // Its folder moved since: nobody checked that one.
        m.tasks.list[1].repo = Some("/code/third".into());
        m.update(Action::Tick { now: 20 }.sent_by(Origin::System));
        assert_eq!(status(&m, 1), Some(Status::Expired));
    }

    /// A draft that cannot be sent now is in nobody's way: not the user's other cards', nor
    /// another draft's. A rename of its sender changes nothing it says.
    #[test]
    fn a_draft_to_a_working_agent_waits_out_of_the_way() {
        let (mut m, a, b) = two();
        draft(&mut m, a, b, "x");
        draft(&mut m, b, a, "y");
        let said = m.drafts.get(1).unwrap().message();
        m.tasks.list[0].title = "another name".into();
        assert_eq!(m.drafts.get(1).unwrap().message(), said);
        let events = vec![Event::TurnStarted];
        m.update(Action::AgentEvents { task: Subject::Task(b), events, at: 5 }.sent_by(Origin::System));
        assert_eq!((m.draft_card(), m.proposals_waiting()), (Some(WeekCard::Draft(2)), 1));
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

    /// The sender's name is an agent's words: nothing hidden in it reaches the message.
    #[test]
    fn a_senders_name_is_one_line_of_what_shows() {
        let (mut m, a, b) = two();
        m.tasks.list[0].title = format!("fix\u{202e} it {}", "x".repeat(200));
        draft(&mut m, a, b, "x");
        let name = &m.drafts.get(1).unwrap().name;
        assert!(name.starts_with("fix it xxx") && name.chars().count() <= crate::tasks::NAME_MOST + 1, "{name}");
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
