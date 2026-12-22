//! `session_send`: an agent's message to another task's agent, sent only by the user's ↵ on its
//! card. The record and its fence: `crate::drafts`. It reaches an agent ottospace runs, through
//! that agent's queue: at once if idle, else after its turn. Any other recipient (a session in the
//! user's terminal, live or ended) is never written to: the user copies the message.

use super::decisions::On;
use super::focus::WeekCard;
use super::{Action, Effect, Model};
use crate::chat_page::{RowAct, RowAsks};
use crate::drafts::{Choice, Draft, EXPIRES_MS, Given, MAX_ID, MAX_OPEN, MAX_PENDING, Status, shown};
use crate::features::Feature;
use crate::talk::Subject;
use crate::tasks::TaskId;

/// Why a message cannot go now: its recipient's queue is full. It stays pending.
const FULL: &str = "has a full queue";
/// Why it cannot go yet: ottospace is starting or ending its agent, a new effort's say.
const RESTARTING: &str = "has an agent starting or stopping";
/// Why its row does not send it: the same agent's one before it, to the same recipient, waits.
const EARLIER: &str = "has your agent's message before this one: answer that first";

/// What ↵ on a draft's card does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Its agent is idle: its next turn.
    Now,
    /// Its agent works or has messages waiting: the end of its queue.
    Queue,
    /// Its queue waits for the user (they stopped it): the end of it, and it stays held.
    Held,
    /// ottospace does not run its agent: nothing is written there, the user copies it (C).
    Copy,
}

impl Model {
    /// Every task's drafts, by sender.
    pub fn every_draft(&self) -> impl Iterator<Item = &Draft> {
        self.tasks.list.iter().flat_map(|task| &task.drafts)
    }

    pub fn message_draft(&self, id: u64) -> Option<&Draft> {
        self.every_draft().find(|d| d.id == id)
    }

    /// Those waiting for the user, oldest first.
    pub fn drafts_pending(&self) -> Vec<&Draft> {
        let mut list: Vec<&Draft> = self.every_draft().filter(|d| d.status == Status::Pending).collect();
        list.sort_by_key(|d| d.id);
        list
    }

    /// Whose conversation `to` is, for task `from`: a session that is `from`'s, or an open task's, is
    /// that task's.
    pub fn draft_target(&self, from: TaskId, to: Subject) -> Subject {
        let Subject::Session { runner, id } = &to else { return to };
        // Its link, one its agents ran before, or one its agent says it is before the link is found.
        let has = |task: &crate::tasks::Task| {
            let of = Subject::Task(task.id);
            task.work.iter().any(|w| w.runner == *runner && w.session == *id)
                || self.chat(&of).is_some_and(|chat| chat.transcript.session.as_ref() == Some(id))
                    && self.runner_of(&of).is_some_and(|of| of.name() == runner)
        };
        let own = self.tasks.get(from).filter(|task| has(task));
        let linked = || self.tasks.adopter(runner, id).filter(|task| task.id == from || task.undone());
        let earlier = || self.tasks.list.iter().find(|task| task.undone() && has(task));
        own.or_else(linked).or_else(earlier).map(|task| Subject::Task(task.id)).unwrap_or(to)
    }

    /// Why task `from`'s agent may not draft `given` now, or `None`. `given.to` is as `draft_target`
    /// says. `dirs`: the sender's folder and the recipient's, if the shell found them to be of one
    /// repository.
    pub fn draft_refusal(&self, from: TaskId, given: &Given, dirs: Option<&[String; 2]>) -> Option<String> {
        if given.to == Subject::Task(from) {
            return Some("to: your own task".into());
        }
        if let Some(to) = given.to.task().filter(|to| !self.undone(*to)) {
            return Some(format!("to: no open task {to}"));
        }
        if self.draft_target(from, given.to.clone()) != given.to {
            return Some("to: that session is a task's: send to the task".into());
        }
        if dirs.is_none_or(|dirs| !self.draft_stands(from, &given.to, dirs)) {
            return Some(match given.to.task() {
                Some(to) => format!("to: task {to} is in another repository"),
                None => "to: no such session in your repository (session_search lists them)".into(),
            });
        }
        if let Some(why) = given.wrong() {
            return Some(why);
        }
        if self.drafts_pending().iter().filter(|d| d.from == from).count() >= MAX_PENDING {
            return Some(format!("{MAX_PENDING} of your messages wait for the user already"));
        }
        let open = |d: &&Draft| d.from == from && matches!(d.status, Status::Pending | Status::Queued);
        if self.every_draft().filter(open).count() >= MAX_OPEN {
            return Some(format!("{MAX_OPEN} of your messages wait for their agents already"));
        }
        None
    }

    /// The folders are still those the shell checked. A session's never moves.
    fn draft_stands(&self, from: TaskId, to: &Subject, dirs: &[String; 2]) -> bool {
        match to {
            Subject::Task(to) => self.draft_dirs(from, *to).as_ref() == Some(dirs),
            Subject::Session { .. } => self.tasks.get(from).and_then(|task| task.dir()) == Some(&dirs[0]),
        }
    }

    /// The folders of a draft's two tasks, for the shell to say whether one repository holds both.
    pub fn draft_dirs(&self, from: TaskId, to: TaskId) -> Option<[String; 2]> {
        let dir = |id| self.tasks.get(id)?.dir().cloned();
        Some([dir(from)?, dir(to)?])
    }

    fn undone(&self, id: TaskId) -> bool {
        self.tasks.get(id).is_some_and(crate::tasks::Task::undone)
    }

    /// How `draft` goes now, or why it cannot. Only a task whose agent ottospace runs is written to.
    pub fn draft_way(&self, draft: &Draft) -> Result<Way, &'static str> {
        let subject = &draft.given.to;
        let runs = |chat: &&super::chat::Chat| chat.transcript.live && !self.is_ending(subject);
        let Some(chat) = self.chat(subject).filter(|_| subject.task().is_some()).filter(runs) else {
            let task = subject.task();
            let restarts = self.is_ending(subject)
                || self.switching.contains(subject)
                || self.starting.iter().any(|(of, _)| of == subject)
                || task.is_some_and(|id| self.continuing.contains(&id));
            return if task.is_some() && restarts { Err(RESTARTING) } else { Ok(Way::Copy) };
        };
        if !self.queue_room(subject, &draft.message()) {
            return Err(FULL);
        }
        let waits = chat.transcript.busy() || !self.queue_of(subject).is_empty() || self.handover_holds(subject);
        Ok(match (chat.held, waits) {
            (true, _) => Way::Held,
            (_, true) => Way::Queue,
            _ => Way::Now,
        })
    }

    /// What sending `draft` does now (`way`), or why it cannot go, for the user.
    pub fn draft_advice(&self, draft: &Draft, way: Result<Way, &'static str>) -> String {
        let named = match &draft.given.to {
            Subject::Task(id) => format!("task {id}"),
            Subject::Session { .. } => "that session".into(),
        };
        match way {
            Ok(Way::Copy) => {
                format!("Copy, and paste it there: ottospace does not run {named}, so it never writes to it")
            }
            Ok(Way::Now) => format!("Send: {named} is idle, it reads this as its next turn"),
            Ok(Way::Queue) => format!("Send: {named} is working, it will be queued"),
            Ok(Way::Held) => format!("Send: {named} was stopped, it waits in its queue for you to go on there"),
            Err(why) => format!("Not now: {named} {why}"),
        }
    }

    /// What `draft`'s row in its sender's conversation asks the user, while it waits.
    pub(crate) fn draft_asks(&self, draft: &Draft) -> Option<RowAsks> {
        if draft.status != Status::Pending || !self.features.on(Feature::SessionSend) {
            return None;
        }
        // Read in the order written: a short one never passes an older one its queue has no room for.
        let earlier = |d: &&Draft| (d.from, &d.given.to) == (draft.from, &draft.given.to) && d.id < draft.id;
        let way = if self.drafts_pending().iter().any(earlier) { Err(EARLIER) } else { self.draft_way(draft) };
        Some(RowAsks {
            of: "draft",
            id: draft.id,
            why: crate::transcript::clean(&draft.given.why),
            advice: self.draft_advice(draft, way),
            act: way.ok().map(|way| if way == Way::Copy { RowAct::Copy } else { RowAct::Send }),
            refuse: RowAct::Decline,
        })
    }

    /// The conversation shown is task `task`'s, whole (no sub-agent's view): its foot rows are on show.
    pub(crate) fn foot_on_show(&self, task: TaskId) -> bool {
        let of = Subject::Task(task);
        self.talk.as_ref().is_some_and(|talk| talk.open && talk.task == of)
            && self.chat(&of).is_some_and(|chat| chat.drilled().is_none())
    }

    /// Draft `id`'s question on its row, while its sender's conversation shows it: never under a
    /// sub-agent's calls.
    pub(crate) fn draft_row(&self, id: u64) -> Option<RowAsks> {
        let draft = self.message_draft(id).filter(|draft| self.foot_on_show(draft.from))?;
        self.draft_asks(draft)
    }

    /// The draft to show, as its card. One card a recipient, its drafts read in order: the one on
    /// show stays until its recipient's are done; one that cannot go now waits out of the way.
    pub(crate) fn draft_card(&self) -> Option<WeekCard> {
        self.drafts_ready().first().map(|id| WeekCard::Draft(*id))
    }

    /// How many recipients have a card.
    pub(super) fn draft_cards(&self) -> usize {
        self.drafts_ready().len()
    }

    /// How many more messages wait for `id`'s recipient: they come next, on the same card.
    pub fn drafts_after(&self, id: u64) -> usize {
        let to = self.message_draft(id).map(|d| &d.given.to);
        self.drafts_pending().iter().filter(|d| d.id != id && Some(&d.given.to) == to).count()
    }

    /// Each recipient's first draft to show, the card on show's recipient first.
    fn drafts_ready(&self) -> Vec<u64> {
        if !self.features.on(Feature::SessionSend) {
            return Vec::new();
        }
        let on = match self.decisions.as_ref().and_then(|run| run.week) {
            Some(WeekCard::Draft(id)) => self.message_draft(id),
            _ => None,
        };
        let mut pending = self.drafts_pending();
        // The very one on show, then its recipient's others, then the rest (a stable sort).
        pending.sort_by_key(|d| (on.map(|s| s.id) != Some(d.id), on.map(|s| &s.given.to) != Some(&d.given.to)));
        let mut seen = Vec::new();
        pending.retain(|d| {
            !seen.contains(&&d.given.to) && {
                seen.push(&d.given.to);
                true
            }
        });
        // Its first alone is asked: a shorter one never goes before it.
        pending.retain(|d| on.is_some_and(|s| s.id == d.id) || self.draft_way(d).is_ok());
        pending.iter().map(|d| d.id).collect()
    }

    /// Draft `id` (none: a message of the user's) goes to `status`.
    pub(super) fn draft_set(&mut self, id: Option<u64>, status: Status, effects: &mut Vec<Effect>) {
        let Some(id) = id else { return };
        let owed = self.message_draft(id).is_some_and(|d| {
            d.given.to.task().and_then(|to| self.tasks.get(to)).is_some_and(|task| task.to_answer.contains(&d.from))
        });
        let Some(task) = self.tasks.list.iter_mut().find(|task| task.drafts.iter().any(|d| d.id == id)) else { return };
        let Some(at) = task.drafts.iter().position(|d| d.id == id && d.status != status) else { return };
        let mut was = task.drafts.remove(at);
        if status == Status::Delivered {
            was.again = owed;
        }
        let again = was.again;
        let (from, to, answers) = (was.from, was.given.to.clone(), was.answers);
        let failed = (was.status, status) == (Status::Delivered, Status::Failed);
        task.drafts.push(Draft { status, ..was });
        crate::drafts::trim(&mut task.drafts);
        // Delivered: its recipient's next to the sender is the reply. Failed after that: as before it.
        if let Some(to) = to.task().filter(|_| failed || status == Status::Delivered) {
            for task in &mut self.tasks.list {
                let (other, owes) = match task.id {
                    id if id == to => (from, !failed || again),
                    id if id == from => (to, failed && answers.is_some()),
                    _ => continue,
                };
                if owes {
                    task.to_answer.insert(other);
                } else {
                    task.to_answer.remove(&other);
                }
            }
        }
        effects.push(Effect::DraftStatus { draft: id, from, to, status });
    }

    pub(super) fn drafts_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        match action {
            Action::SessionSendDraft { from, given, dirs, title, at } => {
                let Some(dirs) = dirs.filter(|dirs| self.draft_refusal(from, &given, Some(dirs)).is_none()) else {
                    return;
                };
                // As the card shows it whole: one short line, each character one that shows.
                let name = shown(&self.row_named(&Subject::Task(from)));
                let title = title.as_deref().map(shown);
                let owes = |to: &TaskId| self.tasks.get(from).is_some_and(|task| task.to_answer.contains(to));
                let answers = given.to.task().filter(owes);
                let queued = self.tasks.list.iter().flat_map(|task| task.queued.iter().filter_map(|q| q.draft));
                let used = self.every_draft().map(|d| d.id).chain(queued).filter(|id| *id < MAX_ID).max().unwrap_or(0);
                let id = self.draft_next.max(used + 1);
                self.draft_next = id + 1;
                if let Some(task) = self.tasks.list.iter_mut().find(|task| task.id == from) {
                    task.drafts.push(Draft {
                        id,
                        from,
                        name,
                        title,
                        answers,
                        again: false,
                        dirs,
                        given: *given,
                        at,
                        status: Status::Pending,
                    });
                }
            }
            // Only a draft on show, its card or its row, and only while it waits.
            Action::SessionSendDecide { draft: id, choice } => {
                let card = self.on_show().is_some_and(|(on, _)| on == On::Draft(id));
                let act = match choice {
                    Choice::Send => RowAct::Send,
                    Choice::Copy => RowAct::Copy,
                    Choice::Decline => RowAct::Decline,
                };
                if !card && !self.draft_row(id).is_some_and(|asks| asks.offers(act)) {
                    return;
                }
                let Some(draft) = self.message_draft(id).filter(|d| d.status == Status::Pending).cloned() else {
                    return;
                };
                // Asked again now: its agent may have ended or started, its queue filled. A key that no
                // longer fits does nothing; the card says what does.
                match (choice, self.draft_way(&draft)) {
                    (Choice::Decline, _) => self.draft_set(Some(id), Status::Declined, effects),
                    (Choice::Copy, Ok(Way::Copy)) => {
                        effects.push(Effect::CopyText { text: draft.message() });
                        self.draft_set(Some(id), Status::Copied, effects);
                    }
                    (Choice::Send, Ok(Way::Now | Way::Queue | Way::Held)) => {
                        let to = &draft.given.to;
                        let queued = self.queued(draft.message(), Vec::new());
                        if let Some(queue) = self.queue_mut(to) {
                            queue.push(crate::tasks::Queued { draft: Some(id), ..queued });
                        }
                        self.draft_set(Some(id), Status::Queued, effects);
                        // Written at once if it is idle: delivered then.
                        self.send_queued(to, effects);
                    }
                    _ => return,
                }
                if card && self.drafts_after(id) == 0 {
                    self.card_done();
                }
            }
            _ => {}
        }
    }

    /// `text` never reached `subject`'s agent: the draft it was, if one, failed. It goes back to
    /// that agent's queue as itself, so a later write still delivers it.
    pub(super) fn draft_failed(&mut self, subject: &Subject, text: &str, effects: &mut Vec<Effect>) -> Option<u64> {
        let to = |d: &&Draft| d.given.to == *subject && d.status == Status::Delivered;
        let id = self.every_draft().filter(to).filter(|d| d.message() == text).map(|d| d.id).max()?;
        self.draft_set(Some(id), Status::Failed, effects);
        Some(id)
    }

    /// A draft waiting for a session that an open task has now (the user took it over) is that
    /// task's; its sender's own, or one whose task is in a folder nobody checked: over.
    fn drafts_follow(&mut self, effects: &mut Vec<Effect>) {
        let waits = |d: &&Draft| d.status == Status::Pending && d.given.to.task().is_none();
        let held: Vec<(u64, TaskId, TaskId)> = (self.every_draft().filter(waits))
            .filter_map(|d| Some((d.id, d.from, self.draft_target(d.from, d.given.to.clone()).task()?)))
            .collect();
        for (id, from, to) in held {
            let dirs = self.draft_dirs(from, to).filter(|_| from != to);
            let draft = self.tasks.list.iter_mut().flat_map(|task| &mut task.drafts).find(|d| d.id == id);
            let Some(draft) = draft else { continue };
            match dirs {
                // One of the two folders the shell checked.
                Some(dirs) if dirs[0] == draft.dirs[0] && draft.dirs.contains(&dirs[1]) => {
                    (draft.given.to, draft.dirs) = (Subject::Task(to), dirs);
                }
                _ => self.draft_set(Some(id), Status::Expired, effects),
            }
        }
    }

    /// After every step: a draft waits no more once its sender's or its recipient's task ended or
    /// moved to a folder the shell did not check, or after a day; one the user took off its
    /// recipient's queue failed. One already approved goes on after a day or its sender's end, but
    /// never to a recipient that moved: it leaves that queue, failed.
    pub(super) fn settle_drafts(&mut self, effects: &mut Vec<Effect>) {
        self.drafts_follow(effects);
        let moved: Vec<u64> = self
            .every_draft()
            .filter(|d| {
                d.given.to.task().and_then(|id| self.tasks.get(id)).is_some_and(|task| task.dir() != Some(&d.dirs[1]))
            })
            .map(|d| d.id)
            .collect();
        for task in self.tasks.list.iter_mut().filter(|_| !moved.is_empty()) {
            task.queued.retain(|q| q.draft.is_none_or(|id| !moved.contains(&id)));
        }
        let stands = |d: &Draft| {
            let ends = [Some(d.from), d.given.to.task()].into_iter().flatten().all(|id| self.undone(id));
            ends && self.draft_stands(d.from, &d.given.to, &d.dirs) && self.now < d.at.saturating_add(EXPIRES_MS)
        };
        let waits = |d: &Draft| self.queue_of(&d.given.to).iter().any(|q| q.draft == Some(d.id));
        let ended: Vec<(u64, Status)> = self
            .every_draft()
            .filter_map(|d| match d.status {
                Status::Pending if !stands(d) => Some((d.id, Status::Expired)),
                Status::Queued if !waits(d) => Some((d.id, Status::Failed)),
                _ => None,
            })
            .collect();
        ended.into_iter().for_each(|(id, status)| self.draft_set(Some(id), status, effects));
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
        let given = Box::new(Given { to: Subject::Task(to), text: text.into(), why: "it helps".into() });
        let dirs = m.draft_dirs(from, to);
        m.update(Action::SessionSendDraft { from, given, dirs, title: None, at: 9 }.sent_by(Origin::Socket))
    }

    fn refusal(m: &Model, from: TaskId, given: &Given) -> Option<String> {
        m.draft_refusal(from, given, given.to.task().and_then(|to| m.draft_dirs(from, to)).as_ref())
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
        m.message_draft(id).map(|d| d.status)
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
            for choice in [Choice::Send, Choice::Decline, Choice::Copy] {
                assert!(m.update(Action::SessionSendDecide { draft: 1, choice }.sent_by(origin)).is_empty());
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

    fn events(m: &mut Model, id: TaskId, event: Event) -> Vec<Effect> {
        m.update(Action::AgentEvents { task: Subject::Task(id), events: vec![event], at: 5 }.sent_by(Origin::System))
    }

    fn turn_ends(m: &mut Model, id: TaskId) -> Vec<Effect> {
        events(m, id, Event::TurnFinished { outcome: crate::transcript::Outcome::Completed })
    }

    /// ↵ on the draft on show, Decisions opened for it.
    fn send(m: &mut Model) -> Vec<Effect> {
        m.update(Action::DecisionsOpen);
        key(m, "enter")
    }

    fn queue(m: &Model, id: TaskId) -> Vec<Option<u64>> {
        m.queue_of(&Subject::Task(id)).iter().map(|q| q.draft).collect()
    }

    /// Its agent works: ↵ queues it, last; the turn's end writes it.
    #[test]
    fn a_working_recipients_queue_takes_it_and_its_turns_end_delivers_it() {
        let (mut m, a, b) = two();
        events(&mut m, b, Event::TurnStarted);
        draft(&mut m, a, b, "x");
        assert_eq!(m.draft_way(m.message_draft(1).unwrap()), Ok(Way::Queue));
        let effects = send(&mut m);
        assert!(sends(&effects).is_empty());
        assert!(effects.contains(&Effect::DraftStatus {
            draft: 1,
            from: a,
            to: Subject::Task(b),
            status: Status::Queued
        }));
        assert_eq!((status(&m, 1), queue(&m, b)), (Some(Status::Queued), vec![Some(1)]));
        assert_eq!(sends(&turn_ends(&mut m, b)).len(), 1);
        assert_eq!((status(&m, 1), queue(&m, b)), (Some(Status::Delivered), vec![]));
    }

    /// The user stopped its agent: a send never lifts that; their own next message does.
    #[test]
    fn a_held_queue_takes_it_and_stays_held() {
        let (mut m, a, b) = two();
        m.chat_mut(&Subject::Task(b)).unwrap().held = true;
        draft(&mut m, a, b, "x");
        assert_eq!(m.draft_way(m.message_draft(1).unwrap()), Ok(Way::Held));
        assert!(sends(&send(&mut m)).is_empty());
        assert!(m.chat(&Subject::Task(b)).unwrap().held);
        assert_eq!((status(&m, 1), queue(&m, b)), (Some(Status::Queued), vec![Some(1)]));
    }

    #[test]
    fn a_full_queue_leaves_it_pending() {
        let (mut m, a, b) = two();
        draft(&mut m, a, b, "x");
        m.update(Action::DecisionsOpen);
        events(&mut m, b, Event::TurnStarted);
        let full = m.queued("y".repeat(crate::model::chat::MAX_QUEUE), Vec::new());
        m.queue_mut(&Subject::Task(b)).unwrap().push(full);
        assert!(key(&mut m, "enter").iter().all(|e| !matches!(e, Effect::AgentSend { .. } | Effect::Notice { .. })));
        assert_eq!((status(&m, 1), queue(&m, b)), (Some(Status::Pending), vec![None]));
        assert_eq!(m.draft_way(m.message_draft(1).unwrap()), Err(FULL));
    }

    fn copies(effects: &[Effect]) -> Vec<&str> {
        effects
            .iter()
            .filter_map(|e| if let Effect::CopyText { text } = e { Some(text.as_str()) } else { None })
            .collect()
    }

    /// A task whose agent ottospace does not run (one in the user's terminal, or ended): ↵ writes
    /// nothing; C copies the fenced message and ends the card.
    #[test]
    fn a_task_whose_agent_runs_elsewhere_is_copy_only() {
        let (mut m, a, b) = two();
        m.chat_mut(&Subject::Task(b)).unwrap().transcript.live = false;
        draft(&mut m, a, b, "x");
        assert_eq!(m.draft_way(m.message_draft(1).unwrap()), Ok(Way::Copy));
        m.update(Action::DecisionsOpen);
        assert!(key(&mut m, "enter").iter().all(|e| !matches!(e, Effect::AgentSend { .. })));
        assert_eq!((status(&m, 1), queue(&m, b)), (Some(Status::Pending), vec![]));
        let effects = key(&mut m, "c");
        assert!(copies(&effects)[0].starts_with(&format!("The agent of task {a} sent you")), "{effects:?}");
        assert!(sends(&effects).is_empty() && queue(&m, b).is_empty());
        assert_eq!((status(&m, 1), m.decisions.is_none()), (Some(Status::Copied), true));
        // Its agent runs here again: C is no key of the card's.
        m.chat_mut(&Subject::Task(b)).unwrap().transcript.live = true;
        draft(&mut m, a, b, "y");
        m.update(Action::DecisionsOpen);
        assert!(copies(&key(&mut m, "c")).is_empty());
        assert_eq!(status(&m, 2), Some(Status::Pending));
    }

    /// A session: a task's own is that task's; the sender's is refused; one no task has is Copy
    /// only, live or ended.
    #[test]
    fn a_session_is_its_tasks_or_copy_only() {
        let (mut m, a, b) = two();
        let session = |id: &str| Subject::Session { runner: "claude".into(), id: id.into() };
        let link = |id: &str| crate::sessions::Link { runner: "claude".into(), id: id.into(), state: None };
        m.tasks.list[0].session = Some(link("s-a"));
        m.tasks.list[1].session = Some(link("s-b"));
        assert_eq!(m.draft_target(a, session("s-b")), Subject::Task(b));
        assert_eq!(m.draft_target(a, session("s-a")), Subject::Task(a));
        assert_eq!(m.draft_target(a, session("s-c")), session("s-c"));
        let given = Given { to: session("s-c"), text: "x".into(), why: "w".into() };
        assert!(m.draft_refusal(a, &given, None).is_some_and(|why| why.contains("no such session")));
        let dirs = Some(["/code/app".into(), "/code/app-2".into()]);
        let title = Some("fix\nthe build".into());
        let action = Action::SessionSendDraft { from: a, given: Box::new(given), dirs, title, at: 9 };
        m.update(action.sent_by(Origin::Socket));
        let draft = m.message_draft(1).unwrap();
        assert_eq!((m.draft_way(draft), draft.title.as_deref()), (Ok(Way::Copy), Some("fix the build")));
        assert_eq!(draft.seen()["to"], serde_json::json!({"runner": "claude", "session": "s-c"}));
        m.update(Action::DecisionsOpen);
        assert!(sends(&key(&mut m, "enter")).is_empty());
        assert_eq!(copies(&key(&mut m, "c")).len(), 1);
        assert_eq!(status(&m, 1), Some(Status::Copied));
    }

    /// Queued, it is never the user's to edit or to join to their words; removed, it failed.
    #[test]
    fn a_queued_draft_goes_alone_is_never_edited_and_fails_when_removed() {
        let (mut m, a, b) = two();
        let to = Subject::Task(b);
        m.update(Action::TaskTalk { id: b });
        events(&mut m, b, Event::TurnStarted);
        let own = m.queued("mine".into(), Vec::new());
        m.queue_mut(&to).unwrap().push(own);
        draft(&mut m, a, b, "x");
        draft(&mut m, a, b, "y");
        send(&mut m);
        send(&mut m);
        m.update(Action::DecisionsClose);
        assert_eq!(queue(&m, b), [None, Some(1), Some(2)]);
        let id = |m: &Model, at: usize| m.queue_of(&to)[at].id;
        let edit = Action::QueueEdit { id: id(&m, 1) };
        m.update(edit);
        assert_eq!((queue(&m, b).len(), m.chat(&to).unwrap().draft.text()), (3, ""));
        assert_eq!(m.queue_key("up", Default::default()), Some(Action::QueueEdit { id: id(&m, 0) }));
        let remove = Action::QueueRemove { id: id(&m, 2) };
        m.update(remove);
        assert_eq!(status(&m, 2), Some(Status::Failed));
        turn_ends(&mut m, b);
        assert_eq!((queue(&m, b), status(&m, 1)), (vec![Some(1)], Some(Status::Queued)), "the user's went alone");
        assert_eq!(sends(&m.update(Action::QueueSendAll)).len(), 1, "into the turn that runs");
        assert_eq!((queue(&m, b), status(&m, 1)), (vec![], Some(Status::Delivered)));
    }

    /// Kept with its sender's task: its words in the file, never in the state.
    #[test]
    fn drafts_outlive_a_restart_and_a_day_ends_them() {
        let (mut m, a, b) = two();
        draft(&mut m, a, b, "the cause is X");
        let file = m.tasks.get(a).unwrap().file_json();
        let back: crate::tasks::Task = serde_json::from_value(file).unwrap();
        assert_eq!(back.drafts, m.tasks.get(a).unwrap().drafts);
        let state = serde_json::to_value(m.tasks.get(a).unwrap()).unwrap();
        assert_eq!(state["drafts"], serde_json::json!([{"draft": 1, "to": {"task": b}, "status": "pending", "at": 9}]));
        assert!(serde_json::from_value::<crate::tasks::Task>(state).unwrap().drafts.is_empty());
        m.update(Action::Tick { now: 8 + EXPIRES_MS }.sent_by(Origin::System));
        assert_eq!(status(&m, 1), Some(Status::Pending));
        m.update(Action::Tick { now: 9 + EXPIRES_MS }.sent_by(Origin::System));
        assert_eq!(status(&m, 1), Some(Status::Expired));
    }

    /// The shell's word that one repository holds both is for those two folders alone.
    #[test]
    fn a_draft_to_itself_elsewhere_or_past_three_is_refused() {
        let (mut m, a, b) = two();
        let given = |to| Given { to: Subject::Task(to), text: "x".into(), why: "w".into() };
        assert!(refusal(&m, a, &given(a)).is_some_and(|why| why.contains("own task")));
        assert!(refusal(&m, a, &given(99)).is_some_and(|why| why.contains("no open task")));
        assert!(m.draft_refusal(a, &given(b), None).is_some_and(|why| why.contains("another repository")));
        let dirs = m.draft_dirs(a, b);
        m.tasks.list[1].repo = Some("/code/other".into());
        assert!(m.draft_refusal(a, &given(b), dirs.as_ref()).is_some_and(|why| why.contains("another repository")));
        (0..5).for_each(|_| drop(draft(&mut m, a, b, "x")));
        // One card for its one recipient.
        assert_eq!((m.every_draft().count(), m.proposals_waiting(), m.drafts_after(1)), (MAX_PENDING, 1, 2));
        // Its folder moved since: nobody checked that one.
        m.tasks.list[1].repo = Some("/code/third".into());
        m.update(Action::Tick { now: 20 }.sent_by(Origin::System));
        assert_eq!(status(&m, 1), Some(Status::Expired));
    }

    /// Two recipients, two cards; one's drafts are read in order before the other's.
    #[test]
    fn each_recipient_is_one_card_and_a_rename_changes_nothing_said() {
        let (mut m, a, b) = two();
        draft(&mut m, a, b, "x");
        draft(&mut m, b, a, "z");
        draft(&mut m, a, b, "y");
        let said = m.message_draft(1).unwrap().message();
        m.tasks.list[0].title = "another name".into();
        assert_eq!(m.message_draft(1).unwrap().message(), said);
        m.update(Action::DecisionsOpen);
        let place = |m: &Model| m.decisions.as_ref().map(|run| (run.at, run.of));
        assert_eq!((m.on_show(), place(&m)), (Some((On::Draft(1), 0)), Some((1, 2))));
        key(&mut m, "n");
        assert_eq!((m.on_show(), place(&m)), (Some((On::Draft(3), 0)), Some((1, 2))));
        key(&mut m, "n");
        assert_eq!((m.on_show(), place(&m)), (Some((On::Draft(2), 0)), Some((2, 2))));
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
        assert_eq!(queue(&m, b), [Some(1)], "back in its queue, held, as itself");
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
        let name = m.message_draft(1).unwrap().name.clone();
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
        assert_eq!(m.every_draft().count(), 1);
    }

    /// Only a recipient's oldest is asked: a shorter one that fits never goes before it.
    #[test]
    fn a_shorter_draft_never_passes_an_older_one_the_queue_has_no_room_for() {
        let (mut m, a, b) = two();
        let long = m.queued("x".repeat(crate::model::chat::MAX_QUEUE - 1_000), Vec::new());
        m.queue_mut(&Subject::Task(b)).unwrap().push(long);
        draft(&mut m, a, b, &"y".repeat(2_000));
        draft(&mut m, a, b, "z");
        assert!(m.drafts_ready().is_empty());
        m.queue_mut(&Subject::Task(b)).unwrap().clear();
        assert_eq!(m.drafts_ready(), [1]);
    }

    /// An old draft delivered after `KEPT` newer ones were decided keeps its record: `delivered`
    /// comes before its write, a failed write puts it back as itself.
    #[test]
    fn the_draft_just_delivered_is_never_the_one_forgotten() {
        let (mut m, a, b) = two();
        m.chat_mut(&Subject::Task(b)).unwrap().held = true;
        draft(&mut m, a, b, "first");
        send(&mut m);
        for _ in 0..25 {
            draft(&mut m, a, b, "x");
            m.update(Action::DecisionsOpen);
            key(&mut m, "n");
        }
        let mut effects = Vec::new();
        m.queue_send_all(&Subject::Task(b), false, &mut effects);
        let at = |found: fn(&Effect) -> bool| effects.iter().position(found);
        let told = at(|e| matches!(e, Effect::DraftStatus { status: Status::Delivered, .. }));
        assert!(told.is_some() && told < at(|e| matches!(e, Effect::AgentSend { .. })), "{effects:?}");
        assert_eq!(status(&m, 1), Some(Status::Delivered));
        let (task, text) = sends(&effects).remove(0);
        m.update(Action::AgentSendFailed { task, text, images: Vec::new() }.sent_by(Origin::System));
        assert_eq!((status(&m, 1), queue(&m, b)), (Some(Status::Failed), vec![Some(1)]));
        let listed = crate::drafts::listed(&m.tasks.list[0].drafts);
        assert!(listed.is_sorted_by_key(|d| d["draft"].as_u64()), "by id, not by change: {listed:?}");
    }

    /// Approved and still queued as its recipient moves to a folder nobody checked: it never goes.
    #[test]
    fn a_queued_message_leaves_a_recipient_that_moved() {
        let (mut m, a, b) = two();
        m.chat_mut(&Subject::Task(b)).unwrap().held = true;
        draft(&mut m, a, b, "x");
        send(&mut m);
        assert_eq!(queue(&m, b), [Some(1)]);
        m.tasks.list[1].repo = Some("/code/other".into());
        m.settle_drafts(&mut Vec::new());
        assert_eq!((status(&m, 1), queue(&m, b)), (Some(Status::Failed), vec![]));
    }

    /// Two files' drafts with one id (a tasks folder two Macs share): the first is kept.
    #[test]
    fn two_files_drafts_never_share_an_id() {
        let (mut m, a, b) = two();
        draft(&mut m, a, b, "x");
        let mut tasks = m.tasks.list.clone();
        let copy = Draft { from: b, ..tasks[0].drafts[0].clone() };
        tasks[1].drafts = vec![copy.clone(), Draft { id: u64::MAX, ..copy }];
        let mut back = crate::tasks::Tasks::default();
        back.restore(tasks, 0);
        assert_eq!(back.list.iter().map(|t| t.drafts.len()).collect::<Vec<_>>(), [1, 0]);
    }

    /// A session the user takes over while a draft waits for it: Send, to its task. A key pressed on
    /// the card as it was drawn before does nothing.
    #[test]
    fn a_session_taken_over_is_sent_to_and_a_key_on_the_old_card_is_not_taken() {
        let (mut m, a, b) = two();
        let to = Subject::Session { runner: "claude".into(), id: "s-c".into() };
        let given = Box::new(Given { to, text: "x".into(), why: "w".into() });
        let dirs = Some(["/code/app".into(), "/code/app".into()]);
        m.update(Action::SessionSendDraft { from: a, given, dirs, title: None, at: 9 }.sent_by(Origin::Socket));
        m.update(Action::DecisionsOpen);
        let drawn = m.on_show();
        m.tasks.list[1].session =
            Some(crate::sessions::Link { runner: "claude".into(), id: "s-c".into(), state: None });
        m.settle_drafts(&mut Vec::new());
        assert_eq!(m.message_draft(1).unwrap().given.to, Subject::Task(b));
        assert!(!matches!(m.week_click("enter", 10, drawn), Key::Act(_)), "↵ on a card that said Copy");
        assert_eq!(sends(&key(&mut m, "enter"))[0].0, Subject::Task(b));
    }

    /// A session an open task's agent ran before its link moved on, or says it is with no link yet,
    /// is that task's; the sender's own is refused so.
    #[test]
    fn a_tasks_earlier_or_unlinked_session_is_its_own() {
        let (mut m, a, b) = two();
        let session = |id: &str| Subject::Session { runner: "claude".into(), id: id.into() };
        for (task, id) in [(a, "live-a"), (b, "live-b")] {
            m.chat_mut(&Subject::Task(task)).unwrap().transcript.session = Some(id.into());
            assert_eq!(m.draft_target(a, session(id)), Subject::Task(task));
        }
    }

    /// Its agent stopping to start again with another effort: neither Send nor Copy, until it runs.
    #[test]
    fn a_restarting_agent_is_no_reason_to_copy() {
        let (mut m, a, b) = two();
        draft(&mut m, a, b, "x");
        m.ending.push(Subject::Task(b));
        assert_eq!(m.draft_way(m.message_draft(1).unwrap()), Err(RESTARTING));
        assert!(m.drafts_ready().is_empty());
    }

    /// B's own draft to A, after A's was delivered, says inside its fence what it answers; one more
    /// from A is no answer until B wrote.
    #[test]
    fn a_reply_says_whose_message_it_answers() {
        let (mut m, a, b) = two();
        draft(&mut m, a, b, "x");
        send(&mut m);
        assert_eq!(status(&m, 1), Some(Status::Delivered));
        draft(&mut m, a, b, "y");
        draft(&mut m, b, a, "z");
        let answers = |m: &Model, id| m.message_draft(id).unwrap().answers;
        assert_eq!((answers(&m, 1), answers(&m, 2), answers(&m, 3)), (None, None, Some(a)));
        assert!(m.message_draft(3).unwrap().message().contains(&format!("\nIn reply to task {a}'s message\n")));
    }

    /// By what was delivered last, not drafted last: A's first waits in B's queue while B's own to A
    /// goes; and a long history forgotten changes nothing.
    #[test]
    fn a_reply_goes_by_the_last_delivery() {
        let (mut m, a, b) = two();
        m.chat_mut(&Subject::Task(b)).unwrap().held = true;
        draft(&mut m, a, b, "first");
        send(&mut m);
        draft(&mut m, b, a, "second");
        send(&mut m);
        assert_eq!((status(&m, 1), status(&m, 2)), (Some(Status::Queued), Some(Status::Delivered)));
        m.queue_send_all(&Subject::Task(b), false, &mut Vec::new());
        for _ in 0..25 {
            draft(&mut m, a, b, "x");
            m.update(Action::DecisionsOpen);
            key(&mut m, "n");
        }
        draft(&mut m, a, b, "no reply");
        draft(&mut m, b, a, "a reply");
        let last = |m: &Model, at: usize| m.tasks.list[at].drafts.last().unwrap().answers;
        assert_eq!((last(&m, 0), last(&m, 1)), (None, Some(a)));
    }

    /// One that failed after it was sent leaves no reply owed; a failed reply is owed still.
    #[test]
    fn a_failed_delivery_is_not_answered() {
        let (mut m, a, b) = two();
        let owes = |m: &Model, at: usize| m.tasks.list[at].to_answer.iter().copied().collect::<Vec<_>>();
        draft(&mut m, a, b, "x");
        send(&mut m);
        assert_eq!((owes(&m, 0), owes(&m, 1)), (vec![], vec![a]));
        m.draft_set(Some(1), Status::Failed, &mut Vec::new());
        assert!(owes(&m, 1).is_empty());
        m.draft_set(Some(1), Status::Delivered, &mut Vec::new());
        draft(&mut m, b, a, "reply");
        m.draft_set(Some(2), Status::Delivered, &mut Vec::new());
        assert_eq!((owes(&m, 0), owes(&m, 1)), (vec![b], vec![]));
        m.draft_set(Some(2), Status::Failed, &mut Vec::new());
        assert_eq!((owes(&m, 0), owes(&m, 1)), (vec![], vec![a]));
        // A second to a task that owes the first an answer: failed, the first is still unanswered.
        draft(&mut m, a, b, "y");
        m.draft_set(Some(3), Status::Delivered, &mut Vec::new());
        m.draft_set(Some(3), Status::Failed, &mut Vec::new());
        assert_eq!(owes(&m, 1), vec![a]);
    }

    /// In both transcripts it is a message, never a call nor the user's words: the sender's has its
    /// status, the recipient's has it only once delivered.
    #[test]
    fn both_transcripts_draw_it_as_a_message() {
        let (mut m, a, b) = two();
        draft(&mut m, a, b, "the <cause>");
        let start = |id: &str| Event::ToolStart {
            id: id.into(),
            parent: None,
            tool: crate::drafts::TOOL.into(),
            station: crate::activity::Station::Mcp,
            label: String::new(),
            detail: Default::default(),
            diff: None,
            gist: None,
        };
        let end = |id: &str, output: &str| Event::ToolEnd {
            id: id.into(),
            failed: false,
            output: Some(crate::transcript::Text::new(output)),
        };
        events(&mut m, a, start("c1"));
        events(&mut m, a, end("c1", r#"{"ok":true,"status":"pending","draft":1}"#));
        let rows = |m: &Model, id| {
            let of = Subject::Task(id);
            let items = m.chat(&of).unwrap().transcript.items();
            items.filter_map(|item| crate::chat_page::message_row(m, &of, item)).collect::<Vec<_>>()
        };
        let sent = rows(&m, a);
        assert_eq!((sent.len(), sent[0].status, sent[0].text.as_str()), (1, Some("Waiting for you"), "the <cause>"));
        assert!(sent[0].who.starts_with(&format!("To task {b} ")) && rows(&m, b).is_empty());
        send(&mut m);
        let got = rows(&m, b);
        assert_eq!((rows(&m, a)[0].status, got.len(), got[0].status), (Some("Delivered"), 1, None));
        assert!(got[0].who.starts_with(&format!("From task {a} ")) && got[0].text == "the <cause>");
        // The summarizer's and the dispatcher's too: never as the user's words.
        assert!(m.exchanges(b).any(|(tag, text)| tag == "other-agent" && text.contains("cause")));
        assert!(!m.exchanges(b).any(|(tag, text)| tag == "user" && text.contains("cause")));
        // One with a comment's heading in it is kept whole; one cut short is still not the user's.
        let noted = crate::capture::with_comments("a", &[(1, "The user commented on x".into())]);
        draft(&mut m, a, b, &noted);
        send(&mut m);
        let sent = m.message_draft(2).unwrap().message();
        let user = |text: &str| Event::UserText { text: crate::transcript::Text::new(text), images: Vec::new() };
        events(&mut m, b, user(&sent));
        assert_eq!(rows(&m, b).last().unwrap().text, noted);
        events(&mut m, b, user(&sent[..sent.len() - 20]));
        assert_eq!(m.exchanges(b).next().unwrap().0, "other-agent");
        // Another session's own `SendMessage`, mid-reply: its card, and never the user's words.
        let words = crate::transcript::Text::new;
        events(&mut m, b, Event::Peer { name: words("bright-beacon"), text: words("add <set-arguments>") });
        let peer = rows(&m, b).pop().unwrap();
        assert_eq!((peer.who.as_str(), peer.status), ("From another session “bright-beacon”", None));
        assert_eq!(peer.text, "add <set-arguments>");
        assert_eq!(m.exchanges(b).next(), Some(("other-agent", "add <set-arguments>")));
        // A refused call is a call as any other.
        events(&mut m, a, start("c2"));
        events(&mut m, a, end("c2", r#"{"ok":false,"error":"no such task"}"#));
        assert_eq!(rows(&m, a).len(), 1);
    }

    /// Its row at the foot of its sender's conversation answers it: only the user's act, and only
    /// while that conversation shows it. At its own place it is drawn once answered.
    #[test]
    fn a_draft_is_answered_on_its_row_in_its_senders_conversation() {
        use crate::chat_page::{foot_rows, held_at_foot, message_row};
        let (mut m, a, b) = two();
        let of = Subject::Task(a);
        for (call, id) in [("c1", 1), ("c2", 2)] {
            draft(&mut m, a, b, "x");
            let start = Event::ToolStart {
                id: call.into(),
                parent: None,
                tool: crate::drafts::TOOL.into(),
                station: crate::activity::Station::Shell,
                label: String::new(),
                detail: Default::default(),
                diff: None,
                gist: None,
            };
            let reply = crate::transcript::Text::new(&format!(r#"{{"ok":true,"status":"pending","draft":{id}}}"#));
            events(&mut m, a, start);
            events(&mut m, a, Event::ToolEnd { id: call.into(), failed: false, output: Some(reply) });
        }
        let asks = |m: &Model| {
            foot_rows(m, &of).into_iter().filter_map(|row| row.asks).map(|a| (a.id, a.act)).collect::<Vec<_>>()
        };
        let held = |m: &Model| m.chat(&of).unwrap().transcript.items().filter(|i| held_at_foot(m, &of, i)).count();
        let decide = |draft, choice| Action::SessionSendDecide { draft, choice };
        assert_eq!((asks(&m), held(&m)), (vec![(1, Some(RowAct::Send)), (2, None)], 2), "in the order written");
        // Nor by a click that was on its way.
        assert!(sends(&m.update(decide(2, Choice::Send))).is_empty());
        assert_eq!(status(&m, 2), Some(Status::Pending));
        // Another conversation shown, or a client's: nothing.
        m.talk = Some(crate::talk::Talk { task: Subject::Task(b), ..m.talk.clone().unwrap() });
        assert!(sends(&m.update(decide(1, Choice::Send))).is_empty());
        m.talk = Some(crate::talk::Talk { task: of.clone(), open: true, ..m.talk.clone().unwrap() });
        assert!(m.update(decide(1, Choice::Send).sent_by(Origin::Socket)).is_empty());
        assert_eq!(status(&m, 1), Some(Status::Pending));
        // A sub-agent's calls shown in its place: its row is not.
        let agent = Event::ToolStart {
            id: "s1".into(),
            parent: None,
            tool: "Agent".into(),
            station: crate::activity::Station::Shell,
            label: String::new(),
            detail: Default::default(),
            diff: None,
            gist: None,
        };
        events(&mut m, a, agent);
        m.chat_mut(&of).unwrap().drilled = Some("s1".into());
        assert!(m.chat(&of).unwrap().drilled().is_some());
        assert!(sends(&m.update(decide(1, Choice::Send))).is_empty());
        m.chat_mut(&of).unwrap().drilled = None;
        assert_eq!(sends(&m.update(decide(1, Choice::Send))).len(), 1);
        m.update(decide(2, Choice::Decline));
        assert_eq!((status(&m, 1), status(&m, 2)), (Some(Status::Delivered), Some(Status::Declined)));
        assert_eq!((asks(&m).len(), held(&m)), (0, 0));
        let rows = m.chat(&of).unwrap().transcript.items().filter_map(|i| message_row(&m, &of, i)?.status).count();
        assert_eq!(rows, 2, "at their own places");
    }
}
