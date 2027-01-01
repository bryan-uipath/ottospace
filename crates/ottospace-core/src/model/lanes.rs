//! A call as its task's conversation draws it: a tab per agent (`lanes`), the board in its
//! mediator's, whose conversation a tab shows (`lane`) and who the composer writes to (`addressed`).
//! Everything else (panes, spaces, Done) knows the task alone (`Talk::task`).

use super::chat::{Chat, Handover};
use super::mention::tagged;
use super::{Action, Effect, Model};
use crate::activity::clock;
use crate::board::{Board, Lane, Post, Step, StepState};
use crate::call::{Call, Member, Phase, Seat};
use crate::chat_page::{HeadState, Row};
use crate::dictation::Target;
use crate::talk::Subject;
use crate::tasks::{Pasted, TaskId};
use crate::transcript::Notice;

/// The first board's row, and a member's first one: ids no transcript's entry reaches, and JS keeps whole.
pub const BOARD: u64 = 1 << 52;
const RULE: u64 = BOARD + 1;
/// A later board's row is this and its place among its task's calls: past every run's (`dispatch_rows`).
const ROUNDS: u64 = BOARD + (1 << 40);

/// The row is a call's board.
pub fn is_board(id: u64) -> bool {
    id == BOARD || id > ROUNDS
}

fn board_row(at: usize) -> u64 {
    if at == 0 { BOARD } else { ROUNDS + at as u64 }
}

pub const NOBODY: &str = "nobody in the call takes a message now: not sent";

impl Model {
    /// The conversation `subject`'s place is: a member's is its task's.
    pub fn hosted(&self, subject: &Subject) -> Subject {
        match subject {
            Subject::Task(id) => Subject::Task(self.tasks.host(*id)),
            other => other.clone(),
        }
    }

    fn call_of(&self, subject: &Subject) -> Option<(TaskId, &Call)> {
        let host = self.tasks.host(subject.task()?);
        let call = self.tasks.get(host)?.board.as_ref()?;
        call.members.iter().any(|member| member.task.is_some()).then_some((host, call))
    }

    /// The mediator's own tab while the members work: what is said there goes to them.
    fn call_told(&self, subject: &Subject) -> Option<(TaskId, &Call)> {
        self.call_of(subject).filter(|(host, call)| subject.task() == Some(*host) && call.phase.waits())
    }

    /// The agents of `subject`'s call: its mediator, then each member called. Itself, in none.
    pub(crate) fn call_agents(&self, subject: &Subject) -> Vec<Subject> {
        let Some((host, call)) = self.call_of(subject) else { return vec![subject.clone()] };
        std::iter::once(host).chain(call.members.iter().filter_map(|m| m.task)).map(Subject::Task).collect()
    }

    /// The conversation shown at `subject`'s place: the picked tab's, else its own.
    pub fn lane(&self, subject: &Subject) -> Subject {
        let picked = subject.task().and_then(|id| self.lanes.iter().find(|(host, _)| *host == id));
        let picked = picked.map(|(_, member)| Subject::Task(*member));
        picked.filter(|member| self.call_agents(subject).contains(member)).unwrap_or_else(|| subject.clone())
    }

    /// Who the composer at `subject`'s place writes to: the tab's agent; while nothing is written to
    /// it and it asks nothing, the first agent of the call that asks, whose card shows on every tab.
    /// That one stays (`carded`): a card another raises meanwhile takes no click or word meant for it.
    pub fn addressed(&self, subject: &Subject) -> Subject {
        let lane = self.lane(subject);
        let agents = self.call_agents(subject);
        let held = self.carded.filter(|(host, _)| subject.task() == Some(*host)).map(|(_, id)| Subject::Task(id));
        if let Some(held) = held.filter(|of| agents.contains(of) && (self.cards_wait(of) || self.typing_to(of))) {
            return held;
        }
        if self.written_to(&lane) || self.cards_wait(&lane) {
            return lane;
        }
        agents.into_iter().find(|of| self.cards_wait(of)).unwrap_or(lane)
    }

    fn cards_wait(&self, of: &Subject) -> bool {
        self.chat(of).is_some_and(|chat| chat.transcript.live && !chat.transcript.cards.is_empty())
    }

    /// The user's words go to `of` this moment: the editor's, dictated, a side question's.
    fn typing_to(&self, of: &Subject) -> bool {
        let heard = self.dictation.as_ref().is_some_and(|on| on.target == Target::Reply(of.clone()));
        let asks = self.chat(of).and_then(|chat| chat.btw.as_ref()).is_some_and(|btw| btw.keys);
        heard || asks || self.edits(of)
    }

    /// The user is writing to `of`: also a draft, images, a side question left there.
    fn written_to(&self, of: &Subject) -> bool {
        let words = |chat: &Chat| {
            !chat.draft.text().is_empty() || !chat.images.is_empty() || chat.commenting > 0 || chat.btw.is_some()
        };
        self.typing_to(of) || self.chat(of).is_some_and(words)
    }

    /// The composer at `subject` writes to its call's agents before its own is up: the mediator's to
    /// the members at work, a member's while it gets its worktree.
    pub(super) fn call_takes_words(&self, subject: &Subject) -> bool {
        subject.task().is_some_and(|id| self.call_waits(id)) || self.member_comes(subject)
    }

    /// `subject` is a member still getting its worktree, or its agent: the call starts it.
    pub(super) fn member_comes(&self, subject: &Subject) -> bool {
        let member = self.call_of(subject).zip(subject.task()).and_then(|((_, call), id)| call.member(id));
        member.is_some_and(|member| member.seat == Seat::Making) && !self.agent_runs(subject)
    }

    /// Keeps whose card is on show, once every step: `addressed` stays on it.
    pub(super) fn settle_carded(&mut self) {
        let Some(host) = self.talk.as_ref().filter(|talk| talk.open).and_then(|talk| talk.task.task()) else { return };
        let to = self.addressed(&Subject::Task(host));
        let held = self.carded.is_some_and(|(_, id)| to == Subject::Task(id));
        self.carded = to.task().filter(|_| self.cards_wait(&to) || (held && self.typing_to(&to))).map(|id| (host, id));
        // The composer is another's now: one that ended takes no keys.
        let takes = self.talk_writable(&Subject::Task(host));
        if let Some(talk) = self.talk.as_mut() {
            talk.keys &= takes;
        }
    }

    /// The open drawer's conversation: its picked tab's.
    pub fn talk_lane(&self) -> Option<Subject> {
        self.talk.as_ref().filter(|talk| talk.open).map(|talk| self.lane(&talk.task))
    }

    /// Who the open drawer's composer and card are of.
    pub fn talk_addressed(&self) -> Option<Subject> {
        self.talk.as_ref().filter(|talk| talk.open).map(|talk| self.addressed(&talk.task))
    }

    /// `Action::TalkLane`: the shown conversation's tab.
    pub(super) fn lane_show(&mut self, task: TaskId) {
        let Some(host) = self.talk.as_ref().and_then(|talk| talk.task.task()) else { return };
        if self.tasks.host(task) == host {
            self.lane_pick(task);
        }
    }

    pub(super) fn lane_pick(&mut self, task: TaskId) {
        let host = self.tasks.host(task);
        // The tab picked already: the card on show, and words under way in it, stay.
        if self.lane(&Subject::Task(host)) == Subject::Task(task) {
            return;
        }
        let there = &self.tasks;
        self.carded = None;
        self.lanes.retain(|(of, _)| *of != host && there.get(*of).is_some());
        if task != host {
            self.lanes.push((host, task));
        }
    }

    /// The agent `name`'s colour: its persona's, a saved agent's own or the worker's.
    fn colour_named(&self, name: &str) -> Option<u8> {
        let personas = self.personas();
        let own = personas.iter().find(|p| self.is_saved(name) && p.name.eq_ignore_ascii_case(name));
        let worker = || personas.iter().find(|p| p.kind == super::personas::Kind::Worker);
        let colour = own.or_else(|| worker().filter(|_| name.eq_ignore_ascii_case(self.default_agent())));
        colour.map(|p| p.colour)
    }

    /// As drawn; one with none, muted.
    fn agent_token(&self, name: &str) -> crate::theme::Token {
        crate::theme::identity(self.colour_named(name))
    }

    /// As the page reads it.
    fn agent_css(&self, name: &str) -> String {
        crate::chat_page::css(self.agent_token(name))
    }

    /// The tabs over the conversation at `subject`'s place; none with no call.
    pub fn lanes(&self, subject: &Subject) -> Vec<Lane> {
        let Some((host, call)) = self.call_of(subject) else { return Vec::new() };
        let shown = self.lane(subject);
        let lane = |task: TaskId, name: String, (state, line, tip): (HeadState, String, String)| {
            let on = shown == Subject::Task(task);
            Lane { task, colour: self.agent_token(&name), name, line, state, on, tip }
        };
        let own = self.host_line(host, call);
        let mediator = lane(host, self.agent_of(host), own);
        let members = call.members.iter().filter_map(|m| {
            let id = m.task?;
            Some(lane(id, m.called().to_string(), self.member_line(call, m, id)))
        });
        std::iter::once(mediator).chain(members).collect()
    }

    fn asks_now(&self, id: TaskId) -> bool {
        self.tasks.get(id).is_some_and(|task| task.asks || self.agent_asks(task))
    }

    fn turn_time(&self, id: TaskId) -> Option<u64> {
        let turn = self.chat(&Subject::Task(id)).filter(|c| c.transcript.live)?.transcript.turn.as_ref()?;
        Some(self.now.saturating_sub(turn.since))
    }

    fn host_line(&self, host: TaskId, call: &Call) -> (HeadState, String, String) {
        let tip = "The task: the call's posts, then the answer".to_string();
        let (state, line) = match call.phase {
            _ if self.asks_now(host) => (HeadState::Need, "needs you".to_string()),
            _ if let Some(ms) = self.turn_time(host) => (HeadState::Run, format!("working {}", clock(ms))),
            Phase::Paused => (HeadState::Idle, "paused".into()),
            Phase::Over if call.answered => (HeadState::Done, "answered".into()),
            Phase::Over => (HeadState::Idle, "no answer".into()),
            Phase::Answer => (HeadState::Run, "starting".into()),
            _ => (HeadState::Idle, "waiting".into()),
        };
        (state, line, tip)
    }

    fn member_line(&self, call: &Call, member: &Member, id: TaskId) -> (HeadState, String, String) {
        let name = member.called();
        let tip = format!("{name}'s own conversation");
        let spent = clock(member.spent);
        let (state, line) = match &member.seat {
            _ if self.asks_now(id) => (HeadState::Need, "needs you".to_string()),
            Seat::Working if call.phase == Phase::Apart => (HeadState::Run, format!("working {spent}")),
            _ if let Some(ms) = self.turn_time(id) => (HeadState::Run, format!("working {}", clock(ms))),
            Seat::Out(why) => return (HeadState::Fail, "out".into(), format!("{tip}\nOut: {why}")),
            Seat::Through => (HeadState::Done, format!("answered {spent}")),
            _ if call.phase == Phase::Paused => (HeadState::Idle, "paused".into()),
            _ => (HeadState::Run, "getting its worktree".into()),
        };
        (state, line, tip)
    }

    /// The calls of task `host`, the last one's last, each its board's row; none before it begins.
    fn calls_drawn(&self, host: TaskId) -> impl Iterator<Item = (u64, &Call)> {
        let task = self.tasks.get(host);
        let calls = task.into_iter().flat_map(|task| task.rounds.iter().chain(&task.board)).enumerate();
        calls.filter(|(_, call)| call.phase != Phase::Filed).map(|(at, call)| (board_row(at), call))
    }

    /// Each call of task `host` as its board, by its row.
    pub fn call_boards(&self, host: TaskId) -> Vec<(u64, Board)> {
        self.calls_drawn(host).map(|(id, call)| (id, self.call_board(host, call))).collect()
    }

    fn call_board(&self, host: TaskId, call: &Call) -> Board {
        let mediator = self.agent_of(host);
        let names: Vec<(String, String)> =
            call.members.iter().map(|m| (m.called().to_string(), self.agent_css(&m.name))).collect();
        let mut what = vec![("Call with ".to_string(), None)];
        for (at, (name, colour)) in names.iter().enumerate() {
            let gap = if at == 0 {
                ""
            } else if at + 1 == names.len() {
                " and "
            } else {
                ", "
            };
            what.extend((!gap.is_empty()).then(|| (gap.to_string(), None)));
            what.push((name.clone(), Some(colour.clone())));
        }
        let begun = self.tasks.get(host).is_some_and(|task| task.session.is_some());
        let (apart, answer) = match call.phase {
            Phase::Answer => (StepState::Done, StepState::On),
            Phase::Over if call.answered => (StepState::Done, StepState::Done),
            // Stopped as the handoff was saved: nobody was called.
            Phase::Over if call.members.iter().all(|m| m.task.is_none()) => (StepState::Todo, StepState::Todo),
            // Stopped, or cut by a quit as the mediator answered.
            Phase::Over => (StepState::Done, StepState::Todo),
            Phase::Paused if begun => (StepState::Done, StepState::Todo),
            Phase::Handoff => (StepState::Todo, StepState::Todo),
            _ => (StepState::On, StepState::Todo),
        };
        let time = clock(call.ended.unwrap_or(self.now).saturating_sub(call.began));
        let said = call.said().count();
        let meta = match call.phase.waits() || call.phase == Phase::Handoff {
            true => {
                let of = call.members.iter().filter(|m| m.seat == Seat::Through).count();
                format!("{of} of {} answered", names.len())
            }
            false => format!("{said} {}", if said == 1 { "post" } else { "posts" }),
        };
        let mut steps = vec![Step::new("Apart", apart)];
        match &call.round {
            Some(round) => {
                let saved = match call.phase {
                    Phase::Handoff => StepState::On,
                    _ if round.handed => StepState::Done,
                    _ => StepState::No,
                };
                steps.insert(0, Step::new("Handoff", saved));
                steps.push(Step::new(format!("{mediator} sums up"), answer));
            }
            None => steps.push(Step::new(format!("{mediator} answers"), answer)),
        }
        Board {
            what,
            meta,
            time,
            steps,
            posts: self.call_posts(call, &mediator),
            lines: Vec::new(),
            held: None,
            note: self.call_note(call, &mediator),
        }
    }

    fn call_posts(&self, call: &Call, mediator: &str) -> Vec<Post> {
        let given = matches!(call.phase, Phase::Answer | Phase::Over);
        let mut posts: Vec<Post> = (call.posts.iter())
            .map(|post| {
                let member = |id: TaskId| call.member(id).map_or("a member", |m| m.called());
                let others: Vec<&str> = call.members.iter().filter(|m| m.task != post.by).map(|m| m.called()).collect();
                let status = match post.by {
                    None => String::new(),
                    _ if given => format!("for {mediator}"),
                    _ if others.is_empty() => String::new(),
                    _ => format!("hidden from {}", super::rounds::and(&others)),
                };
                Post {
                    n: post.by.map(|_| post.n),
                    who: post.by.map_or("you", member).to_string(),
                    to: post.by.is_none().then(|| match &post.to[..] {
                        [] => "everyone".to_string(),
                        some => super::rounds::and(&some.iter().map(|id| member(*id)).collect::<Vec<_>>()),
                    }),
                    colour: post.by.map_or(crate::theme::identity(None), |id| self.agent_token(member(id))),
                    status,
                    text: post.text.clone(),
                }
            })
            .collect();
        // Each with no post says what it does, or why it is out.
        for member in &call.members {
            if member.task.is_some_and(|id| call.said().any(|post| post.by == Some(id))) && !call.phase.waits() {
                continue;
            }
            let doing = || {
                let chat = member.task.and_then(|id| self.chat(&Subject::Task(id)));
                chat.and_then(|chat| chat.transcript.live_label()).unwrap_or("Working").to_string()
            };
            let (status, text) = match &member.seat {
                Seat::Through => continue,
                Seat::Out(why) => ("out", why.clone()),
                _ if call.phase == Phase::Handoff => ("no answer yet", "Waits for the handoff".into()),
                _ if !call.phase.waits() => ("no answer", "Stopped before it answered".into()),
                Seat::Making => ("no answer yet", "Getting its worktree".into()),
                Seat::Working => ("no answer yet", doing()),
            };
            posts.push(Post {
                n: None,
                who: member.called().to_string(),
                to: None,
                colour: self.agent_token(&member.name),
                status: status.into(),
                text,
            });
        }
        posts
    }

    fn call_note(&self, call: &Call, mediator: &str) -> Option<String> {
        let both = if call.members.len() == 2 { "both are" } else { "all are" };
        let builds = if call.no_builds { " No builds: the disk is nearly full." } else { "" };
        // Never in another mode than the task's with no word of it.
        let own = |m: &&Member| call.round.is_some() && call.mode.is_some() && m.mode.is_none();
        let own: Vec<&str> = call.members.iter().filter(own).map(Member::called).collect();
        let builds = match &own[..] {
            [] => builds.to_string(),
            [one] => format!(" {one} has no permission modes: it keeps its own rules.{builds}"),
            more => {
                format!(" {} have no permission modes: they keep their own rules.{builds}", super::rounds::and(more))
            }
        };
        match call.phase {
            Phase::Handoff => Some(format!("{mediator} saves a handoff for them first.{builds}")),
            Phase::Paused if call.round.is_some() => {
                Some(format!("Paused. Start {mediator} again: it sums up what is here."))
            }
            Phase::Apart if call.members.len() == 1 => Some(format!("{mediator} takes it from there.{builds}")),
            Phase::Apart => Some(format!("None sees another's answer. {mediator} reads them once {both} in.{builds}")),
            Phase::Closing => Some(format!("{mediator} starts now.")),
            Phase::Paused => Some(format!("Paused as Taloplex quit. Start: {mediator} goes on with what is here.")),
            Phase::Over if !call.answered => Some(format!("Stopped before {mediator} answered.")),
            _ => None,
        }
    }

    /// Not started is not paused in a call: its members work, or this one never came up.
    fn lane_unpaused(&self, subject: &Subject) -> bool {
        self.call_of(subject).is_some_and(|(host, call)| subject.task() != Some(host) || call.phase.waits())
    }

    /// What its calls add to the rows of `subject`'s conversation: a board under the message that called each, open
    /// by itself until it is answered; a line naming a member's worktree. `toggled`: the user's click on a board.
    pub fn lane_rows(&self, subject: &Subject, toggled: impl Fn(u64) -> bool, rows: &mut Vec<Row>) {
        let Some(id) = subject.task() else { return };
        self.board_rows(id, toggled, rows);
        let Some((host, call)) = self.call_of(subject) else { return };
        if self.lane_unpaused(subject) {
            rows.retain(|row| !matches!(row, Row::Notice { notice: Notice::Paused, .. }));
        }
        if id == host {
            return;
        }
        let made = self.tasks.get(id).and_then(|task| task.made.as_ref());
        if let Some((member, made)) = call.member(id).zip(made) {
            let gone = if made.removed { " · gone, its branch kept" } else { "" };
            rows.insert(
                0,
                Row::Rule { id: RULE, text: format!("{}'s own worktree · {}{gone}", member.called(), made.branch) },
            );
        }
    }

    /// Task `id`'s boards, each under its message: a round's by its words, from its place among the user's then.
    fn board_rows(&self, id: TaskId, toggled: impl Fn(u64) -> bool, rows: &mut Vec<Row>) {
        let yours: Vec<(usize, &str)> = (rows.iter().enumerate())
            .filter_map(|(at, row)| if let Row::You { text, .. } = row { Some((at, text.trim())) } else { None })
            .collect();
        let mut made: Vec<(usize, Row)> = Vec::new();
        for (row, call) in self.calls_drawn(id) {
            let place = match &call.round {
                None => rows.iter().take(2).position(|row| matches!(row, Row::You { .. })).map_or(0, |at| at + 1),
                Some(round) => {
                    let message = crate::transcript::clean(&round.message);
                    let same = |n: &usize| yours[*n].1 == message.trim();
                    let from = round.before.map_or(0, |n| n as usize).min(yours.len());
                    // Its conversation read again may hold fewer: then the last of the same words.
                    let n = (from..yours.len()).find(same).or_else(|| (0..from).rev().find(same));
                    match n {
                        Some(n) => yours[n].0 + 1,
                        // Gone from memory with its message, or not read yet.
                        None if call.phase == Phase::Over => continue,
                        None => 0,
                    }
                }
            };
            let open = (call.phase != Phase::Over) != toggled(row);
            made.push((place, Row::Board { id: row, open, board: self.call_board(id, call) }));
        }
        made.sort_by_key(|(place, _)| *place);
        made.into_iter().rev().for_each(|(place, row)| rows.insert(place, row));
    }

    /// The composer's chip at `subject`'s place while its call goes on: `to everyone`, `to bob`.
    pub fn addressed_words(&self, to: &Subject) -> Option<String> {
        match self.asker(to) {
            // One out, its agent gone, takes none.
            Some((name, _)) => self.draft_open(to).then(|| format!("to {name}")),
            None => self.call_told(to).map(|_| "to everyone".into()),
        }
    }

    /// Whose card or question `of` is, on a call's conversation: `bob`, in its colour.
    pub fn asker(&self, of: &Subject) -> Option<(String, String)> {
        let (_, call) = self.call_of(of)?;
        let member = call.member(of.task()?)?;
        Some((member.called().to_string(), self.agent_css(&member.name)))
    }

    /// Whose request waits at `subject`'s conversation, where none is drawn: `Its agent waits`, `bob and
    /// alice wait` (a call's, on any tab).
    pub fn waiting_agents(&self, subject: &Subject) -> Option<String> {
        // The mediator, first of all, starts the sentence.
        let name = |of: &Subject| self.asker(of).map_or_else(|| "Its agent".to_string(), |(name, _)| name);
        let names: Vec<String> = self.call_agents(subject).iter().filter(|of| self.cards_wait(of)).map(name).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let verb = if names.len() == 1 { "waits" } else { "wait" };
        (!names.is_empty()).then(|| format!("{} {verb}", super::rounds::and(&names)))
    }

    /// Whom a message at the mediator's tab names: `bob`, or `bob and alice`; none of a call at work.
    pub fn everyone(&self, subject: &Subject) -> Option<String> {
        let (_, call) = self.call_told(subject)?;
        let names: Vec<&str> = call.members.iter().map(|m| m.called()).collect();
        Some(super::rounds::and(&names))
    }

    /// The members the mediator's composer may name with `@`, while they work.
    pub(super) fn call_tags(&self, subject: &Subject) -> Vec<Handover> {
        let Some((_, call)) = self.call_told(subject) else { return Vec::new() };
        let tag = |m: &Member| Handover {
            key: m.called().to_string(),
            tag: m.name.clone(),
            name: m.called().to_string(),
            colour: self.colour_named(&m.name),
        };
        call.members.iter().map(tag).collect()
    }

    /// ↵ at the mediator's tab while the members work: the words to each of them, or to those `@`
    /// names; kept on the board, for the mediator too. False: nobody took them, the draft stays.
    pub(super) fn call_say(
        &mut self,
        host: TaskId,
        text: &str,
        images: Vec<Pasted>,
        effects: &mut Vec<Effect>,
    ) -> bool {
        let subject = Subject::Task(host);
        let tags: Vec<String> = tagged(text, &self.call_tags(&subject)).into_iter().map(|to| to.tag.clone()).collect();
        let Some((_, call)) = self.call_of(&subject).filter(|(_, call)| call.phase == Phase::Apart) else {
            effects.push(Effect::Notice { text: NOBODY.into() });
            return false;
        };
        let named = |m: &&Member| tags.is_empty() || tags.contains(&m.name);
        // One that is out takes no more, unless its agent still runs.
        let takes = |id: &TaskId| {
            let working = call.member(*id).is_some_and(|m| matches!(m.seat, Seat::Making | Seat::Working));
            working || self.chat(&Subject::Task(*id)).is_some_and(|chat| chat.transcript.live)
        };
        let to: Vec<TaskId> = call.members.iter().filter(named).filter_map(|m| m.task).filter(takes).collect();
        // All or none: a full queue keeps the words where they are.
        let room = to.iter().all(|id| self.queue_room(&Subject::Task(*id), text));
        if to.is_empty() || !room {
            let why = if to.is_empty() { NOBODY } else { super::chat::QUEUE_FULL };
            effects.push(Effect::Notice { text: why.into() });
            return false;
        }
        for id in &to {
            let member = Subject::Task(*id);
            self.call_send(&member, text.to_string(), images.clone(), effects);
        }
        let now = self.now;
        if let Some(call) = self.tasks.get_mut(host).and_then(|task| task.board.as_mut()) {
            // None: everyone.
            let to = if to.len() == call.members.len() { Vec::new() } else { to };
            call.post(None, to, text, now);
        }
        true
    }

    /// While the members work, whose work the mediator's header says: one that asks, else one at work.
    pub fn call_at_work(&self, subject: &Subject) -> Option<(Subject, String)> {
        let (_, call) = self.call_told(subject)?;
        let members = || call.members.iter().filter_map(|m| Some((m.task?, m.called())));
        let asks = members().find(|(id, _)| self.asks_now(*id));
        let (id, name) = asks.or_else(|| members().find(|(id, _)| self.turn_time(*id).is_some()))?;
        Some((Subject::Task(id), name.to_string()))
    }

    /// The mediator's header's Stop: every agent of the call.
    pub fn call_stops(&self, subject: &Subject) -> Option<Action> {
        self.call_told(subject).map(|(host, _)| Action::TaskStop { id: Subject::Task(host) })
    }
}

#[cfg(test)]
mod tests {
    use super::super::Origin;
    use super::super::chat::tests::{card as ask, typed};
    use super::super::rounds::tests::{ALICE, BOB, HOST, begun, filed, gone, says, system, up, working};
    use super::*;
    use crate::transcript::{Event, Transcript};

    fn show(m: &mut Model, task: TaskId) {
        m.update(Action::TalkLane { task });
    }

    /// `text` written and sent; what went to an agent, and what was said instead.
    fn send(m: &mut Model, text: &str) -> Vec<Effect> {
        typed(m, text);
        m.update(Action::TalkSend)
    }

    fn sent(effects: &[Effect]) -> Vec<&Subject> {
        let to = effects.iter().filter_map(|e| if let Effect::AgentSend { task, .. } = e { Some(task) } else { None });
        to.collect()
    }

    fn queued(m: &Model, of: &Subject) -> usize {
        m.queue_of(of).len()
    }

    fn card(m: &mut Model, task: Subject, ticket: u64) {
        system(m, Action::AgentEvents { task, events: vec![Event::TurnStarted, ask(ticket, false)], at: 1_500 });
    }

    fn board(m: &Model, toggled: bool) -> (bool, Board, usize) {
        let mut rows = m.chat(&HOST).map(|chat| crate::chat_page::rows(&chat.transcript, &look())).unwrap_or_default();
        m.lane_rows(&HOST, |_| toggled, &mut rows);
        assert!(!rows.iter().any(|row| matches!(row, Row::Notice { notice: Notice::Paused, .. })), "not paused");
        let found = rows.iter().enumerate().find_map(|(at, row)| match row {
            Row::Board { open, board, .. } => Some((*open, board.clone(), at)),
            _ => None,
        });
        found.expect("a board")
    }

    fn look() -> crate::chat_page::Look<'static> {
        crate::chat_page::Look {
            group_open: &|_| false,
            row_open: &|_| false,
            drilled: None,
            repo: None,
            place: None,
            elsewhere: false,
            audited: false,
            win: None,
            away: None,
            now: 2_000,
            calm: false,
            still: true,
            activity: true,
        }
    }

    #[test]
    fn a_tab_shows_a_members_conversation_at_its_tasks_place() {
        let (mut m, _) = working();
        let names = |m: &Model| m.lanes(&HOST).into_iter().map(|l| (l.name, l.on)).collect::<Vec<_>>();
        let of = |on| {
            ["claude", "bob", "alice"].iter().enumerate().map(|(at, n)| (n.to_string(), at == on)).collect::<Vec<_>>()
        };
        assert_eq!((names(&m), m.talk_lane()), (of(0), Some(HOST)));
        show(&mut m, 2);
        assert_eq!((names(&m), m.talk_lane(), m.talk_addressed()), (of(1), Some(BOB), Some(BOB)));
        assert_eq!(m.talk.as_ref().map(|talk| talk.task.clone()), Some(HOST), "the place stays its task's");
        // Only the user's click, and only a tab of this call.
        assert!(m.refusal(&Action::TalkLane { task: 3 }, Origin::Socket).is_some());
        show(&mut m, 9);
        assert_eq!(m.talk_lane(), Some(BOB));
        // The task's own row shows the task; a member's brings its tab.
        m.update(Action::TaskTalk { id: 1 });
        assert_eq!(m.talk_lane(), Some(HOST));
        m.update(Action::TaskTalk { id: 3 });
        assert_eq!((m.talk_lane(), m.talk.as_ref().map(|talk| talk.task.clone())), (Some(ALICE), Some(HOST)));
    }

    #[test]
    fn a_calls_tabs_share_their_tasks_dial_and_no_member_that_ended_is_called_read_only() {
        let (mut m, _) = working();
        show(&mut m, 2);
        let was = m.dial_collapsed(&HOST);
        assert!(!was, "open while they work: Stop is in it");
        m.update(Action::DialToggle);
        assert_eq!(m.dial_collapsed(&HOST), !was, "on bob's tab");
        show(&mut m, 3);
        m.update(Action::DialToggle);
        assert_eq!(m.dial_collapsed(&HOST), was, "on alice's");
        show(&mut m, 2);
        says(&mut m, BOB, "38 queries");
        gone(&mut m, BOB);
        assert!(!m.agent_runs(&BOB));
        assert_eq!(m.talk_note(), None);
    }

    #[test]
    fn the_composer_writes_to_the_tabs_agent_and_the_mediators_to_everyone_or_the_one_named() {
        let (mut m, _) = working();
        assert_eq!(m.addressed_words(&HOST).as_deref(), Some("to everyone"));
        let effects = send(&mut m, "skip the tests");
        assert_eq!(
            (queued(&m, &BOB) + queued(&m, &ALICE) + sent(&effects).len(), queued(&m, &HOST)),
            (2, 0),
            "{effects:?}"
        );
        assert!(m.chat(&HOST).is_none_or(|chat| chat.draft.text().is_empty()));
        // One named: it alone.
        let before = queued(&m, &ALICE);
        let effects = send(&mut m, "@bob look at the cache");
        assert_eq!((queued(&m, &ALICE), sent(&effects).contains(&&ALICE)), (before, false));
        let (_, board, _) = board(&m, false);
        let yours: Vec<_> = board.posts.iter().filter(|p| p.who == "you").map(|p| (p.n, p.to.as_deref())).collect();
        assert_eq!(yours, [(None, Some("everyone")), (None, Some("bob"))]);
        // On its tab: to it, its board none the wiser.
        show(&mut m, 3);
        assert_eq!(m.addressed_words(&ALICE).as_deref(), Some("to alice"));
        let effects = send(&mut m, "and the index?");
        assert!(queued(&m, &ALICE) > before || sent(&effects) == [&ALICE], "{effects:?}");
        assert_eq!(m.call_boards(1)[0].1.posts.iter().filter(|p| p.who == "you").count(), 2);
    }

    #[test]
    fn a_members_card_shows_on_every_tab_and_its_answer_goes_to_it() {
        let (mut m, _) = working();
        card(&mut m, BOB, 7);
        assert_eq!((m.talk_lane(), m.talk_addressed()), (Some(HOST), Some(BOB)));
        assert_eq!(m.asker(&BOB).map(|(name, _)| name).as_deref(), Some("bob"));
        show(&mut m, 3);
        assert_eq!(m.talk_addressed(), Some(BOB));
        let answered = m.update(Action::TalkAnswer { card: m.card_id(&BOB, 7), allow: true });
        assert!(matches!(&answered[..], [Effect::AgentAnswer { task: BOB, .. }]), "{answered:?}");
        assert_eq!(m.talk_addressed(), Some(ALICE));
        // Words written to alice stay hers: bob's card waits behind them.
        typed(&mut m, "wait");
        card(&mut m, BOB, 8);
        assert_eq!(m.talk_addressed(), Some(ALICE));
        assert!(m.lanes(&HOST).iter().any(|lane| lane.name == "bob" && lane.state == HeadState::Need));
    }

    fn note(m: &Model, of: &Subject) -> Option<String> {
        m.chat(of).filter(|chat| chat.deny).map(|chat| chat.note.text().to_string())
    }

    fn closes(m: &mut Model, task: Subject, ticket: u64) {
        system(m, Action::AgentEvents { task, events: vec![Event::PermissionClosed { ticket }], at: 1_600 });
    }

    /// Each agent counts its tickets from the start: an answer names whose card the user saw.
    #[test]
    fn an_answer_reaches_the_drawn_cards_agent_though_anothers_has_its_number() {
        let (mut m, _) = working();
        card(&mut m, BOB, 1);
        // Alice asks between bob's card drawn and its answer: bob's stays, and takes it.
        card(&mut m, ALICE, 1);
        assert_eq!(m.talk_addressed(), Some(BOB));
        let allow = |m: &Model, of| Action::TalkAnswer { card: m.card_id(&of, 1), allow: true };
        assert_eq!(m.update(allow(&m, ALICE)), [], "not the card on show");
        let answered = m.update(allow(&m, BOB));
        assert!(
            matches!(&answered[..], [Effect::AgentAnswer { task: BOB, ticket: 1, allow: true, .. }]),
            "{answered:?}"
        );
        assert_eq!(m.talk_addressed(), Some(ALICE), "then hers");
        // Bob's again, withdrawn before its answer: alice's, now on show, takes none of it.
        assert_eq!(m.update(allow(&m, BOB)), []);
        let all = Action::TalkExpand { card: m.card_id(&BOB, 1) };
        let deny = Action::TalkDenyNote { card: m.card_id(&BOB, 1) };
        assert_eq!((m.update(all), m.update(deny), note(&m, &ALICE)), (vec![], vec![], None));
        assert_eq!(m.chat(&ALICE).map(|chat| chat.transcript.cards.len()), Some(1));
        // A key is for the card it was read on.
        let key = m.shown_chat().map(|chat| chat.key("a", Default::default()));
        assert_eq!(key, Some(crate::model::chat::Key::Act(allow(&m, ALICE))));
        // Nor one outside the call.
        assert_eq!(m.update(allow(&m, Subject::Task(9))), []);
    }

    /// A ticket is counted again in each run of an agent: an answer names the run too.
    #[test]
    fn an_answer_to_an_earlier_runs_card_reaches_nothing() {
        let (mut m, _) = working();
        card(&mut m, BOB, 1);
        let seen = m.card_id(&BOB, 1);
        let old = crate::model::chat::CardId { run: seen.run.wrapping_sub(1), ..seen.clone() };
        for act in [
            Action::TalkAnswer { card: old.clone(), allow: true },
            Action::TalkExpand { card: old.clone() },
            Action::TalkDenyNote { card: old.clone() },
            Action::TalkAsk { card: old.clone(), act: crate::ask::Act::Submit },
        ] {
            assert_eq!(m.update(act), []);
        }
        assert_eq!(note(&m, &BOB), None);
        assert!(!m.update(Action::TalkAnswer { card: seen, allow: true }).is_empty());
    }

    /// Esc and Stop act on the tab's agent, never on the one whose card is docked there.
    #[test]
    fn esc_and_stop_never_stop_the_agent_whose_card_is_docked() {
        let (mut m, _) = working();
        let stops = |effects: &[Effect]| {
            let of = |e: &Effect| if let Effect::AgentInterrupt { task } = e { Some(task.clone()) } else { None };
            effects.iter().filter_map(of).collect::<Vec<_>>()
        };
        card(&mut m, BOB, 1);
        system(&mut m, Action::AgentEvents { task: ALICE, events: vec![Event::TurnStarted], at: 1_500 });
        // The mediator's tab: it has no turn to stop.
        assert_eq!((stops(&m.update(Action::TalkEscape)), stops(&m.update(Action::TalkInterrupt))), (vec![], vec![]));
        show(&mut m, 3);
        assert_eq!(m.talk_addressed(), Some(BOB));
        assert!(stops(&m.update(Action::TalkEscape)).is_empty());
        assert_eq!(stops(&m.update(Action::TalkInterrupt)), [ALICE]);
        show(&mut m, 2);
        assert_eq!(stops(&m.update(Action::TalkEscape)), [BOB]);
    }

    /// Words left in bob's composer do not keep him docked once his card closed: alice's card shows.
    #[test]
    fn a_left_draft_docks_nobody_once_its_card_closed() {
        let (mut m, _) = working();
        show(&mut m, 2);
        typed(&mut m, "later");
        show(&mut m, 1);
        card(&mut m, BOB, 1);
        assert_eq!(m.talk_addressed(), Some(BOB));
        card(&mut m, ALICE, 1);
        closes(&mut m, BOB, 1);
        assert_eq!(m.talk_addressed(), Some(ALICE));
        closes(&mut m, ALICE, 1);
        assert_eq!(m.talk_addressed(), Some(HOST));
        assert_eq!(m.chat(&BOB).map(|chat| chat.draft.text()), Some("later"));
    }

    #[test]
    fn at_the_mediators_tab_cmd_enter_sends_and_never_finishes_the_task() {
        let (mut m, _) = working();
        m.update(Action::TalkKeys { on: true });
        assert_eq!((m.talk_sends(), m.done_key()), (false, None));
        typed(&mut m, "skip the tests");
        assert!(m.talk_sends());
        m.update(Action::TalkSendNow);
        assert!(m.chat(&HOST).is_none_or(|chat| chat.draft.text().is_empty()));
    }

    #[test]
    fn two_of_three_named_are_kept_as_those_two() {
        let mut call = Call::new(["bob", "alice", "carol"].map(|n| Member::new(n.into(), None)).to_vec());
        call.post(None, vec![2, 3], "look at auth", 1);
        for n in 0..200 {
            call.post(None, vec![], &n.to_string(), 1);
        }
        call.post(Some(2), vec![], "found it", 2);
        assert_eq!((call.posts[0].to.clone(), call.said().count()), (vec![2, 3], 1), "notes leave the posts room");
    }

    #[test]
    fn members_apart_send_each_other_nothing() {
        let (mut m, _) = working();
        let given = |to| crate::drafts::Given { to, text: "cache it".into(), why: "it is slow".into() };
        for to in [ALICE, HOST] {
            assert_eq!(m.draft_refusal(2, &given(to)).as_deref(), Some(super::super::drafts::APART));
        }
        for of in [BOB, ALICE] {
            says(&mut m, of.clone(), "done");
            gone(&mut m, of);
        }
        system(&mut m, Action::Tick { now: 60_000 });
        up(&mut m, HOST);
        assert_ne!(m.draft_refusal(2, &given(ALICE)).as_deref(), Some(super::super::drafts::APART));
    }

    #[test]
    fn whoever_waits_in_a_call_is_named_on_every_tab() {
        let (mut m, _) = working();
        assert_eq!(m.waiting_agents(&HOST), None);
        card(&mut m, BOB, 1);
        for tab in [HOST, BOB, ALICE] {
            assert_eq!(m.waiting_agents(&tab).as_deref(), Some("bob waits"), "{tab:?}");
        }
        card(&mut m, ALICE, 1);
        assert_eq!(m.waiting_agents(&HOST).as_deref(), Some("bob and alice wait"));
    }

    #[test]
    fn the_mode_picker_acts_on_the_tabs_agent() {
        use crate::row_menu::MenuOf;
        let (mut m, _) = working();
        show(&mut m, 2);
        m.update(Action::RowMenu { row: MenuOf::Permission(BOB), dots: None, keys: true });
        let mode = crate::agents::Permission::Plan;
        assert_eq!(
            m.update(Action::RowMenuChoose { index: Some(2) }),
            [Effect::AgentSetPermission { task: BOB, mode }]
        );
        // alice's card docked there: the reply is hers, the pick still bob's.
        card(&mut m, ALICE, 9);
        assert_eq!((m.talk_addressed(), m.talk_lane()), (Some(ALICE), Some(BOB)));
        m.update(Action::RowMenu { row: MenuOf::Permission(ALICE), dots: None, keys: true });
        assert_eq!(m.row_menu(), None);
        assert_eq!(m.update(Action::TalkPermission { mode }), [Effect::AgentSetPermission { task: BOB, mode }]);
        let model = m.talk_models(&BOB).last().cloned().expect("a model");
        m.update(Action::TalkModel { model: model.clone() });
        let next = |m: &Model, of| m.chat(of).and_then(|chat| chat.model_next.clone());
        assert_eq!((next(&m, &BOB), next(&m, &ALICE)), (Some(model), None));
        // The mediator's tab writes to everyone: no one agent's menu but its own, which is not up.
        show(&mut m, 1);
        m.update(Action::RowMenu { row: MenuOf::Permission(BOB), dots: None, keys: true });
        assert_eq!(m.row_menu(), None);
    }

    #[test]
    fn members_apart_find_nothing_of_each_others_sessions() {
        let (mut m, _) = working();
        let ran = |session: &str| crate::progress::Work {
            runner: "claude".into(),
            session: session.into(),
            ..Default::default()
        };
        m.tasks.get_mut(3).expect("alice").work.push(ran("alice-before"));
        let events = |id: &str| vec![Event::Started { session: Some(id.into()), model: None, mode: None }];
        for (of, id) in [(BOB, "bob-now"), (ALICE, "alice-now")] {
            system(&mut m, Action::AgentEvents { task: of, events: events(id), at: 1_200 });
        }
        let kept = |m: &Model, of| {
            let mut ids: Vec<_> = m.sessions_unsearched(of).into_iter().map(|(_, id)| id).collect();
            ids.sort();
            ids.dedup();
            ids
        };
        assert_eq!(kept(&m, 2), ["alice-before", "alice-now", "bob-now"]);
        // Her worktree too: a session there may be on disk before its id is known.
        let alices = m.tasks.get(3).and_then(|t| t.dir().cloned()).expect("her worktree");
        assert_eq!((m.folders_unsearched(2), m.folders_unsearched(1).len()), (vec![alices], 2));
        for of in [BOB, ALICE] {
            says(&mut m, of.clone(), "done");
            gone(&mut m, of);
        }
        system(&mut m, Action::Tick { now: 60_000 });
        up(&mut m, HOST);
        assert_eq!(kept(&m, 2), ["bob-now"], "apart no more: its own alone");
        assert!(kept(&m, 1).is_empty(), "the mediator reads them");
        assert!(m.folders_unsearched(1).is_empty() && m.folders_unsearched(2).is_empty());
    }

    #[test]
    fn a_denys_words_stay_with_their_agent_while_another_asks() {
        let (mut m, _) = working();
        show(&mut m, 3);
        card(&mut m, BOB, 1);
        m.update(Action::TalkDenyNote { card: m.card_id(&BOB, 1) });
        typed(&mut m, "use the ");
        card(&mut m, ALICE, 1);
        typed(&mut m, "index");
        assert_eq!((note(&m, &BOB).as_deref(), note(&m, &ALICE)), (Some("use the index"), None));
        let denied = m.update(Action::TalkSend);
        let [Effect::AgentAnswer { task: BOB, allow: false, message: Some(words), .. }] = &denied[..] else {
            panic!("{denied:?}")
        };
        assert_eq!(words, "use the index");
        assert_eq!(m.talk_addressed(), Some(ALICE));
        // Withdrawn mid-word: the words go with it, never to the next card.
        card(&mut m, BOB, 2);
        m.update(Action::TalkDenyNote { card: m.card_id(&ALICE, 1) });
        typed(&mut m, "no");
        closes(&mut m, ALICE, 1);
        assert_eq!((m.talk_addressed(), note(&m, &BOB)), (Some(BOB), None));
        // Its own tab clicked again moves nothing; another tab is the user's own move.
        card(&mut m, ALICE, 3);
        show(&mut m, 3);
        assert_eq!(m.talk_addressed(), Some(BOB));
        show(&mut m, 1);
        show(&mut m, 3);
        assert_eq!(m.talk_addressed(), Some(ALICE));
    }

    #[test]
    fn an_other_answers_words_stay_with_their_agent_while_another_asks() {
        use crate::ask::{Act, tests::question};
        let (mut m, _) = working();
        let asks = |m: &mut Model, task: Subject| {
            let (tool, label) = ("AskUserQuestion".to_string(), String::new());
            let (detail, claim) = Default::default();
            let questions = vec![question(2, false)];
            let ask = Event::Permission { ticket: 1, tool, label, detail, len: 0, cut: false, claim, questions };
            system(m, Action::AgentEvents { task, events: vec![Event::TurnStarted, ask], at: 1_500 });
        };
        asks(&mut m, BOB);
        m.update(Action::TalkAsk { card: m.card_id(&BOB, 1), act: Act::Row { question: 0, row: 2 } });
        assert!(m.shown_chat().is_some_and(|chat| chat.answers_other()));
        typed(&mut m, "neither: ");
        asks(&mut m, ALICE);
        typed(&mut m, "cache it");
        assert_eq!(m.update(Action::TalkAsk { card: m.card_id(&ALICE, 1), act: Act::Submit }), []);
        let sent = m.update(Action::TalkAsk { card: m.card_id(&BOB, 1), act: Act::Submit });
        let [Effect::AgentAnswers { task: BOB, answers, .. }] = &sent[..] else { panic!("{sent:?}") };
        assert_eq!(answers[0].other.as_deref(), Some("neither: cache it"));
        // A device names the member too: alice's card takes hers alone.
        let run = m.chat(&ALICE).map_or(0, |chat| chat.run);
        let device = |task| Action::RemoteAnswer { task, ticket: 1, run, answers: vec![vec![0]] };
        let all = crate::model::remote::Grants { read: true, answer: true, start: true, control: true };
        assert_eq!(m.update(device(2).sent_by(Origin::Remote(all))), [], "bob asks nothing now");
        let told = m.update(device(3).sent_by(Origin::Remote(all)));
        assert!(matches!(&told[..], [Effect::AgentAnswers { task: ALICE, .. }]), "{told:?}");
    }

    #[test]
    fn the_board_numbers_the_posts_and_says_who_does_not_see_them() {
        let (mut m, _) = working();
        says(&mut m, BOB, "N+1 query in session.rs:88");
        let (open, board, _) = board(&m, false);
        assert!(open && !self::board(&m, true).0, "open while it runs; a click folds it");
        let bob = &board.posts[0];
        assert_eq!((bob.n, bob.who.as_str(), bob.status.as_str()), (Some(1), "bob", "hidden from alice"));
        assert_eq!((board.posts[1].who.as_str(), board.posts[1].status.as_str()), ("alice", "no answer yet"));
        assert_ne!(bob.colour, crate::theme::identity(None), "in its own colour");
        assert_eq!(board.steps.iter().map(|s| s.state).collect::<Vec<_>>(), [StepState::On, StepState::Todo]);
        says(&mut m, ALICE, "bcrypt cost 14");
        gone(&mut m, BOB);
        gone(&mut m, ALICE);
        system(&mut m, Action::Tick { now: 60_000 });
        up(&mut m, HOST);
        let (open, board, at) = self::board(&m, false);
        assert!(open && at == 1, "under the first message");
        assert!(board.posts.iter().all(|post| post.status == "for claude"));
        says(&mut m, HOST, "Fixed.");
        assert!(!self::board(&m, false).0, "folded once answered");
        // Over: the composer is the mediator's as in any task.
        assert_eq!((m.addressed_words(&HOST), m.everyone(&HOST)), (None, None));
    }

    /// Its answer in, with no session (Codex with `sessions` off; its task back from a machine): the call
    /// stays over, and a start does not ask for the answer again.
    #[test]
    fn a_call_answered_stays_so_without_its_session() {
        let (mut m, _) = working();
        says(&mut m, BOB, "N+1 query");
        says(&mut m, ALICE, "bcrypt cost 14");
        gone(&mut m, BOB);
        gone(&mut m, ALICE);
        system(&mut m, Action::Tick { now: 60_000 });
        up(&mut m, HOST);
        says(&mut m, HOST, "Fixed.");
        gone(&mut m, HOST);
        assert!(m.tasks.get(1).is_some_and(|task| task.session.is_none()));
        assert_eq!((m.lanes(&HOST)[0].line.as_str(), board(&m, false).1.note), ("answered", None));
        let effects = m.update(Action::TalkStart);
        let told = effects.iter().find_map(|effect| match effect {
            Effect::StartAgent { start: crate::agents::Start::New(launch), .. } => launch.body.clone(),
            _ => None,
        });
        assert!(told.is_some_and(|told| told.contains("N+1 query") && !told.contains("Do the task now")));
        assert_eq!(m.call_phase(1), Some(Phase::Over));
    }

    /// Its answer counts though its next turn, a queued message's, is cut; also one in the batch of its exit.
    #[test]
    fn an_answer_counts_whatever_comes_next() {
        let answers = |m: &mut Model, more: Vec<Event>| {
            for (member, said) in [(BOB, "N+1 query"), (ALICE, "bcrypt cost 14")] {
                says(m, member.clone(), said);
                gone(m, member);
            }
            system(m, Action::Tick { now: 60_000 });
            up(m, HOST);
            system(m, Action::AgentEvents { task: HOST, events: vec![Event::TurnStarted], at: 1_500 });
            if more.is_empty() {
                typed(m, "and add a test");
                m.update(Action::TalkSend);
            }
            let text = Event::Text { text: crate::transcript::Text::new("Fixed.") };
            let end = Event::TurnFinished { outcome: crate::transcript::Outcome::Completed };
            system(m, Action::AgentEvents { task: HOST, events: [vec![text, end], more].concat(), at: 1_600 });
        };
        let (mut m, _) = working();
        answers(&mut m, Vec::new());
        assert_eq!(m.call_phase(1), Some(Phase::Answer), "the queued message's turn runs");
        gone(&mut m, HOST);
        assert_eq!((m.call_phase(1), m.lanes(&HOST)[0].line.as_str()), (Some(Phase::Over), "answered"));
        let (mut m, _) = working();
        answers(&mut m, vec![Event::Exited { code: Some(1), signal: None, details: false }]);
        gone(&mut m, HOST);
        assert_eq!((m.call_phase(1), m.lanes(&HOST)[0].line.as_str()), (Some(Phase::Over), "answered"));
    }

    /// Paused by a quit in the middle of its turn: what that turn said is no answer once resumed.
    #[test]
    fn a_half_turn_read_back_is_no_answer() {
        let (mut m, _) = working();
        for (member, said) in [(BOB, "N+1 query"), (ALICE, "bcrypt cost 14")] {
            says(&mut m, member.clone(), said);
            gone(&mut m, member);
        }
        system(&mut m, Action::Tick { now: 60_000 });
        up(&mut m, HOST);
        let half = vec![Event::TurnStarted, Event::Text { text: crate::transcript::Text::new("Looking.") }];
        system(&mut m, Action::AgentEvents { task: HOST, events: half, at: 1_500 });
        gone(&mut m, HOST);
        m.tasks.get_mut(1).unwrap().board.as_mut().unwrap().end(Phase::Paused, "Taloplex quit", 1_000);
        m.agents.push(HOST);
        m.chat_mut(&HOST).unwrap().transcript.started(true);
        system(&mut m, Action::Tick { now: 61_000 });
        assert_eq!((m.call_phase(1), m.lanes(&HOST)[0].line.as_str()), (Some(Phase::Paused), "paused"));
        says(&mut m, HOST, "Fixed.");
        assert_eq!((m.call_phase(1), m.lanes(&HOST)[0].line.as_str()), (Some(Phase::Over), "answered"));
    }

    /// Paused by a quit, then gone on with in the mediator's own session: at work, then answered.
    #[test]
    fn a_paused_call_gone_on_with_is_answered() {
        let (mut m, _) = working();
        for (member, said) in [(BOB, "N+1 query"), (ALICE, "bcrypt cost 14")] {
            says(&mut m, member.clone(), said);
            gone(&mut m, member);
        }
        system(&mut m, Action::Tick { now: 60_000 });
        up(&mut m, HOST);
        m.tasks.get_mut(1).unwrap().board.as_mut().unwrap().end(Phase::Paused, "Taloplex quit", 1_000);
        system(&mut m, Action::AgentEvents { task: HOST, events: vec![Event::TurnStarted], at: 1_500 });
        assert_eq!(m.call_phase(1), Some(Phase::Answer));
        says(&mut m, HOST, "Fixed.");
        assert_eq!((m.call_phase(1), m.lanes(&HOST)[0].line.as_str()), (Some(Phase::Over), "answered"));
    }

    /// A done call whose own worktree went: a member's tab opened brings the task and its worktree back,
    /// never the mediator's agent; the user's own opening of the task does.
    #[test]
    fn a_done_calls_member_opened_starts_no_mediator() {
        for (opened, starts) in [(vec![2], false), (vec![1], true), (vec![1, 2], true)] {
            let (mut m, _) = working();
            for member in [BOB, ALICE] {
                gone(&mut m, member);
            }
            let path = crate::repos::worktree_dir("/w", "/code/app", &m.repos, "login");
            let link = crate::sessions::Link {
                runner: "claude".into(),
                id: "5f3b2c1a-0000-4000-8000-000000000001".into(),
                state: None,
            };
            let task = m.tasks.get_mut(1).unwrap();
            (task.state, task.session) = (crate::tasks::State::Done, Some(link));
            task.made = Some(crate::tasks::Made {
                repo: "/code/app".into(),
                branch: "login".into(),
                path: path.clone(),
                asked: path.clone(),
                root: "/w".into(),
                removed: true,
                own: true,
            });
            let asked: Vec<Effect> = opened.iter().flat_map(|id| m.update(Action::TaskTalk { id: *id })).collect();
            assert!(asked.iter().any(|e| matches!(e, Effect::AddWorktree { restore: true, .. })), "{opened:?}");
            assert!(m.tasks.get(1).is_some_and(|task| task.undone()));
            let (repo, mut repos) = ("/code/app".into(), m.repos.clone());
            let (name, branch) = ("login".to_string(), Some("login".into()));
            repos[0].worktrees.push(crate::repos::Worktree { name, path: path.clone(), branch, locked: false });
            let back = Action::WorktreeAdded { repo, path: path.clone(), asked: path, fresh: false, repos };
            let effects = system(&mut m, back);
            let goes = |e: &Effect| matches!(e, Effect::ReadSession { .. } | Effect::StartAgent { .. });
            assert_eq!(effects.iter().any(goes), starts, "{opened:?}: {effects:?}");
        }
    }

    /// A member's tab says where it works; the state never waits on a chat that is not there.
    #[test]
    fn a_members_tab_names_its_worktree() {
        let (m, _) = working();
        let mut rows = crate::chat_page::rows(&Transcript::default(), &look());
        m.lane_rows(&BOB, |_| false, &mut rows);
        assert!(matches!(&rows[..], [Row::Rule { text, .. }] if text.starts_with("bob's own worktree · ")));
        let mut m = filed();
        assert_eq!(m.lanes(&HOST), [], "no tab before the call begins");
        begun(&mut m);
        assert_eq!(m.lanes(&HOST).len(), 3);
    }
}
