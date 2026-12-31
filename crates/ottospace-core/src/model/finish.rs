//! How a conversation's task ends: ✓ Done, the task is finished, its agent stopped (mid-turn too);
//! Snooze, the agent keeps working and the task is off the drawer's rail until the next thing that
//! needs the user: a turn's end, a question, or the agent's exit.
//! Only the user's own click or key does any of it. Design: `docs/ai/done.md`.

use serde::Serialize;

use super::{Action, Effect, Envelope, Model, Origin, Owner};
use crate::notice::{self, Notice};
use crate::talk::Subject;
use crate::tasks::{State, TaskId};
use crate::transcript::{Entry, View};

/// Why a client's Done, Snooze or Undo is refused.
pub const USERS_ALONE: &str = "only the user marks a task done or puts it away";
/// Why a client's press of "Done · <task>"'s New task here is refused: the notice is the user's.
pub const NEW_TASK_USERS: &str = "only the user takes New task here";
/// Why Done kept the task's own worktree, when it was not git that said.
pub const KEPT_TERMINAL: &str = "Kept the worktree: a terminal is in it";
pub const KEPT_TASK: &str = "Kept the worktree: another task works in it";

/// Why Done keeps the task's own worktree, before git is asked.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kept {
    Task,
    Terminal,
}

impl Kept {
    /// The Done line's words, after Done.
    fn said(self) -> &'static str {
        match self {
            Kept::Task => KEPT_TASK,
            Kept::Terminal => KEPT_TERMINAL,
        }
    }

    /// Done's tip's reason, before it: "Keeps worktree fix-login: <reason>".
    fn reason(self) -> &'static str {
        match self {
            Kept::Task => "another task works in it",
            Kept::Terminal => "a terminal is in it",
        }
    }
}
/// Why a client's word on the day is refused.
pub const DAY_SHELLS: &str = "only Taloplex says when the day began";
/// Why a client's report of a worktree removed is refused.
pub const SHELLS_ALONE: &str = "only Taloplex says what git did with a worktree";
/// How long "Done · <task>" offers its Undo, in milliseconds: as every other Undo.
pub const DONE_MS: u64 = crate::tasks::NOTICE_MS;

/// The tasks the user put away and the Done that may be taken back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Finishing {
    /// Done or snoozed by the user (or parked by an older build's Later): off the rail, never in
    /// front, until they open it again.
    pub(crate) away: Vec<TaskId>,
    /// Those of `away` snoozed: back at the next thing that needs the user.
    pub(crate) snoozed: Vec<Snooze>,
    pub offer: Option<DoneOffer>,
    /// The worktrees an Undo asked git to add back, as asked: their answer opens nothing.
    pub(crate) readding: Vec<String>,
    /// The worktrees Done asked git to remove, by task: only their answer counts.
    pub(crate) removing: Vec<(TaskId, String)>,
    /// The workspaces whose default fell back to the repository when a task's worktree went.
    pub(crate) fell_back: Vec<(TaskId, Vec<crate::workbook::WorkbookId>)>,
    /// Done tasks opened again whose worktree git adds back: their session goes on once it is.
    pub(crate) resume: Vec<TaskId>,
    /// The calls whose members' worktrees were asked to go before the mediator starts (`rounds`).
    pub(crate) cleaned: Vec<TaskId>,
    /// The members Done stopped: each one's worktree goes once its agent has, never under it.
    pub(crate) leaving: Vec<TaskId>,
}

/// A task the user snoozed. `worked`: its agent has worked since; `mark`: the first item of its
/// conversation after the snooze, so a reply in it is news even when a whole turn came at once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Snooze {
    pub(crate) task: TaskId,
    pub(crate) worked: bool,
    mark: u64,
    /// Snoozed until this time (ms since 1970): only it wakes the task, not its agent's news.
    pub(crate) until: Option<u64>,
}

/// "Done · <task>" on the toast, with Undo, until `until` (ms since 1970).
#[derive(Clone, Debug, PartialEq)]
pub struct DoneOffer {
    pub task: TaskId,
    pub title: String,
    /// Its state before: what Undo gives back.
    pub(crate) before: State,
    pub until: u64,
    /// Why its own worktree was kept: "Kept the worktree: 3 uncommitted changes".
    pub kept: Option<String>,
    /// Its call's members' that were kept, and why: "Kept bob's worktree: 3 uncommitted changes".
    pub(crate) members: Vec<String>,
    /// Its own workspace left the row with it (`Some`: whether it was on show): Undo brings it back.
    pub(crate) hid: Option<bool>,
    /// That workspace's entry in Workspaces, deleted with it (its file too): Undo adds it back.
    pub(crate) book: Option<crate::workbook::Workbook>,
}

/// What a task's conversation header offers at its right end, given its agent (`Model::finish`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Buttons {
    /// ✓ Done: always, but while its agent stops. Mid-turn it stops the turn too.
    pub done: bool,
    /// Snooze: while its agent or a member's runs (working, or idle and waiting on something of its own).
    pub snooze: bool,
    /// Cancel: while it waits, never started (`Model::cancels`).
    pub cancel: bool,
}

impl Model {
    /// True if the user put the task away (Done or Snooze) and has not opened it since.
    pub fn put_away(&self, id: TaskId) -> bool {
        self.finish.away.contains(&id)
    }

    /// True if the user snoozed the task and it has not needed them since, or their reply to it waits for room.
    pub fn snoozed(&self, id: TaskId) -> bool {
        self.put_off(id) || self.reply_in_line(id)
    }

    fn put_off(&self, id: TaskId) -> bool {
        self.finish.snoozed.iter().any(|snooze| snooze.task == id)
    }

    /// When the user's snooze of the task in its header ends, if they gave it a time.
    pub fn snooze_until(&self, id: TaskId) -> Option<u64> {
        self.finish.snoozed.iter().find(|snooze| snooze.task == id).and_then(|snooze| snooze.until)
    }

    /// When a snoozed task is back: the later of its row's snooze and its header's, the one that hides it.
    pub(crate) fn back_at(&self, task: &crate::tasks::Task) -> Option<u64> {
        task.snoozed_until().max(self.snooze_until(task.id))
    }

    /// The header's snoozes for a time, kept across a restart: each task and its time.
    pub(crate) fn timed_snoozes(&self) -> Vec<(TaskId, u64)> {
        self.finish.snoozed.iter().filter_map(|snooze| Some((snooze.task, snooze.until?))).collect()
    }

    /// Those snoozes read back: put away until their time.
    pub(crate) fn restore_snoozes(&mut self, snoozes: Vec<(TaskId, u64)>) {
        for (task, until) in snoozes {
            if !self.finish.away.contains(&task) {
                self.finish.away.push(task);
            }
            self.finish.snoozed.push(Snooze { task, worked: false, mark: 0, until: Some(until) });
        }
    }

    /// The person's message or answer to a snoozed task ends its snooze, header's and row's: they
    /// took it up again, so it is under Running, not Later.
    pub(crate) fn end_snooze(&mut self, subject: &Subject) {
        // A member's is the snooze of the task it shows as.
        let Some(id) = subject.task().map(|id| self.tasks.host(id)) else { return };
        if self.put_off(id) || self.tasks.get(id).is_some_and(|t| t.snoozed_until().is_some()) {
            self.bring_back(id);
            // One held too is back as its agent is: at work, not needing them.
            self.chat_state(&Subject::Task(id));
        }
    }

    /// A native turn runs, a background task it started does, or it wakes itself later: it goes on.
    fn native_turn(&self, subject: &Subject) -> bool {
        self.chat(subject).is_some_and(|chat| {
            let t = &chat.transcript;
            t.live && (t.turn.is_some() || t.goes_on())
        })
    }

    /// True if its agent is at work: a native turn runs, or in a terminal its task is Running.
    pub(super) fn works(&self, subject: &Subject) -> bool {
        self.native_turn(subject) || (self.talk_view(subject) != View::Native && self.talk_working(subject))
    }

    /// The header's Snooze and Done, for a live task that is not done. None while its agent stops;
    /// no Snooze with no agent running, on a task held by hand (parked), nor while it asks: that
    /// needs the user now.
    pub fn finish(&self, subject: &Subject) -> Option<Buttons> {
        let task = self.tasks.live(subject.task()?)?;
        if task.state == State::Done {
            return None;
        }
        let ending = self.is_ending(subject);
        let asks = self.chat(subject).is_some_and(|chat| !chat.transcript.cards.is_empty()) || self.foot_asks(task.id);
        let asks = asks || self.call_needs(task.id);
        let snooze = !ending && self.call_runs(task.id) && task.state != State::Parked && !asks;
        Some(Buttons { done: !ending, snooze, cancel: self.cancels(task.id) })
    }

    /// The task waits (captured or on hold) and never started: Cancel takes it off the list, with Undo.
    pub fn cancels(&self, id: TaskId) -> bool {
        let waits = |task: &crate::tasks::Task| matches!(task.state, State::Captured | State::Parked);
        self.tasks.live(id).is_some_and(waits) && self.never_started(id) && !self.call_runs(id)
    }

    /// Its agent, or one of its call's, runs and was not asked to stop: its row's menu offers Stop agent.
    pub(crate) fn can_stop(&self, id: TaskId) -> bool {
        let up = |id| self.agent_runs(&Subject::Task(id)) && !self.is_ending(&Subject::Task(id));
        let any = self.call_waits(id) || up(id) || self.call(id).any(|task| up(task.id));
        self.tasks.live(id).is_some() && any
    }

    /// ⌘↵ in the conversation: its Done, while its agent and its members' idle. Mid-turn ⌘↵ sends now: a second
    /// press must not stop the turn it just went into; the header's Done does.
    pub fn done_key(&self) -> Option<Action> {
        let id = self.talk.as_ref().filter(|talk| talk.open && talk.keys)?.task.task()?;
        self.key_finishes(id).then_some(Action::TaskDone { id })
    }

    /// ⌘↵ in the conversation of a task never started: its Start agent, over the limit too, never its Done.
    pub fn start_key(&self) -> Option<Action> {
        let id = self.talk.as_ref().filter(|talk| talk.open && talk.keys)?.task.task()?;
        self.key_starts(id).then_some(Action::TalkStart)
    }

    /// Whether ⌘↵ in task `id`'s conversation starts it: its Start says the key.
    pub fn key_starts(&self, id: TaskId) -> bool {
        self.unbegun(id) && self.resumes(&Subject::Task(id)) == Some(false)
    }

    /// Task `id`, no call's, never started: ⌘↵ is never its Done, though nothing here can start it.
    fn unbegun(&self, id: TaskId) -> bool {
        self.never_started(id) && self.tasks.host(id) == id && self.call(id).next().is_none()
    }

    /// Whether ⌘↵ in task `id`'s conversation is its Done: its Done says the key. Not while it sends what is
    /// written or waits (`talk_sends`), nor while its agent is on its way: a second press of the start.
    pub fn key_finishes(&self, id: TaskId) -> bool {
        let subject = Subject::Task(id);
        let comes = self.worktree_making(id)
            || self.starting.iter().any(|(of, _)| *of == subject)
            || self.awaiting.contains(&subject)
            || self.finish.resume.contains(&id)
            || self.resume_reads.contains(&id);
        let sends = self.talk.as_ref().is_some_and(|talk| talk.task == subject) && self.talk_sends();
        let idle = !self.call_waits(id)
            && !self.works(&subject)
            && !self.call(id).any(|task| self.works(&Subject::Task(task.id)));
        idle && !comes && !sends && !self.unbegun(id) && self.finish(&subject).is_some_and(|buttons| buttons.done)
    }

    /// The seal of the user's Done plays on while its task is done and put away: an Undo, or the
    /// task opened again, ends it at once.
    pub fn seal_plays(&self, id: TaskId) -> bool {
        self.put_away(id) && self.tasks.live(id).is_some_and(|t| t.state == State::Done)
    }

    /// The Done line offers New task here: its task's workspace is the one on show.
    pub fn done_here(&self) -> bool {
        self.finish.offer.as_ref().is_some_and(|offer| self.task_space(offer.task) == *self.space())
    }

    /// The user's New task here, while offered, is the new-task box opened (⌘N). Anyone else's
    /// stays as sent, and is refused (`Model::refusal`); one not offered does nothing.
    pub(crate) fn done_new_task(&self, sent: Envelope) -> Envelope {
        match sent.action {
            Action::DoneNewTask if sent.origin == Origin::User && self.done_here() => {
                Action::OpenCompose { text: String::new() }.sent_by(sent.origin)
            }
            _ => sent,
        }
    }

    /// "Done · <task>" while its Undo is offered.
    pub fn done_notice(&self) -> Option<Notice> {
        let offer = self.finish.offer.as_ref()?;
        let kept = offer.kept.iter().chain(&offer.members).map(|kept| format!(" · {kept}")).collect::<String>();
        Some(Notice { kind: notice::Kind::Undo, text: format!("Done · {}{kept}", offer.title) })
    }

    /// The task of conversation pane `pane`, if done, whoever said so: with its conversation not
    /// shown, the pane says so and offers Undo.
    pub fn done_pane(&self, pane: super::PaneId) -> Option<TaskId> {
        match self.pane(pane).map(|p| &p.kind) {
            Some(super::Kind::Conversation { subject }) => {
                subject.task().filter(|id| self.tasks.live(*id).is_some_and(|t| t.state == State::Done))
            }
            _ => None,
        }
    }

    /// Which saying of `card` this is, of those the core times: an Undo's end, when the editor's note came.
    pub fn notice_which(&self, card: &Notice) -> u64 {
        let until = match card.kind {
            notice::Kind::Editor => self.editor_note.as_ref().map(|(_, at)| *at),
            _ if self.done_notice().as_ref() == Some(card) => self.finish.offer.as_ref().map(|offer| offer.until),
            _ if self.archived_notice().as_ref() == Some(card) => self.archived.as_ref().map(|gone| gone.until),
            _ => self.workbooks.offer_until(),
        };
        until.unwrap_or_default()
    }

    /// How much of the time of the Undo `card` offers is left at `now`, 1 to 0. None: it offers none.
    pub fn undo_left(&self, card: &Notice, now: u64) -> Option<f32> {
        let (until, lasts) = if self.done_notice().as_ref() == Some(card) {
            (self.finish.offer.as_ref()?.until, DONE_MS)
        } else if self.archived_notice().as_ref() == Some(card) {
            (self.archived.as_ref()?.until, crate::tasks::NOTICE_MS)
        } else if self.workbooks.notice().as_ref() == Some(card) {
            (self.workbooks.offer_until()?, crate::tasks::NOTICE_MS)
        } else {
            return None;
        };
        Some((until.saturating_sub(now) as f32 / lasts as f32).min(1.))
    }

    pub(crate) fn finish_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        match action {
            Action::TaskDone { id } => {
                let subject = Subject::Task(id);
                let Some(task) = self.tasks.live(id).filter(|t| t.state != State::Done) else { return };
                let (before, title) = (task.state, task.title.clone());
                // Its conversation is on show: the seal plays there.
                let shown = self.talk.as_ref().is_some_and(|talk| talk.open && talk.task == subject);
                // Done ends a Later: else, its agent stopped, the snooze would wake it, off the
                // put-away list though done.
                self.finish.snoozed.retain(|snooze| snooze.task != id);
                self.put_task_away(id, State::Done, effects);
                // Its workspace first: a terminal of it in the worktree has closed by then.
                let (hid, book) = self.close_done_space(id, effects).unzip();
                let kept = self.remove_worktree(id, effects);
                let members = self.members_clean(id, true, effects);
                let until = self.now.saturating_add(DONE_MS);
                let book = book.flatten();
                self.finish.offer = Some(DoneOffer { task: id, title, before, until, kept, members, hid, book });
                // Its workspace gone from view: what needs the user next is on show instead, as ⌘J
                // would. The seal plays over what is on show now, closed or not.
                let closed = hid == Some(true);
                if closed {
                    self.act(self.next_needs_you(), effects);
                }
                if closed || shown {
                    effects.push(Effect::Seal { task: id, closed });
                }
            }
            Action::TaskDoneAsked { id, running } => {
                // The question is ottospace's own UI: a live window would cover it.
                self.leave(effects);
                self.confirm = Some(super::Confirm { running, done: Some(id), ..Default::default() });
            }
            Action::TaskAwait { id, until } => {
                let Some(title) = self.tasks.live(id).filter(|t| t.state != State::Done).map(|t| t.title.clone())
                else {
                    return;
                };
                if !self.finish(&Subject::Task(id)).is_some_and(|b| b.snooze) {
                    return;
                }
                let subject = Subject::Task(id);
                let worked = self.works(&subject) || self.call_works(id);
                let last = self.chat(&subject).and_then(|chat| chat.transcript.items().last().map(|item| item.id));
                let until = until.filter(|at| *at > self.now);
                self.finish.snoozed.retain(|snooze| snooze.task != id);
                let mark = last.map_or(0, |id| id + 1);
                self.finish.snoozed.push(Snooze { task: id, worked, mark, until });
                self.set_aside(id, effects);
                let back = match until {
                    Some(until) => format!("back {}", crate::tasks::back(until, self.now)),
                    None => "back when it needs you".into(),
                };
                effects.push(Effect::Told { text: format!("Snoozed · {title}: {back}") });
            }
            Action::DoneUndo => {
                let Some(offer) = self.finish.offer.take() else { return };
                if self.tasks.live(offer.task).is_some_and(|t| t.state == State::Done) {
                    self.undo_done(offer.task, Some(offer), effects);
                }
            }
            Action::DoneBack { pane } => {
                let Some(id) = self.done_pane(pane) else { return };
                // Another task's offer stays on the toast.
                let offer = self.finish.offer.take_if(|offer| offer.task == id);
                self.undo_done(id, offer, effects);
                self.act(Action::Focus { pane }, effects);
            }
            Action::WorktreeRemoved { task: Some(task), path, kept, changes } => {
                self.worktree_removed(task, &path, kept, changes, effects)
            }
            Action::WorktreeRemoved { task: None, path, kept, .. } => self.worktree_deleted(&path, kept, effects),
            _ => {}
        }
    }

    /// Done task `id` back as it was before, as `offer` kept it; its offer over, it needs the user.
    fn undo_done(&mut self, id: TaskId, offer: Option<DoneOffer>, effects: &mut Vec<Effect>) {
        let (before, hid, book) = offer.map_or((State::NeedsYou, None, None), |o| (o.before, o.hid, o.book));
        // Done mid-turn stopped its agent: the turn is over, the task needs the user.
        let before = if before == State::Running { State::NeedsYou } else { before };
        self.tasks.set_state(id, before);
        self.finish.away.retain(|task| *task != id);
        let tasks = &self.tasks;
        self.finish.leaving.retain(|task| tasks.host(*task) != id);
        if let Some(book) = book {
            self.workbooks.add(book);
        }
        self.readd_worktree(id, effects);
        match hid {
            Some(true) => self.open_space(Owner::Task { id }, effects),
            Some(false) => self.add_space(&Owner::Task { id }),
            None => {}
        }
        self.set_front(id);
        // Back where it was: the drawer on it, if its workspace is the one on show.
        if self.task_space(id) == *self.space() {
            if let Some(talk) = &mut self.talk {
                talk.open = true;
            }
            self.drawer_open = true;
        }
    }

    /// The user's ↵ or click on a task put away, dismissed or done: it is a task like any other
    /// again. True if it was done: its session is gone on with.
    pub(super) fn revive(&mut self, id: TaskId, effects: &mut Vec<Effect>) -> bool {
        let away = self.put_away(id);
        self.finish.away.retain(|task| *task != id);
        if self.tasks.get(id).is_some_and(|task| task.dismissed) {
            self.tasks.show(id);
        }
        let Some(state) = self.tasks.live(id).map(|t| t.state) else { return false };
        let done = state == State::Done;
        if done || (away && state == State::Parked) {
            self.tasks.set_state(id, State::NeedsYou);
        }
        // Its own worktree, removed by its Done: back first, then its session goes on there.
        if done && self.readd_worktree(id, effects) {
            self.finish.resume.push(id);
            return false;
        }
        if self.finish.offer.as_ref().is_some_and(|offer| offer.task == id) {
            self.finish.offer = None;
        }
        done
    }

    /// Its agent stops (as Stop stops it), it is `state`, off the rail, and the next task of its
    /// workspace is in front; the drawer folds into the rail.
    fn put_task_away(&mut self, id: TaskId, state: State, effects: &mut Vec<Effect>) {
        self.stop_call(id, effects);
        self.tasks.set_state(id, state);
        self.set_aside(id, effects);
    }

    /// A routine run whose verdict is `normal`, or one an earlier run's alert speaks for (or `normal`
    /// cleared): done, its agent stopped, off the rail, with no
    /// Undo offered. Its conversation on show stays so, the run kept on the rail as done: put
    /// away, its space would move the drawer on (`follow_space`) under the user.
    pub(super) fn verdict_done(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        // A note it leaves a routine waits for the user first (`verdict_waited`).
        if self.board_asks(id).next().is_some() {
            return;
        }
        // As Done's: a Later ends, else its agent stopped would wake it.
        self.finish.snoozed.retain(|snooze| snooze.task != id);
        self.stop_call(id, effects);
        self.tasks.set_state(id, State::Done);
        if !self.talk.as_ref().is_some_and(|talk| talk.open && talk.task == Subject::Task(id)) {
            self.set_aside(id, effects);
        }
    }

    /// Run `id`'s last note answered: its `normal` verdict, held for it, makes it done now.
    pub(crate) fn verdict_waited(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        let normal = |t: &&crate::tasks::Task| {
            t.state == State::NeedsYou && t.verdict.as_ref().is_some_and(|v| v.level == crate::routines::Level::Normal)
        };
        if self.tasks.live(id).filter(normal).is_some() && self.run_over(id) {
            self.verdict_done(id, effects);
        }
    }

    /// Done would close the task's workspace: the one made for it (with its own worktree,
    /// `Made::own`, or one git still makes), no other task there not done. Never one it joined.
    fn done_closes(&self, id: TaskId) -> bool {
        let of = Owner::Task { id };
        let done = |t: &TaskId| *t == id || self.tasks.get(*t).is_none_or(|t| !t.undone());
        let alone = self.task_space(id) == of && self.members(&of).iter().all(done);
        let making = self.making.iter().any(|making| making.task == id && !making.bug);
        let made = making || self.tasks.get(id).and_then(|t| t.made.as_ref()).is_some_and(|made| made.own);
        alone && made && self.shown_spaces().iter().any(|space| space.of == of)
    }

    /// The user's Done: what the workspace it closes runs, if anything (`running` of its panes).
    pub(super) fn done_asks(&self, id: TaskId, mut running: Vec<super::Running>) -> Option<Vec<super::Running>> {
        let panes = self.closing_panes(id);
        running.retain(|r| panes.contains(&r.pane));
        // An owned window with unsaved changes is asked about too, as its own close would.
        let edited = |pane: &&super::PaneId| self.edited.contains(pane);
        let unsaved = panes.iter().filter(edited).map(|pane| {
            let name = match self.pane(*pane).map(|p| &p.kind) {
                Some(super::Kind::App { name, .. }) => format!("{name}, unsaved changes"),
                _ => "unsaved changes".into(),
            };
            super::Running { pane: *pane, program: Some(name), background: false }
        });
        running.extend(unsaved.collect::<Vec<_>>());
        running.extend(self.unsaved_rows(&panes));
        let live = self.tasks.live(id).is_some_and(|t| t.state != State::Done);
        (live && self.done_closes(id) && !running.is_empty()).then_some(running)
    }

    /// The panes Done closes with the task's workspace: none if it stays.
    fn closing_panes(&self, id: TaskId) -> Vec<super::PaneId> {
        if !self.done_closes(id) {
            return Vec::new();
        }
        let of = Owner::Task { id };
        let tabs = self.tabs.iter().zip(self.tab_panes());
        tabs.filter(|(tab, _)| tab.space == of).flat_map(|(_, panes)| panes).collect()
    }

    /// Done closes the task's workspace (`done_closes`): off the row, its tabs and panes closed,
    /// its workbook off Workspaces (the shell deletes its file). `Some`: whether it was on show, and
    /// the workbook, for Undo.
    fn close_done_space(
        &mut self,
        id: TaskId,
        effects: &mut Vec<Effect>,
    ) -> Option<(bool, Option<crate::workbook::Workbook>)> {
        if !self.done_closes(id) {
            return None;
        }
        let of = Owner::Task { id };
        let at = self.shown_spaces().iter().position(|space| space.of == of)?;
        let shown = *self.space() == of;
        self.hide_space(Some(at), effects);
        // What was open in it ends with the task: asked first if a terminal ran something.
        while let Some(at) = (0..self.tabs.len()).find(|at| self.tabs[*at].space == of && *at != self.active) {
            self.close_background_tab(at, effects);
        }
        let book = self.workbooks.bound_to(id).and_then(|book| self.workbooks.take(book));
        Some((shown, book))
    }

    /// Off the rail, the next task of its workspace in front, the drawer folded. Its agent as it is.
    fn set_aside(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        let subject = Subject::Task(id);
        let of = self.task_space(id);
        let was_front = self.front(&of) == Some(id);
        if !self.finish.away.contains(&id) {
            self.finish.away.push(id);
        }
        let next = self.members(&of).into_iter().filter(|t| !self.put_away(*t)).min_by_key(|t| self.urgency(*t));
        if let Some(next) = next.filter(|_| was_front) {
            self.set_front(next);
        }
        let shown = self.talk.as_ref().is_some_and(|talk| talk.task == subject);
        if shown {
            self.talk_keys(false, effects);
            if let Some(talk) = &mut self.talk {
                talk.open = false;
            }
            self.drawer_open = false;
        }
    }

    /// After every step: a task put away is one still there, in the state it was put away in
    /// or whatever its runner said since. The offer ends with its task.
    pub(super) fn settle_finish(&mut self) {
        // One whose state anyone changed since (a runner's report, a client's) is news: back on the rail.
        // A snoozed one is news at the next thing that needs the user: a question, its agent's
        // end, or, once it has worked since, its work over.
        let mut snoozed = std::mem::take(&mut self.finish.snoozed);
        let mut woke = Vec::new();
        snoozed.retain_mut(|snooze| {
            if let Some(until) = snooze.until {
                let sleeps = self.now < until && self.tasks.live(snooze.task).is_some();
                if !sleeps {
                    woke.push(snooze.task);
                }
                return sleeps;
            }
            let subject = Subject::Task(snooze.task);
            let running =
                self.tasks.live(snooze.task).is_some_and(|t| t.state == State::Running) || self.call_works(snooze.task);
            let chat = self.chat(&subject).map(|chat| &chat.transcript);
            let replied = chat.is_some_and(|t| {
                t.items()
                    .rev()
                    .take_while(|item| item.id >= snooze.mark)
                    .any(|item| matches!(item.entry, Entry::Assistant { .. }))
            });
            snooze.worked |= running || replied;
            let asks = chat.is_some_and(|t| !t.cards.is_empty())
                || self.foot_asks(snooze.task)
                || self.call_needs(snooze.task);
            // Opened since (a preview), still snoozed: only its agent's news wakes it.
            let sleeps = self.call_runs(snooze.task) && !asks && (running || !snooze.worked);
            if !sleeps {
                woke.push(snooze.task);
            }
            sleeps
        });
        // Woken, whatever its state says now (a report of done or parked with its agent still on).
        let tasks = &self.tasks;
        let kept = |id: &TaskId, state: State| {
            !woke.contains(id)
                && (matches!(state, State::Done | State::Parked) || snoozed.iter().any(|snooze| snooze.task == *id))
        };
        self.finish.away.retain(|id| tasks.live(*id).is_some_and(|t| kept(id, t.state)));
        self.finish.snoozed = snoozed;
        let gone = self
            .finish
            .offer
            .as_ref()
            .is_some_and(|offer| tasks.live(offer.task).is_none_or(|t| t.state != State::Done));
        if gone {
            self.finish.offer = None;
        }
    }

    /// Done's step for the task's own worktree (`Task::made`), still listed: removed (git refuses
    /// a dirty one: `WorktreeRemoved` says), unless another task works there or a terminal is in
    /// it, which keeps it. The repository's own checkout and a worktree it did not make are never
    /// touched. `Some`: why it was kept.
    pub(super) fn remove_worktree(&mut self, id: TaskId, effects: &mut Vec<Effect>) -> Option<String> {
        let (made, kept) = self.done_worktree(id)?;
        if let Some(why) = kept {
            return Some(why.said().into());
        }
        // The user's delete of it is at git already, or this removal.
        if self.deleting.iter().any(|d| d.path == made.path) || self.removing(&made.path).is_some() {
            return None;
        }
        self.finish.removing.push((id, made.path.clone()));
        effects.push(Effect::RemoveWorktree {
            task: Some(id),
            repo: made.repo,
            path: made.path,
            branch: Some(made.branch),
            force: false,
        });
        None
    }

    /// "Remove this worktree?" still asks: its task is done, its own worktree still listed.
    pub(super) fn discardable(&self, id: TaskId) -> bool {
        self.tasks.get(id).is_some_and(|t| t.state == State::Done) && self.done_worktree(id).is_some()
    }

    /// Yes to "Remove this worktree?": git removes the done task's own with `--force`, unless a
    /// terminal went into it since, or another task works there now.
    pub(super) fn discard_worktree(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        if self.tasks.get(id).is_none_or(|t| t.state != State::Done) {
            return;
        }
        let Some((made, kept)) = self.done_worktree(id) else { return };
        if let Some(why) = kept {
            return effects.push(Effect::Notice { text: why.said().into() });
        }
        if self.deleting.iter().any(|d| d.path == made.path) || self.removing(&made.path).is_some() {
            return;
        }
        if let Some(offer) = self.finish.offer.as_mut().filter(|offer| offer.task == id) {
            offer.kept = None;
        }
        self.finish.removing.push((id, made.path.clone()));
        let branch = Some(made.branch);
        effects.push(Effect::RemoveWorktree { task: Some(id), repo: made.repo, path: made.path, branch, force: true });
    }

    /// The task's own worktree Done would remove, still listed on its branch, and why Done would
    /// keep it instead: another task works there, or a terminal is in it. `None`: none to remove.
    fn done_worktree(&self, id: TaskId) -> Option<(crate::tasks::Made, Option<Kept>)> {
        let made = self.tasks.get(id)?.made.clone().filter(|made| !made.removed)?;
        self.own_worktree(&made)?;
        // Listed, on its own branch: one the user made in its place since, or switched, is not its.
        let mut listed = self.repos.iter().filter(|r| r.path == made.repo).flat_map(|r| &r.worktrees);
        if !listed.any(|w| w.path == made.path && w.branch.as_deref() == Some(made.branch.as_str())) {
            return None;
        }
        let inside = |dir: &str| crate::sessions::below(dir, &made.path);
        // Its own members with no worktree of theirs have its place, and never start there.
        let working =
            |t: &&crate::tasks::Task| t.id != id && t.member_of != Some(id) && !t.dismissed && t.state != State::Done;
        let others = self.tasks.all().filter(working).any(|t| self.task_worktree(t.id).is_some_and(inside));
        let kept = if others {
            Some(Kept::Task)
        } else if self.terminal_in_but(&made.path, &self.closing_panes(id)) {
            Some(Kept::Terminal)
        } else {
            None
        };
        Some((made, kept))
    }

    /// Done's tip: what Done does, and with the task's worktree, before the user presses it.
    /// e.g. "I'm done: stop the agent, finish the task · Removes worktree fix-login, unless it has changes · ⌘↵".
    pub fn done_tip(&self, id: TaskId) -> String {
        let key = if self.key_finishes(id) { " · ⌘↵" } else { "" };
        format!("{}{key}", self.done_does(id))
    }

    fn done_does(&self, id: TaskId) -> String {
        let closes = if self.done_closes(id) { " · Closes its workspace" } else { "" };
        let tip = format!("I'm done: stop the agent, finish the task{closes}");
        if let Some((made, kept)) = self.done_worktree(id) {
            return match kept {
                Some(why) => format!("{tip} · Keeps worktree {}: {}", made.branch, why.reason()),
                None => format!("{tip} · Removes worktree {}, unless it has changes", made.branch),
            };
        }
        // Git still makes it: Done removes it once made (`late_worktree`).
        if let Some(making) = self.making.iter().find(|making| making.task == id && !making.bug) {
            return format!("{tip} · Removes worktree {} once made, unless it has changes", making.branch);
        }
        // A worktree it works in, never touched: one it made, changed since (its branch switched,
        // the worktrees folder moved), or one it did not make.
        let Some((_, tree)) = self.task_worktree(id).and_then(|path| self.linked_worktree(path)) else {
            return tip;
        };
        let made = self.tasks.get(id).and_then(|t| t.made.as_ref()).is_some_and(|m| !m.removed && m.path == tree.path);
        let why = if made { "no longer as the task made it" } else { "the task did not make it" };
        format!("{tip} · Keeps worktree {}: {why}", tree.label())
    }

    /// What git did with Done's removal: gone (the list is read again; a workspace whose default
    /// it was falls back to its repository), or kept, and why.
    fn worktree_removed(
        &mut self,
        id: TaskId,
        path: &str,
        kept: Option<String>,
        changes: usize,
        effects: &mut Vec<Effect>,
    ) {
        let Some(at) = self.finish.removing.iter().position(|(task, asked)| *task == id && asked == path) else {
            return;
        };
        self.finish.removing.remove(at);
        let Some(made) = self.tasks.get(id).and_then(|t| t.made.clone()).filter(|made| made.path == path) else {
            return;
        };
        if self.tasks.host(id) != id {
            return self.member_removed(id, made, kept, effects);
        }
        // Kept: the Done line says why. Its line gone (an Undo, its time up): git's answer is no
        // act of the user's, so no notice.
        if let Some(why) = kept {
            let Some(offer) = self.finish.offer.as_mut().filter(|offer| offer.task == id) else { return };
            offer.kept = Some(why);
            // Kept for its changes, the user's Done just now: whether they go too is theirs to say.
            let done = self.tasks.get(id).is_some_and(|t| t.state == State::Done);
            if changes > 0 && done && self.confirm.is_none() {
                // The question is ottospace's own UI: a live window would cover it.
                self.leave(effects);
                let discard = super::Discard { task: id, changes, at: self.now };
                self.confirm = Some(super::Confirm { discard: Some(discard), ..Default::default() });
            }
            return;
        }
        if let Some(task) = self.tasks.get_mut(id) {
            task.made = Some(crate::tasks::Made { removed: true, ..made.clone() });
        }
        let books = self.workbooks.default_gone(path, &made.repo);
        self.finish.fell_back.retain(|(task, _)| *task != id);
        self.finish.fell_back.push((id, books));
        effects.push(Effect::ReadRepos);
        // Undone, or opened again, while git removed it: added back at once.
        if self.tasks.get(id).is_some_and(|t| t.state != State::Done) {
            self.readd_worktree(id, effects);
        }
    }

    /// What git did with a member's: gone, or kept, which its task's Done line says. No question: its
    /// changes are the mediator's to have read, and its tab's to look at.
    fn member_removed(
        &mut self,
        id: TaskId,
        made: crate::tasks::Made,
        kept: Option<String>,
        effects: &mut Vec<Effect>,
    ) {
        let host = self.tasks.host(id);
        if let Some(why) = kept {
            let said = self.member_kept(id, &why);
            if let Some(offer) = self.finish.offer.as_mut().filter(|offer| offer.task == host) {
                offer.members.push(said);
            }
            return;
        }
        self.workbooks.default_gone(&made.path, &made.repo);
        if let Some(task) = self.tasks.get_mut(id) {
            task.made = Some(crate::tasks::Made { removed: true, ..made });
        }
        effects.push(Effect::ReadRepos);
    }

    /// The task's own worktree made after its Done (git was still at it): removed as Done would.
    pub(super) fn late_worktree(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        // A member's, its call over meanwhile: nothing was made in it.
        if self.tasks.host(id) != id {
            if !self.call_waits(self.tasks.host(id)) {
                self.remove_worktree(id, effects);
            }
            return;
        }
        if self.put_away(id) && self.tasks.get(id).is_some_and(|t| t.state == State::Done) {
            let kept = self.remove_worktree(id, effects);
            if let Some(offer) = self.finish.offer.as_mut().filter(|offer| offer.task == id) {
                offer.kept = kept;
            }
        }
    }

    /// A removal of the task's own worktree is asked for and not answered yet.
    pub(super) fn removing(&self, path: &str) -> Option<&crate::tasks::Made> {
        let (id, _) = self.finish.removing.iter().find(|(_, p)| p == path)?;
        self.tasks.get(*id)?.made.as_ref()
    }

    /// The worktrees folder, if the task's record names the place the box makes for its repository
    /// and branch (`worktree_dir`), git's `path` that same place (the setting is resolved), of a
    /// listed repository, on a branch git takes. The record is read from the tasks folder, maybe
    /// a shared notes repository: its own `root` is not trusted, the setting is.
    fn own_worktree(&self, made: &crate::tasks::Made) -> Option<String> {
        let root = self.repo_dirs.worktrees.clone()?;
        let listed = self.repos.iter().any(|r| r.path == made.repo);
        let branch = crate::repos::check_branch(&made.branch).is_ok();
        let at = made.asked == crate::repos::worktree_dir(&root, &made.repo, &self.repos, &made.branch);
        (at && made.path == made.asked && listed && branch).then_some(root)
    }

    /// Undo of a Done that removed its worktree: git adds it back on its branch, where it was.
    /// True if one is asked for. Only in the worktrees folder the setting names now.
    pub(super) fn readd_worktree(&mut self, id: TaskId, effects: &mut Vec<Effect>) -> bool {
        let Some(made) = self.tasks.get(id).and_then(|t| t.made.clone()).filter(|made| made.removed) else {
            return false;
        };
        let Some(root) = self.own_worktree(&made) else { return false };
        if self.finish.readding.contains(&made.asked) {
            return true;
        }
        self.finish.readding.push(made.asked.clone());
        let crate::tasks::Made { repo, branch, asked, .. } = made;
        effects.push(Effect::AddWorktree {
            repo,
            branch,
            path: asked,
            root,
            fresh: false,
            there: false,
            restore: true,
            from: None,
        });
        true
    }

    /// A made worktree gone: its repository listed, it is not among that one's.
    pub(super) fn unlisted_tree(&self, made: &crate::tasks::Made) -> bool {
        let repo = self.repos.iter().find(|repo| repo.path == made.repo);
        repo.is_some_and(|repo| repo.worktrees.iter().all(|tree| tree.path != made.path))
    }

    /// The user's Resume of a task whose own worktree went outside ottospace (a lander's
    /// `git worktree remove`): git adds it back where it was, and its session goes on there
    /// (`readded`). True if one is asked for.
    pub(super) fn regain_worktree(&mut self, id: TaskId, effects: &mut Vec<Effect>) -> bool {
        // A session to go on with: a new one starts as asked, in a folder that is there or not.
        let task = self.tasks.get(id).filter(|t| t.session.is_some());
        let Some(made) = task.and_then(|t| t.made.clone()) else { return false };
        // Also after a failed add back.
        if !self.unlisted_tree(&made) {
            return false;
        }
        let set = |m: &mut Self, made: crate::tasks::Made| {
            if let Some(task) = m.tasks.get_mut(id) {
                task.made = Some(made);
            }
        };
        set(self, crate::tasks::Made { removed: true, ..made.clone() });
        let asked = self.readd_worktree(id, effects);
        match asked {
            true if !self.finish.resume.contains(&id) => self.finish.resume.push(id),
            true => {}
            // Not ours to add back (`own_worktree`): its record as it was.
            false => set(self, made),
        }
        asked
    }

    /// Git's answer for a worktree asked for at `asked`: true if an Undo asked for it. Added
    /// (`WorktreeAdded`), its task's again; it opens nothing.
    /// Its workspaces' default is the worktree again, and a task opened again goes on with its session.
    pub(super) fn readded(&mut self, asked: &str, added: bool, effects: &mut Vec<Effect>) -> bool {
        let Some(at) = self.finish.readding.iter().position(|a| a == asked) else { return false };
        self.finish.readding.remove(at);
        let of = self.tasks.all().find(|t| t.made.as_ref().is_some_and(|made| made.asked == asked));
        let Some((id, made)) = of.and_then(|t| Some((t.id, t.made.clone()?))) else { return true };
        let resumes = self.finish.resume.contains(&id);
        self.finish.resume.retain(|task| *task != id);
        if !added {
            if resumes {
                self.reply_holds(&Subject::Task(id));
            }
            return true;
        }
        if let Some(task) = self.tasks.get_mut(id) {
            task.made = Some(crate::tasks::Made { removed: false, ..made.clone() });
        }
        if let Some(at) = self.finish.fell_back.iter().position(|(task, _)| *task == id) {
            let (_, books) = self.finish.fell_back.remove(at);
            self.workbooks.default_back(&books, &made.repo, &made.path);
        }
        // Put away again (Done, Later) while git added it back: no resume.
        let resumes = resumes && !self.put_away(id);
        let subject = Subject::Task(id);
        let start = self.agent_start(&subject).filter(|_| resumes && !self.agent_runs(&subject));
        let start = start.filter(|(start, _)| matches!(start, crate::agents::Start::Resume { .. }));
        if let Some(start) = start {
            // Its session not listed: read first, as any resume; `SessionRead` goes on with it if idle.
            self.read_before_resume(&subject, true, effects);
            if !self.awaiting.contains(&subject) {
                self.launch(subject, start, None, effects);
            }
        }
        true
    }

    /// × on the bar over "Done · <task>": the offer ends.
    pub(super) fn done_dismiss(&mut self, text: &str) {
        if self.done_notice().is_some_and(|said| said.text == text) {
            self.finish.offer = None;
        }
    }

    pub(super) fn finish_tick(&mut self, now: u64) {
        self.finish.offer = self.finish.offer.take().filter(|offer| offer.until > now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Confirm;
    use crate::model::chat::Primary;
    use crate::model::rail::RailItem;
    use crate::model::tests::started;
    use crate::transcript::{Event, Outcome, Text};

    /// The tasks of the workspace on show that ⌘⌥] / ⌘⌥[ step through: not put away, done only in
    /// front (the rail's, which is drawn no more).
    fn rail(m: &Model) -> Vec<RailItem> {
        let front = m.front(m.space());
        let done = |id: &TaskId| m.tasks.get(*id).is_some_and(|task| task.state == State::Done);
        let shown = |id: &TaskId| (Some(*id) == front || !done(id)) && !m.put_away(*id);
        m.space_tasks(m.space()).into_iter().filter(shown).map(|id| RailItem::Task { id }).collect()
    }

    /// One task whose native agent answered and idles, its conversation shown with the keyboard.
    fn idle() -> Model {
        let mut m = Model::default();
        let assign = crate::tasks::Assign::default();
        m.update(Action::TaskAdd { title: "fix login".into(), priority: 3, state: State::Triaged, tab: None, assign });
        started(&mut m, Action::TaskTalk { id: 1 });
        let session = Some("8f14e45f-ceea-467f-a8d3-0242ac130003".into());
        m.update(Action::AgentStarted { task: Subject::Task(1), session, at: 1 }.sent_by(Origin::System));
        replied(&mut m);
        m
    }

    fn events(m: &mut Model, events: Vec<Event>) -> Vec<Effect> {
        m.update(Action::AgentEvents { task: Subject::Task(1), events, at: 5 }.sent_by(Origin::System))
    }

    fn replied(m: &mut Model) {
        let text = Event::Text { text: Text::new("Fixed: the redirect keeps the cookie.") };
        events(m, vec![Event::TurnStarted, text, Event::TurnFinished { outcome: Outcome::Completed }]);
    }

    fn state(m: &Model, id: TaskId) -> Option<State> {
        m.tasks.get(id).map(|t| t.state)
    }

    const ONE: Subject = Subject::Task(1);

    #[test]
    fn done_on_an_idle_task_stops_its_agent_seals_it_and_undo_brings_it_back() {
        let mut m = idle();
        assert_eq!(m.finish(&ONE), Some(Buttons { done: true, snooze: true, cancel: false }));
        assert_eq!((rail(&m), m.done_key()), (vec![RailItem::Task { id: 1 }], Some(Action::TaskDone { id: 1 })));
        let effects = m.update(Action::TaskDone { id: 1 });
        assert_eq!(effects, [Effect::StopAgent { task: ONE }, Effect::Seal { task: 1, closed: false }]);
        assert_eq!((state(&m, 1), m.put_away(1), rail(&m)), (Some(State::Done), true, vec![]));
        // No conversation in front; the workspace stays on the row, with no task in front.
        assert!(m.talk.is_none());
        assert_eq!((m.front(m.space()), m.space().clone()), (None, crate::model::Owner::Task { id: 1 }));
        assert_eq!(m.done_notice().map(|n| (n.kind, n.text)), Some((notice::Kind::Undo, "Done · fix login".into())));
        // Its stopping agent's last word moves it nowhere.
        events(&mut m, vec![Event::Exited { code: Some(0), signal: None, details: false }]);
        m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
        assert_eq!(state(&m, 1), Some(State::Done));
        // Undo: as it was, in front, its conversation open in its pane; its agent is not started again.
        assert!(m.seal_plays(1));
        assert_eq!(m.update(Action::DoneUndo), []);
        assert!(!m.seal_plays(1), "an Undo ends the seal");
        assert_eq!(
            (state(&m, 1), m.put_away(1), rail(&m)),
            (Some(State::NeedsYou), false, vec![RailItem::Task { id: 1 }])
        );
        let open = m.talk.as_ref().is_some_and(|talk| talk.open) && m.talk_pane(&ONE).is_some();
        assert_eq!((open, m.done_notice()), (true, None));
        assert_eq!(m.composer_button(), Some(Primary::Resume));
    }

    /// Task 495: an ended conversation that ↵ goes on with takes a message shown or not (a kept
    /// pane's composer draws its draft).
    #[test]
    fn an_ended_resumable_conversation_takes_a_message_shown_or_not() {
        let mut m = idle();
        m.update(Action::TaskDone { id: 1 });
        events(&mut m, vec![Event::Exited { code: Some(0), signal: None, details: false }]);
        m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
        m.update(Action::DoneUndo);
        assert_eq!(m.composer_button(), Some(Primary::Resume));
        assert!(m.draft_open(&ONE) && m.shown_draft_chat().is_some());
        // Not the shown conversation now: still open to a message.
        if let Some(talk) = m.talk.as_mut() {
            talk.open = false;
        }
        assert!(m.draft_open(&ONE) && m.shown_draft_chat().is_none());
        assert!(!m.draft_open(&Subject::Task(2)), "no conversation");
    }

    #[test]
    fn the_offer_to_take_done_back_lasts_six_seconds_or_until_dismissed() {
        let mut m = idle();
        m.update(Action::Tick { now: 10_000 }.sent_by(Origin::System));
        m.update(Action::TaskDone { id: 1 });
        assert_eq!(m.next_due(), Some(10_000 + DONE_MS));
        m.update(Action::Tick { now: 10_000 + DONE_MS - 1 }.sent_by(Origin::System));
        assert!(m.done_notice().is_some());
        m.update(Action::Tick { now: 10_000 + DONE_MS }.sent_by(Origin::System));
        assert_eq!(m.done_notice(), None);
        m.update(Action::DoneUndo);
        assert_eq!(state(&m, 1), Some(State::Done), "its time is up");
        // A second one, dismissed by its ×.
        let mut m = idle();
        m.update(Action::TaskDone { id: 1 });
        let text = m.done_notice().map(|n| n.text).unwrap_or_default();
        m.update(Action::NoticeDismiss { notice: notice::Kind::Undo, text });
        assert_eq!(m.done_notice(), None);
    }

    #[test]
    fn done_mid_turn_stops_the_turn_and_its_agent() {
        let mut m = idle();
        events(&mut m, vec![Event::TurnStarted]);
        assert_eq!(m.finish(&ONE), Some(Buttons { done: true, snooze: true, cancel: false }));
        assert!(m.turn_stops(&ONE));
        assert_eq!(m.done_key(), None, "⌘↵ mid-turn sends now: a second press stops nothing");
        let effects = m.update(Action::TaskDone { id: 1 });
        assert!(effects.contains(&Effect::StopAgent { task: ONE }), "{effects:?}");
        assert_eq!((state(&m, 1), m.put_away(1), rail(&m)), (Some(State::Done), true, vec![]));
        // Undo: its turn was stopped with it, so it needs the user, not running.
        m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
        m.update(Action::DoneUndo);
        assert_eq!((state(&m, 1), m.put_away(1)), (Some(State::NeedsYou), false));
    }

    /// The shell reads a short turn whole, in one step: its reply still wakes a snooze.
    #[test]
    fn a_snoozed_idle_agents_whole_turn_in_one_step_brings_it_back() {
        let mut m = idle();
        m.update(Action::TaskAwait { id: 1, until: None });
        replied(&mut m);
        assert_eq!((m.put_away(1), rail(&m)), (false, vec![RailItem::Task { id: 1 }]));
    }

    /// A state reported while snoozed (done, by a client) ends the snooze: never away with its agent on.
    #[test]
    fn a_state_reported_while_snoozed_ends_it() {
        let mut m = idle();
        events(&mut m, vec![Event::TurnStarted]);
        m.update(Action::TaskAwait { id: 1, until: None });
        m.update(Action::TaskSetState { id: 1, state: State::Done }.sent_by(Origin::System));
        assert_eq!((m.put_away(1), m.snoozed(1)), (false, false));
    }

    #[test]
    fn snooze_while_a_turn_runs_keeps_its_agent_and_the_turns_end_brings_it_back() {
        let mut m = idle();
        events(&mut m, vec![Event::TurnStarted]);
        let effects = m.update(Action::TaskAwait { id: 1, until: None });
        assert!(!effects.iter().any(|e| matches!(e, Effect::StopAgent { .. })), "{effects:?}");
        assert_eq!((m.put_away(1), rail(&m), m.agent_runs(&ONE)), (true, vec![], true));
        assert_eq!(state(&m, 1), Some(State::Running));
        let text = Event::Text { text: Text::new("Merged.") };
        events(&mut m, vec![text, Event::TurnFinished { outcome: Outcome::Completed }]);
        assert_eq!(
            (m.put_away(1), rail(&m), state(&m, 1)),
            (false, vec![RailItem::Task { id: 1 }], Some(State::NeedsYou))
        );
    }

    /// Snoozed for a time: its turn's end does not wake it; the time does.
    #[test]
    fn snooze_for_a_time_sleeps_through_its_news_until_then() {
        let mut m = idle();
        m.update(Action::Tick { now: 10_000 }.sent_by(Origin::System));
        events(&mut m, vec![Event::TurnStarted]);
        let effects = m.update(Action::TaskAwait { id: 1, until: Some(20_000) });
        assert!(
            effects.iter().any(|e| matches!(e, Effect::Told { text } if text.ends_with(": back in 1m"))),
            "{effects:?}"
        );
        assert_eq!((m.put_away(1), m.snooze_until(1)), (true, Some(20_000)));
        let text = Event::Text { text: Text::new("Merged.") };
        events(&mut m, vec![text, Event::TurnFinished { outcome: Outcome::Completed }]);
        assert_eq!((m.put_away(1), m.needs_you()), (true, 0), "its news waits for its time");
        m.update(Action::Tick { now: 20_000 }.sent_by(Origin::System));
        assert_eq!((m.put_away(1), rail(&m), m.needs_you()), (false, vec![RailItem::Task { id: 1 }], 1));
    }

    /// Task 587: the user's message to a task snoozed for a time takes it up again: Running, not
    /// Later. Opening it, or its agent's own turn, does not.
    #[test]
    fn the_users_message_ends_a_snooze() {
        use crate::tasks::Heading;
        let heading = |m: &Model| m.task_places().first().map(|p| p.heading);
        let until = 9_000_000;
        for (header, working) in [(true, false), (true, true), (false, false), (false, true)] {
            let mut m = idle();
            m.update(Action::Tick { now: 10_000 }.sent_by(Origin::System));
            if working {
                events(&mut m, vec![Event::TurnStarted]);
            }
            m.update(match header {
                true => Action::TaskAwait { id: 1, until: Some(until) },
                false => Action::RowSnooze { id: 1, until },
            });
            m.update(Action::TaskTalk { id: 1 });
            assert_eq!(heading(&m), Some(Heading::Later), "a preview: header {header}, working {working}");
            let edit = crate::edit::Edit::Replace { range: None, text: "carry on".into() };
            m.update(Action::FieldEdit { edit });
            m.update(Action::TalkSend);
            assert_eq!(heading(&m), Some(Heading::Running), "header {header}, working {working}");
            assert_eq!((m.put_away(1), rail(&m)), (false, vec![RailItem::Task { id: 1 }]));
        }
        // Held, then snoozed, mid-turn: at work once written to, not needing the user.
        let mut m = idle();
        m.update(Action::Tick { now: 10_000 }.sent_by(Origin::System));
        events(&mut m, vec![Event::TurnStarted]);
        m.update(Action::TaskHold { id: 1 });
        m.update(Action::RowSnooze { id: 1, until });
        m.update(Action::TaskTalk { id: 1 });
        let edit = crate::edit::Edit::Replace { range: None, text: "carry on".into() };
        m.update(Action::FieldEdit { edit });
        m.update(Action::TalkSend);
        assert_eq!(heading(&m), Some(Heading::Running), "held");
        // Snoozed again, its message still queued: an empty ↵ sends nothing, so it stays snoozed.
        m.update(Action::RowSnooze { id: 1, until });
        m.update(Action::TalkSend);
        assert_eq!(heading(&m), Some(Heading::Later), "nothing sent");
        // Its agent's own turn (a background task's news) leaves it snoozed.
        let mut m = idle();
        m.update(Action::Tick { now: 10_000 }.sent_by(Origin::System));
        m.update(Action::TaskAwait { id: 1, until: Some(until) });
        events(&mut m, vec![Event::TurnStarted]);
        assert_eq!(heading(&m), Some(Heading::Later));
    }

    /// A row's snooze and a header's both: the task is back at the later, and says so.
    #[test]
    fn a_rows_and_a_headers_snooze_say_the_later_time() {
        let mut m = idle();
        m.update(Action::Tick { now: 10_000 }.sent_by(Origin::System));
        m.update(Action::TaskAwait { id: 1, until: Some(10_000 + 3 * 3_600_000) });
        m.update(Action::RowSnooze { id: 1, until: 10_000 + 3_600_000 });
        let task = m.tasks.get(1).cloned().expect("task 1");
        assert_eq!(m.back_at(&task), Some(10_000 + 3 * 3_600_000));
    }

    /// Snooze's menu: until it needs you, or for a time; only the user's.
    #[test]
    fn snoozes_menu_picks_how_long() {
        use crate::row_menu::{For, Item, MenuOf, SNOOZE_FOR};
        let mut m = idle();
        m.update(Action::Tick { now: 10_000 }.sent_by(Origin::System));
        let open = Action::RowMenu { row: MenuOf::Snooze(1), dots: None, keys: false };
        assert!(m.update(open.clone().sent_by(Origin::Socket)).is_empty());
        assert_eq!(m.row_menu(), None, "a client opens none");
        m.update(open);
        let items = m.row_menu().map(|(_, items)| items).unwrap_or_default();
        assert_eq!(items, SNOOZE_FOR.map(Item::Snooze));
        assert_eq!(m.menu_label(Item::Snooze(For::Tomorrow)), "Tomorrow 09:00");
        m.update(Action::RowMenuChoose { index: Some(1) });
        assert_eq!((m.row_menu(), m.put_away(1)), (None, true));
        assert_eq!(m.snooze_until(1), Some(10_000 + 3_600_000));
        // Until it needs you: no time.
        let mut m = idle();
        m.update(Action::RowMenu { row: MenuOf::Snooze(1), dots: None, keys: true });
        m.update(Action::RowMenuChoose { index: None });
        assert_eq!((m.snoozed(1), m.snooze_until(1)), (true, None));
    }

    /// A row's Snooze menu: times alone; its pick snoozes the row as its button did.
    #[test]
    fn a_rows_snooze_menu_picks_a_time() {
        use crate::row_menu::{Item, MenuOf, ROW_SNOOZE_FOR};
        let mut m = idle();
        m.update(Action::Tick { now: 10_000 }.sent_by(Origin::System));
        m.update(Action::ToggleSection { section: crate::model::Section::Tasks });
        m.update(Action::RowMenu { row: MenuOf::RowSnooze(1), dots: None, keys: false });
        let items = m.row_menu().map(|(_, items)| items).unwrap_or_default();
        assert_eq!(items, ROW_SNOOZE_FOR.map(Item::Snooze));
        assert_eq!(m.row_menu_action(Some(1)), Some(Action::RowSnooze { id: 1, until: 10_000 + 3 * 3_600_000 }));
        m.update(Action::RowMenuChoose { index: Some(1) });
        let task = m.tasks.get(1).cloned().expect("task 1");
        assert_eq!((m.row_menu(), task.snoozed_until()), (None, Some(10_000 + 3 * 3_600_000)));
        // Done while it is open: it offers nothing, so it closes.
        m.update(Action::RowMenu { row: MenuOf::RowSnooze(2), dots: None, keys: false });
        m.update(Action::TaskSetState { id: 2, state: crate::tasks::State::Done }.sent_by(Origin::Socket));
        assert_eq!(m.row_menu(), None);
    }

    /// Idle, waiting on work of its own (a background review): Snooze waits for its next turn's end.
    #[test]
    fn snooze_on_an_idle_agent_waits_for_its_next_turn() {
        let mut m = idle();
        assert_eq!(m.finish(&ONE), Some(Buttons { done: true, snooze: true, cancel: false }));
        m.update(Action::TaskAwait { id: 1, until: None });
        assert_eq!((m.put_away(1), state(&m, 1)), (true, Some(State::NeedsYou)), "no news yet");
        events(&mut m, vec![Event::TurnStarted]);
        assert!(m.put_away(1), "at work: still snoozed");
        replied(&mut m);
        assert_eq!((m.put_away(1), rail(&m)), (false, vec![RailItem::Task { id: 1 }]));
    }

    /// Snoozed, still Needs you: last under its heading, and ⌘J opens another first.
    #[test]
    fn a_snoozed_task_goes_to_the_bottom_of_needs_you() {
        let mut m = idle();
        let assign = crate::tasks::Assign::default();
        m.update(Action::TaskAdd { title: "ask".into(), priority: 3, state: State::NeedsYou, tab: None, assign });
        let needs = |m: &Model| {
            let rows = m.task_inbox().into_iter().filter(|(g, _)| *g == crate::tasks::Group::NeedsYou);
            rows.map(|(_, t)| t.id).collect::<Vec<_>>()
        };
        assert_eq!((needs(&m), m.next_task()), (vec![1, 2], Some(1)));
        m.update(Action::TaskAwait { id: 1, until: None });
        assert_eq!((needs(&m), m.next_task()), (vec![2, 1], Some(2)));
        // The user's click previews it: still snoozed, still last, until its agent's news.
        m.update(Action::TaskTalk { id: 1 });
        assert_eq!((m.snoozed(1), needs(&m)), (true, vec![2, 1]));
        replied(&mut m);
        assert_eq!((m.snoozed(1), needs(&m)), (false, vec![1, 2]));
    }

    /// ⌘J on a task that needs you moves on to the next one, not the same again; past the last, the first.
    #[test]
    fn cmd_j_again_moves_down_the_needs_you_stack() {
        let mut m = idle();
        for title in ["two", "three"] {
            let assign = crate::tasks::Assign::default();
            m.update(Action::TaskAdd { title: title.into(), priority: 3, state: State::NeedsYou, tab: None, assign });
        }
        let shown = |m: &Model| m.talk.as_ref().and_then(|t| t.task.task());
        let mut went = vec![];
        for _ in 0..4 {
            m.update(m.next_needs_you());
            went.push(shown(&m));
        }
        // Task 1 on show (`idle`): 2, 3, then back round.
        assert_eq!(went, [Some(2), Some(3), Some(1), Some(2)]);
        // `task_pop` (a socket's) still names the first.
        assert_eq!(m.next_task(), Some(1));
    }

    /// Snoozed, in sight: under Later, saying when it is back, until its agent's news or its time.
    #[test]
    fn a_snoozed_task_is_listed_under_later_with_when_it_is_back() {
        use crate::tasks::Heading;
        let mut m = idle();
        let assign = crate::tasks::Assign::default();
        m.update(Action::TaskAdd { title: "ask".into(), priority: 3, state: State::NeedsYou, tab: None, assign });
        let shown = |m: &Model, now| {
            let sections = m.task_sections(now);
            let rows =
                |s: &crate::tasks::TaskSection| s.rows.iter().map(|r| (r.id, r.fact.clone())).collect::<Vec<_>>();
            sections.iter().map(|s| (s.heading, rows(s))).collect::<Vec<_>>()
        };
        m.update(Action::TaskAwait { id: 1, until: None });
        m.update(Action::RowSnooze { id: 2, until: 3_600_000 });
        let snoozed = vec![(2, Some("back in 1h".to_string())), (1, Some("when it needs you".to_string()))];
        assert_eq!((shown(&m, 0), m.needs_you(), m.agents().needs_you), ([(Heading::Later, snoozed)].to_vec(), 0, 0));
        // ⌘J opens neither; the card says where it is.
        let card = m.card(2, 0).map(|c| c.state);
        assert_eq!((m.next_task(), card), (None, Some("Later")));
        replied(&mut m);
        let needs = |id| (Heading::NeedsYou, vec![(id, None)]);
        assert_eq!(shown(&m, 0), [needs(1), (Heading::Later, vec![(2, Some("back in 1h".to_string()))])]);
        m.update(Action::Tick { now: 3_600_000 }.sent_by(Origin::System));
        assert_eq!(shown(&m, 3_600_000), [(Heading::NeedsYou, vec![(1, None), (2, None)])]);
    }

    /// Snoozed and captured tasks share Later, by When, each row saying it.
    #[test]
    fn what_waits_is_one_later_heading_by_when() {
        use crate::tasks::Heading;
        let mut m = idle();
        let assign = crate::tasks::Assign::default();
        m.update(Action::TaskAdd { title: "ask".into(), priority: 3, state: State::NeedsYou, tab: None, assign });
        let assign = crate::tasks::Assign::default();
        m.update(Action::TaskAdd { title: "idea".into(), priority: 3, state: State::Captured, tab: None, assign });
        let shown = |m: &Model, now| {
            let sections = m.task_sections(now);
            let rows =
                |s: &crate::tasks::TaskSection| s.rows.iter().map(|r| (r.id, r.fact.clone())).collect::<Vec<_>>();
            sections.iter().map(|s| (s.heading, rows(s))).collect::<Vec<_>>()
        };
        m.update(Action::TaskAwait { id: 1, until: None });
        m.update(Action::RowSnooze { id: 2, until: 3_600_000 });
        let fact = |s: &str| Some(s.to_string());
        let later = vec![(2, fact("back in 1h")), (1, fact("when it needs you")), (3, None)];
        assert_eq!(shown(&m, 0), [(Heading::Later, later)]);
        let card = |m: &Model, id| m.card(id, 0).map(|c| c.state);
        assert_eq!((card(&m, 1), card(&m, 2), card(&m, 3)), (Some("Later"), Some("Later"), Some("Later")));
    }

    /// Snoozed mid-turn, it waits under Later while it works; done, its card says Done.
    #[test]
    fn a_task_snoozed_while_it_works_waits_under_later() {
        use crate::tasks::{Group, Heading};
        let mut m = idle();
        events(&mut m, vec![Event::TurnStarted]);
        m.update(Action::TaskAwait { id: 1, until: None });
        let place =
            |m: &Model| m.task_places().into_iter().map(|p| (p.heading, p.group, p.task.id)).collect::<Vec<_>>();
        assert_eq!(place(&m), [(Heading::Later, Group::Running, 1)]);
        let fact = |m: &Model| m.task_sections(0)[0].rows[0].fact.clone();
        assert_eq!(fact(&m).as_deref(), Some("when it needs you"));
        m.update(Action::TaskSetState { id: 1, state: State::Done });
        assert_eq!(m.card(1, 0).map(|c| c.state), Some("Done"));
    }

    #[test]
    fn a_snoozed_task_that_asks_comes_back() {
        let ask = Event::Permission {
            ticket: 7,
            tool: "Bash".into(),
            label: "Bash".into(),
            detail: Text::default(),
            len: 0,
            cut: false,
            claim: Text::default(),
            questions: vec![],
        };
        // A question waiting: no Snooze, it needs the user now.
        let mut m = idle();
        events(&mut m, vec![Event::TurnStarted, ask.clone()]);
        assert_eq!(m.finish(&ONE), Some(Buttons { done: true, snooze: false, cancel: false }));
        assert_eq!(m.update(Action::TaskAwait { id: 1, until: None }), []);
        // Mid-turn, and idle: a question in the same step its turn starts.
        for working in [true, false] {
            let mut m = idle();
            if working {
                events(&mut m, vec![Event::TurnStarted]);
            }
            m.update(Action::TaskAwait { id: 1, until: None });
            events(&mut m, vec![Event::TurnStarted, ask.clone()]);
            assert_eq!((m.put_away(1), state(&m, 1)), (false, Some(State::NeedsYou)), "working {working}");
        }
    }

    /// A client proposes a setting for task `task`.
    fn propose(m: &mut Model, task: TaskId) {
        let (key, value, why) = ("opacity".to_string(), "0.8".to_string(), "w".to_string());
        let action = Action::SettingPropose { task, key, value, why, current: None, now: 1 };
        m.update(action.sent_by(Origin::Socket));
    }

    /// A setting to answer wakes it as a question does, in the same step.
    #[test]
    fn a_snoozed_task_that_proposes_a_setting_comes_back() {
        let mut m = idle();
        m.update(Action::TaskAwait { id: 1, until: None });
        assert!(m.put_away(1) && m.snoozed(1));
        propose(&mut m, 1);
        assert!(!m.put_away(1) && !m.snoozed(1));
        assert_eq!(m.finish(&ONE), Some(Buttons { done: true, snooze: false, cancel: false }), "it needs the user now");
    }

    /// So does a member of its call that proposes one (prop seed 209: a step late, by any action).
    #[test]
    fn a_snoozed_call_whose_member_proposes_a_setting_comes_back() {
        let mut m = idle();
        let member = crate::tasks::Task { id: 9, member_of: Some(1), ..m.tasks.list[0].clone() };
        m.tasks.members.push(member);
        m.update(Action::TaskAwait { id: 1, until: None });
        assert!(m.put_away(1) && m.snoozed(1));
        propose(&mut m, 9);
        assert!(!m.put_away(1) && !m.snoozed(1));
    }

    /// Done with its own row still waiting: ⌘J's step never comes back to it.
    #[test]
    fn done_on_the_only_task_that_asks_goes_elsewhere() {
        let mut m = in_its_worktree();
        propose(&mut m, 1);
        assert_eq!(m.next_task(), Some(1));
        m.update(Action::TaskDone { id: 1 });
        assert_eq!((state(&m, 1), m.next_task()), (Some(State::Done), None));
        assert!(!m.talk.as_ref().is_some_and(|talk| talk.open && talk.task == ONE));
        assert_eq!(m.space(), &crate::model::Owner::Workbook { id: 1 });
    }

    #[test]
    fn a_snoozed_task_whose_agent_ends_comes_back() {
        let mut m = idle();
        m.update(Action::TaskAwait { id: 1, until: None });
        m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
        assert_eq!((m.put_away(1), rail(&m)), (false, vec![RailItem::Task { id: 1 }]));
        assert_eq!(
            m.finish(&ONE),
            Some(Buttons { done: true, snooze: false, cancel: false }),
            "no agent: nothing to wait on"
        );
        assert_eq!(m.update(Action::TaskAwait { id: 1, until: None }), []);
    }

    #[test]
    fn only_the_user_marks_done_snoozes_or_takes_back() {
        let m = idle();
        for origin in [Origin::Socket, Origin::System] {
            for action in [
                Action::TaskDone { id: 1 },
                Action::TaskAwait { id: 1, until: None },
                Action::DoneUndo,
                Action::DoneBack { pane: 1 },
                Action::TalkInterrupt,
            ] {
                assert!(m.refusal(&action, origin).is_some(), "{action:?} from {origin:?}");
            }
            assert_eq!(m.refusal(&Action::TaskDone { id: 1 }, origin), Some(USERS_ALONE));
        }
        assert_eq!(m.refusal(&Action::TaskDone { id: 1 }, Origin::User), None);
    }

    /// Three tasks in one workspace: Done on the one in front folds the drawer, the next in front.
    #[test]
    fn in_a_workspace_of_several_the_next_task_comes_in_front() {
        let mut m = Model::default();
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::model::Kind::Terminal });
        for title in ["one", "two", "three"] {
            m.update(Action::OpenCompose { text: title.into() });
            m.update(Action::ComposeWorktree { new: Some(false) });
            m.update(Action::ComposeSubmit { open: true });
        }
        let front = |m: &Model| m.front(m.space());
        assert_eq!(front(&m), Some(3));
        m.update(Action::TaskDone { id: 3 });
        assert_eq!((front(&m), m.drawer_collapsed(), m.put_away(3)), (Some(1), true, true));
        m.update(Action::TaskDone { id: 1 });
        assert_eq!(front(&m), Some(2));
        let ids: Vec<RailItem> = rail(&m);
        assert_eq!(ids, [RailItem::Task { id: 2 }]);
    }

    /// ↵ on a task's row in list mode brings one put away back, as its click does: a snoozed one
    /// stays snoozed (a preview).
    #[test]
    fn the_keyboard_on_its_row_brings_a_task_put_away_back() {
        let mut m = idle();
        m.update(Action::TaskAwait { id: 1, until: None });
        // The user's opening gives its list the keyboard.
        m.update(Action::ToggleSection { section: crate::model::Section::Tasks });
        let at = m.list_rows().iter().position(|row| *row == crate::model::ListRow::Task(1));
        m.list = at;
        m.update(Action::ListChoose { axis: crate::Axis::Right });
        assert_eq!((m.put_away(1), m.snoozed(1), m.front(m.space())), (false, true, Some(1)));
        assert!(m.talk.as_ref().is_some_and(|talk| talk.open && talk.task == ONE));
    }

    /// Undo in its pane works long after the toast's went, and leaves another task's on the toast.
    #[test]
    fn undo_in_a_done_tasks_pane_brings_it_back_however_late() {
        let mut m = idle();
        m.update(Action::OpenCompose { text: "two".into() });
        m.update(Action::ComposeWorktree { new: Some(false) });
        started(&mut m, Action::ComposeSubmit { open: true });
        m.update(Action::TaskTalk { id: 1 });
        let pane = m.talk_pane(&ONE).expect("its pane");
        assert_eq!(m.done_pane(pane), None, "not done");
        m.update(Action::Tick { now: 10_000 }.sent_by(Origin::System));
        m.update(Action::TaskDone { id: 1 });
        assert_eq!(m.done_pane(pane), Some(1));
        m.update(Action::Tick { now: 10_000 + DONE_MS }.sent_by(Origin::System));
        assert_eq!((m.done_notice(), m.done_pane(pane)), (None, Some(1)));
        m.update(Action::TaskDone { id: 2 });
        let other = m.done_notice();
        assert!(other.is_some());
        m.update(Action::DoneBack { pane });
        assert_eq!((state(&m, 2), m.done_notice()), (Some(State::Done), other));
        assert_eq!((state(&m, 1), m.put_away(1), m.done_pane(pane)), (Some(State::NeedsYou), false, None));
        let shown = m.talk.as_ref().is_some_and(|talk| talk.open && talk.task == ONE);
        assert_eq!((shown, m.focused), (true, Some(pane)));
        // In time: its state before, as the toast's.
        let mut m = idle();
        let pane = m.talk_pane(&ONE).expect("its pane");
        m.update(Action::TaskDone { id: 1 });
        m.update(Action::DoneBack { pane });
        assert_eq!((state(&m, 1), m.done_notice()), (Some(State::NeedsYou), None));
        assert_eq!(m.focused, Some(pane));
    }

    /// The pane's Undo takes the keyboard as a click on the pane does: from the new-task box, whose
    /// line is put aside, and from the task list.
    #[test]
    fn undo_in_a_done_tasks_pane_takes_the_keyboard_as_a_click_does() {
        let mut m = idle();
        let pane = m.talk_pane(&ONE).expect("its pane");
        m.update(Action::TaskDone { id: 1 });
        m.update(Action::OpenCompose { text: "fix login".into() });
        assert_eq!(m.mode(), crate::Mode::Compose);
        m.update(Action::DoneBack { pane });
        assert_eq!((state(&m, 1), m.focused), (Some(State::NeedsYou), Some(pane)));
        assert_ne!(m.mode(), crate::Mode::Compose);
        m.update(Action::TaskDone { id: 1 });
        m.update(Action::FocusList);
        assert_eq!(m.mode(), crate::Mode::List);
        m.update(Action::DoneBack { pane });
        assert_ne!(m.mode(), crate::Mode::List);
    }

    /// A click in a done task's pane, still open: while its agent stops it moves nothing; after, its
    /// composer takes the keys. Its Undo stays offered, and it stays put away.
    #[test]
    fn a_click_in_a_done_tasks_pane_keeps_its_undo_and_gives_the_composer_the_keys() {
        let mut m = idle();
        let pane = m.talk_pane(&ONE).expect("its pane");
        m.update(Action::TaskDone { id: 1 });
        m.update(Action::Focus { pane });
        assert!(!m.talk_typing(), "its agent stops still");
        events(&mut m, vec![Event::Exited { code: Some(0), signal: None, details: false }]);
        m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
        m.update(Action::Focus { pane });
        assert!(m.talk_typing());
        assert_eq!((state(&m, 1), m.put_away(1), rail(&m)), (Some(State::Done), true, vec![]));
        m.update(Action::DoneUndo);
        assert_eq!((state(&m, 1), m.put_away(1)), (Some(State::NeedsYou), false));
    }

    /// From a done task's pane to a terminal beside it: the keys are the terminal's, never those of
    /// the workspace's other task, whose agent runs.
    #[test]
    fn leaving_a_done_tasks_pane_for_a_terminal_gives_its_neighbour_no_keys() {
        let mut m = idle();
        m.update(Action::OpenCompose { text: "two".into() });
        m.update(Action::ComposeWorktree { new: Some(false) });
        started(&mut m, Action::ComposeSubmit { open: true });
        m.update(Action::AgentStarted { task: Subject::Task(2), session: None, at: 2 }.sent_by(Origin::System));
        assert_eq!(m.members(m.space()), [1, 2]);
        m.update(Action::TaskTalk { id: 1 });
        let pane = m.talk_pane(&ONE).expect("its pane");
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::model::Kind::Terminal });
        let terminal = m.focused.expect("a terminal");
        m.update(Action::TaskDone { id: 1 });
        m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
        m.update(Action::Focus { pane });
        assert!(m.talk_typing() && m.put_away(1));
        let panes = m.panes.len();
        m.update(Action::Focus { pane: terminal });
        assert_eq!(m.panes.len(), panes, "nothing opens");
        assert_eq!((m.focused, m.talk.as_ref().is_some_and(|talk| talk.keys)), (Some(terminal), false));
    }

    /// A state anyone reports since is news: the task is back on the rail.
    #[test]
    fn a_task_put_away_whose_state_is_reported_comes_back() {
        let mut m = idle();
        m.update(Action::TaskDone { id: 1 });
        m.update(Action::TaskSetState { id: 1, state: State::NeedsYou }.sent_by(Origin::System));
        assert_eq!((m.put_away(1), rail(&m)), (false, vec![RailItem::Task { id: 1 }]));
    }

    const ROOT: &str = "/home/.ottospace/worktrees";
    const WORKTREE: &str = "/home/.ottospace/worktrees/app/swift-robin";

    fn app(worktrees: &[&str]) -> Vec<crate::repos::Repo> {
        let tree = |path: &&str| crate::repos::Worktree {
            name: "swift-robin".into(),
            path: path.to_string(),
            branch: Some("swift-robin".into()),
            locked: false,
        };
        let worktrees = worktrees.iter().map(tree).collect();
        vec![crate::repos::Repo {
            name: "app".into(),
            path: "/code/app".into(),
            branch: Some("main".into()),
            worktrees,
        }]
    }

    /// The user's workspace of `app`; from Home, a task of `app` in a new worktree the box made,
    /// in a workspace of its own, its agent answered and idle.
    fn in_its_worktree() -> Model {
        let mut m = Model::default();
        m.update(Action::SetRepos { repos: app(&[]) });
        let dirs = crate::repos::RepoDirs { worktrees: Some(ROOT.into()), ..Default::default() };
        m.update(Action::SetRepoDirs { dirs });
        m.update(Action::RepoClick { path: "/code/app".into(), axis: crate::Axis::Right });
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::model::Kind::Terminal });
        m.update(Action::SpaceOpen { space: crate::model::Owner::Home });
        m.update(Action::OpenCompose { text: "fix login >app".into() });
        m.update(Action::ComposeWorktree { new: Some(true) });
        m.update(Action::ComposeEnter);
        let made = Action::WorktreeAdded {
            repo: "/code/app".into(),
            path: WORKTREE.into(),
            asked: WORKTREE.into(),
            fresh: true,
            repos: app(&[WORKTREE]),
        };
        m.update(made.sent_by(Origin::System));
        let session = Some("8f14e45f-ceea-467f-a8d3-0242ac130003".into());
        m.update(Action::AgentStarted { task: ONE, session, at: 1 }.sent_by(Origin::System));
        replied(&mut m);
        assert_eq!(m.space_worktree(m.space()), Some(WORKTREE), "the workspace of one task follows it");
        // The box its empty workspace opened put aside.
        m.update(Action::ComposeEscape);
        m
    }

    /// A terminal in the repository's workspace, beside the task's: Done closes only its own.
    fn split_beside(m: &mut Model) {
        let task = m.space().clone();
        m.update(Action::SpaceOpen { space: crate::model::Owner::Workbook { id: 1 } });
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::model::Kind::Terminal });
        m.update(Action::SpaceOpen { space: task });
    }

    fn removes(effects: &[Effect]) -> bool {
        effects.contains(&Effect::RemoveWorktree {
            task: Some(1),
            repo: "/code/app".into(),
            path: WORKTREE.into(),
            branch: Some("swift-robin".into()),
            force: false,
        })
    }

    fn removed(m: &mut Model, kept: Option<&str>) -> Vec<Effect> {
        let kept = kept.map(String::from);
        m.update(
            Action::WorktreeRemoved { task: Some(1), path: WORKTREE.into(), kept, changes: 0 }.sent_by(Origin::System),
        )
    }

    /// Done removes the worktree the task's box made; the branch stays (git's `worktree remove`
    /// keeps it). Its workspace goes with it.
    #[test]
    fn done_removes_its_own_clean_worktree_and_its_workspace() {
        let mut m = in_its_worktree();
        let of = m.space().clone();
        assert!(removes(&m.update(Action::TaskDone { id: 1 })));
        assert_eq!(
            m.refusal(
                &Action::WorktreeRemoved { task: Some(1), path: WORKTREE.into(), kept: None, changes: 0 },
                Origin::Socket
            ),
            Some(SHELLS_ALONE)
        );
        assert_eq!(removed(&mut m, None), [Effect::ReadRepos]);
        assert_eq!(m.tasks.get(1).and_then(|t| t.made.as_ref()).map(|made| made.removed), Some(true));
        m.update(Action::SetRepos { repos: app(&[]) }.sent_by(Origin::System));
        assert_eq!((m.space() == &of, m.workbooks.bound_to(1)), (false, None), "its workspace gone");
    }

    /// Done on the one task of the workspace made for it: the workspace leaves the row and
    /// Workspaces, the neighbour on show. Undo brings it back, on show, its conversation in its pane.
    #[test]
    fn done_on_the_one_task_of_its_own_workspace_takes_the_workspace_off_the_row() {
        let mut m = in_its_worktree();
        let of = m.space().clone();
        let on_row = |m: &Model| m.shown_spaces().iter().any(|space| space.of == of);
        let book = m.workbooks.bound_to(1);
        assert!(book.is_some(), "the box's workspace is bound to it");
        let effects = m.update(Action::TaskDone { id: 1 });
        assert_eq!((on_row(&m), m.space() == &of), (false, false));
        let sealed = effects.iter().filter(|e| **e == Effect::Seal { task: 1, closed: true }).count();
        assert_eq!((sealed, m.seal_plays(1)), (1, true), "its seal plays once, over the neighbour");
        assert_eq!(m.workbooks.bound_to(1), None, "off Workspaces too");
        m.update(Action::DoneUndo);
        assert_eq!((on_row(&m), m.space() == &of, m.front(&of)), (true, true, Some(1)));
        assert_eq!(m.workbooks.bound_to(1), book, "back in Workspaces");
        assert!(m.talk.as_ref().is_some_and(|talk| talk.open) && m.talk_pane(&ONE).is_some(), "its pane on show");
        // Its time up, the task opened again from Tasks: the workspace is back too.
        m.update(Action::TaskDone { id: 1 });
        m.update(Action::Tick { now: m.now + DONE_MS }.sent_by(Origin::System));
        m.update(Action::TaskTalk { id: 1 });
        assert_eq!((on_row(&m), m.space() == &of), (true, true));
    }

    /// Its workspace closed while on show: what needs the user next is on show, as ⌘J would.
    #[test]
    fn done_closing_its_workspace_goes_to_what_needs_you_next() {
        let mut m = in_its_worktree();
        let assign = crate::tasks::Assign::default();
        let other = Action::TaskAdd { title: "review".into(), priority: 1, state: State::NeedsYou, tab: None, assign };
        m.update(other.sent_by(Origin::System));
        assert_eq!(m.next_task(), Some(2));
        m.update(Action::TaskDone { id: 1 });
        assert_eq!(m.talk.as_ref().map(|talk| talk.task.clone()), Some(Subject::Task(2)));
        // Nothing needs you: the neighbour, as a workspace's × leaves it.
        let mut m = in_its_worktree();
        m.update(Action::TaskDone { id: 1 });
        assert_eq!(m.space(), &crate::model::Owner::Workbook { id: 1 });
    }

    /// Done closes the workspace with its panes, asked first if a terminal there runs something
    /// (`TaskDoneAsked`); a workspace with another task not done stays.
    #[test]
    fn done_closes_its_workspaces_panes_and_asks_first_if_one_runs_something() {
        let mut m = in_its_worktree();
        let of = m.space().clone();
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::model::Kind::Terminal });
        let pane = m.panes.last().map(|p| p.id).unwrap_or_default();
        let running = vec![crate::model::Running { pane, program: Some("cargo".into()), background: false }];
        m.update(Action::TaskDoneAsked { id: 1, running: running.clone() });
        let asked = m.confirm.clone().unwrap_or_default();
        assert_eq!((asked.done, asked.running.len(), asked.quits()), (Some(1), 1, false));
        assert_eq!(state(&m, 1), Some(State::NeedsYou), "not done until the user says so");
        assert_eq!(m.refusal(&Action::QuitConfirm, Origin::Socket), Some(USERS_ALONE));
        m.update(Action::QuitCancel);
        assert_eq!((state(&m, 1), m.space()), (Some(State::NeedsYou), &of));
        m.update(Action::TaskDoneAsked { id: 1, running });
        m.update(Action::QuitConfirm);
        assert_eq!(state(&m, 1), Some(State::Done));
        assert!(m.pane(pane).is_none() && m.space() != &of, "its pane closed with it");
        // An owned window with unsaved changes asks too, as its own close would.
        let mut m = in_its_worktree();
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::model::Kind::Terminal });
        let pane = m.panes.last().map(|p| p.id).unwrap_or_default();
        if let Some(p) = m.panes.iter_mut().find(|p| p.id == pane) {
            let (bundle, title) = (Some("com.example.notes".into()), "notes".into());
            (p.kind, p.owned) = (crate::model::Kind::App { window: 7, title, bundle, name: "Notes".into() }, true);
        }
        m.update(Action::WindowEdited { pane, edited: true }.sent_by(Origin::System));
        m.update(Action::TaskDoneAsked { id: 1, running: Vec::new() });
        let asked = m.confirm.clone().unwrap_or_default();
        assert_eq!((asked.done, asked.lines()), (Some(1), vec![format!("pane {pane} · Notes, unsaved changes")]));
        // Nothing running: no question.
        let mut m = in_its_worktree();
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::model::Kind::Terminal });
        m.update(Action::TaskDoneAsked { id: 1, running: Vec::new() });
        assert_eq!((m.confirm.is_none(), state(&m, 1)), (true, Some(State::Done)));
        let mut m = in_its_worktree();
        let of = m.space().clone();
        m.update(Action::OpenCompose { text: "write docs".into() });
        m.update(Action::ComposeWorktree { new: Some(false) });
        m.update(Action::ComposeEnter);
        assert_eq!(m.task_space(2), of);
        m.update(Action::TaskDone { id: 1 });
        assert_eq!(m.space(), &of, "another task in it");
    }

    #[test]
    fn undo_of_done_adds_its_worktree_back_on_its_branch_and_opens_nothing() {
        let mut m = in_its_worktree();
        m.update(Action::TaskDone { id: 1 });
        removed(&mut m, None);
        m.update(Action::SetRepos { repos: app(&[]) }.sent_by(Origin::System));
        let effects = m.update(Action::DoneUndo);
        let spaces = m.spaces.len();
        let add = Effect::AddWorktree {
            repo: "/code/app".into(),
            branch: "swift-robin".into(),
            path: WORKTREE.into(),
            root: ROOT.into(),
            fresh: false,
            there: false,
            restore: true,
            from: None,
        };
        assert!(effects.contains(&add), "{effects:?}");
        let made = Action::WorktreeAdded {
            repo: "/code/app".into(),
            path: WORKTREE.into(),
            asked: WORKTREE.into(),
            fresh: false,
            repos: app(&[WORKTREE]),
        };
        m.update(made.sent_by(Origin::System));
        assert_eq!(m.spaces.len(), spaces, "no workspace opened for it");
        assert_eq!(m.tasks.get(1).and_then(|t| t.made.as_ref()).map(|made| made.removed), Some(false));
        assert_eq!((state(&m, 1), m.task_worktree(1)), (Some(State::NeedsYou), Some(WORKTREE)));
    }

    /// Its worktree removed outside ottospace (a lander), its agent ended: the user's Resume adds
    /// it back where it was, reads its session (held elsewhere: not gone on with), then goes on
    /// with it there, not in a folder that is gone. A failed add back is tried again.
    #[test]
    fn resume_of_a_task_whose_worktree_went_adds_it_back_then_resumes() {
        const ID: &str = "8f14e45f-ceea-467f-a8d3-0242ac130003";
        let add = Effect::AddWorktree {
            repo: "/code/app".into(),
            branch: "swift-robin".into(),
            path: WORKTREE.into(),
            root: ROOT.into(),
            fresh: false,
            there: false,
            restore: true,
            from: None,
        };
        let added = |m: &mut Model| {
            let made = Action::WorktreeAdded {
                repo: "/code/app".into(),
                path: WORKTREE.into(),
                asked: WORKTREE.into(),
                fresh: false,
                repos: app(&[WORKTREE]),
            };
            m.update(made.sent_by(Origin::System))
        };
        let read_again = |m: &mut Model| {
            let read = Action::SessionRead { runner: "claude".into(), id: ID.into(), found: None, past: Vec::new() };
            m.update(read.sent_by(Origin::System))
        };
        let starts = |effects: &[Effect]| effects.iter().any(|e| matches!(e, Effect::StartAgent { .. }));
        let mut m = in_its_worktree();
        m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
        m.update(Action::SetRepos { repos: app(&[]) }.sent_by(Origin::System));
        // A client's start adds nothing back: only the user's Resume.
        let effects = m.update(Action::TalkStart.sent_by(Origin::Socket));
        assert!(!effects.contains(&add), "{effects:?}");
        m.update(Action::TaskStop { id: ONE });
        let effects = m.update(Action::TalkStart);
        assert!(effects.contains(&add), "{effects:?}");
        assert!(!starts(&effects), "nothing starts in a gone folder");
        // Git refused (its branch checked out elsewhere): the next Resume asks again.
        let failed = Action::WorktreeFailed { asked: WORKTREE.into(), fresh: false, taken: false, repos: app(&[]) };
        m.update(failed.sent_by(Origin::System));
        let effects = m.update(Action::TalkStart);
        assert!(effects.contains(&add), "{effects:?}");
        // Added: its session is read first, then gone on with there.
        let effects = added(&mut m);
        assert!(effects.iter().any(|e| matches!(e, Effect::ReadSession { .. })), "{effects:?}");
        assert!(!starts(&effects), "{effects:?}");
        let effects = read_again(&mut m);
        let resumed = effects.iter().any(|e| {
            matches!(e, Effect::StartAgent { start: crate::agents::Start::Resume { .. }, cwd: Some(cwd), .. } if cwd == WORKTREE)
        });
        assert!(resumed, "{effects:?}");
        assert_eq!(m.tasks.get(1).and_then(|t| t.made.as_ref()).map(|made| made.removed), Some(false));
        // Listed still: a Resume adds nothing.
        m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
        let effects = m.update(Action::TalkStart);
        assert!(!effects.contains(&add), "{effects:?}");
        // Its session read, then the worktree gone: Resume is offered still, and adds it back.
        m.update(Action::TaskStop { id: ONE });
        m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
        let found = crate::sessions::Found {
            runner: "claude".into(),
            id: ID.into(),
            cwd: WORKTREE.into(),
            repo: WORKTREE.into(),
            started: None,
            last_activity: Some(1),
            len: None,
            active: false,
            station: None,
            label: None,
            title: None,
            model: None,
            held: false,
            subagents: 0,
            sub_files: Vec::new(),
        };
        let read = Action::SessionRead { runner: "claude".into(), id: ID.into(), found: Some(found), past: Vec::new() };
        m.update(read.sent_by(Origin::System));
        m.update(Action::SetRepos { repos: app(&[]) }.sent_by(Origin::System));
        assert_eq!(m.talk_resumes(), Some(true));
        let effects = m.update(Action::TalkStart);
        assert!(effects.contains(&add) && !starts(&effects), "{effects:?}");
        added(&mut m);
        assert!(starts(&read_again(&mut m)), "gone on with once read again");
    }

    /// Git kept it for its changes, after the user's Done: "Remove this worktree?". Yes (the
    /// user's alone) removes it with `--force`; Keep it leaves it, as it was.
    #[test]
    fn a_dirty_worktree_asks_whether_its_changes_go_too() {
        let dirty = |m: &mut Model| {
            let kept = Some("Kept the worktree: 3 uncommitted changes".to_string());
            let said = Action::WorktreeRemoved { task: Some(1), path: WORKTREE.into(), kept, changes: 3 };
            m.update(said.sent_by(Origin::System))
        };
        let mut m = in_its_worktree();
        m.update(Action::TaskDone { id: 1 });
        dirty(&mut m);
        let asked = m.confirm.clone().unwrap_or_default();
        assert_eq!(asked.discard.as_ref().map(|d| (d.task, d.changes)), Some((1, 3)));
        assert_eq!((asked.title(), asked.destroys(), asked.quits()), ("Remove this worktree?".into(), true, false));
        for origin in [Origin::Socket, Origin::System] {
            assert!(m.refusal(&Action::QuitConfirm, origin).is_some(), "{origin:?}");
        }
        // The ⌘↵ of a Done pressed twice: too soon to have been seen, it answers nothing.
        assert!(m.update(Action::QuitConfirm).is_empty() && m.confirm.is_some());
        m.update(Action::Tick { now: m.now + crate::copy_ask::GUARD_MS }.sent_by(Origin::System));
        let effects = m.update(Action::QuitConfirm);
        let force = Effect::RemoveWorktree {
            task: Some(1),
            repo: "/code/app".into(),
            path: WORKTREE.into(),
            branch: Some("swift-robin".into()),
            force: true,
        };
        assert!(effects.contains(&force), "{effects:?}");
        assert_eq!((m.confirm.is_none(), m.done_notice().map(|n| n.text)), (true, Some("Done · fix login".into())));
        assert_eq!(removed(&mut m, None), [Effect::ReadRepos]);
        // Keep it: nothing more asked of git.
        let mut m = in_its_worktree();
        m.update(Action::TaskDone { id: 1 });
        dirty(&mut m);
        assert!(!m.update(Action::QuitCancel).iter().any(|e| matches!(e, Effect::RemoveWorktree { .. })));
        assert!(m.confirm.is_none());
        // Undone first: no question.
        let mut m = in_its_worktree();
        m.update(Action::TaskDone { id: 1 });
        m.update(Action::DoneUndo);
        dirty(&mut m);
        assert_eq!(m.confirm, None);
    }

    #[test]
    fn a_dirty_worktree_or_one_a_terminal_is_in_is_kept_and_the_line_says_why() {
        // Git refused: uncommitted changes.
        let mut m = in_its_worktree();
        m.update(Action::TaskDone { id: 1 });
        assert_eq!(removed(&mut m, Some("Kept the worktree: 3 uncommitted changes")), []);
        let said = m.done_notice().map(|n| n.text);
        assert_eq!(said.as_deref(), Some("Done · fix login · Kept the worktree: 3 uncommitted changes"));
        assert_eq!(m.tasks.get(1).and_then(|t| t.made.as_ref()).map(|made| made.removed), Some(false));
        // A terminal of another workspace is in it: kept, not asked of git.
        let mut m = in_its_worktree();
        split_beside(&mut m);
        let pane = m.panes.last().map(|p| p.id).unwrap_or_default();
        let cwd = Some(format!("{WORKTREE}/src"));
        let terminals = vec![crate::model::TerminalInfo { pane, cwd, program: None, shell: None }];
        m.update(Action::SetTerminals { terminals, home: None }.sent_by(Origin::System));
        assert!(!removes(&m.update(Action::TaskDone { id: 1 })));
        assert_eq!(m.done_notice().map(|n| n.text), Some(format!("Done · fix login · {KEPT_TERMINAL}")));
        // An answer nobody asked for changes nothing.
        assert_eq!(removed(&mut m, None), []);
    }

    /// Done's tip says what Done will do with the task's worktree: removes its own, keeps it while
    /// a terminal is in it, and names one it works in and did not make.
    #[test]
    fn dones_tip_names_the_worktree_and_what_done_does_with_it() {
        let mut m = in_its_worktree();
        let tip = "I'm done: stop the agent, finish the task · Closes its workspace";
        assert_eq!(m.done_tip(1), format!("{tip} · Removes worktree swift-robin, unless it has changes · ⌘↵"));
        // A terminal of its own workspace in it closes with it: the worktree goes still.
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::model::Kind::Terminal });
        let own = m.panes.last().map(|p| p.id).unwrap_or_default();
        let inside = |pane| crate::model::TerminalInfo {
            pane,
            cwd: Some(format!("{WORKTREE}/src")),
            program: None,
            shell: None,
        };
        m.update(Action::SetTerminals { terminals: vec![inside(own)], home: None }.sent_by(Origin::System));
        assert_eq!(m.done_tip(1), format!("{tip} · Removes worktree swift-robin, unless it has changes · ⌘↵"));
        // One of another workspace keeps it.
        split_beside(&mut m);
        let beside = m.panes.last().map(|p| p.id).unwrap_or_default();
        m.update(
            Action::SetTerminals { terminals: vec![inside(own), inside(beside)], home: None }.sent_by(Origin::System),
        );
        assert_eq!(m.done_tip(1), format!("{tip} · Keeps worktree swift-robin: a terminal is in it · ⌘↵"));
        // Gone from the list: nothing to say of it.
        m.update(Action::SetRepos { repos: app(&[]) }.sent_by(Origin::System));
        assert_eq!(m.done_tip(1), format!("{tip} · ⌘↵"));
        let tip = "I'm done: stop the agent, finish the task";
        // A worktree it works in that it did not make: named, kept.
        let mut m = idle();
        m.update(Action::SetRepos { repos: app(&[WORKTREE]) });
        if let Some(task) = m.tasks.list.iter_mut().find(|t| t.id == 1) {
            task.repo = Some(WORKTREE.into());
        }
        assert_eq!(m.done_tip(1), format!("{tip} · Keeps worktree swift-robin: the task did not make it · ⌘↵"));
    }

    /// Done's tip while git still makes the worktree says Done removes it once made; once its
    /// branch is switched, Done keeps it, and the tip says the task made it, changed since.
    #[test]
    fn dones_tip_while_git_makes_it_and_after_its_branch_is_switched() {
        let mut m = Model::default();
        m.update(Action::SetRepos { repos: app(&[]) });
        let dirs = crate::repos::RepoDirs { worktrees: Some(ROOT.into()), ..Default::default() };
        m.update(Action::SetRepoDirs { dirs });
        m.update(Action::RepoClick { path: "/code/app".into(), axis: crate::Axis::Right });
        m.update(Action::OpenCompose { text: "fix login".into() });
        m.update(Action::ComposeEnter);
        let tip = "I'm done: stop the agent, finish the task · Closes its workspace";
        // On its way: ⌘↵ is not its Done (a start pressed twice).
        assert_eq!(m.done_tip(1), format!("{tip} · Removes worktree swift-robin once made, unless it has changes"));
        let made = Action::WorktreeAdded {
            repo: "/code/app".into(),
            path: WORKTREE.into(),
            asked: WORKTREE.into(),
            fresh: true,
            repos: app(&[WORKTREE]),
        };
        m.update(made.sent_by(Origin::System));
        assert_eq!(m.done_tip(1), format!("{tip} · Removes worktree swift-robin, unless it has changes"));
        let mut switched = app(&[WORKTREE]);
        switched[0].worktrees[0].branch = Some("login-v2".into());
        m.update(Action::SetRepos { repos: switched }.sent_by(Origin::System));
        assert_eq!(m.done_tip(1), format!("{tip} · Keeps worktree login-v2: no longer as the task made it"));
        assert!(!removes(&m.update(Action::TaskDone { id: 1 })));
    }

    /// A pull request of `swift-robin` from `o/app`, in `state` (`OPEN`, `MERGED`, `CLOSED`), at `oid`.
    fn pr(state: &str, oid: &str) -> crate::prs::Pr {
        crate::prs::Pr {
            number: 7,
            head_ref_name: Some("swift-robin".into()),
            head_repository_owner: Some(crate::prs::Login { login: "o".into() }),
            head_repository: Some(crate::prs::Named { name: "app".into() }),
            head_ref_oid: Some(oid.into()),
            state: Some(state.into()),
            ..Default::default()
        }
    }

    /// The worktree's branch read at commit `c1`, with its own pull requests (`None`: unread).
    fn read_prs(m: &mut Model, prs: Option<Vec<crate::prs::Pr>>) {
        let branch = crate::prs::Branch {
            path: WORKTREE.into(),
            name: "swift-robin".into(),
            slug: Some("o/app".into()),
            tracked: false,
            upstream: None,
            oid: Some("c1".into()),
            prs,
        };
        let set = Action::SetPrs { repo: "/code/app".into(), prs: Vec::new(), branches: vec![branch] };
        m.update(set.sent_by(Origin::System));
    }

    /// The box's worktree, kept by Done (changes), its task done and agent stopped.
    fn done_and_kept() -> Model {
        let mut m = in_its_worktree();
        m.update(Action::TaskDone { id: 1 });
        removed(&mut m, Some("Kept the worktree: 3 uncommitted changes"));
        m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
        m
    }

    /// Repos marks the box's worktree `done` once its task is done, its agent stopped and its
    /// branch read with nothing to merge; never while a terminal is in it, nor one of no task.
    #[test]
    fn a_worktree_whose_tasks_are_done_is_marked_done_and_one_of_no_task_never() {
        let mut m = in_its_worktree();
        read_prs(&mut m, Some(Vec::new()));
        assert!(!m.worktree_done(WORKTREE), "its task works there");
        m.update(Action::TaskDone { id: 1 });
        removed(&mut m, Some("Kept the worktree: 3 uncommitted changes"));
        assert!(!m.worktree_done(WORKTREE), "its agent still stopping");
        m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
        assert!(m.worktree_done(WORKTREE));
        assert!(!m.worktree_done("/code/app"), "the repository's own folder");
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::model::Kind::Terminal });
        let terminal = m.panes.iter().rev().find(|p| p.kind == crate::model::Kind::Terminal);
        let pane = terminal.map(|p| p.id).unwrap_or_default();
        let terminals =
            vec![crate::model::TerminalInfo { pane, cwd: Some(WORKTREE.into()), program: None, shell: None }];
        m.update(Action::SetTerminals { terminals, home: None }.sent_by(Origin::System));
        assert!(!m.worktree_done(WORKTREE), "a terminal in it");
        let mut m = idle();
        m.update(Action::SetRepos { repos: app(&[WORKTREE]) });
        read_prs(&mut m, Some(Vec::new()));
        assert!(!m.worktree_done(WORKTREE), "no task's");
    }

    /// Nothing left to merge, by the branch's own read: unread is unknown, never "none"; an open
    /// pull request (one of two too), or one closed unmerged, keeps it; merged at its commit marks
    /// it, merged before a local commit does not.
    #[test]
    fn a_done_worktree_is_marked_only_once_its_pull_requests_say_nothing_is_left_to_merge() {
        let mut m = done_and_kept();
        assert!(!m.worktree_done(WORKTREE), "unread");
        let cases = [
            (vec![], true),
            (vec![pr("OPEN", "c1")], false),
            (vec![pr("OPEN", "c1"), pr("OPEN", "c1")], false),
            (vec![pr("CLOSED", "c1")], false),
            (vec![pr("MERGED", "c1")], true),
            (vec![pr("MERGED", "c0")], false),
            (vec![pr("CLOSED", "c0"), pr("MERGED", "c1")], true),
        ];
        for (prs, done) in cases {
            read_prs(&mut m, Some(prs.clone()));
            assert_eq!(m.worktree_done(WORKTREE), done, "{prs:?}");
        }
        read_prs(&mut m, None);
        assert!(!m.worktree_done(WORKTREE), "the read failed");
    }

    /// Only the worktree the box made: at its path on its branch, not removed. One recreated on
    /// another branch, or after Done removed it, is the user's.
    #[test]
    fn a_worktree_at_the_same_path_that_the_box_did_not_make_is_never_marked() {
        let mut m = done_and_kept();
        read_prs(&mut m, Some(Vec::new()));
        assert!(m.worktree_done(WORKTREE));
        let mut other = app(&[WORKTREE]);
        other[0].worktrees[0].branch = Some("other".into());
        m.update(Action::SetRepos { repos: other }.sent_by(Origin::System));
        assert!(!m.worktree_done(WORKTREE), "another branch at its path");
        m.update(Action::SetRepos { repos: app(&[WORKTREE]) }.sent_by(Origin::System));
        read_prs(&mut m, Some(Vec::new()));
        if let Some(made) = m.tasks.list.iter_mut().find(|t| t.id == 1).and_then(|t| t.made.as_mut()) {
            made.removed = true;
        }
        assert!(!m.worktree_done(WORKTREE), "removed, then made again");
    }

    /// A task with no worktree of its own (its repository's checkout): Done touches nothing on disk.
    #[test]
    fn done_never_removes_a_checkout_the_task_did_not_make() {
        let mut m = idle();
        m.update(Action::SetRepos { repos: app(&[WORKTREE]) });
        let effects = m.update(Action::TaskDone { id: 1 });
        assert!(!effects.iter().any(|e| matches!(e, Effect::RemoveWorktree { .. })), "{effects:?}");
    }

    /// Done since the local day began is under "Done today", below the open tasks; older, under
    /// Done, folded. A click on one there makes it a task again and goes on with its session.
    #[test]
    fn done_today_is_its_own_group_and_its_row_resumes_the_task() {
        use crate::tasks::Heading;
        let mut m = idle();
        m.local_day = 50_000;
        m.update(Action::Tick { now: 60_000 }.sent_by(Origin::System));
        m.update(Action::TaskDone { id: 1 });
        let headings: Vec<(Heading, bool)> = m.task_sections(60_000).iter().map(|s| (s.heading, s.collapsed)).collect();
        assert_eq!(headings, [(Heading::DoneToday, false)]);
        m.local_day = 70_000;
        let headings: Vec<Heading> = m.task_sections(80_000).iter().map(|s| s.heading).collect();
        assert_eq!(headings, [Heading::Done], "yesterday's");
        m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
        let effects = m.update(Action::TaskTalk { id: 1 });
        // Its session read first (the Tasks section is closed), then gone on with.
        let resumes = effects.iter().any(|e| matches!(e, Effect::ReadSession { .. }));
        assert!(resumes, "{effects:?}");
        assert_eq!(
            (state(&m, 1), m.put_away(1), rail(&m)),
            (Some(State::NeedsYou), false, vec![RailItem::Task { id: 1 }])
        );
    }

    /// Done while git still makes the task's worktree: once it is made, no agent starts for it.
    #[test]
    fn a_worktree_made_after_done_starts_no_agent() {
        let mut m = Model::default();
        m.update(Action::SetRepos { repos: app(&[]) });
        let dirs = crate::repos::RepoDirs { worktrees: Some(ROOT.into()), ..Default::default() };
        m.update(Action::SetRepoDirs { dirs });
        m.update(Action::RepoClick { path: "/code/app".into(), axis: crate::Axis::Right });
        m.update(Action::OpenCompose { text: "fix login".into() });
        m.update(Action::ComposeWorktree { new: Some(true) });
        m.update(Action::ComposeEnter);
        m.update(Action::TaskDone { id: 1 });
        let made = Action::WorktreeAdded {
            repo: "/code/app".into(),
            path: WORKTREE.into(),
            asked: WORKTREE.into(),
            fresh: true,
            repos: app(&[WORKTREE]),
        };
        let effects = m.update(made.sent_by(Origin::System));
        assert!(!effects.iter().any(|e| matches!(e, Effect::StartAgent { .. })), "{effects:?}");
        assert_eq!(state(&m, 1), Some(State::Done));
        assert!(removes(&effects), "removed as its Done would have: {effects:?}");
        assert_eq!(m.workbooks.bound_to(1), None, "its workspace with it");
        assert!(!m.shown_spaces().iter().any(|space| space.of == Owner::Task { id: 1 }));
    }

    fn adds_back(effects: &[Effect]) -> bool {
        effects.iter().any(
            |e| matches!(e, Effect::AddWorktree { path, root, fresh: false, .. } if path == WORKTREE && root == ROOT),
        )
    }

    /// Its worktree went (a lander's) while a reply waited for room: added back, then its agent; failing, held.
    #[test]
    fn a_reply_in_line_brings_its_worktree_back_first() {
        for added in [true, false] {
            let mut m = in_its_worktree();
            m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
            m.update(Action::SetRepos { repos: app(&[]) });
            let queued = m.queued("go on".into(), Vec::new());
            m.queue_mut(&ONE).unwrap().push(queued);
            m.chat_mut(&ONE).unwrap().lined = true;
            let read = |m: &mut Model| {
                let (runner, id) = m.session_of(&ONE).unwrap();
                m.update(Action::SessionRead { runner, id, found: None, past: Vec::new() }.sent_by(Origin::System))
            };
            read(&mut m);
            let mut effects = Vec::new();
            m.reply_go(1, &mut effects);
            assert!(adds_back(&effects) && m.running_here() == 1, "{effects:?}");
            assert!(!effects.iter().any(|e| matches!(e, Effect::StartAgent { .. })), "{effects:?}");
            let (repo, path, asked) = ("/code/app".into(), WORKTREE.into(), WORKTREE.into());
            let answer = if added {
                Action::WorktreeAdded { repo, path, asked, fresh: false, repos: app(&[WORKTREE]) }
            } else {
                Action::WorktreeFailed { asked, fresh: false, taken: false, repos: app(&[]) }
            };
            let mut effects = m.update(answer.sent_by(Origin::System));
            effects.extend(read(&mut m));
            assert_eq!(effects.iter().any(|e| matches!(e, Effect::StartAgent { .. })), added, "{effects:?}");
            assert_eq!(m.chat(&ONE).unwrap().held, !added);
        }
    }

    /// Undo while git still removes it: once it is gone, it is added back, and the workspace's
    /// default with it.
    #[test]
    fn undo_while_git_removes_the_worktree_adds_it_back_after() {
        let mut m = in_its_worktree();
        let of = m.space().clone();
        m.update(Action::TaskDone { id: 1 });
        assert!(!adds_back(&m.update(Action::DoneUndo)), "nothing removed yet");
        let effects = removed(&mut m, None);
        assert!(adds_back(&effects), "{effects:?}");
        assert_eq!(m.space_worktree(&of), Some("/code/app"));
        m.update(
            Action::WorktreeAdded {
                repo: "/code/app".into(),
                path: WORKTREE.into(),
                asked: WORKTREE.into(),
                fresh: false,
                repos: app(&[WORKTREE]),
            }
            .sent_by(Origin::System),
        );
        assert_eq!((m.space_worktree(&of), state(&m, 1)), (Some(WORKTREE), Some(State::NeedsYou)));
    }

    /// A done task opened again from Done today: its worktree back first, then its session goes on there.
    #[test]
    fn a_done_task_opened_again_gets_its_worktree_back_then_resumes() {
        let mut m = in_its_worktree();
        m.update(Action::TaskDone { id: 1 });
        removed(&mut m, None);
        m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
        m.update(Action::SetRepos { repos: app(&[]) }.sent_by(Origin::System));
        m.update(Action::Tick { now: 99_000 }.sent_by(Origin::System));
        let effects = m.update(Action::TaskTalk { id: 1 });
        assert!(adds_back(&effects), "{effects:?}");
        assert!(
            !effects.iter().any(|e| matches!(e, Effect::StartAgent { .. } | Effect::ReadSession { .. })),
            "{effects:?}"
        );
        let effects = m.update(
            Action::WorktreeAdded {
                repo: "/code/app".into(),
                path: WORKTREE.into(),
                asked: WORKTREE.into(),
                fresh: false,
                repos: app(&[WORKTREE]),
            }
            .sent_by(Origin::System),
        );
        // Its session read first: held elsewhere, it is not gone on with.
        assert!(effects.iter().any(|e| matches!(e, Effect::ReadSession { .. })), "{effects:?}");
        let id = "8f14e45f-ceea-467f-a8d3-0242ac130003".into();
        let read = Action::SessionRead { runner: "claude".into(), id, found: None, past: Vec::new() };
        let effects = m.update(read.sent_by(Origin::System));
        let resumed = effects.iter().any(|e| matches!(e, Effect::StartAgent { start: crate::agents::Start::Resume { .. }, cwd: Some(cwd), .. } if cwd == WORKTREE));
        assert!(resumed, "{effects:?}");
    }

    /// The setting moved since its Done: not added back, outside the worktrees folder it names.
    #[test]
    fn a_worktree_made_in_another_worktrees_folder_is_not_added_back() {
        let mut m = in_its_worktree();
        m.update(Action::TaskDone { id: 1 });
        removed(&mut m, None);
        let dirs = crate::repos::RepoDirs { worktrees: Some("/elsewhere".into()), ..Default::default() };
        m.update(Action::SetRepoDirs { dirs });
        let effects = m.update(Action::DoneUndo);
        assert!(!effects.iter().any(|e| matches!(e, Effect::AddWorktree { .. })), "{effects:?}");
    }

    /// Opened again, then done again before git adds its worktree back: no resume.
    #[test]
    fn a_task_put_away_while_its_worktree_comes_back_does_not_resume() {
        let mut m = in_its_worktree();
        m.update(Action::TaskDone { id: 1 });
        removed(&mut m, None);
        m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
        m.update(Action::SetRepos { repos: app(&[]) }.sent_by(Origin::System));
        m.update(Action::Tick { now: 99_000 }.sent_by(Origin::System));
        assert!(adds_back(&m.update(Action::TaskTalk { id: 1 })));
        m.update(Action::TaskDone { id: 1 });
        assert!(m.put_away(1));
        let back = Action::WorktreeAdded {
            repo: "/code/app".into(),
            path: WORKTREE.into(),
            asked: WORKTREE.into(),
            fresh: false,
            repos: app(&[WORKTREE]),
        };
        let effects = m.update(back.sent_by(Origin::System));
        assert!(!effects.iter().any(|e| matches!(e, Effect::StartAgent { .. })), "{effects:?}");
    }

    /// One the user made in its place since, on another branch, is not the task's.
    #[test]
    fn done_leaves_a_worktree_on_another_branch_at_its_path() {
        let mut m = in_its_worktree();
        let mut repos = app(&[WORKTREE]);
        repos[0].worktrees[0].branch = Some("someone-else".into());
        m.update(Action::SetRepos { repos }.sent_by(Origin::System));
        assert!(!removes(&m.update(Action::TaskDone { id: 1 })));
    }

    /// While git removes it a new task there starts from the repository; a shell in it, with
    /// a program elsewhere in front, keeps it.
    #[test]
    fn a_worktree_being_removed_is_no_new_tasks_folder_and_a_shell_in_one_keeps_it() {
        let mut m = in_its_worktree();
        m.update(Action::TaskDone { id: 1 });
        m.update(Action::OpenCompose { text: "write docs".into() });
        assert_eq!(m.compose_plan().and_then(|plan| plan.dir).as_deref(), Some("app"));
        let mut m = in_its_worktree();
        split_beside(&mut m);
        let pane = m.panes.last().map(|p| p.id).unwrap_or_default();
        let info = crate::model::TerminalInfo {
            pane,
            cwd: Some("/tmp".into()),
            program: Some("sleep".into()),
            shell: Some(WORKTREE.into()),
        };
        m.update(Action::SetTerminals { terminals: vec![info], home: None }.sent_by(Origin::System));
        assert!(!removes(&m.update(Action::TaskDone { id: 1 })));
    }

    /// Its worktree removed outside ottospace (git, another agent): a new task in its workspace
    /// starts from the repository, not the folder that is gone (task 207: "Not running").
    #[test]
    fn a_worktree_removed_elsewhere_is_no_new_tasks_folder() {
        let mut m = in_its_worktree();
        m.update(Action::SetRepos { repos: app(&[]) }.sent_by(Origin::System));
        m.update(Action::OpenCompose { text: "write docs".into() });
        assert_eq!(m.compose_plan().and_then(|plan| plan.dir).as_deref(), Some("app"));
        // ↵: a new worktree of the repository, as from its own folder.
        let effects = m.update(Action::ComposeEnter);
        let repo = effects.iter().find_map(|effect| match effect {
            Effect::AddWorktree { repo, .. } => Some(repo.as_str()),
            _ => None,
        });
        assert_eq!(repo, Some("/code/app"), "{effects:?}");
    }

    /// A task read from the tasks folder (maybe a shared notes repository) whose record names a
    /// worktree elsewhere: `root` and all, it is not trusted.
    fn planted(state: &str, removed: bool, path: &str, root: &str) -> Model {
        let mut m = Model::default();
        m.update(Action::SetRepos { repos: app(&[path]) });
        let dirs = crate::repos::RepoDirs { worktrees: Some(ROOT.into()), ..Default::default() };
        m.update(Action::SetRepoDirs { dirs });
        let kept = format!(
            r#"{{"id":1,"title":"x","state":"{state}","priority":3,"repo":"{path}","made":{{"repo":"/code/app",
                "branch":"swift-robin","path":"{path}","asked":"{path}","root":"{root}","removed":{removed}}}}}"#
        );
        let task: crate::tasks::Task = serde_json::from_str(&kept).expect("a task as kept");
        m.update(Action::RestoreTasks { tasks: vec![task], floor: 1 }.sent_by(Origin::System));
        m
    }

    /// Opened again: no worktree is made outside the worktrees folder the settings name.
    #[test]
    fn a_kept_record_adds_back_no_worktree_outside_the_worktrees_folder() {
        let mut m = planted("done", true, "/Users/me/Dropbox/app/swift-robin", "/Users/me/Dropbox");
        let effects = m.update(Action::TaskTalk { id: 1 });
        assert!(!effects.iter().any(|e| matches!(e, Effect::AddWorktree { .. })), "{effects:?}");
    }

    /// Done: a listed worktree outside the worktrees folder is not the task's to remove.
    #[test]
    fn a_kept_record_removes_no_worktree_outside_the_worktrees_folder() {
        let mut m = planted("needs_you", false, "/code/app-hand-made", "/code");
        let effects = m.update(Action::TaskDone { id: 1 });
        assert!(!effects.iter().any(|e| matches!(e, Effect::RemoveWorktree { .. })), "{effects:?}");
        // In the folder, not where the box puts its repository's branch: one the user put there.
        let mut m = planted("needs_you", false, &format!("{ROOT}/manual/keep"), ROOT);
        let effects = m.update(Action::TaskDone { id: 1 });
        assert!(!effects.iter().any(|e| matches!(e, Effect::RemoveWorktree { .. })), "{effects:?}");
        // Its `asked` inside, git's `path` elsewhere, ending the same: not the one the box made there.
        let mut m = planted("needs_you", false, "/code/app/swift-robin", ROOT);
        if let Some(made) = m.tasks.list[0].made.as_mut() {
            made.asked = WORKTREE.into();
        }
        let effects = m.update(Action::TaskDone { id: 1 });
        assert!(!effects.iter().any(|e| matches!(e, Effect::RemoveWorktree { .. })), "{effects:?}");
    }

    /// A task started in the repository's own checkout (⌥⌘N): it takes the repository's
    /// workspace, which stays after its Done.
    fn in_the_checkout() -> Model {
        let mut m = Model::default();
        m.update(Action::SetRepos { repos: app(&[]) });
        m.update(Action::RepoClick { path: "/code/app".into(), axis: crate::Axis::Right });
        m.update(Action::OpenCompose { text: "fix login".into() });
        m.update(Action::ComposeWorktree { new: Some(false) });
        m.update(Action::ComposeEnter);
        let session = Some("8f14e45f-ceea-467f-a8d3-0242ac130003".into());
        m.update(Action::AgentStarted { task: ONE, session, at: 1 }.sent_by(Origin::System));
        replied(&mut m);
        m
    }

    /// New task here only while the done task's workspace is on show: none once it left the row.
    #[test]
    fn new_task_here_is_offered_in_the_done_tasks_workspace_only() {
        let mut m = in_its_worktree();
        m.update(Action::TaskDone { id: 1 });
        assert!(!m.done_here(), "its workspace left the row");
        let mut m = in_the_checkout();
        m.update(Action::TaskDone { id: 1 });
        assert!(m.done_here());
        m.update(Action::SpaceOpen { space: Owner::Home });
        assert!(!m.done_here());
    }

    /// A done task's workspace that Done left on show closes once left and its Undo over; one
    /// holding a terminal stays, and its row in Tasks opens a closed one again.
    #[test]
    fn a_done_tasks_workspace_closes_once_left_unless_something_is_in_it() {
        let of = Owner::Task { id: 1 };
        let there = |m: &Model| m.spaces().iter().any(|space| space.of == of);
        // Whether the shell's next look closes it: a tick only once due.
        let looked = |m: &mut Model| {
            if m.due(m.now) {
                m.update(Action::Tick { now: m.now }.sent_by(Origin::System));
            }
            there(m)
        };
        let done = || {
            let mut m = idle();
            m.update(Action::TaskDone { id: 1 });
            m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
            m
        };
        let left = |m: &mut Model| {
            m.update(Action::SpaceOpen { space: Owner::Home });
        };
        let mut m = idle();
        left(&mut m);
        assert!(looked(&mut m), "its task is not done");
        let mut m = done();
        left(&mut m);
        assert!(looked(&mut m), "its Undo is offered");
        let said = m.done_notice().expect("its Undo");
        m.update(Action::NoticeDismiss { notice: said.kind, text: said.text });
        assert!(!looked(&mut m));
        m.update(Action::TaskTalk { id: 1 });
        assert_eq!(m.space(), &of, "its row opens it again");
        // Kept: on show, a terminal in it, a box pinned to it, its agent to resume, its box.
        let over = |m: &mut Model| {
            m.update(Action::Tick { now: m.now + DONE_MS }.sent_by(Origin::System));
        };
        let mut m = done();
        over(&mut m);
        assert!(looked(&mut m), "on show");
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::model::Kind::Terminal });
        left(&mut m);
        assert!(looked(&mut m), "a terminal");
        let mut m = done();
        over(&mut m);
        m.resume_left.push(1);
        left(&mut m);
        assert_eq!(m.spent_spaces(), [], "to resume");
        m.resume_left.clear();
        assert_eq!(m.spent_spaces(), [of.clone()]);
        m.compose_to = Some((u32::MAX, of.clone()));
        assert_eq!(m.spent_spaces(), [], "the box is pinned to it");
    }

    /// New task here is the user's alone: a client's or a timer's is refused and opens no box.
    #[test]
    fn only_the_user_takes_new_task_here() {
        let mut m = in_the_checkout();
        m.update(Action::TaskDone { id: 1 });
        for origin in [Origin::Socket, Origin::System] {
            assert_eq!(m.refusal(&Action::DoneNewTask, origin), Some(NEW_TASK_USERS));
            assert_eq!(m.update(Action::DoneNewTask.sent_by(origin)), []);
            assert!(m.compose.is_none(), "{origin:?} opened the box");
        }
        assert_eq!(m.refusal(&Action::DoneNewTask, Origin::User), None);
        m.update(Action::DoneNewTask);
        assert!(m.compose.is_some(), "the user's opens the box");
        // Not offered (another workspace on show): nothing, the user's too.
        m.update(Action::CloseCompose);
        m.update(Action::SpaceOpen { space: Owner::Home });
        m.update(Action::DoneNewTask);
        assert!(m.compose.is_none());
    }

    /// `in_its_worktree`, its agent stopped and the task dismissed, the Repos section open, and
    /// `row`'s menu opened by a right click.
    fn worktree_menu(row: &str) -> Model {
        let mut m = in_its_worktree();
        m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
        m.update(Action::TaskDismiss { id: 1 });
        if m.sidebar() != Some(crate::model::Section::Repos) {
            m.update(Action::ToggleSection { section: crate::model::Section::Repos });
        }
        let row = crate::list::ListRow::Repo(row.into());
        m.update(Action::RowMenu { row: row.into(), dots: None, keys: false });
        m
    }

    #[test]
    fn a_linked_worktrees_row_offers_delete_and_the_repositorys_own_folder_none() {
        use crate::row_menu::Item;
        let m = worktree_menu(WORKTREE);
        assert_eq!(
            m.row_menu().map(|(_, items)| items.to_vec()),
            Some(vec![Item::ExplorerHere, Item::Review, Item::LockWorktree, Item::DeleteWorktree])
        );
        assert_eq!(Item::DeleteWorktree.label(), "Delete worktree…");
        assert_eq!(m.row_menu_action(Some(3)), Some(Action::WorktreeDelete { path: WORKTREE.into() }));
        assert_eq!(m.row_menu_why(3), None);
        // The `default` row: `git worktree remove` cannot remove it, so its explorer and review alone.
        let own = worktree_menu("/code/app");
        assert_eq!(own.row_menu().map(|(_, items)| items.to_vec()), Some(vec![Item::ExplorerHere, Item::Review]));
        assert_eq!(own.row_menu_action(Some(1)), Some(Action::ReviewOpen { root: Some("/code/app".into()) }));
    }

    #[test]
    fn delete_asks_first_no_is_the_default_and_yes_asks_git_without_touching_the_branch() {
        use crate::keys::Mods;
        let mut m = worktree_menu(WORKTREE);
        m.update(Action::RowMenuChoose { index: Some(3) });
        let confirm = m.confirm.clone().unwrap_or_default();
        assert_eq!(
            (confirm.delete.as_deref(), confirm.title(), confirm.quits()),
            (Some(WORKTREE), "Delete this worktree?".into(), false)
        );
        assert!(m.row_menu().is_none());
        // It cannot be undone: the user's ⌘↵ deletes, ↵ alone does nothing; Esc or any other key keeps it.
        let cmd = Mods { cmd: true, ..Mods::default() };
        let shift = Mods { shift: true, ..Mods::default() };
        for (key, mods) in
            [("escape", Mods::default()), ("backspace", cmd), ("y", Mods::default()), ("enter", shift), ("d", cmd)]
        {
            assert_eq!(Confirm::answer_delete(key, mods, Origin::User), Some(Action::QuitCancel), "{key}");
        }
        assert_eq!(Confirm::answer_delete("enter", cmd, Origin::User), Some(Action::QuitConfirm));
        assert_eq!(Confirm::answer_delete("enter", Mods::default(), Origin::User), None);
        // Its buttons: Keep it, then the red Delete worktree with ⌘↵.
        let [no, yes] = confirm.answers();
        assert_eq!((no.label, no.action, no.look), ("Keep it", Action::QuitCancel, crate::model::Look::Cancel));
        assert_eq!(
            (yes.label, yes.action, yes.look, yes.keys),
            ("Delete worktree", Action::QuitConfirm, crate::model::Look::Destroys, &["⌘", "↵"][..])
        );
        for origin in [Origin::Socket, Origin::System] {
            assert_eq!(Confirm::answer_delete("enter", Mods::default(), origin), None);
            assert_eq!(Confirm::answer_delete("escape", Mods::default(), origin), None);
        }
        let mut no = worktree_menu(WORKTREE);
        no.update(Action::RowMenuChoose { index: Some(3) });
        assert!(no.update(Action::QuitCancel).is_empty() && no.confirm.is_none());
        // Yes: git removes the linked worktree, with no `--force` (`RemoveWorktree`); no branch is deleted.
        let effects = m.update(Action::QuitConfirm);
        let remove = Effect::RemoveWorktree {
            task: None,
            repo: "/code/app".into(),
            path: WORKTREE.into(),
            branch: None,
            force: false,
        };
        assert_eq!((effects, m.confirm.is_none()), (vec![remove], true));
        // Removed: said, and the list read again. Asked again meanwhile: no second removal.
        assert!(m.update(Action::WorktreeDelete { path: WORKTREE.into() }).is_empty() && m.confirm.is_none());
        let done = Action::WorktreeRemoved { task: None, path: WORKTREE.into(), kept: None, changes: 0 };
        let told = Effect::Told { text: "Deleted the worktree of swift-robin · its branch is kept".into() };
        assert_eq!(m.update(done.clone().sent_by(Origin::System)), [told, Effect::ReadRepos]);
        // The task's own worktree: removed, as its Done would have.
        assert_eq!(m.tasks.get(1).and_then(|t| t.made.as_ref()).map(|made| made.removed), Some(true));
        // An answer nobody asked for changes nothing.
        assert!(m.update(done.sent_by(Origin::System)).is_empty());
    }

    #[test]
    fn a_dirty_worktree_stays_and_the_notice_gives_gits_reason() {
        let mut m = worktree_menu(WORKTREE);
        m.update(Action::RowMenuChoose { index: Some(3) });
        m.update(Action::QuitConfirm);
        let why = "Kept the worktree: 3 uncommitted changes";
        let kept = Action::WorktreeRemoved { task: None, path: WORKTREE.into(), kept: Some(why.into()), changes: 0 };
        assert_eq!(m.update(kept.sent_by(Origin::System)), [Effect::Notice { text: why.into() }]);
        assert!(m.linked_worktree(WORKTREE).is_some() && m.deleting.is_empty());
    }

    #[test]
    fn a_worktree_a_terminal_or_a_running_agent_is_in_is_not_deleted() {
        // The agent runs there: the item says why, and choosing it asks nothing.
        let mut m = in_its_worktree();
        m.update(Action::ToggleSection { section: crate::model::Section::Repos });
        if m.sidebar() != Some(crate::model::Section::Repos) {
            m.update(Action::ToggleSection { section: crate::model::Section::Repos });
        }
        m.update(Action::RowMenu { row: crate::list::ListRow::Repo(WORKTREE.into()).into(), dots: None, keys: true });
        assert_eq!(m.row_menu_why(3).as_deref(), Some(crate::repos::TASK_IN));
        let effects = m.update(Action::RowMenuChoose { index: Some(3) });
        assert_eq!((effects, m.confirm.is_none()), (vec![Effect::Notice { text: crate::repos::TASK_IN.into() }], true));
        // A terminal is in it.
        let mut m = worktree_menu(WORKTREE);
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::model::Kind::Terminal });
        let pane = m.panes.last().map(|p| p.id).unwrap_or_default();
        let terminals =
            vec![crate::model::TerminalInfo { pane, cwd: Some(format!("{WORKTREE}/src")), program: None, shell: None }];
        m.update(Action::SetTerminals { terminals, home: None }.sent_by(Origin::System));
        assert_eq!(m.worktree_busy(WORKTREE), Some(crate::repos::TERMINAL_IN));
        let effects = m.update(Action::WorktreeDelete { path: WORKTREE.into() });
        assert_eq!(
            (effects, m.confirm.is_none()),
            (vec![Effect::Notice { text: crate::repos::TERMINAL_IN.into() }], true)
        );
    }

    /// `worktree_menu`'s, its worktree locked or not, its menu opened again.
    fn locked_menu(locked: bool) -> Model {
        let mut m = worktree_menu(WORKTREE);
        let mut repos = m.repos.clone();
        repos.iter_mut().flat_map(|r| r.worktrees.iter_mut()).for_each(|w| w.locked = locked && w.path == WORKTREE);
        m.update(Action::SetRepos { repos }.sent_by(Origin::System));
        m.update(Action::RowMenuClose);
        let row = crate::list::ListRow::Repo(WORKTREE.into());
        m.update(Action::RowMenu { row: row.into(), dots: None, keys: false });
        m
    }

    #[test]
    fn a_locked_worktree_is_not_asked_about_and_the_item_says_why() {
        let mut m = locked_menu(true);
        assert_eq!(m.row_menu_why(3).as_deref(), Some(crate::repos::LOCKED));
        let effects = m.update(Action::RowMenuChoose { index: Some(3) });
        assert_eq!((effects, m.confirm.is_none()), (vec![Effect::Notice { text: crate::repos::LOCKED.into() }], true));
    }

    #[test]
    fn lock_and_unlock_ask_git_and_only_the_user_does() {
        use crate::row_menu::Item;
        let mut m = locked_menu(false);
        assert_eq!(m.row_menu().map(|(_, items)| items[2]), Some(Item::LockWorktree));
        let lock = Effect::LockWorktree { repo: "/code/app".into(), path: WORKTREE.into(), lock: true };
        assert_eq!(m.update(Action::RowMenuChoose { index: Some(2) }), vec![lock]);
        let mut m = locked_menu(true);
        assert_eq!(m.row_menu().map(|(_, items)| items[2]), Some(Item::UnlockWorktree));
        let unlock = Effect::LockWorktree { repo: "/code/app".into(), path: WORKTREE.into(), lock: false };
        assert_eq!(m.update(Action::RowMenuChoose { index: Some(2) }), vec![unlock]);
        // Already so, or a client's: nothing.
        assert!(m.update(Action::WorktreeLock { path: WORKTREE.into(), lock: true }).is_empty());
        let theirs = Action::WorktreeLock { path: WORKTREE.into(), lock: false };
        assert_eq!(m.refusal(&theirs, Origin::Socket), Some(crate::repos::LOCK_USERS));
    }

    #[test]
    fn the_question_goes_when_its_worktree_does_or_something_starts_in_it() {
        let asked = || {
            let mut m = worktree_menu(WORKTREE);
            m.update(Action::RowMenuChoose { index: Some(3) });
            assert!(m.confirm.as_ref().is_some_and(|c| c.delete.is_some()));
            m
        };
        let mut m = asked();
        m.update(Action::SetRepos { repos: app(&[]) }.sent_by(Origin::System));
        assert!(m.confirm.is_none());
        // A terminal's shell went into it.
        let mut m = asked();
        let terminal = m.panes.iter().rev().find(|p| p.kind == crate::model::Kind::Terminal);
        let pane = terminal.map(|p| p.id).unwrap_or_default();
        let terminals =
            vec![crate::model::TerminalInfo { pane, cwd: Some(WORKTREE.into()), program: None, shell: None }];
        m.update(Action::SetTerminals { terminals, home: None }.sent_by(Origin::System));
        assert!(m.confirm.is_none());
    }

    #[test]
    fn only_the_user_deletes_a_worktree() {
        let mut m = worktree_menu(WORKTREE);
        // A client's right click on the row, or a move in its open menu: refused in a worktree's words.
        let right_click =
            Action::RowMenu { row: crate::list::ListRow::Repo(WORKTREE.into()).into(), dots: None, keys: false };
        for action in [
            right_click,
            Action::RowMenuMove { delta: 1 },
            Action::RowMenuChoose { index: Some(3) },
            Action::RowMenuClose,
        ] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(crate::repos::DELETE_USERS), "{action:?}");
        }
        for origin in [Origin::Socket, Origin::System] {
            let theirs = Action::WorktreeDelete { path: WORKTREE.into() };
            assert_eq!(m.refusal(&theirs, origin), Some(crate::repos::DELETE_USERS));
            assert!(m.update(theirs.sent_by(origin)).is_empty() && m.confirm.is_none());
        }
        m.update(Action::RowMenuChoose { index: Some(3) });
        for origin in [Origin::Socket, Origin::System] {
            for answer in [Action::QuitConfirm, Action::QuitCancel] {
                assert_eq!(m.refusal(&answer, origin), Some(crate::repos::DELETE_USERS));
                assert!(m.update(answer.sent_by(origin)).is_empty());
            }
        }
        assert!(m.confirm.is_some());
    }

    /// One the user made by hand, outside `worktrees_dir`, is theirs to delete too.
    #[test]
    fn a_worktree_outside_worktrees_dir_is_deleted_by_the_users_act() {
        const BY_HAND: &str = "/code/app-wheel";
        let mut m = worktree_menu(WORKTREE);
        m.update(Action::SetRepos { repos: app(&[WORKTREE, BY_HAND]) }.sent_by(Origin::System));
        m.update(Action::WorktreeDelete { path: BY_HAND.into() });
        assert_eq!(m.confirm.as_ref().and_then(|c| c.delete.as_deref()), Some(BY_HAND));
        let remove = Effect::RemoveWorktree {
            task: None,
            repo: "/code/app".into(),
            path: BY_HAND.into(),
            branch: None,
            force: false,
        };
        assert_eq!(m.update(Action::QuitConfirm), [remove]);
    }

    /// Review: a task not done there, its agent stopped, still works in it (an adopted session's
    /// agent may run with no pane); and Done and the user's delete never both ask git.
    #[test]
    fn an_idle_tasks_worktree_and_one_git_is_removing_are_not_deleted() {
        let mut m = in_its_worktree();
        m.update(Action::AgentExited { task: ONE }.sent_by(Origin::System));
        assert_eq!(m.worktree_busy(WORKTREE), Some(crate::repos::TASK_IN));
        // Done's removal at git: no delete asked.
        m.update(Action::TaskDone { id: 1 });
        assert!(m.worktree_busy(WORKTREE).is_none() && !m.deletable(WORKTREE));
        assert!(m.update(Action::WorktreeDelete { path: WORKTREE.into() }).is_empty() && m.confirm.is_none());
        // The user's delete at git: Done asks git for none (without it, Done would).
        let mut m = worktree_menu(WORKTREE);
        m.update(Action::TaskUndo);
        assert!(removes(&m.update(Action::TaskDone { id: 1 })));
        let mut m = worktree_menu(WORKTREE);
        m.update(Action::RowMenuChoose { index: Some(3) });
        m.update(Action::QuitConfirm);
        m.update(Action::TaskUndo);
        assert!(!removes(&m.update(Action::TaskDone { id: 1 })));
    }
}
