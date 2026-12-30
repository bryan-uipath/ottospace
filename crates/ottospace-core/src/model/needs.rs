//! What needs the person next: the tasks under Needs you in the order ⌘J walks them, those an agent
//! is stopped on first, and the agents' question cards in that order for a remote device.

use super::{Action, Model, chat};
use crate::tasks::{Group, State, Task, TaskId};

/// A question card waiting, and when it was first seen waiting (`Model::now` then).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Waiting {
    /// Whose agent asks: a member's own, though it shows on its task (`Tasks::host`).
    pub task: TaskId,
    pub ticket: u64,
    pub since: u64,
}

impl Model {
    /// ⌘J, what needs the person next: the next task's conversation.
    pub fn next_needs_you(&self) -> Action {
        Action::TaskGo { id: None }
    }

    /// The questions waiting on the person: each task whose native agent runs and shows a question
    /// card first, unless the task (or the one it is a member of) is done, put away, dismissed or snoozed.
    fn asking(&self) -> Vec<(TaskId, u64)> {
        let now = self.now;
        let free = |id: TaskId| {
            let task = self.tasks.there(id).filter(|task| task.state != State::Done);
            let snoozed = task.and_then(|task| self.back_at(task)).is_some_and(|until| until > now);
            task.is_some() && !snoozed && !self.put_away(id)
        };
        let card = |chat: &chat::Chat| {
            let id = chat.subject.task()?;
            let front = chat.transcript.cards.front()?;
            let host = self.tasks.host(id);
            let free = free(id) && (host == id || free(host) && self.tasks.open(id));
            (chat.transcript.live && chat.form().is_some() && free).then_some((id, front.ticket))
        };
        self.chats.iter().filter_map(card).collect()
    }

    /// The question cards in order: this week's focus first, then priority, then the longest waiting.
    pub(crate) fn cards_waiting(&self) -> Vec<Waiting> {
        let since = |task, ticket| {
            let seen = self.waiting.iter().find(|seen| (seen.task, seen.ticket) == (task, ticket));
            seen.map_or(self.now, |seen| seen.since)
        };
        let asking = self.asking().into_iter();
        let mut queue: Vec<Waiting> =
            asking.map(|(task, ticket)| Waiting { task, ticket, since: since(task, ticket) }).collect();
        queue.sort_by_key(|w| {
            let task = self.tasks.get(self.tasks.host(w.task));
            let priority = task.map_or(u8::MAX, |task| task.priority);
            (task.is_some_and(|task| self.out_of_focus(task)), priority, w.since, w.task)
        });
        queue
    }

    /// The Tasks inbox (`Tasks::inbox`), Needs you in this week's focus first,
    /// those the user snoozed last, then as before: P1 first, then the oldest.
    pub fn task_inbox(&self) -> Vec<(Group, &Task)> {
        let mut rows = self.tasks.inbox();
        // Stable: within each tier the inbox's own order.
        rows.sort_by_key(|(group, task)| {
            let needs = *group == Group::NeedsYou;
            (*group, needs && self.snoozed(task.id), needs && self.out_of_focus(task))
        });
        rows
    }

    /// The week has a focus and `task` is in none of its areas: by its `#project`, or its
    /// repository (a worktree counts as the repository it is of).
    fn out_of_focus(&self, task: &Task) -> bool {
        let repo = task.repo.as_deref().map(|path| {
            let at = |p: &str| std::path::Path::new(path).starts_with(p);
            let owner = self.repos.iter().find(|r| at(&r.path) || r.worktrees.iter().any(|w| at(&w.path)));
            owner.map_or(path, |r| r.path.as_str())
        });
        !self.focus.areas().is_empty() && self.focus.area_of(task.project.as_deref(), repo).is_none()
    }

    /// The task ⌘J opens: the first that needs the person, in focus first; never a snoozed one, nor a
    /// run its routine's cap folds away in the view on show (`routines::OPEN_CAP`), unless it asks.
    pub fn next_task(&self) -> Option<TaskId> {
        self.needs_you_after(None)
    }

    /// As `next_task`, but the one after task `after` (wrapping): ⌘J again moves down the stack.
    /// Those with a question, a message or a setting to answer come first.
    pub(crate) fn needs_you_after(&self, after: Option<TaskId>) -> Option<TaskId> {
        let hidden = self.runs_hidden();
        let asks = |task: &Task| self.asks_user(task.id);
        let needs = |(group, task): &(Group, &Task)| {
            // Done's own step asks before its rows are settled.
            task.undone()
                && !self.snoozed(task.id)
                && (asks(task) || *group == Group::NeedsYou && !hidden.contains(&task.id))
        };
        let mut tasks: Vec<&Task> = self.task_inbox().into_iter().filter(needs).map(|(_, task)| task).collect();
        // Stable: each in the inbox's order.
        tasks.sort_by_key(|task| !asks(task));
        let at = after.and_then(|id| tasks.iter().position(|task| task.id == id)).map_or(0, |at| at + 1);
        tasks.get(at).or_else(|| tasks.first()).map(|task| task.id)
    }

    /// Task `id`, or a member of it, has a question, a message or a setting for the user to answer.
    pub(crate) fn asks_user(&self, id: TaskId) -> bool {
        let Some(task) = self.tasks.get(id) else { return false };
        // A member's never ends its task's snooze for a time.
        let of_member = || task.snoozed_until().is_none() && self.call(id).any(|task| task.asks);
        self.waiting.iter().any(|w| self.tasks.host(w.task) == id) || task.asks || of_member()
    }

    /// After every step: the age of each waiting card is kept, and which tasks have a message or a
    /// setting to answer at their conversation's foot (`Task::asks`).
    pub(super) fn settle_asks(&mut self) {
        let asking = self.asking();
        self.waiting.retain(|seen| asking.contains(&(seen.task, seen.ticket)));
        for (task, ticket) in asking {
            if !self.waiting.iter().any(|seen| (seen.task, seen.ticket) == (task, ticket)) {
                self.waiting.push(Waiting { task, ticket, since: self.now });
            }
        }
        let mut asks: Vec<TaskId> = self.drafts_pending().iter().map(|d| d.from).collect();
        asks.extend(self.setting_asks.pending.iter().map(|p| p.task));
        asks.extend(self.move_asks.pending.iter().map(|ask| ask.task));
        asks.extend(self.todo_asks.pending.iter().map(|ask| ask.task));
        let asked = |note: &&crate::routine_board::Note| note.stage == crate::routine_board::Stage::Asked;
        asks.extend(self.routines.board.iter().filter(asked).map(|note| note.from));
        asks.retain(|task| self.foot_asks(*task));
        for task in self.tasks.all_mut() {
            task.asks = asks.contains(&task.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ask::Act;
    use crate::ask::tests::question;
    use crate::model::tests::started;
    use crate::model::{Effect, Origin};
    use crate::talk::Subject;
    use crate::tasks::Assign;
    use crate::transcript::{Event, Outcome, Text};

    /// A task whose native agent runs, its first turn over.
    fn live(m: &mut Model, title: &str, priority: u8) -> TaskId {
        m.update(Action::TaskAdd {
            title: title.into(),
            priority,
            state: State::Triaged,
            tab: None,
            assign: Assign::default(),
        });
        let id = m.tasks.list.last().map(|task| task.id).unwrap_or_default();
        started(m, Action::TaskTalk { id });
        m.update(Action::AgentStarted { task: Subject::Task(id), session: None, at: 1 }.sent_by(Origin::System));
        events(m, id, vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        id
    }

    fn events(m: &mut Model, id: TaskId, events: Vec<Event>) -> Vec<Effect> {
        m.update(Action::AgentEvents { task: Subject::Task(id), events, at: 5 }.sent_by(Origin::System))
    }

    /// Task `id`'s agent asks question `ticket`: of `options` options, single-select.
    fn asks(m: &mut Model, id: TaskId, ticket: u64, options: usize) {
        let (tool, label) = ("AskUserQuestion".to_string(), "AskUserQuestion".to_string());
        let ask = Event::Permission {
            ticket,
            tool,
            label,
            detail: Text::default(),
            len: 0,
            cut: false,
            claim: Text::default(),
            questions: vec![question(options, false)],
        };
        events(m, id, vec![Event::TurnStarted, ask]);
    }

    fn tick(m: &mut Model, at: u64) {
        m.update(Action::Tick { now: at }.sent_by(Origin::System));
    }

    /// A task and a member of it, both with an agent.
    fn call() -> (Model, TaskId, TaskId) {
        let mut m = Model::in_workspace();
        let host = live(&mut m, "login", 1);
        let member = live(&mut m, "bob", 3);
        let mut tasks: Vec<Task> = m.tasks.all().cloned().collect();
        tasks[1].member_of = Some(host);
        m.tasks.restore(tasks, 0);
        (m, host, member)
    }

    fn state(m: &Model, id: TaskId) -> Option<State> {
        m.tasks.get(id).map(Task::shown)
    }

    #[test]
    fn a_task_shows_what_its_members_ask_and_do() {
        let (mut m, host, member) = call();
        let over = || vec![Event::TurnFinished { outcome: Outcome::Completed }];
        events(&mut m, member, vec![Event::TurnStarted]);
        assert_eq!((state(&m, host), m.tasks.needs_you()), (Some(State::Running), 0), "its member works");
        // Its own turn over changes nothing meanwhile.
        events(&mut m, host, vec![Event::TurnStarted]);
        events(&mut m, host, over());
        assert_eq!(state(&m, host), Some(State::Running));
        asks(&mut m, member, 1, 2);
        assert_eq!((state(&m, host), m.next_task()), (Some(State::NeedsYou), Some(host)));
        // Withdrawn, it works on; its turn over with no other at work, the task is the user's.
        events(&mut m, member, vec![Event::PermissionClosed { ticket: 1 }]);
        assert_eq!(state(&m, host), Some(State::Running));
        events(&mut m, member, over());
        assert_eq!(state(&m, host), Some(State::NeedsYou));
        // A member asleep until its own wake is not at work: the task stays the user's.
        let wakes = Event::Wakes { slot: "wakeup".into(), at: 3_600_000, reason: Text::default() };
        events(&mut m, member, [vec![Event::TurnStarted, wakes], over()].concat());
        assert_eq!((state(&m, host), m.agents().working), (Some(State::NeedsYou), 0));
        // Done stops their agents too, and a member's news moves it nowhere.
        let effects = m.update(Action::TaskDone { id: host });
        for id in [host, member] {
            assert!(effects.contains(&Effect::StopAgent { task: Subject::Task(id) }), "{id}: {effects:?}");
        }
        events(&mut m, member, vec![Event::TurnStarted]);
        assert_eq!(state(&m, host), Some(State::Done));
    }

    /// Review: with only a member's agent up, a task's Stop agent stopped nothing.
    #[test]
    fn a_tasks_menu_stops_a_members_agent_alone() {
        let (mut m, host, member) = call();
        m.update(Action::AgentExited { task: Subject::Task(host) }.sent_by(Origin::System));
        assert!(m.can_stop(host));
        m.update(Action::ToggleSection { section: crate::model::Section::Tasks });
        m.update(Action::RowMenu { row: crate::model::ListRow::Task(host).into(), dots: None, keys: false });
        let at = m.row_menu().and_then(|(_, items)| items.iter().position(|i| *i == crate::row_menu::Item::StopAgent));
        assert!(at.is_some());
        let effects = m.update(Action::RowMenuChoose { index: at });
        assert_eq!(effects, [Effect::StopAgent { task: Subject::Task(member) }]);
        assert!(!m.can_stop(host));
    }

    #[test]
    fn dismissing_a_task_asks_while_only_a_member_runs_and_stops_it() {
        let (mut m, host, member) = call();
        m.update(Action::AgentExited { task: Subject::Task(host) }.sent_by(Origin::System));
        m.update(Action::TaskDismiss { id: host });
        assert_eq!(m.confirm.as_ref().and_then(|c| c.dismiss), Some(host));
        let effects = m.update(Action::QuitConfirm);
        assert_eq!(effects, [Effect::StopAgent { task: Subject::Task(member) }]);
        assert!(m.tasks.live(host).is_none() && m.tasks.there(member).is_none());
    }

    /// Only a member runs: a client's dismissal would ask the user over their window.
    #[test]
    fn a_client_dismisses_no_task_whose_member_runs() {
        let (mut m, host, _) = call();
        m.update(Action::AgentExited { task: Subject::Task(host) }.sent_by(Origin::System));
        m.update(Action::ToggleSection { section: crate::model::Section::Tasks });
        m.list = m.list_rows().iter().position(|row| *row == crate::model::ListRow::Task(host));
        assert_eq!(m.selected_task(), Some(host));
        for action in [Action::TaskDismiss { id: host }, Action::RowDismiss { id: host }, Action::ListDismiss] {
            let refusal = |origin| m.refusal(&action, origin);
            assert_eq!(refusal(Origin::Socket), Some(crate::agents::USERS_ALONE), "{action:?}");
            assert_eq!(refusal(Origin::User), None, "{action:?}");
        }
        m.update(Action::TaskDismiss { id: host }.sent_by(Origin::Socket));
        assert!(m.confirm.is_none());
    }

    /// What its members do never moves its own state, so the user's moves stand and their undo is whole.
    #[test]
    fn a_hold_a_dismissal_and_a_timed_snooze_stand_through_a_call() {
        let over = || vec![Event::TurnFinished { outcome: Outcome::Completed }];
        let (mut m, host, member) = call();
        events(&mut m, member, vec![Event::TurnStarted]);
        m.update(Action::TaskHold { id: host });
        assert_eq!(state(&m, host), Some(State::Parked));
        events(&mut m, member, over());
        m.update(Action::TaskUndo);
        assert_eq!(state(&m, host), Some(State::NeedsYou), "no member works any more");
        // A member's question: still snoozed, and the snooze's undo is there.
        events(&mut m, member, vec![Event::TurnStarted]);
        m.now = 1;
        m.update(Action::TaskSnooze { id: host, until: 9_000 });
        asks(&mut m, member, 1, 2);
        assert_eq!((m.tasks.get(host).and_then(Task::group), m.next_task()), (None, None));
        m.update(Action::TaskUndo);
        assert_eq!(m.next_task(), Some(host));
        // Dismissed, its agent's end brings it back not.
        m.update(Action::TaskDismiss { id: host });
        m.update(Action::QuitConfirm);
        for id in [host, member] {
            m.update(Action::AgentExited { task: Subject::Task(id) }.sent_by(Origin::System));
        }
        assert!(m.tasks.live(host).is_none());
    }

    /// Snooze is offered by what wakes it, and ⌘↵ stops no member at work.
    #[test]
    fn a_tasks_snooze_and_done_key_know_its_members() {
        let (mut m, host, member) = call();
        m.update(Action::TaskTalk { id: host });
        let snooze = |m: &Model| m.finish(&Subject::Task(host)).map(|buttons| buttons.snooze);
        assert!(m.done_key().is_some());
        events(&mut m, member, vec![Event::TurnStarted]);
        assert_eq!((snooze(&m), m.done_key()), (Some(true), None));
        asks(&mut m, member, 1, 2);
        assert_eq!((snooze(&m), m.done_key()), (Some(false), None));
        // Done, a phone's late answer to the member finds no question.
        let run = m.remote_cards()[0].run;
        m.update(Action::TaskDone { id: host });
        assert!(m.remote_answer_check(member, 1, run, &[vec![0]]).is_err());
    }

    /// A routine's run waits for its call: no verdict is read while a member asks or works.
    #[test]
    fn a_runs_verdict_is_read_once_its_call_is_over() {
        let (mut m, host, member) = call();
        m.tasks.list[0].routine = Some("nightly".into());
        let reads = |effects: Vec<Effect>| effects.iter().any(|e| matches!(e, Effect::RoutineVerdictRead { .. }));
        let over = || vec![Event::TurnFinished { outcome: Outcome::Completed }];
        events(&mut m, member, vec![Event::TurnStarted]);
        events(&mut m, host, vec![Event::TurnStarted]);
        assert!(!reads(events(&mut m, host, over())));
        asks(&mut m, member, 1, 2);
        assert!(!reads(events(&mut m, member, vec![Event::PermissionClosed { ticket: 1 }])));
        assert!(reads(events(&mut m, member, over())));
        // A member's setting to answer, then gone: the call is over with it.
        let propose = Action::SettingPropose {
            task: member,
            key: "opacity".into(),
            value: "0.8".into(),
            why: "see through".into(),
            current: None,
            now: 10,
        };
        m.update(propose.sent_by(Origin::Socket));
        assert_eq!((m.tasks.needs_you(), m.asks_user(host)), (1, true));
        assert!(m.routine_at_work("nightly"), "no second run beside it");
        let revision = m.setting_asks.pending[0].revision;
        m.setting_asks.take(revision);
        assert!(reads(m.update(Action::Tick { now: 11 }.sent_by(Origin::System))));
        assert!(!m.routine_at_work("nightly"));
        // At work again, a verdict read late waits; the routine's stop is every member's.
        events(&mut m, member, vec![Event::TurnStarted]);
        let normal = Some(r#"{"level":"normal"}"#.to_string());
        m.update(Action::RoutineVerdict { task: host, text: normal, report: None }.sent_by(Origin::System));
        assert_eq!(state(&m, host), Some(State::Running));
        m.update(Action::AgentExited { task: Subject::Task(host) }.sent_by(Origin::System));
        assert!(m.routine_stoppable("nightly"));
        let effects = m.update(Action::RoutineStop { name: "nightly".into() });
        assert!(effects.contains(&Effect::StopAgent { task: Subject::Task(member) }), "{effects:?}");
    }

    /// "Until it needs me" wakes for a member's question too.
    #[test]
    fn a_snoozed_task_wakes_for_its_members_question() {
        let (mut m, host, member) = call();
        events(&mut m, member, vec![Event::TurnStarted]);
        m.update(Action::TaskAwait { id: host, until: None });
        assert!(m.snoozed(host));
        m.update(Action::AgentExited { task: Subject::Task(host) }.sent_by(Origin::System));
        assert!(m.snoozed(host), "its member works still");
        asks(&mut m, member, 1, 2);
        assert_eq!((m.snoozed(host), m.next_task()), (false, Some(host)));
    }

    #[test]
    fn a_members_question_is_answered_to_it_and_shows_and_ranks_as_its_task() {
        let (mut m, host, member) = call();
        let other = live(&mut m, "cache", 2);
        asks(&mut m, other, 1, 2);
        asks(&mut m, member, 1, 2);
        let cards = m.remote_cards();
        let rows: Vec<_> = cards.iter().map(|c| (c.task, c.host, c.title.as_str())).collect();
        assert_eq!(rows, [(member, host, "login"), (other, other, "cache")], "the task's P1, not the member's P3");
        assert_eq!(m.remote_answer_check(member, 1, cards[0].run, &[vec![0]]), Ok(()));
        assert!(m.asks_user(host));
        // The user's snooze on the task puts it off, its state as it was.
        m.now = 1;
        m.update(Action::TaskSnooze { id: host, until: 9_000 });
        assert_eq!((state(&m, host), m.remote_cards().len()), (Some(State::NeedsYou), 1));
        // Its member's question answered from a device: the task's snooze ends.
        let run = cards[0].run;
        let answer = Action::RemoteAnswer { task: member, ticket: 1, run, answers: vec![vec![0]] };
        let grants = crate::model::remote::Grants { read: true, answer: true, ..Default::default() };
        m.update(answer.sent_by(Origin::Remote(grants)));
        assert_eq!(m.tasks.get(host).and_then(|t| t.snoozed_until()), None);
    }

    /// Two tasks waiting on a question, the second of higher priority; the user on a terminal.
    fn two() -> (Model, TaskId, TaskId) {
        let mut m = Model::in_workspace();
        let a = live(&mut m, "login", 3);
        let b = live(&mut m, "cache", 1);
        tick(&mut m, 1_000);
        asks(&mut m, a, 1, 2);
        tick(&mut m, 2_000);
        asks(&mut m, b, 1, 3);
        (m, a, b)
    }

    fn queue(m: &Model) -> Vec<TaskId> {
        m.cards_waiting().into_iter().map(|w| w.task).collect()
    }

    fn talk(m: &Model) -> Option<TaskId> {
        m.talk.as_ref().filter(|talk| talk.open).and_then(|talk| talk.task.task())
    }

    #[test]
    fn the_queue_is_priority_then_the_longest_waiting() {
        let (mut m, a, b) = two();
        assert_eq!(queue(&m), [b, a], "P1 before P3");
        let c = live(&mut m, "docs", 1);
        tick(&mut m, 3_000);
        asks(&mut m, c, 1, 2);
        assert_eq!(queue(&m), [b, c, a], "two P1: the one waiting longest first");
    }

    /// ⌘J: the tasks with a question first, each in its conversation, then the rest of Needs you.
    #[test]
    fn cmd_j_goes_to_each_question_then_to_what_else_needs_you() {
        let (mut m, a, b) = two();
        // A P1 that finished its turn: Needs you, but no agent is stopped on the user.
        let c = live(&mut m, "docs", 1);
        assert_eq!(m.tasks.get(c).and_then(Task::group), Some(Group::NeedsYou));
        m.update(Action::TaskTalk { id: c });
        let mut went = Vec::new();
        for _ in 0..3 {
            m.update(m.next_needs_you());
            went.push(talk(&m));
        }
        assert_eq!(went, [Some(b), Some(a), Some(c)]);
        // Its conversation closed over what it asks: ⌘J opens it, not the next.
        m.update(Action::TaskTalk { id: a });
        m.update(Action::TalkToggle);
        assert_eq!(talk(&m), None);
        m.update(m.next_needs_you());
        assert_eq!(talk(&m), Some(a));
        m.update(Action::TaskTalk { id: c });
        // Answered where it is: the next.
        m.update(m.next_needs_you());
        assert_eq!(talk(&m), Some(b));
        m.update(Action::TalkAsk { card: m.card_id(&Subject::Task(b), 1), act: Act::Number { n: 1 } });
        m.update(Action::TalkAsk { card: m.card_id(&Subject::Task(b), 1), act: Act::Submit });
        assert_eq!((queue(&m), m.next_task()), (vec![a], Some(a)));
    }

    /// Task `id` is of project `project`; this week's focus is that project.
    fn in_focus(m: &mut Model, id: TaskId, project: &str) {
        if let Some(task) = m.tasks.list.iter_mut().find(|t| t.id == id) {
            task.project = Some(project.into());
        }
        m.update(Action::SetWeek { week: "2026-W48".into() }.sent_by(Origin::System));
        let area = crate::focus::Area { name: "Login rewrite".into(), projects: vec![project.into()], repos: vec![] };
        m.focus.set(&[area], crate::focus::SetBy::User, 1);
    }

    #[test]
    fn this_weeks_focus_comes_first() {
        let (mut m, a, b) = two();
        assert_eq!(queue(&m), [b, a], "no focus: P1 first");
        in_focus(&mut m, a, "atlas");
        assert_eq!(queue(&m), [a, b], "login is in focus: before the P1 out of it");
        assert_eq!(m.next_task(), Some(a));
        let rows = m.task_list_rows(crate::model::TasksView::State, true);
        let place = |id| rows.iter().position(|r| *r == crate::list::ListRow::Task(id));
        assert!(place(a) < place(b), "{rows:?}");
    }

    #[test]
    fn a_task_in_a_worktree_is_in_its_repositorys_area() {
        let (mut m, a, b) = two();
        m.repos = vec![crate::repos::Repo {
            name: "app".into(),
            path: "/code/app".into(),
            branch: None,
            worktrees: vec![crate::repos::Worktree {
                name: "w".into(),
                path: "/wt/app/w".into(),
                branch: None,
                locked: false,
            }],
        }];
        if let Some(task) = m.tasks.list.iter_mut().find(|t| t.id == a) {
            task.repo = Some("/wt/app/w".into());
        }
        m.update(Action::SetWeek { week: "2026-W48".into() }.sent_by(Origin::System));
        let area = crate::focus::Area { name: "App".into(), projects: vec![], repos: vec!["/code/app".into()] };
        m.focus.set(&[area], crate::focus::SetBy::User, 1);
        assert_eq!(queue(&m), [a, b]);
    }

    /// A working agent that proposes a setting: its task needs the user, and ⌘J opens its
    /// conversation, out of a sub-agent's view, with the row to answer on show.
    #[test]
    fn a_task_with_a_setting_to_answer_needs_the_user_and_cmd_j_lands_on_it() {
        let mut m = Model::in_workspace();
        let (a, b) = (live(&mut m, "login", 3), live(&mut m, "cache", 1));
        events(&mut m, a, vec![Event::TurnStarted]);
        assert_eq!(m.tasks.get(a).and_then(Task::group), Some(Group::Running));
        m.update(Action::TaskTalk { id: b });
        let propose = Action::SettingPropose {
            task: a,
            key: "opacity".into(),
            value: "0.8".into(),
            why: "see through".into(),
            current: None,
            now: 10,
        };
        m.update(propose.sent_by(Origin::Socket));
        assert_eq!(m.tasks.get(a).and_then(Task::group), Some(Group::NeedsYou));
        m.update(m.next_needs_you());
        let revision = m.setting_asks.pending[0].revision;
        assert!(talk(&m) == Some(a) && m.setting_row_on_show(revision));
        m.update(Action::SettingDecline { revision });
        assert_eq!(m.tasks.get(a).and_then(Task::group), Some(Group::Running));
    }
}
