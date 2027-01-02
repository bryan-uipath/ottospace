//! The native conversation in the drawer: transcripts folded from the runner's events, a
//! composer draft and a permission card per conversation, and the Chat | Terminal switch. Only
//! the user sends, answers, interrupts or switches, and only in the conversation shown.
//! Design: `docs/ai/agent-runners.md`.

use super::call_box::freely;
use super::personas::{Kind, Persona, WORKER};
use super::{Action, Effect, Model};
use crate::activity::Pulse;
use crate::agents;
use crate::ask::{self, Act, Form};
use crate::drafts::Status as DraftStatus;
use crate::edit::Field;
use crate::runner::{RunnerId, SetMode, Status, Support};
use crate::talk::{self, Chip, Subject};
use crate::tasks::{Group, Pasted, Queued, State};
use crate::transcript::{Event, Transcript, View};

/// Why a client's send, answer, interrupt or switch is refused.
pub const USERS_ALONE: &str = "only the user sends to, answers or interrupts a conversation's agent";
/// Why a client's report of an agent's events is refused: only ottospace's own runner reports.
pub const RUNNERS_ALONE: &str = "only Taloplex's own runner reports an agent's events";
/// Why a client's collapse of a dial is refused: it is how the user keeps their drawer.
pub const DIAL_USERS: &str = "only the user collapses or opens a conversation's dial";
pub const DRILL_USERS: &str = "only the user opens a sub-agent's view or goes back";

/// The most characters a composer draft holds.
pub const MAX_DRAFT: usize = 100_000;

/// The most characters a conversation's queued messages hold together: its task's file stays
/// small enough to read back (`config::load_tasks`).
pub const MAX_QUEUE: usize = 100_000;
/// Why ↵ queued nothing: the queue is full; the message stays in the composer.
pub const QUEUE_FULL: &str = "The queue is full: send or remove a queued message first. This one stays in the box";
/// Why Edit took nothing back: the composer has no room for it beside what is written.
pub const NO_ROOM: &str = "No room in the box for that message (or its images) beside what is written: it stays queued";

/// The most conversations whose transcript is kept: twice the sessions whose reads are kept.
const KEPT: usize = crate::talk::KEPT * 2;

/// What a task's model menu may hand it to: another runner's model, the worker, a saved agent.
#[derive(Clone, Debug, PartialEq)]
pub struct Handover {
    /// Its key: a model's tag (`codex-gpt-6-astra`), an agent's row (`worker`, `@bob`).
    pub key: String,
    /// The agent tag the task then starts with.
    pub tag: String,
    /// As drawn: `codex · gpt-6-astra`, `bob`.
    pub name: String,
    /// An agent's colour (`theme::IDENTITY`); none for a model.
    pub colour: Option<u8>,
}

impl Handover {
    /// `%atlas`, not `@bob`.
    pub(super) fn is_machine(&self) -> bool {
        self.key.starts_with('%')
    }
}

/// A handover the user picked, waiting for their next message.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Handing {
    pub task: crate::tasks::TaskId,
    pub to: Handover,
    /// The user sent a message since the pick: it waits for the handover; a queue before it does not.
    pub armed: bool,
    /// The first held message's id: those queued before it still go to the outgoing agent.
    pub from: u64,
    /// Its agent asked for a handoff (`handover_ask`): the one it had then, its time. None: not yet.
    pub asked: Option<Option<u64>>,
    /// A turn ended with none saved: the user's next ↵ asks again (a later handoff still counts).
    pub again: bool,
}

impl Handing {
    /// To a machine, not another agent here.
    pub(super) fn moves(&self) -> bool {
        self.to.is_machine()
    }
}

/// A card as the user saw it: whose, in which run of its agent (`Chat::run`), and its ticket. A
/// ticket alone is another agent's too, and a later run's: each counts its own from the start.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CardId {
    pub of: Subject,
    pub run: u64,
    pub ticket: u64,
}

/// One conversation drawn natively.
#[derive(Clone, Debug, PartialEq)]
pub struct Chat {
    pub subject: Subject,
    pub transcript: Transcript,
    /// The composer's text, kept while another conversation shows.
    pub draft: Field,
    /// The user writes words for a Deny (`note`): ↵ denies the card with them.
    pub deny: bool,
    /// The Deny's words, typed in the card: the composer's draft stays as it is.
    pub note: Field,
    /// A message ↵ sent while its agent was not running: sent once the agent it started has.
    pub queued: Option<String>,
    /// Its btw column, while open (`btw`): side questions to its running agent.
    pub btw: Option<super::btw::Btw>,
    /// The draft holds a btw answer ("Use as my answer"): the model's words, never in the state.
    pub untrusted: bool,
    /// What ottospace added to its agent's run beside the user's words: its context dot.
    pub added: Option<agents::Added>,
    /// The first message's entry, and the user's line as text and tag pills (`compose::parts`).
    pub asked: Option<(u64, Vec<crate::compose::Part>)>,
    /// Images pasted in its composer, sent with its next message (or queued with it).
    pub images: Vec<Pasted>,
    /// Its task's queued messages wait for the user's ↵ (an empty composer sends the next): they
    /// stopped the turn, or the queue was read back after a restart. The queue is the task's
    /// (`Task::queued`, `Model::queue_of`).
    pub held: bool,
    /// The user's ↵ found no room: its queue waits in line (`room::replies`), its next sent once there is.
    pub lined: bool,
    /// Since when, while it does.
    pub lined_at: u64,
    /// The sub-agent whose own calls the drawer shows (its call's id), drilled into by the user.
    pub drilled: Option<String>,
    /// The list of the shown level's sub-agents is open ("+n").
    pub switcher: bool,
    /// The model the user picked while a turn ran: its agent is switched once the turn ends.
    pub model_next: Option<String>,
    /// The permission mode the user picked, until its CLI says it is in it.
    pub mode_asked: Option<agents::Permission>,
    /// Which start of an agent its process is, counted over every conversation (`Model::runs`):
    /// its tickets start again at each, so a device's answer names both.
    pub run: u64,
    /// A machine's job taken up again at rest (`rests_there`), no turn or card of it heard since.
    pub rests: bool,
    /// Its process was started asking nothing (`Launch::bypass`).
    pub unasked: bool,
    /// A call's mediator, started anew, that has said and done nothing yet: what others than ottospace sent
    /// it since its first message (their ids 0), for the next one if it ends so (`requeue_unheard`).
    pub unheard: Option<Vec<Queued>>,
    /// The last message of a device without `control` its process was sent (`Queued::device`): queued again
    /// as such if its write fails (`AgentSendFailed`, in the same step as the send).
    pub device: Option<String>,
    /// Comments taken for its draft whose picture the shell is still keeping: ↵ waits for them.
    pub commenting: u32,
    /// The user's Resume after a limit: at this time (ms since 1970) its agent is sent `continue`.
    pub resume_at: Option<u64>,
}

impl Chat {
    /// Its agent is sent `text`, not ottospace's own: kept while the agent has said nothing (`unheard`).
    fn sending(&mut self, text: &str, images: &[Pasted], device: bool, draft: Option<u64>) {
        if device {
            self.device = Some(text.into());
        }
        if let Some(sent) = &mut self.unheard {
            sent.push(Queued { id: 0, text: text.into(), images: images.to_vec(), device, draft, calls: Vec::new() });
        }
    }

    /// The sub-agent shown, while its call is still kept (one evicted shows the agent again).
    pub fn drilled(&self) -> Option<&crate::transcript::Face> {
        self.transcript.face(self.drilled.as_deref()?)
    }

    /// What the agent waits on (`Transcript::waiting`), for its own view: never a sub-agent's.
    pub fn waiting(&self) -> Option<(&crate::transcript::Open, usize)> {
        self.transcript.waiting().filter(|_| self.drilled().is_none())
    }

    /// The wake its agent sleeps until, for its own view: never a sub-agent's.
    pub fn sleeping(&self) -> Option<&crate::transcript::Wake> {
        self.transcript.sleeping().filter(|_| self.drilled().is_none())
    }

    /// Up one level: the parent sub-agent if it is kept, else the agent; the list closes.
    fn back(&mut self) {
        let up = self.drilled().and_then(|face| face.parent.clone()).filter(|of| self.transcript.face(of).is_some());
        (self.drilled, self.switcher) = (up, false);
    }

    /// How deep the drawer is: 0 the agent, 1 a sub-agent of it, 2 one of that one's, ….
    pub fn depth(&self) -> usize {
        let mut depth = 0;
        let mut at = self.drilled();
        // At most one step a kept sub-agent: a chain of parents never loops forever.
        while let Some(face) = at.filter(|_| depth <= self.transcript.faces_kept()) {
            depth += 1;
            at = face.parent.as_deref().and_then(|of| self.transcript.face(of));
        }
        depth
    }

    /// The card shown.
    pub fn card_shown(&self) -> Option<CardId> {
        let ticket = self.transcript.cards.front()?.ticket;
        Some(CardId { of: self.subject.clone(), run: self.run, ticket })
    }

    /// The card shown, and whether a cut request was opened whole (`TalkExpand`): another picture.
    pub fn card_look(&self) -> Option<(CardId, bool)> {
        self.card_shown().zip(self.transcript.cards.front().map(|card| card.cut && card.expanded))
    }

    /// True if `ticket` is the card shown: an answer or Show all is for what the user saw.
    pub fn front_is(&self, ticket: u64) -> bool {
        self.transcript.cards.front().is_some_and(|card| card.ticket == ticket)
    }

    /// The question card shown, unless a Deny's message is written under it.
    pub fn form(&self) -> Option<&Form> {
        self.transcript.cards.front().and_then(|card| card.ask.as_ref()).filter(|_| !self.deny)
    }

    /// The cursor of the question card shown is on "Other…": typing goes there.
    pub fn answers_other(&self) -> bool {
        self.form().is_some_and(Form::on_other)
    }

    /// The words typed in its card: a Deny's, or a question's "Other…".
    pub(super) fn card_field(&self) -> Option<&Field> {
        if self.deny {
            return Some(&self.note);
        }
        let form = self.form().filter(|form| form.on_other())?;
        form.other(form.cursor.0)
    }

    /// An edit of the words typed in its card: a Deny's, or a question's "Other…", which they pick.
    pub(super) fn card_edit(&mut self, edit: crate::edit::Edit) {
        if self.deny {
            return drop(self.note.apply(edit));
        }
        let other = self.answers_other();
        if let Some(form) = self.transcript.form_mut().filter(|_| other) {
            if let Some(field) = form.typing() {
                field.apply(edit);
            }
            form.typed();
        }
    }

    /// What `key` does in it: a question card's keys while one is shown, else `key`'s.
    pub fn key(&self, key: &str, mods: crate::keys::Mods) -> Key {
        if self.btw.as_ref().is_some_and(|btw| btw.keys) {
            return super::btw::Btw::key(key, mods);
        }
        if super::btw::is_key(key, mods) {
            return Key::Act(Action::BtwOpen);
        }
        // Esc leaves the list or a sub-agent's view before it declines a question.
        if key == "escape" && (self.switcher || self.drilled().is_some()) {
            return Key::Act(Action::TalkEscape);
        }
        let card = self.card_shown().filter(|_| !self.deny);
        match (card.as_ref(), self.form()) {
            (Some(card), Some(form)) => ask_key(key, mods, card, form.on_other()),
            // ↵ with a Deny's words: the Deny of the card they are under (the Deny takes them).
            (None, _) if let Some(card) = self.card_shown().filter(|_| self.deny && key == "enter" && bare(mods)) => {
                Key::Act(Action::TalkAnswer { card, allow: false })
            }
            (card, _) => self::key(key, mods, card),
        }
    }

    pub(crate) fn new(subject: Subject) -> Self {
        let (transcript, draft) = (Transcript::default(), Field::lines(MAX_DRAFT));
        let (queued, btw, added, asked) = (None, None, None, None);
        let (held, images) = (false, Vec::new());
        Self {
            subject,
            transcript,
            draft,
            deny: false,
            note: Field::lines(MAX_DRAFT),
            queued,
            btw,
            untrusted: false,
            added,
            asked,
            held,
            lined: false,
            lined_at: 0,
            images,
            drilled: None,
            switcher: false,
            model_next: None,
            mode_asked: None,
            run: 0,
            rests: false,
            unasked: false,
            unheard: None,
            device: None,
            commenting: 0,
            resume_at: None,
        }
    }
}

/// The button at the composer's right (`Model::composer_button`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Primary {
    /// `TalkStart`: go on with its session, or start its task's agent.
    Resume,
    Start,
}

/// A task's first message as its start sends it: its line (else title), its images, its line as pills.
fn first_message(task: &crate::tasks::Task) -> (String, Vec<Pasted>, Vec<crate::compose::Part>) {
    let line = task.line.clone().unwrap_or_else(|| task.title.clone());
    let parts = crate::compose::parts(&line, task);
    (line, task.images.clone(), parts)
}

/// A message that waited on a start back in the composer, unless the user wrote another since.
fn unqueue(chat: &mut Chat) {
    if let Some(text) = chat.queued.take().filter(|_| chat.draft.text().is_empty()) {
        chat.draft = Field::lines(MAX_DRAFT);
        chat.draft.apply(crate::edit::Edit::Paste(text));
    }
}

/// What a key does in a native conversation that has the keyboard.
#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    /// Dispatch this action.
    Act(Action),
    /// ⇧↵ or ⌥↵: a new line in the draft.
    Newline,
    /// To the composer's field: an editing key, or text the input method types.
    Field,
    /// Nothing at all: a card has the keys, and this one is not among its answers.
    Swallow,
    /// Not the conversation's: a ⌘ shortcut goes on to its binding.
    Pass,
}

fn bare(mods: crate::keys::Mods) -> bool {
    mods == crate::keys::Mods::default()
}

/// The key `key` with `mods`, while a card waits (`card`; no Deny's message is
/// written) or not.
/// On a card ↵ does nothing, so an Allow is never a reflex: `a` allows, `d` denies, `s` shows
/// all, `m` writes a message for the Deny. In the composer ↵ sends (or denies with the message),
/// ⇧↵ or ⌥↵ starts a new line, Esc leaves, or stops a running turn. ⌃G, card or not: the
/// draft in the user's editor, or back to the editor that has it.
pub fn key(key: &str, mods: crate::keys::Mods, card: Option<&CardId>) -> Key {
    if mods.cmd {
        return Key::Pass;
    }
    let bare = !mods.ctrl && !mods.alt && !mods.shift;
    match key {
        "escape" => Key::Act(Action::TalkEscape),
        "g" if mods.ctrl && !mods.alt && !mods.shift => Key::Act(Action::EditorOpen),
        _ if let Some(card) = card => match key {
            "a" if bare => Key::Act(Action::TalkAnswer { card: card.clone(), allow: true }),
            "d" if bare => Key::Act(Action::TalkAnswer { card: card.clone(), allow: false }),
            "s" if bare => Key::Act(Action::TalkExpand { card: card.clone() }),
            "m" if bare => Key::Act(Action::TalkDenyNote { card: card.clone() }),
            _ => Key::Swallow,
        },
        "enter" if mods.shift || (mods.alt && !mods.ctrl) => Key::Newline,
        "enter" if bare => Key::Act(Action::TalkSend),
        _ => Key::Field,
    }
}

/// A key on a question card (`typing`: the cursor is on an "Other…" row, whose words take the
/// letters, digits and space). ↑/↓ or j/k move, space picks, 1 to 9 pick that row, ⇥ / ⇧⇥ go
/// between questions, ↵ answers (and goes on, or sends), Esc declines.
pub fn ask_key(key: &str, mods: crate::keys::Mods, card: &CardId, typing: bool) -> Key {
    if mods.cmd {
        return Key::Pass;
    }
    let bare = !mods.ctrl && !mods.alt && !mods.shift;
    let act = |act| Key::Act(Action::TalkAsk { card: card.clone(), act });
    let digit = key.parse::<usize>().ok().filter(|n| key.len() == 1 && *n > 0);
    match key {
        "escape" => act(Act::Decline),
        "enter" if bare => act(Act::Submit),
        "up" => act(Act::Move { down: false }),
        "down" => act(Act::Move { down: true }),
        "tab" if !mods.ctrl && !mods.alt => act(Act::Tab { forward: !mods.shift }),
        _ if typing => Key::Field,
        "k" if bare => act(Act::Move { down: false }),
        "j" if bare => act(Act::Move { down: true }),
        "space" if bare => act(Act::Toggle),
        _ if let Some(n) = digit.filter(|_| bare) => act(Act::Number { n }),
        _ => Key::Swallow,
    }
}

impl Model {
    pub fn chat(&self, subject: &Subject) -> Option<&Chat> {
        self.chats.iter().find(|chat| chat.subject == *subject)
    }

    pub(crate) fn chat_mut(&mut self, subject: &Subject) -> Option<&mut Chat> {
        self.chats.iter_mut().find(|chat| chat.subject == *subject)
    }

    /// The conversation the open drawer shows, if it is drawn natively and its agent runs.
    pub fn shown_chat(&self) -> Option<&Chat> {
        self.chat(&self.talk_addressed()?).filter(|chat| chat.transcript.live)
    }

    pub(super) fn shown_chat_mut(&mut self) -> Option<&mut Chat> {
        let subject = self.talk_addressed()?;
        self.chat_mut(&subject).filter(|chat| chat.transcript.live)
    }

    /// The shown conversation while `card` is its card: an answer is for the card the user saw,
    /// never another agent's, or an earlier run's, with the same number.
    fn carded_mut(&mut self, card: &CardId) -> Option<&mut Chat> {
        self.shown_chat_mut().filter(|chat| chat.card_shown().as_ref() == Some(card))
    }

    /// `of`'s card `ticket`, in the run its agent is in.
    #[cfg(test)]
    pub(crate) fn card_id(&self, of: &Subject, ticket: u64) -> CardId {
        CardId { of: of.clone(), run: self.chat(of).map_or(0, |chat| chat.run), ticket }
    }

    /// The conversation the open drawer shows: its picked tab's, whoever its card is of.
    fn lane_chat_mut(&mut self) -> Option<&mut Chat> {
        let subject = self.talk_lane()?;
        self.chat_mut(&subject).filter(|chat| chat.transcript.live)
    }

    /// The shown native conversation whose composer takes a message: its agent runs, or it
    /// ended and ↵ can go on with it (`talk_resumes`). Not a watched one.
    pub fn shown_draft_chat(&self) -> Option<&Chat> {
        let subject = self.talk_addressed()?;
        self.chat(&subject).filter(|_| self.draft_open(&subject))
    }

    /// True if `subject`'s composer takes a message, shown or kept in a pane: its agent runs, or it
    /// ended and ↵ can go on with it (`resumes`). Not a watched one.
    pub fn draft_open(&self, subject: &Subject) -> bool {
        let Some(chat) = self.chat(subject) else { return false };
        let native = self.talk_view(subject) == View::Native;
        chat.transcript.live
            || self.call_takes_words(subject)
            || (native && !chat.transcript.watched && self.resumes(subject).is_some())
    }

    pub(super) fn shown_draft_chat_mut(&mut self) -> Option<&mut Chat> {
        let subject = self.shown_draft_chat()?.subject.clone();
        self.chat_mut(&subject)
    }

    /// True if the keyboard may go into the conversation: its agent runs, or its native
    /// composer can go on with it.
    pub(super) fn talk_writable(&self, subject: &Subject) -> bool {
        let shown = self.talk.as_ref().is_some_and(|talk| talk.open && talk.task == *subject);
        self.talk_live(subject) || (shown && self.shown_draft_chat().is_some())
    }

    /// The card `ticket` first in its conversation's queue: the one shown. A Deny's message is
    /// for the card it was written under, so it ends.
    pub(super) fn card_first(&mut self, subject: &Subject, ticket: Option<u64>) {
        let Some(chat) = self.chat_mut(subject) else { return };
        let cards = &mut chat.transcript.cards;
        let at = ticket.and_then(|ticket| cards.iter().position(|card| card.ticket == ticket));
        if let Some(card) = at.filter(|at| *at > 0).and_then(|at| cards.remove(at)) {
            cards.push_front(card);
            chat.deny = false;
        }
    }

    /// The composer takes keys: the shown native conversation has the keyboard, no card waits
    /// (or the user writes a Deny's message), and the user's editor does not have its draft.
    /// Or a question card's "Other…" does: the editor has the draft, not it. None while the editor has the keyboard.
    pub fn talk_typing(&self) -> bool {
        let keys = self.talk.as_ref().is_some_and(|talk| talk.keys);
        // Its draft's, or over it as its own conversation is gone (`editor_shown`).
        let edited = |chat: &Chat| self.edits(&chat.subject) || self.editor_shown();
        let free = |chat: &Chat| {
            let btw = chat.btw.as_ref().is_some_and(|btw| btw.keys);
            !btw && !self.editor_keys()
                && (chat.answers_other() || ((chat.transcript.cards.is_empty() || chat.deny) && !edited(chat)))
        };
        keys && !self.editor_keys() && self.shown_draft_chat().is_some_and(free)
    }

    /// The open field's words are never in the state: a side question, the user's words to a
    /// question card, a draft that took a btw answer (the model's words).
    pub fn field_hidden(&self) -> bool {
        match self.field() {
            Some(("btw" | "card", _)) => true,
            // A task's brief is an agent's words.
            Some(("compose", _)) => self.compose_brief.is_some(),
            // A repository's name may be a private one's: drawn, never in the state.
            Some(("clone", _)) => true,
            // The cookie import's filter names the user's sites: drawn, never in the state.
            Some(("cookie", _)) => true,
            // A slot's title words are a window's title: drawn, never in the state.
            Some(("slot", _)) => true,
            // A web address may carry a token: drawn, never in the state.
            Some(("address", _)) => true,
            // A project's name, as its title: drawn, never in the state. Nor what a section of `config.ts` asked for.
            Some(("project" | "own", _)) => true,
            // Nor a file's name.
            Some(("file", _)) => true,
            // A comment's words are the user's review: drawn, never in the state.
            Some(("comment", _)) => true,
            // Nor what the user asks of an app in Design, or calls a new thing.
            Some(("design" | "name", _)) => true,
            // Nor a work packet's title.
            Some(("packet", _)) => true,
            // Nor a note for a routine's next run.
            Some(("board", _)) => true,
            // Go to finds by address and prompt, pasted ones too: drawn, never in the state.
            Some(("palette", _)) => self.palette.as_ref().is_some_and(|palette| palette.goto.is_some()),
            // Its draft's chat: also an ended one the composer goes on with.
            // A Deny's words (`chat.deny`): the user's, for the agent alone.
            Some(("talk", _)) => {
                self.shown_draft_chat().is_some_and(|chat| chat.answers_other() || chat.untrusted || chat.deny)
            }
            _ => false,
        }
    }

    /// The composer's draft; while a question card's cursor is on "Other…", its words.
    pub(super) fn talk_draft(&self) -> Option<&Field> {
        let chat = self.shown_draft_chat()?;
        if chat.answers_other() && !chat.deny { chat.card_field() } else { chat.card_field().or(Some(&chat.draft)) }
    }

    /// An edit of `talk_draft`. Words typed on "Other…" pick it.
    pub(super) fn talk_edit(&mut self, edit: crate::edit::Edit) {
        self.several = None;
        self.talk_edit_field(edit);
        self.mention_edited();
    }

    fn talk_edit_field(&mut self, edit: crate::edit::Edit) {
        let Some(chat) = self.shown_draft_chat_mut() else { return };
        if chat.deny || chat.answers_other() {
            return chat.card_edit(edit);
        }
        chat.draft.apply(edit);
    }

    /// Saves `given` as task `id`'s handoff, superseding its last, with its runner's name. A
    /// handoff that fails its checks, or a task that is gone, saves nothing.
    pub(crate) fn task_handoff(&mut self, id: crate::tasks::TaskId, given: crate::handoff::Given, at: u64) {
        let Ok(given) = given.checked() else { return };
        let runner = self.runner_of(&Subject::Task(id)).map(|runner| runner.name().to_string());
        if let Some(task) = self.tasks.get_mut(id) {
            task.handoff = Some(crate::handoff::Handoff::over(task.handoff.as_ref(), given, at, runner));
        }
        // A new one comes folded, as the first: only the user's click opens it.
        self.handoffs_open.retain(|open| *open != id);
    }

    /// The runner a Continue on task `id`'s handoff hands it to: the first other than its own.
    /// `None`: no handoff, the task is not live, or its agent is being stopped.
    pub fn handoff_next(&self, id: crate::tasks::TaskId) -> Option<RunnerId> {
        if !self.handoff_ready(id) {
            return None;
        }
        let now = self.runner_of(&Subject::Task(id));
        RunnerId::ALL.into_iter().find(|runner| Some(*runner) != now)
    }

    /// Task `id` may go on from its handoff now: it has one, its agent is not being stopped, and
    /// its session is not at work or held elsewhere. One writer at a time.
    fn handoff_ready(&self, id: crate::tasks::TaskId) -> bool {
        // A done task is gone on with by nobody.
        // A worker's goes on there, or is brought back.
        let here = |task: &crate::tasks::Task| task.undone() && task.machine.is_none();
        let saved = self.tasks.get(id).is_some_and(|task| here(task) && task.handoff.is_some());
        saved && !self.call_draws(id) && !self.ending.contains(&Subject::Task(id)) && !self.session_away(id)
    }

    /// What a task's model menu hands it to: the worker and each saved agent that runs
    /// something, then another runner's models. Never the dispatcher or the briefer: theirs are
    /// ottospace's jobs. Its own runner's models are `talk_models`: those switch in place.
    pub fn talk_agents(&self, subject: &Subject) -> Vec<Handover> {
        // A call's agents are its own: none is handed to another while it goes on.
        match subject.task().filter(|id| !self.call_draws(*id)) {
            Some(_) => self.every_agent(subject),
            None => Vec::new(),
        }
    }

    /// `talk_agents`, in a call too.
    pub(super) fn every_agent(&self, subject: &Subject) -> Vec<Handover> {
        // Its own runner's never: those switch in place, or not at all (Codex).
        let here = self.runner_of(subject);
        let models = RunnerId::ALL.into_iter().filter(|runner| Some(*runner) != here).flat_map(|runner| {
            self.models.of(runner).iter().map(move |id| {
                let tag = crate::agents::tag(runner, id);
                Handover { key: tag.clone(), tag, name: self.model_label(Some(runner), id), colour: None }
            })
        });
        // A saved agent only as its file runs: a `claude.md` is the runner's name, not the file.
        let offered =
            |p: &Persona| !p.broken && (p.kind == Kind::Worker || (p.kind == Kind::Saved && self.is_saved(&p.name)));
        let agents = self.personas().into_iter().filter(offered).map(|p| Handover {
            key: p.key(),
            tag: if p.kind == Kind::Worker { self.default_agent().to_string() } else { p.name.clone() },
            colour: Some(p.colour),
            name: p.name,
        });
        agents.chain(models).collect()
    }

    /// A model as the model menu names it, its runner's name before it: `claude · opus-5.5`.
    pub(crate) fn model_label(&self, runner: Option<RunnerId>, id: &str) -> String {
        let short = crate::sessions::short_model(id).unwrap_or_else(|| id.to_string());
        match runner {
            Some(runner) => format!("{} · {short}", runner.name()),
            None => short,
        }
    }

    /// The model chip opens a menu: a model to switch to, or an agent to go on with.
    pub fn talk_switch(&self, subject: &Subject) -> bool {
        !self.talk_models(subject).is_empty() || !self.talk_agents(subject).is_empty()
    }

    /// The agent task `id` works under, as its row's key: a saved agent's (`@bob`), else the worker.
    pub fn task_agent_key(&self, id: crate::tasks::TaskId) -> Option<String> {
        let task = self.tasks.get(id)?;
        Some(self.agent_key(task.who()))
    }

    /// The row's key of the agent tag `who` starts, as `personas` files it: a saved agent's
    /// (`@bob`), a built-in's file its row (`briefer`), else the worker.
    pub(super) fn agent_key(&self, who: Option<&str>) -> String {
        let Some(name) = who.filter(|name| self.is_saved(name)) else { return WORKER.to_string() };
        let name = name.to_lowercase();
        if crate::agents::BUILTIN.contains(&name.as_str()) { name } else { format!("@{name}") }
    }

    /// True if `key` (a `Handover`'s) is what task `id` runs now: the worker while the default is
    /// a saved agent is that agent (`default_agent: bob`).
    pub fn handover_own(&self, id: crate::tasks::TaskId, key: &str) -> bool {
        let key = if key == WORKER { self.agent_key(Some(self.default_agent())) } else { key.to_string() };
        self.task_agent_key(id) == Some(key)
    }

    /// Its messages wait for the user's ↵, the one written meanwhile back in the composer.
    pub(super) fn hold_queue(&mut self, subject: &Subject) {
        if let Some(chat) = self.chat_mut(subject) {
            chat.held = true;
            unqueue(chat);
        }
    }

    /// The handover task `id` waits on, picked in its model menu: done at the user's next message.
    pub(crate) fn handing(&self, id: crate::tasks::TaskId) -> Option<&Handing> {
        self.handing.iter().find(|handing| handing.task == id)
    }

    /// True if `subject`'s queue waits for a handover: a message sent since the pick, or a switch
    /// under way (the outgoing agent gets none of it).
    pub(super) fn handover_holds(&self, subject: &Subject) -> bool {
        let Some(id) = subject.task() else { return false };
        self.handing(id).is_some_and(|handing| handing.armed)
            || self.switching.contains(subject)
            || self.continuing.contains(&id)
            || self.move_holds(id)
    }

    /// The user's message, a handover picked: it waits for it from now on.
    fn handover_arm(&mut self, subject: &Subject) {
        let last = self.queue_of(subject).last().map_or(0, |queued| queued.id);
        if let Some(handing) = self.handing.iter_mut().find(|handing| Some(handing.task) == subject.task())
            && !handing.armed
        {
            (handing.armed, handing.from) = (true, last);
            // The handover goes now, room or not.
            self.unline(subject);
        }
    }

    /// True if task `id`'s session is at work or held outside ottospace's drawer: a terminal of
    /// the user's, one of our panes, a process holding it. One writer at a time.
    pub(super) fn session_away(&self, id: crate::tasks::TaskId) -> bool {
        let Some(link) = self.tasks.get(id).and_then(|task| task.session.as_ref()) else { return false };
        let ours = self.agent_runs(&Subject::Task(id));
        let found = self.facts(&link.runner, &link.id).flatten();
        let away = link.state == Some(State::Running) || found.is_some_and(|s| self.in_use(s));
        self.pane_runs(&link.runner, &link.id) || (away && !ours)
    }

    /// The user's Continue: the task is the next runner's from now on. A running agent ends first,
    /// as for a switch of view (`chat_restart`): one writer at a time.
    pub(crate) fn handoff_continue(
        &mut self,
        id: crate::tasks::TaskId,
        agent: Option<String>,
        effects: &mut Vec<Effect>,
    ) {
        // The other runner, now; or one picked in the model menu, at the user's next message.
        let tag = match agent {
            None => self.handoff_next(id).map(|next| next.spec().name.to_string()),
            Some(key) => return self.handover_pick(id, &key, effects),
        };
        let Some(tag) = tag else { return };
        // The card's Continue takes over from a handover picked, not from work on its way to a machine.
        if self.move_holds(id) {
            return effects.push(Effect::Notice { text: "It is moving to a machine: stop that first".into() });
        }
        self.move_drop(id);
        self.handing.retain(|handing| handing.task != id);
        self.continue_with(id, tag, effects);
    }

    /// The model menu's pick of a handover: it waits for the user's next message (`handing`); its
    /// own agent takes the pick back, the messages held going to it. An ask already sent stays sent.
    fn handover_pick(&mut self, id: crate::tasks::TaskId, key: &str, effects: &mut Vec<Effect>) {
        let Some(to) = self.talk_agents(&Subject::Task(id)).into_iter().find(|to| to.key == key) else { return };
        self.move_drop(id);
        let was = self.handing(id).cloned();
        self.handing.retain(|handing| handing.task != id);
        if self.handover_own(id, key) {
            return self.send_queued(&Subject::Task(id), effects);
        }
        if let Some(chat) = self.chat_mut(&Subject::Task(id)) {
            chat.model_next = None;
        }
        let (armed, from, asked, again) =
            was.map_or((false, 0, None, false), |was| (was.armed, was.from, was.asked, was.again));
        self.handing.push(Handing { task: id, to, armed, from, asked, again });
    }

    /// The user's next message, a handover waiting: its agent is asked for a handoff first, the
    /// message held (`send_queued`). True if asked now.
    fn handover_ask(&mut self, subject: &Subject, effects: &mut Vec<Effect>) -> bool {
        let Some(id) = subject.task() else { return false };
        let before = self.tasks.get(id).and_then(|task| task.handoff.as_ref()).map(|handoff| handoff.at);
        let Some(handing) = self.handing.iter_mut().find(|handing| handing.task == id) else { return false };
        if !handing.armed || (handing.asked.is_some() && !handing.again) {
            return false;
        }
        handing.again = false;
        handing.asked = Some(handing.asked.unwrap_or(before));
        let text = format!(
            "The user is handing this task to {} from your next turn on. Save a handoff now with \
             task_handoff (what is done, decisions, what is open, how to verify), then stop: do not \
             go on with the work.",
            handing.to.name
        );
        let now = self.now;
        if let Some(chat) = self.chat_mut(subject) {
            chat.transcript.send_with(&text, Vec::new(), now);
        }
        effects.push(sent(subject, text, Vec::new()));
        self.chat_state(subject);
        true
    }

    /// A handover asked for: once its handoff is saved and its turn over, the task goes on with
    /// the one picked, the user's message its after. A turn over with none saved says so.
    pub(super) fn handover_go(&mut self, id: crate::tasks::TaskId, ended: bool, effects: &mut Vec<Effect>) {
        let Some(Handing { asked: Some(before), to, .. }) = self.handing(id).cloned() else { return };
        let subject = Subject::Task(id);
        let saved = self.tasks.get(id).and_then(|task| task.handoff.as_ref()).map(|handoff| handoff.at);
        let busy = self.chat(&subject).is_some_and(|chat| chat.transcript.live && chat.transcript.busy());
        // Only a handoff newer than the ask.
        if saved.is_none() || saved <= before {
            if ended && to.is_machine() {
                return self.move_failed(id, &to.name, "its agent saved no handoff".into(), effects);
            }
            if ended {
                // Asked again at the user's next ↵; the messages wait for it.
                if let Some(handing) = self.handing.iter_mut().find(|handing| handing.task == id) {
                    handing.again = true;
                }
                if let Some(chat) = self.chat_mut(&subject) {
                    chat.held = true;
                }
                let text = format!("{} not started yet: its agent saved no handoff", to.name);
                effects.push(Effect::Notice { text });
            }
            return;
        }
        // One writer at a time: not while it stops or its session is at work elsewhere.
        if busy || self.ending.contains(&subject) || self.session_away(id) {
            return;
        }
        self.handing.retain(|handing| handing.task != id);
        if let Some(worker) = self.mover(&to.key) {
            return self.move_go(id, worker, effects);
        }
        // Gone since the pick (its file deleted): nothing stops; the messages wait for the user's ↵.
        let Some(to) = self.talk_agents(&subject).into_iter().find(|now| now.key == to.key) else {
            if let Some(chat) = self.chat_mut(&subject) {
                chat.held = true;
            }
            let text = format!("{} not started: it is no longer listed", to.name);
            return effects.push(Effect::Notice { text });
        };
        // Held by a turn with none saved: the handoff came, the messages go to the one picked.
        if let Some(chat) = self.chat_mut(&subject) {
            chat.held = false;
        }
        self.continue_with(id, to.tag, effects);
    }

    /// Task `id` is `tag`'s from its next start.
    pub(super) fn retag(&mut self, id: crate::tasks::TaskId, tag: String, effects: &mut Vec<Effect>) {
        let tag = self.filed_tag(tag);
        self.tasks.set_persona(id, None);
        self.tasks.set_agent(id, tag.clone());
        // A level picked for the outgoing agent is not the next one's.
        self.tasks.set_effort(id, None);
        // Nor a permission mode; a call's is every agent's of it, its new mediator's too, said if it acts unasked.
        let mode = self.tasks.get(id).and_then(|task| task.board.as_ref()?.mode);
        self.tasks.set_permission(id, mode);
        if let Some(mode) = mode.filter(|mode| !freely(*mode).is_empty()) {
            effects.push(Effect::Notice { text: format!("{tag} starts in {}{}", mode.label(), freely(mode)) });
        }
        self.file_persona(id, tag);
    }

    /// Task `id` goes on with `tag` from its handoff: its running agent ends first, one writer at
    /// a time; then `tag` starts, told the checkpoint.
    pub(super) fn continue_with(&mut self, id: crate::tasks::TaskId, tag: String, effects: &mut Vec<Effect>) {
        let from = self.agent_of(id);
        self.retag(id, tag, effects);
        self.handover_keep(id, from);
        self.continuing.retain(|task| *task != id);
        self.continuing.push(id);
        let subject = Subject::Task(id);
        // A model picked mid-turn is the outgoing runner's: it must not tag the task back.
        if let Some(chat) = self.chat_mut(&subject) {
            chat.model_next = None;
        }
        if !self.agent_runs(&subject) {
            return self.continue_start(id, effects);
        }
        if !self.switching.contains(&subject) {
            self.switching.push(subject.clone());
            effects.push(Effect::StopAgent { task: subject });
        }
    }

    /// A continued task's new session: the last runner's is followed no more.
    pub(super) fn continue_start(&mut self, id: crate::tasks::TaskId, effects: &mut Vec<Effect>) {
        self.tasks.unlink(id);
        let subject = Subject::Task(id);
        // The outgoing agent's, until the new one says its own.
        if let Some(chat) = self.chat_mut(&subject) {
            (chat.transcript.model, chat.transcript.mode) = (None, None);
        }
        if let Some(start) = self.agent_start(&subject) {
            let brief = self.tasks.get(id).and_then(|task| task.materials_dir().map(str::to_string));
            self.launch(subject, start, brief, effects);
            self.handover_started(id);
        }
        self.continuing.retain(|task| *task != id);
    }

    /// The runner a conversation's agent is or would be: its session's, else its `@agent`'s.
    pub fn runner_of(&self, subject: &Subject) -> Option<RunnerId> {
        match subject {
            Subject::Session { runner, .. } => RunnerId::named(runner),
            Subject::Task(id) => {
                let task = self.tasks.get(*id)?;
                // An agent started and not linked yet: its own, though the default changed since.
                let started = self.starting.iter().filter(|(of, _)| of == subject).find_map(|(_, runner)| *runner);
                let started =
                    started.or_else(|| self.seeking.iter().find(|seek| seek.task == *id).map(|seek| seek.runner));
                match &task.session {
                    Some(link) => RunnerId::named(&link.runner),
                    None => {
                        started.or_else(|| self.agent(task.agent.as_deref().unwrap_or(self.default_agent())).runner)
                    }
                }
            }
        }
    }

    /// The models `subject`'s running native agent can go on with (`structured.set_model`): its
    /// runner's listed ones. None: it runs in no native view, or its runner cannot change.
    pub fn talk_models(&self, subject: &Subject) -> &[String] {
        let live = self.chat(subject).is_some_and(|chat| chat.transcript.live) && self.agent_runs(subject);
        match self.runner_of(subject).filter(|runner| live && runner.spec().structured.set_model) {
            Some(runner) => self.models.of(runner),
            None => &[],
        }
    }

    /// True if `subject`'s agent can go on in another permission mode (`structured.set_mode`): it
    /// runs in a native view here and is not on its way out. Never a worker's: its policy says what it may do; nor one
    /// that only reads (`agents::reader_args`).
    pub fn talk_modes(&self, subject: &Subject) -> bool {
        let live = self.chat(subject).is_some_and(|chat| chat.transcript.live) && self.agent_runs(subject);
        let live = live && !self.is_ending(subject) && !self.is_switching(subject);
        let reads = subject.task().is_some_and(|id| self.task_reads(id));
        live && !reads && !self.on_worker(subject) && self.runner_of(subject).is_some()
    }

    /// A mode picked for `subject`'s agent is its next turn's, never refused (`SetMode::NextTurn`).
    pub(super) fn mode_waits(&self, subject: &Subject) -> bool {
        self.runner_of(subject).is_some_and(|runner| runner.spec().structured.set_mode == SetMode::NextTurn)
    }

    /// The mode picked that waits for `subject`'s turn to end (`SetMode::NextTurn`).
    pub(crate) fn mode_next(&self, subject: &Subject) -> Option<agents::Permission> {
        let waits = self.mode_waits(subject);
        let chat = self.chat(subject).filter(|chat| waits && chat.transcript.busy())?;
        let on = chat.transcript.mode.as_deref().and_then(agents::Permission::named);
        chat.mode_asked.filter(|next| on != Some(*next))
    }

    /// The permission mode `subject`'s agent is in, as its CLI names it; not said yet, the one picked.
    pub(crate) fn talk_mode(&self, subject: &Subject) -> Option<String> {
        let said = self.chat(subject).and_then(|chat| chat.transcript.mode.clone());
        let picked = || self.picked_permission(subject).filter(|_| self.mode_next(subject).is_none());
        said.or_else(|| picked().map(|mode| mode.id().into()))
    }

    /// The permission mode's chip, while it opens a menu (`talk_modes`): `auto`, `manual`, `mode` (not known yet),
    /// `auto → plan` (`mode_next`).
    pub fn mode_chip(&self, subject: &Subject) -> Option<String> {
        self.talk_modes(subject).then(|| {
            let mode = self.talk_mode(subject).unwrap_or_else(|| "mode".into());
            let known = agents::Permission::named(&mode).map(agents::Permission::label);
            let on = known.or_else(|| crate::talk::unasked(&mode)).map_or(mode.clone(), str::to_string);
            match self.mode_next(subject) {
                Some(next) => format!("{on} → {}", next.label()),
                None => on,
            }
        })
    }

    /// The permission mode `subject`'s resume starts in: the user's pick. None: the CLI's own.
    pub(super) fn picked_permission(&self, subject: &Subject) -> Option<agents::Permission> {
        match subject {
            Subject::Session { .. } => self.session_permissions.iter().find(|(of, _)| of == subject).map(|(_, m)| *m),
            Subject::Task(id) => self.tasks.get(*id)?.permission,
        }
    }

    pub(super) fn keep_permission(&mut self, subject: &Subject, mode: agents::Permission) {
        match subject {
            Subject::Task(id) => self.tasks.set_permission(*id, Some(mode)),
            Subject::Session { .. } => {
                self.session_permissions.retain(|(of, _)| of != subject);
                self.session_permissions.push((subject.clone(), mode));
            }
        }
    }

    /// The effort levels task `subject`'s agent can be picked at: its runner and model's
    /// (`Models::levels`), the model it runs on once known. None: no task, one on a worker (its
    /// `Start` carries none), or a runner and model that take none.
    pub fn talk_efforts(&self, subject: &Subject) -> Vec<String> {
        let task = subject.task().and_then(|id| self.tasks.get(id)).filter(|_| !self.on_worker(subject));
        let Some(task) = task else { return Vec::new() };
        let name = task.agent.as_deref().or(task.persona.as_deref()).unwrap_or(self.default_agent());
        let (models, saved) = (&self.models, &self.saved_agents);
        let Some(launch) = agents::launch(Some(name), self.default_agent(), models, saved, String::new()) else {
            return Vec::new();
        };
        // Continued on another runner, its tag not yet its own: none to offer.
        if task.session.as_ref().is_some_and(|link| RunnerId::named(&link.runner) != Some(launch.runner)) {
            return Vec::new();
        }
        let running = self.chat(subject).and_then(|chat| chat.transcript.model.clone());
        self.models.levels(launch.runner, running.or(launch.model).as_deref())
    }

    /// Task `subject`'s effort pick, and the level its agent runs at with none.
    pub fn talk_effort_picks(&self, subject: &Subject) -> (Option<String>, Option<String>) {
        let Some(task) = subject.task().and_then(|id| self.tasks.get(id)) else { return (None, None) };
        (task.effort.clone(), self.effort_at(task, None).1)
    }

    /// The level `subject`'s agent here was started at (`Some(None)`: the CLI's own). None: none runs.
    fn effort_run(&self, subject: &Subject) -> Option<Option<&str>> {
        self.efforts_run.iter().find(|(of, _)| of == subject).map(|(_, level)| level.as_deref())
    }

    /// The effort chip beside the model's: the level task `subject`'s agent runs at (`effort`: the
    /// CLI's own), and another its next start takes: `low → high`. None: it takes none.
    pub fn effort_chip(&self, subject: &Subject) -> Option<String> {
        let task =
            subject.task().and_then(|id| self.tasks.get(id)).filter(|_| !self.talk_efforts(subject).is_empty())?;
        // On the model waiting for the turn's end, if any: it may not take the level picked.
        let model = self.chat(subject).and_then(|chat| chat.model_next.as_deref()).zip(self.runner_of(subject));
        let ahead =
            model.map(|(model, runner)| crate::tasks::Task { agent: Some(agents::tag(runner, model)), ..task.clone() });
        let next = self.task_effort(ahead.as_ref().unwrap_or(task)).1;
        match self.effort_run(subject).filter(|on| *on != next.as_deref()) {
            Some(on) => Some(format!("{} → {}", on.unwrap_or("default"), next.as_deref().unwrap_or("default"))),
            None => Some(next.unwrap_or_else(|| "effort".into())),
        }
    }

    /// Whether an effort picked now takes effect at once (`TalkEffort`): its agent idle here, on
    /// its session, in a native view (a terminal's turn is not seen), no sub-agent at work.
    pub fn effort_now(&self, subject: &Subject) -> bool {
        let linked = subject.task().and_then(|id| self.tasks.get(id)).is_some_and(|task| task.session.is_some());
        let idle = self.chat(subject).is_some_and(|chat| chat.transcript.live && !chat.transcript.goes_on());
        linked && idle && self.agent_runs(subject) && self.talk_switchable()
    }

    /// The model `subject`'s resume runs on: the one the user last picked (`TalkModel`), a task's
    /// in its `@agent` tag (also one it was filed with). None: the CLI's own default.
    pub(super) fn picked_model(&self, subject: &Subject) -> Option<String> {
        match subject {
            Subject::Session { .. } => self.session_models.iter().find(|(of, _)| of == subject).map(|(_, m)| m.clone()),
            Subject::Task(id) => {
                let task = self.tasks.get(*id)?;
                let runner = RunnerId::named(&task.session.as_ref()?.runner)?;
                let tagged = self.agent(task.agent.as_deref()?);
                tagged.model.filter(|_| tagged.runner == Some(runner))
            }
        }
    }

    /// The model's chip: a task's agent, what it runs on, and a pick waiting (a model for the turn's
    /// end, a handover for the next message): `worker · opus-5.5 → haiku-5.5`.
    pub fn model_chip(&self, subject: &Subject, on: &str) -> String {
        let id = subject.task();
        // Not while a handover ends its agent: the model is still the outgoing one's.
        let key = id.filter(|id| !self.continuing.contains(id)).and_then(|id| self.task_agent_key(id));
        let who = key.and_then(|key| self.talk_agents(subject).into_iter().find(|to| to.key == key));
        let on = who.map_or_else(|| on.to_string(), |who| format!("{} · {on}", who.name));
        let model = self.chat(subject).and_then(|chat| chat.model_next.as_deref());
        let model = model.map(|id| self.model_label(None, id));
        match model.or_else(|| Some(self.handing(id?)?.to.name.clone())) {
            Some(next) => format!("{on} → {next}"),
            None => on,
        }
    }

    /// True if `subject`'s agent runs on `model`, its 1M window or not: `claude-opus-5-5[1m]`.
    pub fn talk_on(&self, subject: &Subject, model: &str) -> bool {
        let on = self.chat(subject).and_then(|chat| chat.transcript.model.as_deref());
        on.is_some_and(|on| on.strip_suffix("[1m]").unwrap_or(on) == model)
    }

    /// True if the conversation can be drawn natively: its runner's structured mode is verified.
    pub fn drawable(&self, subject: &Subject) -> bool {
        self.runner_of(subject).is_some_and(|runner| runner.spec().structured.status == Status::Verified)
    }

    pub fn can_deny_note(&self, subject: &Subject) -> bool {
        self.runner_of(subject).is_some_and(|runner| runner.spec().structured.deny_note)
    }

    /// How the drawer shows a conversation: the user's pick for it, else `conversation_view`
    /// if it can be drawn natively, else in a terminal.
    pub fn talk_view(&self, subject: &Subject) -> View {
        let picked = self.views.iter().find(|(of, _)| of == subject).map(|(_, view)| *view);
        let native = self.drawable(subject);
        // A worker's task is drawn from its events: it has no terminal here.
        // Nor does one that only reads: its flags are the structured run's.
        if self.on_worker(subject) || subject.task().is_some_and(|id| self.task_reads(id)) {
            return View::Native;
        }
        picked.filter(|_| native).unwrap_or(if native { self.conversation_view } else { View::Terminal })
    }

    /// True if the shown conversation may switch views now: only one that can be drawn natively,
    /// and not while its native turn runs or a card waits (Stop ends the turn first). From the
    /// terminal at any time: the TUI is hung up on, as Stop does, whatever it was doing.
    pub fn talk_switchable(&self) -> bool {
        let Some(subject) = &self.talk.as_ref().map(|talk| self.addressed(&talk.task)) else { return false };
        // A call is drawn from its agents' events: a terminal's turn end is not seen.
        if subject.task().is_some_and(|id| self.call_draws(id)) {
            return false;
        }
        let busy = self.chat(subject).is_some_and(|chat| chat.transcript.live && chat.transcript.busy());
        // Stopping: the stop stands; a switch now would start it again in the other view.
        self.drawable(subject) && !busy && !self.is_ending(subject) && !self.on_worker(subject)
    }

    /// "Try another account" under a turn that failed on its account's limit (`limit_stopped`), while
    /// `account_switch` names its runner: only a command of the user's (`ja`) picks an account, run
    /// again by the new process. None: one account.
    pub fn restart_offered(&self, subject: &Subject) -> bool {
        self.limit_stopped(subject) && self.runner_of(subject).is_some_and(|r| self.account_switch.contains_key(&r))
    }

    /// "Resume at …" under a turn its account's limit refused (`limit_stopped`): when the refusing
    /// window resets, by the last reading. Not while a resume waits.
    pub fn resume_offered(&self, subject: &Subject) -> Option<u64> {
        let chat = self.chat(subject).filter(|c| c.resume_at.is_none() && self.run_retries(subject).is_none())?;
        chat.transcript.limit_resets.filter(|_| self.limit_stopped(subject))
    }

    /// The time a resume the user chose, or a routine run's own retry, sends `continue`, while it still waits.
    pub fn resuming(&self, subject: &Subject) -> Option<u64> {
        let chosen = self.chat(subject)?.resume_at.filter(|_| self.limit_stopped(subject));
        chosen.or_else(|| self.run_retries(subject).filter(|_| self.limit_idle(subject)))
    }

    fn run_retries(&self, subject: &Subject) -> Option<u64> {
        self.tasks.get(subject.task()?)?.retries()
    }

    /// Its agent is sent `continue`: its limit's window has reset.
    pub(super) fn limit_continue(&mut self, subject: &Subject, now: u64, effects: &mut Vec<Effect>) {
        let Some(chat) = self.chat_mut(subject) else { return };
        chat.transcript.send_with(RESUME, Vec::new(), now);
        effects.push(sent(subject, RESUME.into(), Vec::new()));
        self.chat_state(subject);
    }

    /// When the first resume the user chose is due (`resume_tick`).
    pub(super) fn resume_next(&self) -> Option<u64> {
        self.chats.iter().filter_map(|chat| chat.resume_at).min()
    }

    /// Each resume whose time came: its agent is sent `continue`, as `System` (the user's click is
    /// its arm, `docs/ai/later.md`), only if the limit still stops it (nothing said since, its
    /// agent still here and idle). Else it is dropped.
    pub(super) fn resume_tick(&mut self, now: u64, effects: &mut Vec<Effect>) {
        let due: Vec<Subject> = self
            .chats
            .iter()
            .filter(|chat| chat.resume_at.is_some_and(|at| at <= now))
            .map(|chat| chat.subject.clone())
            .collect();
        for subject in due {
            let stopped = self.limit_stopped(&subject);
            let Some(chat) = self.chat_mut(&subject) else { continue };
            chat.resume_at = None;
            if stopped {
                self.limit_continue(&subject, now, effects);
            }
        }
    }

    /// When a sleeping agent's wake is due, or given up (`wake_tick`).
    pub(super) fn wake_due(&self) -> Option<u64> {
        self.chats.iter().filter_map(|chat| chat.transcript.wake_due()).min()
    }

    /// The soonest wake, a late one too until it is given up: Auto holds the Mac awake for it.
    pub(crate) fn wakes_next(&self) -> Option<u64> {
        self.chats.iter().filter_map(|chat| chat.transcript.sleeping()).map(|wake| wake.at).min()
    }

    /// Each agent whose wake did not come needs the user: never asleep for good.
    pub(super) fn wake_tick(&mut self, now: u64) {
        let late =
            self.chats.iter_mut().filter_map(|chat| chat.transcript.wake_tick(now).then(|| chat.subject.clone()));
        for subject in late.collect::<Vec<_>>() {
            self.chat_state(&subject);
        }
    }

    /// After every step: which tasks' agents sleep, and until when (`Task::asleep`).
    pub(super) fn settle_asleep(&mut self) {
        for task in self.tasks.all_mut() {
            let chat = self.chats.iter().find(|chat| chat.subject.task() == Some(task.id));
            task.asleep = chat.and_then(|chat| chat.transcript.sleeps_long());
            // At work again (its retry, the user's message): its limit is over.
            if chat.is_some_and(|chat| chat.transcript.turn.is_some()) {
                task.limited = None;
            }
        }
    }

    /// The limit stopped it, and no `account_switch` names its runner: the line says how to switch.
    pub fn restart_unset(&self, subject: &Subject) -> bool {
        self.limit_stopped(subject) && self.runner_of(subject).is_some_and(|r| !self.account_switch.contains_key(&r))
    }

    /// Its last turn failed on its account's limit (`Structured::limited`): its agent runs here,
    /// natively, and idles, with no subtask or side question open; its session is known; nothing
    /// was said since.
    pub(super) fn limit_stopped(&self, subject: &Subject) -> bool {
        self.limit_refused(subject) && self.session_of(subject).is_some()
    }

    /// Its native agent runs and waits for words: `continue` would be taken.
    pub(super) fn limit_idle(&self, subject: &Subject) -> bool {
        let Some(chat) = self.chat(subject).filter(|_| self.talk_view(subject) == View::Native) else { return false };
        let t = &chat.transcript;
        let idle =
            t.live && !t.busy() && !t.waits_on_subtasks() && chat.btw.as_ref().is_none_or(|b| b.asking().is_none());
        idle && self.agent_runs(subject) && !self.is_ending(subject) && !self.switching.contains(subject)
    }

    /// `limit_stopped`, its session known or not (Codex names its own, read later).
    pub(super) fn limit_refused(&self, subject: &Subject) -> bool {
        use crate::transcript::{Entry, Notice};
        let Some(chat) = self.chat(subject).filter(|_| self.limit_idle(subject)) else { return false };
        let Some(runner) = self.runner_of(subject) else { return false };
        let t = &chat.transcript;
        // The notices after the last words, either side's, or this process's start.
        let mark = |entry: &Entry| {
            matches!(
                entry,
                Entry::User { .. }
                    | Entry::Peer { .. }
                    | Entry::Assistant { .. }
                    | Entry::Notice(Notice::Resumed { .. } | Notice::Ended { .. })
            )
        };
        let codes = runner.spec().structured.limited;
        // The last turn's failure, if any, was the limit's.
        let last = t.items().rev().take_while(|item| !mark(&item.entry)).find_map(|item| match &item.entry {
            Entry::Notice(Notice::Failed { kind }) => Some(kind.as_str()),
            _ => None,
        });
        last.is_some_and(|kind| codes.contains(&kind))
    }

    /// An agent started: drawn natively, its conversation gets a live transcript (kept from
    /// before, if it had one), and the message that waited on it is sent. `resumed`: its
    /// session was gone on with.
    pub(super) fn chat_started(&mut self, subject: &Subject, resumed: bool, effects: &mut Vec<Effect>) {
        // A new process, perhaps another account (`TalkRestart`): the last one's reading is not its.
        if let Some(chat) = self.chat_mut(subject) {
            chat.transcript.limit_resets = None;
            chat.transcript.limits = Default::default();
        }
        if self.talk_view(subject) != View::Native {
            // In a terminal now: a message that waited is not typed into its TUI; it goes back.
            if let Some(chat) = self.chat_mut(subject) {
                unqueue(chat);
                chat.unheard = None;
            }
            return;
        }
        if self.chat(subject).is_none() {
            let chat = self.new_chat(subject);
            self.chats.push(chat);
        }
        // Room for it (a preview kept for its start too): the oldest ended one goes.
        if self.chats.len() > KEPT
            && let Some(at) = self.chats.iter().position(|chat| self.spare(chat) && chat.subject != *subject)
        {
            self.chats.remove(at);
        }
        // A new session is asked its task first: shown as the user's own line, its tags as pills
        // (`compose::parts`); what ottospace adds (`Task: `, the brief, the skills asked, its
        // guidance) is behind the context dot, as the start recorded it (`Model::adding`).
        // The task's images go with its first message (`Launch::images`): drawn under it.
        let first = subject.task().and_then(|id| self.tasks.get(id)).map(first_message);
        let (line, pictures, parts) = match first {
            Some((line, pictures, parts)) => (Some(line), pictures, Some(parts)),
            None => (None, Vec::new(), None),
        };
        let added = self.adding.iter().position(|(of, _)| of == subject).map(|at| self.adding.remove(at).1);
        let now = self.now;
        self.runs += 1;
        let run = self.runs;
        let called = subject.task().is_some_and(|id| self.call_phase(id).is_some());
        let rests = subject.task().is_some_and(|id| self.rests_there(id));
        let away = subject.task().filter(|id| self.tasks.get(*id).is_some_and(|task| task.machine.is_some()));
        // The flag off: started here, whatever machine it names still.
        let there =
            away.filter(|_| self.features.on(crate::features::Feature::Workers)).map(|id| self.evidence.newest(id));
        if let Some(chat) = self.chat_mut(subject) {
            // Until its next process: one a machine refuses is this Mac's before its last words are read.
            chat.transcript.there = there;
            (chat.run, chat.unasked) = (run, added.as_ref().is_some_and(|added| added.bypass));
            chat.transcript.started(resumed);
            (chat.mode_asked, chat.unheard, chat.device) = (None, None, None);
            (chat.deny, chat.btw, chat.rests) = (false, None, rests);
            if let Some(line) = line.filter(|_| !resumed) {
                chat.transcript.send_with(&line, pictures, now);
                chat.asked = chat.transcript.items().last().map(|item| item.id).zip(parts);
                (chat.added, chat.unheard) = (added, called.then(Vec::new));
                // Answered before the quit: no turn runs, and its machine will not say again that it ended.
                if rests {
                    chat.transcript.fold(Event::TurnFinished { outcome: crate::transcript::Outcome::Completed }, now);
                }
            }
            if let Some(text) = chat.queued.take() {
                let images = std::mem::take(&mut chat.images);
                chat.sending(&text, &images, false, None);
                chat.transcript.send_with(&text, images.clone(), now);
                effects.push(sent(subject, text, images));
            }
        }
        self.send_queued(subject, effects);
    }

    /// `subject` is a task drawn natively whose agent never started, and Start would start it now.
    pub fn unstarted(&self, subject: &Subject) -> bool {
        subject.task().is_some_and(|id| self.never_ran(id))
            && self.talk_view(subject) == View::Native
            && !self.agent_runs(subject)
            && matches!(self.agent_would(subject), Some((agents::Start::New(_), _)))
    }

    /// Task `id`'s agent has no session yet.
    fn never_ran(&self, id: crate::tasks::TaskId) -> bool {
        self.tasks.get(id).is_some_and(|task| task.session.is_none())
    }

    /// The shown task not started yet gets a chat that previews it (`Transcript::preview`): its
    /// first message, Paused, and a composer whose ↵ starts it with what is written. Other
    /// previews go, or lose the preview where the user wrote in them. Never a process's transcript.
    pub(super) fn settle_preview(&mut self) {
        // A call's task too, while its members have it: its composer writes to them. And a member that
        // never started: its tab shows what it was asked.
        let calls = |subject: &Subject| {
            let of = subject.task().filter(|id| self.never_ran(*id) && !self.agent_runs(subject));
            of.is_some_and(|id| self.call_waits(id) || self.tasks.host(id) != id)
        };
        let wanted = self.talk_lane().filter(|subject| self.unstarted(subject) || calls(subject));
        // Kept, its preview cleared: its agent starts (its queue's hold stays), or the editor has its draft.
        let held: Vec<Subject> = (self.chats.iter())
            .filter(|chat| chat.transcript.preview && (self.agent_runs(&chat.subject) || self.edits(&chat.subject)))
            .map(|chat| chat.subject.clone())
            .collect();
        let blank = |chat: &Chat| {
            chat.draft.text().is_empty()
                && chat.images.is_empty()
                && chat.queued.is_none()
                && !held.contains(&chat.subject)
        };
        self.chats.retain(|chat| !chat.transcript.preview || Some(&chat.subject) == wanted.as_ref() || !blank(chat));
        for chat in
            self.chats.iter_mut().filter(|chat| chat.transcript.preview && Some(&chat.subject) != wanted.as_ref())
        {
            (chat.transcript, chat.asked) = (chat.transcript.anew(), None);
        }
        let Some(subject) = wanted else { return };
        let Some(task) = subject.task().and_then(|id| self.tasks.get(id)) else { return };
        let (line, images, parts) = first_message(task);
        if self.chat(&subject).is_none() {
            // Past `KEPT` too: a selection never drops another conversation's transcript.
            let chat = self.new_chat(&subject);
            self.chats.push(chat);
        }
        let Some(chat) = self.chat_mut(&subject) else { return };
        let preview = Transcript::preview(&line, images, chat.transcript.revision());
        // Made again only when its task changed: an unchanged one keeps its ids.
        let empty = chat.transcript == chat.transcript.anew();
        let stale =
            chat.transcript.preview && !chat.transcript.items().map(|i| &i.entry).eq(preview.items().map(|i| &i.entry));
        if empty || stale {
            chat.asked = preview.items().next().map(|item| item.id).zip(Some(parts));
            chat.transcript = preview;
        }
    }

    /// A task filed before personas were kept: the saved agent its tag names becomes its persona,
    /// before a model pick rewrites the tag.
    fn keep_persona(&mut self, subject: &Subject) {
        let Some(id) = subject.task() else { return };
        let task = self.tasks.get(id).filter(|task| task.persona.is_none());
        if let Some(saved) = task.and_then(|task| task.agent.clone()) {
            self.file_persona(id, saved);
        }
    }

    /// A model picked, kept for its resume: a task's `@agent` tag (on disk), a session's here.
    fn keep_model(&mut self, subject: &Subject, model: &str) {
        match (subject, self.runner_of(subject)) {
            (Subject::Task(id), Some(runner)) => {
                self.keep_persona(subject);
                self.tasks.set_agent(*id, agents::tag(runner, model))
            }
            (Subject::Session { .. }, _) => {
                self.session_models.retain(|(of, _)| of != subject);
                self.session_models.push((subject.clone(), model.to_string()));
            }
            _ => {}
        }
    }

    /// A model picked mid-turn, its turn over: kept, and the agent switched before anything is sent.
    fn switch_model_next(&mut self, subject: &Subject, effects: &mut Vec<Effect>) {
        let Some(model) = self.chat_mut(subject).and_then(|chat| chat.model_next.take()) else { return };
        self.keep_model(subject, &model);
        effects.push(Effect::AgentSetModel { task: subject.clone(), model });
    }

    /// The next queued message, if the conversation is idle: live, no turn, no card, not stopping,
    /// not in line for room, and not held by the user's stop. Each is a turn of its own; the next waits for its end.
    pub(super) fn send_queued(&mut self, subject: &Subject, effects: &mut Vec<Effect>) {
        let (now, ending, waiting) = (self.now, self.is_ending(subject), !self.queue_of(subject).is_empty());
        // A move needs no message to go on.
        let moving = subject.task().and_then(|id| self.handing(id)).is_some_and(|h| h.armed && h.moves());
        // Agents it called have the task: the next goes once their answers are in and summed up.
        if subject.task().is_some_and(|id| self.round_holds(id)) {
            return;
        }
        let Some(chat) = self.chat_mut(subject) else { return };
        if ending || chat.held || chat.lined || !chat.transcript.live || chat.transcript.busy() || !(waiting || moving)
        {
            return;
        }
        // A handover waiting: its agent saves a handoff first; the messages wait for the next one.
        let first = self.queue_of(subject).first().map(|queued| queued.id);
        let early = subject
            .task()
            .and_then(|id| self.handing(id))
            .is_some_and(|handing| handing.armed && first.is_some_and(|first| first < handing.from));
        if !early && (self.handover_ask(subject, effects) || self.handover_holds(subject)) {
            return;
        }
        // A device's message, sent unasked to an agent that asks nothing: the user's ↵ sends it, or not.
        let device = self.queue_of(subject).first().is_some_and(|queued| queued.device);
        if device && subject.task().is_some_and(|task| self.remote_unasked(task)) {
            if let Some(chat) = self.chat_mut(subject) {
                chat.held = true;
            }
            return;
        }
        let Some(next) = self.queue_mut(subject).map(|queue| queue.remove(0)) else { return };
        if !next.calls.is_empty() {
            return self.round_start(subject, next, effects);
        }
        if let Some(chat) = self.chat_mut(subject) {
            chat.transcript.send_with(&next.text, next.images.clone(), now);
            chat.sending(&next.text, &next.images, next.device, next.draft);
        }
        // Before the write: one that fails says so after it (`AgentSendFailed`).
        self.draft_set(next.draft, DraftStatus::Delivered, effects);
        effects.push(sent(subject, next.text, next.images));
        self.chat_state(subject);
    }

    /// `chat` may give way to another: no agent, nor words waiting for a worktree being made, or for room.
    fn spare(&self, chat: &Chat) -> bool {
        !chat.transcript.live && !chat.lined && !chat.subject.task().is_some_and(|id| self.worktree_making(id))
    }

    /// A chat for `subject`, made if it has none: the oldest with no agent gives way past `KEPT`.
    pub(super) fn keep_chat(&mut self, subject: &Subject) {
        if self.chat(subject).is_some() {
            return;
        }
        if self.chats.len() >= KEPT
            && let Some(at) = self.chats.iter().position(|chat| self.spare(chat))
        {
            self.chats.remove(at);
        }
        let chat = self.new_chat(subject);
        self.chats.push(chat);
    }

    /// True if a resume reads the conversation's turns from its file first (`ReadSession::past`):
    /// a task's, drawn natively, that shows none of them (none here since a restart).
    pub(super) fn past_wanted(&self, subject: &Subject) -> bool {
        subject.task().is_some() && self.talk_view(subject) == View::Native && self.chat_unread(subject)
    }

    /// True if the conversation shows none of its turns.
    pub(crate) fn chat_unread(&self, subject: &Subject) -> bool {
        self.chat(subject).is_none_or(|chat| {
            let t = &chat.transcript;
            !t.live && t.items().all(|item| matches!(item.entry, crate::transcript::Entry::Notice(_)))
        })
    }

    /// A session's file read before its resume (`SessionRead::past`): its earlier turns, folded as
    /// a watched file's, the user's to go on with. Only into a conversation that shows none.
    pub(super) fn chat_past(&mut self, subject: &Subject, past: &[Event]) {
        if past.is_empty() || subject.task().is_none() || !self.chat_unread(subject) {
            return;
        }
        self.keep_chat(subject);
        let at = self.now;
        let Some(chat) = self.chat_mut(subject) else { return };
        (chat.transcript.watched, chat.transcript.past) = (false, true);
        for event in past.iter().filter(|event| event.shows_when_watched()) {
            chat.transcript.fold(event.clone(), at);
        }
    }

    /// A conversation as it is first made: a task's queue read back (a restart) waits for the
    /// user's ↵, never sent unasked.
    fn new_chat(&mut self, subject: &Subject) -> Chat {
        self.records += 1;
        let mut chat = Chat::new(subject.clone());
        chat.transcript = Transcript::numbered(self.records);
        chat.held = !self.queue_of(subject).is_empty();
        chat
    }

    /// The messages queued in `subject`'s conversation, oldest first: its task's. None for a
    /// session no task owns.
    pub fn queue_of(&self, subject: &Subject) -> &[Queued] {
        subject.task().and_then(|id| self.tasks.get(id)).map_or(&[], |task| &task.queued)
    }

    /// A queued message's row: its first line. e.g. "Task 12's message: the cause is a retry".
    pub(crate) fn queued_line(&self, queued: &Queued) -> String {
        let first = |text: &str| text.lines().next().unwrap_or_default().to_string();
        match (queued.draft, queued.draft.and_then(|id| self.message_draft(id))) {
            (_, Some(draft)) => format!("Task {}'s message: {}", draft.from, first(draft.given.text.trim())),
            (Some(_), None) => "Another agent's message".into(),
            _ => first(&queued.text),
        }
    }

    pub(super) fn queue_mut(&mut self, subject: &Subject) -> Option<&mut Vec<Queued>> {
        let id = subject.task()?;
        self.tasks.get_mut(id).map(|task| &mut task.queued)
    }

    /// The composer emptied: what it held, its images too, was queued.
    pub(super) fn clear_draft(&mut self, subject: &Subject) {
        if let Some(chat) = self.chat_mut(subject) {
            (chat.draft, chat.images) = (Field::lines(MAX_DRAFT), Vec::new());
        }
    }

    /// The images pasted in `subject`'s composer, for the message it sends.
    pub(super) fn draft_images(&self, subject: &Subject) -> Vec<Pasted> {
        self.chat(subject).map(|chat| chat.images.clone()).unwrap_or_default()
    }

    /// `text` to `subject`'s agent as the user's message, as ↵ in its composer sends it: now if it
    /// is idle, else queued, in line with no room. False: not sent (the queue is full).
    pub(super) fn send_message(&mut self, subject: &Subject, text: String, effects: &mut Vec<Effect>) -> bool {
        if self.by_user && !self.stopped(subject) && self.reply_waits(subject) {
            return self.line_up(subject, text, Vec::new(), effects);
        }
        let now = self.now;
        let waits = !self.queue_of(subject).is_empty() || subject.task().is_some_and(|id| self.handing(id).is_some());
        let Some(chat) = self.chat_mut(subject) else { return false };
        if chat.transcript.busy() || waits {
            let queued = self.enqueue(subject, text, Vec::new(), effects);
            if queued {
                self.handover_arm(subject);
            }
            self.send_queued(subject, effects);
            return queued;
        }
        chat.sending(&text, &[], false, None);
        chat.transcript.send(&text, now);
        effects.push(sent(subject, text, Vec::new()));
        self.end_snooze(subject);
        self.chat_state(subject);
        true
    }

    /// `text` to `subject`'s agent as ↵ in its composer sends it, the composer untouched (a remote
    /// device's): to a live agent as `send_message`; else last in its task's queue, sent once the
    /// caller's start makes it idle. The queue, not the composer, keeps it if the start fails.
    pub(super) fn send_or_queue(&mut self, subject: &Subject, text: String, effects: &mut Vec<Effect>) {
        if self.chat(subject).is_some_and(|chat| chat.transcript.live) {
            self.send_message(subject, text, effects);
            return;
        }
        // Asked to go on: the queue read back at a restart goes with it, as `TalkSend` lets it.
        self.call_send(subject, text, Vec::new(), effects);
    }

    /// A message to `subject`, its agent up or still coming: now if it is idle, else queued, and
    /// the queue goes on. At a call's composer, to a member; the caller saw it fits (`queue_room`).
    pub(super) fn call_send(
        &mut self,
        subject: &Subject,
        text: String,
        images: Vec<Pasted>,
        effects: &mut Vec<Effect>,
    ) {
        self.keep_chat(subject);
        if self.enqueue(subject, text, images, effects)
            && let Some(chat) = self.chat_mut(subject)
        {
            chat.held = false;
        }
        self.send_queued(subject, effects);
    }

    /// Messages wait that the user's stop held: their next ↵ lets them go, with words or none.
    pub(super) fn stopped(&self, subject: &Subject) -> bool {
        self.chat(subject).is_some_and(|chat| chat.held) && !self.queue_of(subject).is_empty()
    }

    /// The user's reply with no room for its agent's turn: queued, in line by its task's priority. False: not
    /// taken (the queue is full).
    fn line_up(&mut self, subject: &Subject, text: String, images: Vec<Pasted>, effects: &mut Vec<Effect>) -> bool {
        self.keep_chat(subject);
        let queued = self.enqueue(subject, text, images, effects);
        if queued {
            self.in_line(subject, effects);
        }
        queued
    }

    /// `line_up`, of what its composer holds.
    fn line_up_draft(&mut self, subject: &Subject, text: String, effects: &mut Vec<Effect>) {
        if self.line_up(subject, text, self.draft_images(subject), effects) {
            self.clear_draft(subject);
        }
    }

    /// Queues `text` in `subject`'s conversation, last. False: no task to keep it, or no room
    /// (the box says so); the words stay where they are.
    pub(super) fn enqueue(
        &mut self,
        subject: &Subject,
        text: String,
        images: Vec<Pasted>,
        effects: &mut Vec<Effect>,
    ) -> bool {
        if !self.queue_room(subject, &text) {
            effects.push(Effect::Notice { text: QUEUE_FULL.into() });
            return false;
        }
        self.end_snooze(subject);
        let queued = self.queued(text, images);
        self.queue_mut(subject).map(|queue| queue.push(queued)).is_some()
    }

    /// `subject`'s queue has room for `text`.
    pub(super) fn queue_room(&self, subject: &Subject, text: &str) -> bool {
        let used: usize = self.queue_of(subject).iter().map(|queued| queued.text.chars().count()).sum();
        used + text.chars().count() <= MAX_QUEUE
    }

    /// `text` as a queued message, with an id no other has had in this run, nor in the tasks read
    /// back.
    pub(super) fn queued(&mut self, text: String, images: Vec<Pasted>) -> Queued {
        let kept = self.tasks.all().flat_map(|task| task.queued.iter().map(|queued| queued.id)).max();
        let id = self.queue_next.max(kept.map_or(1, |id| id + 1));
        self.queue_next = id + 1;
        Queued { id, text, images, device: false, draft: None, calls: Vec::new() }
    }

    /// The queue's Send now sends now: its agent runs, no card waits and it does not end. Else
    /// the rows would only merge, queued again unsent.
    pub(crate) fn queue_sends(&self, subject: &Subject) -> bool {
        let ready = self.chat(subject).is_some_and(|chat| chat.transcript.live && chat.transcript.cards.is_empty());
        // One that calls agents goes alone, at the turn's end.
        let first = self.queue_of(subject).first().is_some_and(|queued| queued.calls.is_empty());
        ready && first && !self.is_ending(subject) && !self.handover_holds(subject)
    }

    /// ↑ in the shown composer while it is empty: the last queued message of the user's back
    /// in it, as its ✎, as in a shell. `None`: ↑ does what it did.
    pub fn queue_key(&self, key: &str, mods: crate::keys::Mods) -> Option<Action> {
        if key != "up" || mods != crate::keys::Mods::default() {
            return None;
        }
        let chat = self.shown_draft_chat()?;
        let btw = chat.btw.as_ref().is_some_and(|btw| btw.keys);
        let free = chat.transcript.cards.is_empty() && !chat.deny && !btw && !self.edits(&chat.subject);
        let empty = chat.draft.text().is_empty() && chat.images.is_empty();
        let own = self.queue_of(&chat.subject).iter().rfind(|queued| queued.draft.is_none());
        let last = own.filter(|_| free && empty)?;
        Some(Action::QueueEdit { id: last.id })
    }

    /// ⌘↵ in the shown conversation sends (`TalkSendNow`), not Done: a queue Send now sends (with
    /// what is written, idle too), or a message written while its turn runs.
    pub fn talk_sends(&self) -> bool {
        // At the mediator's tab, to its members (`call_say`): none of its own runs yet.
        let told = self.shown_draft_chat().filter(|chat| self.call_takes_words(&chat.subject));
        if told.is_some_and(|chat| !chat.draft.text().trim().is_empty()) {
            return true;
        }
        // Room or not: it opening as the user presses must not turn a send into Done.
        let waits = |chat: &Chat| {
            let words = !chat.draft.text().trim().is_empty() && self.limited(&chat.subject);
            // An ended agent's held queue too: its box says ⌘↵ sends now.
            let held = chat.held && !chat.transcript.live && self.limited(&chat.subject);
            words || ((chat.lined || held) && !self.queue_of(&chat.subject).is_empty())
        };
        if self.shown_draft_chat().is_some_and(|chat| chat.transcript.cards.is_empty() && !chat.deny && waits(chat)) {
            return true;
        }
        self.shown_chat().filter(|chat| !chat.deny).is_some_and(|chat| {
            let written = !chat.draft.text().trim().is_empty();
            let handing = chat.subject.task().is_some_and(|id| self.handing(id).is_some());
            self.queue_sends(&chat.subject) || (written && (chat.transcript.turn.is_some() || handing))
        })
    }

    /// What "send now" (⌘↵) does in `subject` while its turn runs: true, it stops the turn first
    /// (its runner takes no message mid-turn); false, the message goes into the turn.
    pub fn send_now_stops(&self, subject: &Subject) -> bool {
        !self.runner_of(subject).is_some_and(|runner| runner.spec().structured.mid_turn)
    }

    /// `subject`'s whole queue now, one message, as `send_now` sends a draft: from the front,
    /// as many as fit `MAX_IMAGES` images ("a" and "b" go as "a\n\nb"); the rest stay queued.
    /// An agent's message goes alone: its words are never joined to the user's.
    /// `device`: asked by a device without `control`; what is queued again stays marked its own.
    pub(super) fn queue_send_all(&mut self, subject: &Subject, device: bool, effects: &mut Vec<Effect>) {
        if !self.queue_sends(subject) {
            return;
        }
        let (mut taken, mut pictures) = (0, 0);
        for queued in self.queue_of(subject) {
            let agents = queued.draft.is_some() || !queued.calls.is_empty();
            if taken > 0 && (agents || pictures + queued.images.len() > MAX_IMAGES) {
                break;
            }
            (taken, pictures) = (taken + 1, pictures + queued.images.len());
            if agents {
                break;
            }
        }
        let Some(queue) = self.queue_mut(subject).filter(|_| taken > 0) else { return };
        let sent: Vec<Queued> = queue.drain(..taken).collect();
        let text = sent.iter().map(|queued| queued.text.as_str()).collect::<Vec<_>>().join("\n\n");
        let draft = sent.first().and_then(|queued| queued.draft);
        let devices = sent.iter().any(|queued| queued.device);
        let images = sent.into_iter().flat_map(|queued| queued.images).collect();
        self.send_now(subject.clone(), text.clone(), images, (device, draft), effects);
        if devices {
            self.device_sent(subject, &text);
        }
    }

    /// `text` now, in `subject`'s conversation: into its turn where its runner takes
    /// that; else first in the queue, and the turn stopped (it goes once the turn has ended).
    /// Idle, it is simply sent.
    /// A card waits (a question first), or the agent stops: it goes first in the queue instead.
    /// `device`, `draft`: whose it is, as `Queued`'s.
    fn send_now(
        &mut self,
        subject: Subject,
        text: String,
        images: Vec<Pasted>,
        (device, draft): (bool, Option<u64>),
        effects: &mut Vec<Effect>,
    ) {
        self.end_snooze(&subject);
        let (now, stops, ending) = (self.now, self.send_now_stops(&subject), self.is_ending(&subject));
        let Some(chat) = self.chat_mut(&subject) else { return };
        (chat.held, chat.lined) = (false, false);
        let carded = !chat.transcript.cards.is_empty();
        let (running, owned) = (chat.transcript.turn.is_some(), subject.task().is_some());
        if !carded && !ending && ((running && !stops) || !owned) {
            chat.transcript.send_with(&text, images.clone(), now);
            chat.sending(&text, &images, device, draft);
            self.draft_set(draft, DraftStatus::Delivered, effects);
            effects.push(sent(&subject, text, images));
        } else if !owned {
            // No task to queue it: back in the composer, never lost.
            (chat.draft, chat.images) = (Field::lines_of(&text, MAX_DRAFT), images);
            return self.chat_state(&subject);
        } else {
            let queued = Queued { device, draft, ..self.queued(text, images) };
            if let Some(queue) = self.queue_mut(&subject) {
                queue.insert(0, queued);
            }
            if running && !carded && !ending {
                effects.push(Effect::AgentInterrupt { task: subject.clone() });
            }
        }
        self.send_queued(&subject, effects);
        self.chat_state(&subject);
    }

    /// `subject`'s agent ended with no word: what it was sent after its first message is first in the
    /// queue again, in order, for the next one. Not what ottospace itself sent.
    pub(super) fn requeue_unheard(&mut self, subject: &Subject, effects: &mut Vec<Effect>) {
        let Some(chat) = self.chat_mut(subject) else { return };
        let mut lost = chat.unheard.take().unwrap_or_default();
        // Written as it stopped: after those.
        if let Some(text) = chat.queued.take() {
            let images = std::mem::take(&mut chat.images);
            lost.push(Queued { id: 0, text, images, device: false, draft: None, calls: Vec::new() });
        }
        for (at, Queued { text, images, device, draft, .. }) in lost.into_iter().enumerate() {
            self.draft_set(draft, DraftStatus::Failed, effects);
            let queued = Queued { device, draft, ..self.queued(text, images) };
            if let Some(queue) = self.queue_mut(subject) {
                queue.insert(at, queued);
            }
        }
    }

    /// `text`, just sent to `subject`'s agent, holds words of a device without `control`: so do they queued again.
    pub(super) fn device_sent(&mut self, subject: &Subject, text: &str) {
        let Some(chat) = self.chat_mut(subject) else { return };
        chat.device = Some(text.into());
        let sent = chat.unheard.iter_mut().flatten().rfind(|sent| sent.text == text);
        if let Some(sent) = sent {
            sent.device = true;
        }
    }

    /// Its agent is gone: its transcript stops being live. Returns whether the user switched it
    /// to the other view, and it is to be gone on with there.
    pub(super) fn chat_exited(&mut self, subject: &Subject) -> bool {
        let now = self.now;
        if let Some(chat) = self.chat_mut(subject)
            && chat.transcript.live
        {
            // Now: its calls cut by the stop end then.
            chat.transcript.fold(crate::transcript::Event::Exited { code: None, signal: None, details: false }, now);
        }
        // A btw is of its process: it ends with it; so does a sub-agent's view, and the list.
        if let Some(chat) = self.chat_mut(subject) {
            (chat.deny, chat.btw, chat.drilled, chat.switcher) = (false, None, None, false);
        }
        // A model picked mid-turn: the next process starts on it.
        if let Some(model) = self.chat_mut(subject).and_then(|chat| chat.model_next.take()) {
            self.keep_model(subject, &model);
        }
        let switching = self.switching.contains(subject);
        self.switching.retain(|of| of != subject);
        switching
    }

    /// A message written while its agent stopped: the session is gone on with, and it is sent
    /// once the agent runs (`chat_started`). Nothing to go on with: it is back in the composer.
    pub(super) fn chat_resume(&mut self, subject: &Subject, effects: &mut Vec<Effect>) {
        self.talk_to(subject.clone(), true, effects);
        if !self.talk_live(subject)
            && let Some(chat) = self.chat_mut(subject)
        {
            unqueue(chat);
        }
    }

    /// After a switch: the session is gone on with in the view picked, now that the other
    /// process is gone. Never two processes on one session.
    pub(super) fn chat_restart(&mut self, subject: Subject, effects: &mut Vec<Effect>) {
        if self.agent_runs(&subject) {
            return;
        }
        if subject.task().is_some_and(|id| self.move_send(id, effects)) {
            return;
        }
        if let Some(id) = subject.task().filter(|id| self.continuing.contains(id)) {
            return self.continue_start(id, effects);
        }
        match self.agent_start(&subject) {
            Some((start @ agents::Start::Resume { .. }, cwd)) => {
                self.starting.push((subject.clone(), None));
                effects.push(self.start_effect(subject, start, cwd, None));
            }
            // A call's mediator with no word yet has no session to go on with: told all again.
            Some(start) if subject.task().is_some_and(|id| self.call_phase(id).is_some()) => {
                let task = subject.task().and_then(|id| self.tasks.get(id));
                let brief = task.and_then(|task| task.materials_dir().map(str::to_string));
                self.launch(subject, start, brief, effects);
            }
            _ => {}
        }
    }

    /// An adopted session's conversation is its task's now: its transcript, view and switch too.
    pub(super) fn chat_moves(&mut self, from: &Subject, to: &Subject) {
        self.chats.retain(|chat| chat.subject != *to);
        self.views.retain(|(subject, _)| subject != to);
        self.dials.retain(|(subject, _)| subject != to);
        let rename = |subject: &mut Subject| {
            if subject == from {
                *subject = to.clone();
            }
        };
        self.chats.iter_mut().for_each(|chat| rename(&mut chat.subject));
        self.views.iter_mut().for_each(|(subject, _)| rename(subject));
        self.dials.iter_mut().for_each(|(subject, _)| rename(subject));
        self.switching.iter_mut().for_each(rename);
        if let Some(at) = self.session_permissions.iter().position(|(of, _)| of == from) {
            let (_, mode) = self.session_permissions.remove(at);
            self.keep_permission(to, mode);
        }
        // A dictation into its reply follows it: an adopted session's words still go in.
        if let Some(on) = &mut self.dictation
            && let crate::dictation::Target::Reply(subject) = &mut on.target
        {
            rename(subject);
        }
        self.editor_moves(from, to);
    }

    /// The repository a listed session is of: its links and images may be there.
    pub fn session_repo(&self, runner: &str, id: &str) -> Option<String> {
        self.session(runner, id).map(|found| found.repo.clone())
    }

    /// True if the conversation's agent was stopped for a switch of view and has not ended yet:
    /// the shell waits for its process to exit before it says so (`AgentExited`).
    pub fn is_switching(&self, subject: &Subject) -> bool {
        self.switching.contains(subject)
    }

    /// The one button at the right of the shown native conversation's composer: Resume (or Start)
    /// once its agent ended and it can be gone on with; none while it runs or stops (the header has
    /// Stop), or in a terminal (its body has Start).
    pub fn composer_button(&self) -> Option<Primary> {
        let subject = &self.talk_addressed()?;
        let chat = self.chat(subject).filter(|_| self.talk_view(subject) == View::Native)?;
        if self.is_ending(subject) || chat.transcript.watched {
            return None;
        }
        if chat.transcript.live {
            return None;
        }
        self.talk_resumes().map(|resumes| if resumes { Primary::Resume } else { Primary::Start })
    }

    /// The header's Stop on `subject`'s conversation, the open drawer's tab: its turn runs.
    pub fn turn_stops(&self, subject: &Subject) -> bool {
        let runs = |chat: &Chat| chat.transcript.live && !chat.transcript.watched && chat.transcript.turn.is_some();
        self.talk_lane().as_ref() == Some(subject)
            && self.talk_view(subject) == View::Native
            && !self.is_ending(subject)
            && self.chat(subject).is_some_and(runs)
    }

    /// True if the conversation's agent was asked to stop and its process has not exited yet:
    /// no Resume or Start until it has, and the composer says it is stopping.
    pub fn is_ending(&self, subject: &Subject) -> bool {
        self.ending.contains(subject)
    }

    /// The session to watch: the open drawer's conversation, when its agent does not run here,
    /// its session is at work or held elsewhere, and its runner's file can be followed live
    /// (`attach.watch`). The shell reads that file and sends what it says (`AgentEvents`):
    /// a read-only transcript, words included, as a chat shows it. Or a task's session nothing has, with
    /// none of it here (a restart since its agent ran): its past, read the same way, to go on with.
    pub fn watch_target(&self) -> Option<(Subject, RunnerId, String, String)> {
        let subject = self.talk_lane()?;
        let runner = self.runner_of(&subject)?;
        if self.agent_runs(&subject) || runner.spec().attach.watch != Support::Yes {
            return None;
        }
        let (name, id) = self.session_of(&subject)?;
        // History's look at a past session: read from its file whatever holds it.
        if let Some(found) = self.history.find(&name, &id).filter(|_| self.history_inspects(&subject)) {
            return Some((subject, runner, id, found.cwd.clone()));
        }
        if let Some(found) = self.facts(&name, &id).flatten().filter(|found| self.in_use(found)) {
            return Some((subject, runner, id, found.cwd.clone()));
        }
        let unread = self.chat(&subject).is_none_or(|chat| chat.transcript.past);
        let native = self.talk_view(&subject) == View::Native && !self.talk_live(&subject);
        let (start, cwd) = self.agent_start(&subject).filter(|_| subject.task().is_some() && unread && native)?;
        // No folder of its own: it started in the home folder.
        let cwd = cwd.or_else(|| self.home.clone())?;
        matches!(start, agents::Start::Resume { .. }).then_some((subject, runner, id, cwd))
    }

    /// The folder a session no task has started in, as read (`Found::cwd`).
    pub fn session_dir(&self, runner: &str, id: &str) -> Option<String> {
        self.facts(runner, id).flatten().map(|found| found.cwd.clone())
    }

    /// The conversation shown is a session's (no task's), ours resumed or not: the sessions are
    /// read while it shows, whatever section is open (the sidebar closes as its row opens), so its
    /// watch, its city, the counts and its Track and Hide hold.
    pub fn shows_session(&self) -> bool {
        self.talk.as_ref().is_some_and(|talk| matches!(talk.task, Subject::Session { .. }))
    }

    /// The conversation's transcript is followed from its session's file now (`watch_target`):
    /// "Watching" says so only while it is.
    pub fn watching(&self, subject: &Subject) -> bool {
        self.watch_target().is_some_and(|(watched, ..)| watched == *subject)
    }

    /// The shown watched session's start and last change, while nothing holds it: it ended (also
    /// once its holder let go and it is no longer followed, `watch_target`). None while another
    /// process holds it, or one ottospace runs.
    pub fn watched_ended(&self, subject: &Subject) -> Option<crate::activity::Ended> {
        let shown = self.talk_lane().as_ref() == Some(subject);
        let watched = self.chat(subject).is_some_and(|chat| chat.transcript.watched && !chat.transcript.live);
        if !shown || !watched || self.agent_runs(subject) {
            return None;
        }
        let (runner, id) = self.session_of(subject)?;
        // Both records: History's is read only while its section is open, the sessions' while it shows.
        let history = self.history.find(&runner, &id).filter(|_| self.history_inspects(subject));
        let records: Vec<&crate::sessions::Found> =
            [history, self.facts(&runner, &id).flatten()].into_iter().flatten().collect();
        if records.iter().any(|found| self.in_use(found)) {
            return None;
        }
        let at = records.iter().filter_map(|found| found.last_activity).max()?;
        Some(crate::activity::Ended { started: records.iter().find_map(|found| found.started), at })
    }

    /// The shown watched session ended: its unclosed calls end with it (no spinner over a file
    /// nothing writes). Run as it is read, on each tick and as sessions are read again (its holder
    /// may quit unread). Only once its file is read to its end (a call's result may be in the next
    /// read), and never past a record newer than the listing that says it ended (resumed since).
    pub(super) fn close_ended(&mut self) {
        let Some(subject) = self.talk_lane() else { return };
        let Some(ended) = self.watched_ended(&subject) else { return };
        if let Some(chat) = self.chat_mut(&subject)
            && chat.transcript.caught_up
            && chat.transcript.recorded_at().is_none_or(|at| at <= ended.at)
        {
            chat.transcript.ended_there();
        }
    }

    /// True if the session the drawer follows from its file (`watch_target`) is another
    /// program's now: read-only. Else it is a task's past, the user's to go on with.
    fn watched_elsewhere(&self, subject: &Subject) -> bool {
        if self.history_inspects(subject) {
            return true;
        }
        let found = self.session_of(subject).and_then(|(runner, id)| self.facts(&runner, &id).flatten());
        found.is_some_and(|found| self.in_use(found))
    }

    /// True if `chat`'s session is another program's, its composer closed until Take over: also one taken
    /// since its file was read (nothing new in it, so not `watched` yet).
    pub(crate) fn held_away(&self, chat: &Chat) -> bool {
        let ours = chat.transcript.live || self.agent_runs(&chat.subject);
        !ours && (chat.transcript.watched || self.watched_elsewhere(&chat.subject))
    }

    /// True if the watched session may be taken over here now: idle, and its runner can go on
    /// with an idle session (`attach.take_over_when_idle`). Taking over is the user's click on
    /// it, which resumes it.
    pub fn take_over_ready(&self, subject: &Subject) -> bool {
        let idle =
            self.session_of(subject).and_then(|(r, i)| self.facts(&r, &i).flatten()).is_some_and(|s| !self.in_use(s));
        // Not listed nor read (the Tasks section closed): the click reads it first. Held by an
        // earlier ottospace's agent: the click stops it first (`StrayStop`).
        let idle = idle || self.session_unread(subject) || self.stray(subject).is_some();
        let can = self.runner_of(subject).is_some_and(|r| r.spec().attach.take_over_when_idle == Support::Yes);
        can && idle && !self.agent_runs(subject) && !self.history_inspects(subject)
    }

    /// True if an agent an earlier ottospace left running holds the session (`sessions::Stray`).
    pub fn stray(&self, subject: &Subject) -> Option<&crate::sessions::Stray> {
        let (runner, id) = self.session_of(subject)?;
        self.strays.iter().find(|s| (&s.runner, &s.id) == (&runner, &id))
    }

    /// The views the user picked for tasks' conversations, for the layout file.
    pub(crate) fn saved_views(&self) -> Vec<(crate::tasks::TaskId, View)> {
        self.views.iter().filter_map(|(subject, view)| Some((subject.task()?, *view))).collect()
    }

    /// The views a layout file kept: each task's, as the user last picked it.
    pub(crate) fn restore_views(&mut self, views: Vec<(crate::tasks::TaskId, View)>) {
        for (task, view) in views {
            let subject = Subject::Task(task);
            self.views.retain(|(of, _)| *of != subject);
            self.views.push((subject, view));
        }
    }

    /// The agent chip: the selected space's conversation while it is closed and nothing else
    /// is in the drawer's place. What its agent does, with no clock in it.
    pub fn agent_chip(&self) -> Option<Chip> {
        let subject = &self.talk.as_ref().filter(|talk| !talk.open)?.task;
        if self.drawer_view().shows() || self.inspector.is_some() || self.listen.shown {
            return None;
        }
        let space = self.shown_spaces().iter().position(|space| space.of == *self.space());
        let chat = self.chat(subject);
        // Its transcript says it while it is fed: drawn natively, or watched.
        let fed = chat.filter(|chat| chat.transcript.live || chat.transcript.watched);
        let pulse = match fed {
            Some(chat) => chat.transcript.pulse(),
            None if self.talk_working(subject) => Pulse::Running,
            None if self.agent_runs(subject) => Pulse::Idle,
            // Over: failed, if its transcript kept why.
            None => chat.map_or(Pulse::Ended, |chat| chat.transcript.pulse()),
        };
        let task = subject.task().and_then(|id| self.tasks.get(id));
        let needs = task.is_some_and(|task| task.group() == Some(Group::NeedsYou));
        // Alive and waiting, its task under Needs you: its turn is over, the next word is the user's.
        let long = fed.is_some_and(|chat| chat.transcript.sleeps_long().is_some());
        let waiting = !long && fed.is_some_and(|chat| chat.transcript.goes_on());
        let state = match pulse {
            Pulse::Idle if needs => Pulse::NeedsYou,
            // A background task it started runs, or it naps: not idle.
            Pulse::Idle if waiting => Pulse::Running,
            pulse => pulse,
        };
        let label = fed.and_then(|chat| match pulse {
            Pulse::NeedsYou => chat.transcript.cards.front().map(|card| card.label.as_str()),
            Pulse::Running => chat.transcript.live_label(),
            _ => None,
        });
        // Its machine's link is down: what it last said may be long over.
        let away = self.away_worker(subject).filter(|_| state == Pulse::Running);
        let state = if away.is_some() { Pulse::Idle } else { state };
        let line = if let Some(worker) = away {
            format!("Waiting for {}", worker.name)
        } else if long && state == Pulse::Idle {
            Group::Sleeping.title().to_string()
        } else {
            talk::chip_line(state, label)
        };
        Some(Chip { task: subject.clone(), space, state, line })
    }

    /// The conversation's working line sweeps (`TaskRow::shimmer` for the drawer): a turn runs and
    /// nothing waits on the user, neither a card nor its task under Needs you. Still while its machine is away.
    pub fn working_sweeps(&self, subject: &Subject) -> bool {
        let Some(chat) = self.chat(subject) else { return false };
        let task = subject.task().and_then(|id| self.tasks.get(id));
        let needs = task.is_some_and(|task| task.group() == Some(Group::NeedsYou));
        let away = self.away_worker(subject).is_some();
        chat.transcript.turn.is_some() && chat.transcript.pulse() != Pulse::NeedsYou && !needs && !away
    }

    /// True if the conversation's dial shows as its marker in the header: as the user left it,
    /// else open while its agent runs (or is watched; a call's: any of its agents) and collapsed once it has ended.
    pub fn dial_collapsed(&self, subject: &Subject) -> bool {
        let picked = self.dials.iter().find(|(of, _)| of == subject).map(|(_, collapsed)| *collapsed);
        let watched = self.chat(subject).is_some_and(|chat| chat.transcript.watched);
        let runs = subject.task().map_or_else(|| self.agent_runs(subject), |id| self.call_runs(id));
        picked.unwrap_or(!runs && !watched)
    }

    /// The shown conversation's dial, the other way: the user's pick, kept for its task (a call's tabs
    /// share their task's header).
    pub(super) fn dial_toggle(&mut self) {
        let Some(lane) = self.talk_lane() else { return };
        if self.chat(&lane).is_none() || self.talk_view(&lane) != View::Native {
            return;
        }
        let subject = self.hosted(&lane);
        let collapsed = !self.dial_collapsed(&subject);
        self.dials.retain(|(of, _)| *of != subject);
        self.dials.push((subject, collapsed));
    }

    /// The dials the user collapsed or opened, by task, for the layout file.
    pub(crate) fn saved_dials(&self) -> Vec<(crate::tasks::TaskId, bool)> {
        self.dials.iter().filter_map(|(subject, collapsed)| Some((subject.task()?, *collapsed))).collect()
    }

    pub(crate) fn restore_dials(&mut self, dials: Vec<(crate::tasks::TaskId, bool)>) {
        for (task, collapsed) in dials {
            let subject = Subject::Task(task);
            self.dials.retain(|(of, _)| *of != subject);
            self.dials.push((subject, collapsed));
        }
    }

    /// The conversations gone with their tasks take their transcripts with them. A message that
    /// waited on a start that did not come (it failed, was stopped, or its session was busy when
    /// read) goes back to its composer.
    pub(super) fn settle_chats(&mut self) {
        // Its worktree being made, its agent starts after: the message waits for it.
        let making = |subject: &Subject| subject.task().is_some_and(|id| self.worktree_making(id));
        let waiting = self.chats.iter();
        let waiting = waiting.filter(|c| c.queued.is_some() && !self.talk_live(&c.subject) && !making(&c.subject));
        let waiting: Vec<Subject> = waiting.map(|c| c.subject.clone()).collect();
        for subject in waiting {
            if let Some(chat) = self.chat_mut(&subject) {
                unqueue(chat);
            }
        }
        // A btw only where one is offered (its task's runner restored as one that takes none, say);
        // its input never has the keys while the user's editor has a draft.
        let btws: Vec<(Subject, bool)> = self
            .chats
            .iter()
            .filter(|c| c.btw.is_some())
            .map(|c| (c.subject.clone(), self.btw_offered(&c.subject)))
            .collect();
        let editing = self.editing.is_some();
        for (subject, offered) in btws {
            let Some(chat) = self.chat_mut(&subject) else { continue };
            match &mut chat.btw {
                Some(_) if !offered => chat.btw = None,
                Some(btw) if editing => btw.keys = false,
                _ => {}
            }
        }
        // A draft that took a btw answer keeps it out of the state until it is empty again, and
        // not waiting on a start (`unqueue` may put it back). A fresh field: ⌘Z brings none back.
        let emptied = |chat: &&mut Chat| chat.untrusted && chat.draft.text().is_empty() && chat.queued.is_none();
        for chat in self.chats.iter_mut().filter(emptied) {
            (chat.untrusted, chat.draft) = (false, Field::lines(MAX_DRAFT));
        }
        let tasks = &self.tasks;
        let gone = |subject: &Subject| subject.task().is_some_and(|id| tasks.get(id).is_none());
        self.chats.retain(|chat| !gone(&chat.subject));
        self.views.retain(|(subject, _)| !gone(subject));
        self.dials.retain(|(subject, _)| !gone(subject));
        self.switching.retain(|subject| !gone(subject));
    }

    pub(crate) fn chat_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        let shown = self.talk_addressed();
        match action {
            // The shell's runner alone reports events: a key or click of the user's is none.
            Action::AgentEvents { .. } if self.by_user => {}
            Action::TaskDecision { id, ticket, question } => {
                let subject = Subject::Task(id);
                let now = self.now;
                if self.put_away(id)
                    || self.snoozed(id)
                    || self.is_ending(&subject)
                    || !self
                        .tasks
                        .get(id)
                        .is_some_and(|t| t.state == State::Running && !t.dismissed && t.snoozed_until().is_none())
                {
                    return;
                }
                let Some(chat) = self.chat_mut(&subject) else { return };
                let t = &mut chat.transcript;
                if !t.live || t.turn.is_none() || !t.cards.is_empty() {
                    return;
                }
                t.fold(
                    Event::Permission {
                        ticket,
                        tool: if question.panes.is_empty() { "task_decision" } else { "pane_focus" }.into(),
                        label: "Task decision".into(),
                        detail: Default::default(),
                        len: 0,
                        cut: false,
                        claim: Default::default(),
                        questions: vec![question.question],
                    },
                    now,
                );
                let proof = !question.proof.is_empty();
                if let Some(form) = t.form_mut() {
                    form.panes = question.panes;
                    form.proof = question.proof;
                }
                // Its pieces as they are now: a copy gone or code changed since the last look.
                if proof {
                    self.evidence_check(id, effects);
                }
                self.chat_state(&subject);
            }
            // A watched session's file: what it shows, read-only. No turn, no card: nothing here
            // can be answered or stopped, and nothing reaches its agent.
            Action::AgentEvents { task: subject, events, at }
                if !self.chat(&subject).is_some_and(|chat| chat.transcript.live) =>
            {
                if !self.watching(&subject) {
                    return;
                }
                self.keep_chat(&subject);
                let elsewhere = self.watched_elsewhere(&subject);
                let Some(chat) = self.chat_mut(&subject) else { return };
                (chat.transcript.watched, chat.transcript.past) = (elsewhere, !elsewhere);
                for event in events.into_iter().filter(Event::shows_when_watched) {
                    chat.transcript.fold(event, at);
                }
                self.close_ended();
            }
            Action::AgentEvents { task: subject, events, at } => {
                let newest = subject.task().map_or(0, |id| self.evidence.newest(id));
                let Some(chat) = self.chat_mut(&subject).filter(|chat| chat.transcript.live) else { return };
                chat.transcript.there = chat.transcript.there.map(|_| newest);
                // A turn's start or end, or a request's, may cancel out within one batch: the task's
                // state is set again after any of them, not only when the end state differs.
                let turns = events.iter().any(|event| {
                    matches!(
                        event,
                        Event::TurnStarted
                            | Event::TurnFinished { .. }
                            | Event::Subtask { .. }
                            | Event::SubtaskEnded { .. }
                            | Event::Permission { .. }
                            | Event::PermissionClosed { .. }
                            | Event::Exited { .. }
                    )
                });
                let modes = events.iter().filter_map(|event| match event {
                    Event::Started { mode, .. } => agents::Permission::named(mode.as_deref()?),
                    _ => None,
                });
                let modes: Vec<agents::Permission> = modes.collect();
                let asked = chat.mode_asked.take_if(|asked| modes.contains(asked)).is_some();
                let front = chat.transcript.cards.front().map(|card| card.ticket);
                // A turn started (the user's, a queue's): a resume chosen before it is spent.
                if events.iter().any(|event| matches!(event, Event::TurnStarted)) {
                    chat.resume_at = None;
                }
                // A turn's end switches a model picked mid-turn, also with the next turn's start in the batch.
                let ended = events.iter().any(|event| matches!(event, Event::TurnFinished { .. }));
                let word = |event: &Event| match event {
                    Event::Text { text } | Event::TextDelta { text } => !text.text().trim().is_empty(),
                    Event::ToolStart { .. } | Event::AutoDenied { .. } => true,
                    _ => false,
                };
                if events.iter().any(word) {
                    chat.unheard = None;
                }
                let mut answered = false;
                let well = |event: &Event| {
                    matches!(event, Event::TurnFinished { outcome: crate::transcript::Outcome::Completed })
                };
                let well = events.iter().any(well);
                for event in events {
                    let ends = matches!(event, Event::TurnFinished { .. });
                    // An agent that exited in this batch asks nothing and starts no turn: nothing to answer or stop.
                    if chat.transcript.live || !matches!(event, Event::Permission { .. } | Event::TurnStarted) {
                        // A card open at the quit comes again: its turn goes on once answered.
                        if chat.rests && matches!(event, Event::Permission { .. }) && !chat.transcript.busy() {
                            chat.transcript.fold(Event::TurnStarted, at);
                        }
                        chat.rests &= !matches!(event, Event::Permission { .. } | Event::TurnStarted);
                        chat.transcript.fold(event, at);
                    }
                    answered |= ends && super::rounds::answer_in(&chat.transcript);
                }
                // Its agent gone: the agent's view again. The list closes once none of it runs.
                if !chat.transcript.live {
                    (chat.drilled, chat.switcher) = (None, false);
                }
                let level = chat.drilled().map(|face| face.id.clone());
                chat.switcher &= !chat.transcript.faces(level.as_deref()).is_empty();
                // A Deny's message is for the card it was written under: another one in front ends it.
                chat.deny &= chat.transcript.cards.front().map(|card| card.ticket) == front;
                // A pick is kept once its CLI is in it (never one refused), then follows the agent's own
                // (a plan approved leaves plan), so a resume does not go back.
                // One that only waits kept it as it was picked: what it says may be of an older pick.
                let follows = !self.mode_waits(&subject) && (asked || self.picked_permission(&subject).is_some());
                if let Some(mode) = modes.last().filter(|_| follows) {
                    self.keep_permission(&subject, *mode);
                }
                if ended && self.chat(&subject).is_some_and(|chat| chat.transcript.live) {
                    self.switch_model_next(&subject, effects);
                }
                // Before the queue's next turn, or an exit in the batch: either may be cut.
                if answered && let Some(id) = subject.task() {
                    self.call_answered(id);
                }
                if ended && let Some(id) = subject.task() {
                    self.round_ends(id);
                }
                if well && let Some(id) = subject.task() {
                    self.acts_cheer(id, at);
                }
                if ended && let Some(id) = subject.task() {
                    self.handover_go(id, true, effects);
                }
                if turns {
                    self.chat_state(&subject);
                    self.send_queued(&subject, effects);
                }
            }
            // A comment's picture still being kept: sent without it, it would join the next message.
            Action::TalkSend | Action::TalkSendNow
                if self.shown_draft_chat().is_some_and(|chat| chat.commenting > 0) =>
            {
                effects.push(Effect::Notice { text: COMMENT_PENDING.into() })
            }
            // ↵ while the user's editor has the draft: nothing is sent.
            Action::TalkSend if shown.as_ref().is_some_and(|subject| self.edits(subject)) => {}
            // ↵ at the mediator's tab while the members work: to them (`call_say`).
            Action::TalkSend | Action::TalkSendNow
                if let Some(host) = shown.as_ref().filter(|s| !self.edits(s)).and_then(Subject::task)
                    && self.call_waits(host) =>
            {
                let subject = Subject::Task(host);
                let text = self.chat(&subject).map_or("", |chat| chat.draft.text()).trim().to_string();
                if !text.is_empty() && self.call_say(host, &text, self.draft_images(&subject), effects) {
                    self.clear_draft(&subject);
                }
            }
            // ↵ to a member still getting its worktree: kept for its agent, which its call starts.
            Action::TalkSend | Action::TalkSendNow
                if let Some(subject) = shown.clone().filter(|subject| self.member_comes(subject)) =>
            {
                let text = self.chat(&subject).map_or("", |chat| chat.draft.text()).to_string();
                if !text.trim().is_empty() && self.queue_room(&subject, &text) {
                    self.call_send(&subject, text, self.draft_images(&subject), effects);
                    self.clear_draft(&subject);
                }
            }
            // ↵ while its agent stops: the message waits; once the process is gone the session is
            // gone on with and it is sent (`AgentExited`). Never sent to the one stopping.
            Action::TalkSend if shown.as_ref().is_some_and(|subject| self.is_ending(subject)) => {
                let Some(chat) = self.shown_draft_chat_mut() else { return };
                let text = chat.draft.text().to_string();
                let subject = chat.subject.clone();
                if text.trim().is_empty() || chat.queued.is_some() {
                    return;
                }
                // Messages wait already: behind them, in order.
                if !self.queue_of(&subject).is_empty() {
                    let goes = self.stopped(&subject) && self.limited(&subject);
                    if self.enqueue(&subject, text, self.draft_images(&subject), effects) {
                        self.clear_draft(&subject);
                        // What the stop held goes with it, once the process is gone and there is room.
                        if goes {
                            self.in_line(&subject, effects);
                        }
                    }
                    return;
                }
                self.end_snooze(&subject);
                let Some(chat) = self.chat_mut(&subject) else { return };
                (chat.queued, chat.draft) = (Some(text), Field::lines(MAX_DRAFT));
            }
            // ↵ while the user writes a Deny's message: the Deny, with it.
            Action::TalkSend if self.shown_chat().is_some_and(|chat| chat.deny) => {
                if let Some(card) = self.shown_chat().and_then(Chat::card_shown) {
                    self.chat_act(Action::TalkAnswer { card, allow: false }, effects)
                }
            }
            // ↵ in an ended conversation: its agent goes on (or starts), then gets the message.
            Action::TalkSend | Action::TalkSendNow if self.shown_chat().is_none() => {
                let Some(chat) = self.shown_draft_chat_mut() else { return };
                let text = chat.draft.text().to_string();
                let subject = chat.subject.clone();
                let (blank, waits) = (text.trim().is_empty(), !self.queue_of(&subject).is_empty());
                if matches!(action, Action::TalkSendNow) {
                    // ⌘↵: past the line, with those in it or held.
                    let Some(chat) = self.chat(&subject).filter(|_| self.limited(&subject)) else { return };
                    if blank && !(waits && (chat.lined || chat.held)) {
                        return;
                    }
                    if blank {
                        if let Some(chat) = self.chat_mut(&subject) {
                            (chat.lined, chat.held) = (false, false);
                        }
                        self.end_snooze(&subject);
                        return self.talk_to(subject, true, effects);
                    }
                } else if !blank && self.reply_waits(&subject) {
                    return self.line_up_draft(&subject, text, effects);
                }
                let Some(chat) = self.chat_mut(&subject) else { return };
                // An empty ↵ in a task not started: Start.
                if text.trim().is_empty() && chat.transcript.preview && chat.queued.is_none() {
                    return self.talk_to(subject, true, effects);
                }
                // An empty ↵ with messages waiting: its agent goes on, then gets them; with no room, they
                // wait in line, where they stay.
                if blank && waits && chat.queued.is_none() && !chat.lined && chat.images.is_empty() {
                    chat.held = false;
                    self.end_snooze(&subject);
                    if self.reply_waits(&subject) {
                        return self.in_line(&subject, effects);
                    }
                    return self.talk_to(subject, true, effects);
                }
                if blank || chat.queued.is_some() {
                    return;
                }
                // Messages wait already, or a handover: this one behind them; they go in order once it runs.
                let handing = subject.task().is_some_and(|id| self.handing(id).is_some());
                if handing || !self.queue_of(&subject).is_empty() {
                    if !self.enqueue(&subject, text, self.draft_images(&subject), effects) {
                        return;
                    }
                    self.handover_arm(&subject);
                    self.clear_draft(&subject);
                    // Out of the line only now: a full queue keeps its place.
                    if let Some(chat) = self.chat_mut(&subject) {
                        (chat.lined, chat.held) = (false, false);
                    }
                } else if let Some(chat) = self.chat_mut(&subject) {
                    (chat.queued, chat.draft) = (Some(text), Field::lines(MAX_DRAFT));
                    self.end_snooze(&subject);
                }
                self.talk_to(subject, true, effects);
            }
            Action::TalkSend => {
                let now = self.now;
                let Some(chat) = self.shown_chat_mut() else { return };
                let text = chat.draft.text().to_string();
                let subject = chat.subject.clone();
                // An empty composer: the queue the user's stop held goes on.
                if text.trim().is_empty() {
                    let released = std::mem::take(&mut chat.held);
                    if released && !self.queue_of(&subject).is_empty() {
                        self.end_snooze(&subject);
                        if self.reply_waits(&subject) {
                            return self.in_line(&subject, effects);
                        }
                    }
                    return self.send_queued(&subject, effects);
                }
                // A turn runs, a card waits, or messages wait already: this one waits behind them
                // No task to keep it: sent now.
                let (busy, steers) =
                    (chat.transcript.busy(), chat.transcript.turn.is_some() && chat.transcript.cards.is_empty());
                if steers && subject.task().is_none() && !self.send_now_stops(&subject) {
                    return self.chat_act(Action::TalkSendNow, effects);
                }
                let handing = subject.task().is_some_and(|id| self.handing(id).is_some() || self.move_holds(id));
                if !busy && !handing && self.reply_waits(&subject) {
                    return self.line_up_draft(&subject, text, effects);
                }
                if busy || handing || !self.queue_of(&subject).is_empty() {
                    let stopped = self.stopped(&subject);
                    if self.enqueue(&subject, text, self.draft_images(&subject), effects) {
                        self.handover_arm(&subject);
                        self.clear_draft(&subject);
                        // What the user's stop held goes before it, in order.
                        if stopped && let Some(chat) = self.chat_mut(&subject) {
                            chat.held = false;
                        }
                    }
                    return self.send_queued(&subject, effects);
                }
                let Some(chat) = self.chat_mut(&subject) else { return };
                let images = std::mem::take(&mut chat.images);
                chat.sending(&text, &images, false, None);
                chat.transcript.send_with(&text, images.clone(), now);
                chat.draft = Field::lines(MAX_DRAFT);
                let subject = chat.subject.clone();
                effects.push(sent(&subject, text, images));
                self.end_snooze(&subject);
                self.chat_state(&subject);
            }
            Action::TalkSendNow if shown.as_ref().is_some_and(|subject| self.edits(subject)) => {}
            // A handover waits, or a move: ⌘↵ as ↵, the message held for it, never sent to the outgoing agent.
            Action::TalkSendNow
                if shown
                    .as_ref()
                    .and_then(Subject::task)
                    .is_some_and(|id| self.handing(id).is_some() || self.move_holds(id)) =>
            {
                self.chat_act(Action::TalkSend, effects)
            }
            Action::TalkSendNow => {
                let Some(chat) = self.shown_chat_mut().filter(|chat| !chat.deny) else { return };
                let text = chat.draft.text().to_string();
                // An empty composer: ⌘↵ sends the queue, as its Send now.
                if text.trim().is_empty() {
                    return self.chat_act(Action::QueueSendAll, effects);
                }
                // Messages queued: the words join them, last, and all go as one, as Send now; only
                // if all fit one message (`MAX_IMAGES`, `MAX_QUEUE`) and none is an agent's, else the
                // words alone go now.
                let subject = chat.subject.clone();
                let images = self.draft_images(&subject);
                let queue = self.queue_of(&subject);
                let pictures = images.len() + queue.iter().map(|queued| queued.images.len()).sum::<usize>();
                let chars =
                    text.chars().count() + queue.iter().map(|queued| queued.text.chars().count() + 2).sum::<usize>();
                let own = queue.iter().all(|queued| queued.draft.is_none() && queued.calls.is_empty());
                if own && self.queue_sends(&subject) && pictures <= MAX_IMAGES && chars <= MAX_QUEUE {
                    let queued = self.queued(text, images);
                    if let Some(queue) = self.queue_mut(&subject) {
                        queue.push(queued);
                    }
                    self.clear_draft(&subject);
                    return self.queue_send_all(&subject, false, effects);
                }
                let Some(chat) = self.chat_mut(&subject) else { return };
                chat.draft = Field::lines(MAX_DRAFT);
                let images = std::mem::take(&mut chat.images);
                self.send_now(subject, text, images, (false, None), effects);
            }
            // Not while the user's editor has the draft: an edit would be written over by its save.
            Action::QueueEdit { .. } if shown.as_ref().is_some_and(|subject| self.edits(subject)) => {}
            // By the row's id: a row the queue has moved on from (sent meanwhile) is no other row.
            Action::QueueSendAll => {
                let Some(subject) = self.shown_chat().map(|chat| chat.subject.clone()) else { return };
                // Held for a handover: the outgoing agent gets none of it.
                if self.handover_holds(&subject) {
                    return;
                }
                self.queue_send_all(&subject, false, effects);
            }
            act @ (Action::QueueRemove { id } | Action::QueueEdit { id }) => {
                let Some(subject) = self.shown_draft_chat().map(|chat| chat.subject.clone()) else { return };
                let Some(index) = self.queue_of(&subject).iter().position(|queued| queued.id == id) else { return };
                let Queued { text, images, draft, .. } = self.queue_of(&subject)[index].clone();
                match act {
                    // An agent's words never become the user's.
                    Action::QueueEdit { .. } if draft.is_some() => {}
                    // Back in the composer, after what is written there; if all of it fits. Hidden
                    // from the state as a btw answer is: it may have been one.
                    Action::QueueEdit { .. } => {
                        let Some(chat) = self.chat_mut(&subject) else { return };
                        let before = chat.draft.text().trim_end().to_string();
                        let joined = if before.is_empty() { text } else { format!("{before}\n{text}") };
                        if joined.chars().count() > MAX_DRAFT || chat.images.len() + images.len() > MAX_IMAGES {
                            return effects.push(Effect::Notice { text: NO_ROOM.into() });
                        }
                        (chat.draft, chat.untrusted) = (Field::lines(MAX_DRAFT), true);
                        chat.draft.apply(crate::edit::Edit::Paste(joined));
                        chat.images.extend(images);
                        self.queue_mut(&subject).map(|queue| queue.remove(index));
                    }
                    _ => drop(self.queue_mut(&subject).map(|queue| queue.remove(index))),
                }
            }
            Action::ImagePaste { id, kind } => self.paste_image(&id, &kind, effects),
            Action::ImageRemove { id } => {
                self.compose_images.retain(|image| image.id() != id);
                if let Some(chat) = self.shown_chat_mut() {
                    chat.images.retain(|image| image.id() != id);
                }
            }
            // Not delivered (its agent had ended): first in its queue again, held for the user's ↵
            // (its row says so; no notice: the shell's news interrupts nobody).
            Action::AgentSendFailed { .. } if self.by_user => {}
            Action::AgentSendFailed { task: subject, text, images } => {
                let (text, calls) = match subject.task().map_or(Ok(false), |id| self.round_unsent(id, &text)) {
                    Ok(true) => return,
                    Ok(false) => (text, Vec::new()),
                    Err((message, calls)) => (message, calls),
                };
                let draft = self.draft_failed(&subject, &text, effects);
                // Back in the queue here, so not again as its agent ends (`requeue_unheard`).
                if let Some(sent) = self.chat_mut(&subject).and_then(|chat| chat.unheard.as_mut())
                    && let Some(at) = sent.iter().rposition(|sent| sent.text == text)
                {
                    sent.remove(at);
                }
                if subject.task().is_some() {
                    let device = self.chat(&subject).is_some_and(|chat| chat.device.as_ref() == Some(&text));
                    let queued = Queued { draft, device, calls, ..self.queued(text, images) };
                    if let Some(queue) = self.queue_mut(&subject) {
                        queue.insert(0, queued);
                    }
                    if let Some(chat) = self.chat_mut(&subject) {
                        chat.held = true;
                    }
                } else if let Some(chat) = self.chat_mut(&subject) {
                    // No task to queue it: back in the composer, after what is written there.
                    let before = chat.draft.text().trim_end().to_string();
                    let joined = if before.is_empty() { text } else { format!("{before}\n{text}") };
                    chat.draft = Field::lines_of(&joined, MAX_DRAFT);
                    chat.images.extend(images);
                }
            }
            Action::TalkAnswer { card, allow } => {
                if self.carded_mut(&card).is_some() {
                    self.answer_act(&card, allow, effects);
                }
            }
            Action::TalkExpand { card } => {
                if let Some(chat) = self.carded_mut(&card) {
                    chat.transcript.expand();
                }
            }
            Action::TalkAsk { card, act } => {
                if self.carded_mut(&card).is_some() {
                    self.ask_act(&card.of, card.ticket, act, effects);
                }
            }
            Action::TalkDenyNote { card } => {
                if self.carded_mut(&card).is_some() {
                    self.deny_note(&card);
                }
            }
            Action::TalkEscape => {
                if self.shown_chat_mut().is_some_and(|chat| std::mem::take(&mut chat.deny)) {
                    return;
                }
                // Another agent's card is docked: Esc stops neither turn (the header's Stop, the tab's).
                let docked = shown != self.talk_lane();
                let Some(chat) = self.lane_chat_mut() else { return self.talk_keys(false, effects) };
                // The list first, then a sub-agent's view: Esc goes up a level.
                if std::mem::take(&mut chat.switcher) {
                    return;
                }
                if chat.drilled().is_some() {
                    return chat.back();
                }
                if docked || chat.transcript.turn.is_none() {
                    return self.talk_keys(false, effects);
                }
                // Esc stops the turn, as in the agent's own CLI; what is queued waits for the user.
                chat.held = true;
                effects.push(Effect::AgentInterrupt { task: chat.subject.clone() });
            }
            Action::TalkDrill { id } => {
                let Some(chat) = self.lane_chat_mut() else { return };
                if chat.transcript.face(&id).is_some() {
                    (chat.drilled, chat.switcher) = (Some(id), false);
                }
            }
            Action::TalkBack => {
                if let Some(chat) = self.lane_chat_mut() {
                    chat.back();
                }
            }
            Action::TalkFaces { open } => {
                if let Some(chat) = self.lane_chat_mut() {
                    let level = chat.drilled().map(|face| face.id.clone());
                    chat.switcher = open && !chat.transcript.faces(level.as_deref()).is_empty();
                }
            }
            Action::TalkInterrupt => {
                if let Some(chat) = self.lane_chat_mut().filter(|chat| chat.transcript.turn.is_some()) {
                    chat.held = true;
                    let subject = chat.subject.clone();
                    if let Some(id) = subject.task() {
                        self.move_drop(id);
                        self.back_drop(id, effects);
                    }
                    // A handover picked ends with it: the messages wait for the user's ↵.
                    self.handing.retain(|handing| Some(handing.task) != subject.task());
                    effects.push(Effect::AgentInterrupt { task: subject });
                }
            }
            Action::TalkMention { act } => self.mention_act(act),
            Action::TalkModel { model } => {
                let Some(subject) = self.talk_lane().filter(|subject| self.talk_models(subject).contains(&model))
                else {
                    return;
                };
                let Some(chat) = self.chat_mut(&subject) else { return };
                let turn = chat.transcript.turn.is_some();
                // It takes back a handover picked: the messages held go to the agent it runs.
                if let Some(id) = subject.task().filter(|id| self.handing(*id).is_some()) {
                    self.move_drop(id);
                    self.handing.retain(|handing| handing.task != id);
                    self.send_queued(&subject, effects);
                }
                // The one it runs on asks nothing (`claude-opus-5-5` would drop its `[1m]` window),
                // and takes back a pick waiting for the turn's end.
                if self.talk_on(&subject, &model) {
                    if let Some(chat) = self.chat_mut(&subject) {
                        chat.model_next = None;
                    }
                    return;
                }
                // Its persona as the pick is made, while its tag still names it.
                self.keep_persona(&subject);
                // Mid-turn it waits for the turn's end (or the agent's): the turn goes on as it began.
                if turn {
                    if let Some(chat) = self.chat_mut(&subject) {
                        chat.model_next = Some(model);
                    }
                    return;
                }
                self.keep_model(&subject, &model);
                effects.push(Effect::AgentSetModel { task: subject, model });
            }
            Action::TalkPermission { mode } => {
                let Some(subject) = self.talk_lane().filter(|subject| self.talk_modes(subject)) else { return };
                // Sent though it reads as in it: a pick before may still be on its way.
                if let Some(chat) = self.chat_mut(&subject) {
                    chat.mode_asked = Some(mode);
                }
                // Not refused, only later: kept now, an agent that ends first goes on in it.
                if self.mode_waits(&subject) {
                    self.keep_permission(&subject, mode);
                }
                effects.push(Effect::AgentSetPermission { task: subject, mode });
            }
            Action::TalkEffort { effort } => {
                let Some(subject) = self.talk_lane().filter(|subject| subject.task().is_some()) else { return };
                let levels = self.talk_efforts(&subject);
                let Some(task) = subject.task().and_then(|id| self.tasks.get(id)) else { return };
                // Held against the level it runs at: one picked mid-turn, picked again, is not in effect yet.
                let next = self.effort_at(task, effort.as_deref()).1;
                let runs = self.effort_run(&subject).is_none_or(|on| on == next.as_deref());
                if levels.is_empty()
                    || effort.as_ref().is_some_and(|level| !levels.contains(level))
                    || (runs && task.effort == effort)
                {
                    return;
                }
                let (id, now) = (task.id, self.effort_now(&subject) && !runs);
                let was = self.later_was(id, effects);
                self.tasks.set_effort(id, effort);
                self.later_rearm(id, was, effects);
                // Idle, on its session: it goes on at the new level now, as `TalkRestart` does; a
                // message written meanwhile goes to the new process.
                if now && !self.switching.contains(&subject) {
                    if let Some(chat) = self.chat_mut(&subject) {
                        chat.transcript.stopping = true;
                    }
                    self.ending.push(subject.clone());
                    self.switching.push(subject.clone());
                    effects.push(Effect::StopAgent { task: subject });
                }
            }
            // The view's switch, to the same view: its process ends, then its session goes on.
            // Marked stopping as `TaskStop` is: a message written meanwhile goes to the new one.
            Action::TalkResume { on } => {
                let Some(subject) = shown else { return };
                let at = match on {
                    true => self.resume_offered(&subject).map(|resets| resets.saturating_add(RESUME_MARGIN_MS)),
                    false if self.resuming(&subject).is_some() => None,
                    false => return,
                };
                if let Some(chat) = self.chat_mut(&subject).filter(|_| !on || at.is_some()) {
                    chat.resume_at = at;
                }
                if !on {
                    self.limit_held(&subject);
                }
            }
            Action::TalkWake => {
                let now = self.now;
                // The tab's agent, whose line the button is on, also while another's card is docked.
                let Some(subject) = self.talk_lane() else { return };
                // Never to an agent on its way out: a handover picked, or its process ending.
                let handing = subject.task().is_some_and(|id| self.handing(id).is_some());
                if handing || self.is_ending(&subject) || self.switching.contains(&subject) {
                    effects.push(Effect::Notice { text: "Its agent is changing: send a message instead.".into() });
                    return;
                }
                let Some(chat) = self.chat_mut(&subject).filter(|chat| chat.transcript.sleeping().is_some()) else {
                    return;
                };
                chat.transcript.send_with(WAKE, Vec::new(), now);
                effects.push(sent(&subject, WAKE.into(), Vec::new()));
                self.end_snooze(&subject);
                self.chat_state(&subject);
            }
            Action::TalkRestart => {
                let Some(subject) = shown.filter(|subject| self.restart_offered(subject)) else { return };
                if let Some(chat) = self.chat_mut(&subject) {
                    chat.transcript.stopping = true;
                    // Another account now: no resume on this one's reset.
                    chat.resume_at = None;
                }
                self.limit_held(&subject);
                self.ending.push(subject.clone());
                self.switching.push(subject.clone());
                effects.push(Effect::StopAgent { task: subject });
            }
            Action::TalkView { shows } => {
                let Some(subject) = shown.filter(|subject| self.talk_view(subject) != shows) else { return };
                if !self.talk_switchable() {
                    return;
                }
                self.views.retain(|(of, _)| *of != subject);
                self.views.push((subject.clone(), shows));
                // The process in the other view ends first; the session goes on in this one after. A start that still waits
                // for its tags has none: it starts in this view.
                let waits = self.contexts_awaited(&subject).is_some();
                if self.agent_runs(&subject) && !waits && !self.switching.contains(&subject) {
                    self.switching.push(subject.clone());
                    effects.push(Effect::StopAgent { task: subject });
                }
            }
            _ => {}
        }
    }

    /// The conversation whose card shown is `card`, its agent running: in the drawer or a city.
    pub(super) fn card_chat_mut(&mut self, card: &CardId) -> Option<&mut Chat> {
        self.chat_mut(&card.of).filter(|chat| chat.transcript.live && chat.card_shown().as_ref() == Some(card))
    }

    /// The user's Allow or Deny of `card`, while it is first and its agent runs.
    pub(super) fn answer_act(&mut self, card: &CardId, allow: bool, effects: &mut Vec<Effect>) {
        let (now, needed, subject, ticket) = (self.now, self.waiting_on_user(), &card.of, card.ticket);
        let Some(chat) = self.card_chat_mut(card) else { return };
        let words = chat.note.text().trim().to_string();
        let message = (!allow && chat.deny && !words.is_empty()).then_some(words);
        let Some(answered) = chat.transcript.answer_saying(allow, message.clone(), now) else { return };
        debug_assert_eq!(answered, ticket);
        (chat.deny, chat.note) = (false, Field::lines(MAX_DRAFT));
        effects.push(Effect::AgentAnswer { task: subject.clone(), ticket, allow, message });
        self.end_snooze(subject);
        self.chat_state(subject);
        self.answered(subject, needed);
    }

    /// Words for a Deny of `card`. Not while the editor has the draft: they would have nowhere to be typed.
    pub(super) fn deny_note(&mut self, card: &CardId) {
        if self.edits(&card.of) || !self.can_deny_note(&card.of) {
            return;
        }
        if let Some(chat) = self.card_chat_mut(card) {
            (chat.deny, chat.note) = (true, Field::lines(MAX_DRAFT));
        }
    }

    /// A key or click on `subject`'s question card `ticket`, while its agent runs: a move or a
    /// pick, ↵ (the answers go) or Esc (declined).
    pub(super) fn ask_act(&mut self, subject: &Subject, ticket: u64, act: Act, effects: &mut Vec<Effect>) {
        let now = self.now;
        // A move or a pick answers nothing.
        let needed = if matches!(act, Act::Submit | Act::Decline) { self.waiting_on_user() } else { 0 };
        let waits = |chat: &&mut Chat| chat.transcript.live && chat.front_is(ticket) && !chat.deny;
        let Some(chat) = self.chat_mut(subject).filter(waits) else { return };
        match act {
            Act::Decline if chat.transcript.form_mut().is_some() => {
                chat.transcript.answer(false, now);
                let message = Some(ask::DECLINED.to_string());
                effects.push(Effect::AgentAnswer { task: subject.clone(), ticket, allow: false, message });
            }
            Act::Submit => {
                let Some(form) = chat.transcript.form_mut() else { return };
                let Some(answers) = form.submit() else { return };
                let target = answers[0]
                    .options
                    .first()
                    .and_then(|&index| Some((*form.panes.get(index)?, form.questions[0].options[index].clone())));
                if let Some((pane, choice)) = &target
                    && (!self.by_user
                        || subject.task().and_then(|task| self.pane_choice(task, *pane)).as_ref() != Some(choice))
                {
                    effects.push(Effect::Notice { text: "That pane changed. Ask again.".into() });
                    return self.ask_act(subject, ticket, Act::Decline, effects);
                }
                let Some(chat) = self.chat_mut(subject) else { return };
                let Some((_, answers)) = chat.transcript.replied_with(answers, now) else { return };
                if let Some((pane, _)) = target {
                    self.focus(pane, effects);
                }
                effects.push(Effect::AgentAnswers { task: subject.clone(), ticket, answers });
            }
            act => {
                if let Some(form) = chat.transcript.form_mut() {
                    form.act(act);
                }
                return;
            }
        }
        self.end_snooze(subject);
        self.chat_state(subject);
        self.answered(subject, needed);
    }

    /// The task follows its native agent: running while a turn runs or it goes on by itself (a
    /// background task it started runs, or it wakes later: `Task::asleep`), needs you while a request waits or once both are over.
    pub(super) fn chat_state(&mut self, subject: &Subject) {
        let (Some(task), Some(chat)) = (subject.task(), self.chat(subject)) else { return };
        // Done or put away by the user: what its stopping agent says last moves it nowhere. A
        // snoozed one's agent goes on: its state is news.
        if self.put_away(task) && !self.snoozed(task) {
            return;
        }
        let transcript = &chat.transcript;
        let works = transcript.turn.is_some() || (transcript.live && transcript.goes_on());
        let state = if works && transcript.cards.is_empty() { State::Running } else { State::NeedsYou };
        if self.tasks.get(task).is_some_and(|task| task.state != state) {
            self.tasks.set_state(task, state);
        }
    }
}

/// The most images in one message.
pub const MAX_IMAGES: usize = 5;
/// Why a pasted image was not taken: where it would go, nothing takes images.
pub const IMAGES_NOT_HERE: &str =
    "This agent takes no images here: they go to Claude Code and Codex in Chat view. Nothing was attached";
/// Why: the message has as many as it may.
pub const COMMENT_PENDING: &str = "A comment's picture is still being kept: send once its chip shows";
pub const TOO_MANY_IMAGES: &str = "At most 5 images in a message: nothing was attached";

impl Model {
    /// A pasted image, for the message being written: the new-task box's while it has the keys,
    /// else the shown composer's; only where its agent takes images and draws natively. Refused,
    /// its file goes at once and the box says why.
    fn paste_image(&mut self, id: &str, kind: &str, effects: &mut Vec<Effect>) {
        let Some(image) = Pasted::new(id, kind) else { return };
        // One already held is no new paste: not attached twice, and its file is not dropped.
        if self.holds_image(&image) {
            return;
        }
        let why = if self.composing() {
            let takes = self.box_takes_images();
            match () {
                _ if !takes => Some(IMAGES_NOT_HERE),
                _ if self.compose_images.len() >= MAX_IMAGES => Some(TOO_MANY_IMAGES),
                _ => return self.compose_images.push(image),
            }
        } else if let Some(subject) =
            self.shown_draft_chat().map(|chat| chat.subject.clone()).filter(|_| self.talk_typing())
        {
            match self.chat_room(&subject) {
                Err(why) => Some(why),
                Ok(()) => return drop(self.chat_mut(&subject).map(|chat| chat.images.push(image))),
            }
        } else {
            None
        };
        if let Some(why) = why {
            effects.push(Effect::Notice { text: why.into() });
        }
        effects.push(Effect::ImagesDrop { images: vec![image] });
    }

    /// `subject`'s draft takes one more image: its agent takes images and draws natively, and it
    /// holds fewer than `MAX_IMAGES`. `Err`: why not.
    pub fn chat_room(&self, subject: &Subject) -> Result<(), &'static str> {
        let takes = self.runner_of(subject).is_some_and(|runner| runner.spec().structured.images)
            && self.talk_view(subject) == View::Native;
        let full = self.chat(subject).is_some_and(|chat| chat.images.len() + chat.commenting as usize >= MAX_IMAGES);
        match () {
            _ if !takes => Err(IMAGES_NOT_HERE),
            _ if full => Err(TOO_MANY_IMAGES),
            _ => Ok(()),
        }
    }

    /// The images pasted in the new-task box, for the task it files.
    pub fn compose_images(&self) -> &[Pasted] {
        &self.compose_images
    }

    /// The new-task box's agent, as its line has it now, takes images: it is drawn natively and
    /// its runner takes them. Asked at the paste, and again when the box files.
    pub(super) fn box_takes_images(&self) -> bool {
        if self.compose_applet {
            return false;
        }
        let agent = self.compose_plan().map(|plan| plan.agent).unwrap_or_default();
        self.agent(&agent).runner.is_some_and(|runner| {
            let structured = &runner.spec().structured;
            structured.images && structured.status == Status::Verified && self.conversation_view == View::Native
        })
    }

    /// True if something holds `image` now: a drop decided earlier in a step (before a failed
    /// send put it back) leaves its file.
    pub fn holds_image(&self, image: &Pasted) -> bool {
        self.images_held.contains(image)
    }

    /// Every pasted image something still holds: the box's, a composer's, a queued message's, a
    /// task's not done, a message's a transcript shows. One nothing holds any more is dropped (its
    /// file removed), once.
    pub(super) fn settle_images(&mut self, effects: &mut Vec<Effect>) {
        if self.compose.is_none() {
            self.compose_images.clear();
        }
        // A done task's may come back with it (undone): kept until it is cleaned away, or gone.
        let tasks = self.tasks.all().filter(|task| task.state != State::Cleaned);
        let queued = self.tasks.all().flat_map(|task| task.queued.iter().flat_map(|q| q.images.iter()));
        let held: std::collections::BTreeSet<Pasted> = self
            .compose_images
            .iter()
            .chain(self.kept_lines().flat_map(|kept| kept.images.iter()))
            .chain(self.chats.iter().flat_map(|chat| chat.images.iter().chain(chat.transcript.images())))
            .chain(tasks.flat_map(|task| task.images.iter()))
            .chain(queued)
            .cloned()
            .collect();
        let gone: Vec<Pasted> = self.images_held.difference(&held).cloned().collect();
        if !gone.is_empty() {
            effects.push(Effect::ImagesDrop { images: gone });
        }
        self.images_held = held;
    }
}

/// The send effect for `text` and its images: `AgentSendWith` only when there are some.
/// What a resume after a limit sends: the CLI goes on where it stopped.
const RESUME: &str = "continue";
/// What Wake now sends: the agent may still hold its timer, which it alone can end.
const WAKE: &str = "Go on now: do not wait for your scheduled wake-up.";
/// A resume waits this long past the window's reset: the server's clock may trail.
pub const RESUME_MARGIN_MS: u64 = 60_000;

pub(super) fn sent(task: &Subject, text: String, images: Vec<Pasted>) -> Effect {
    match images.is_empty() {
        true => Effect::AgentSend { task: task.clone(), text },
        false => Effect::AgentSendWith { task: task.clone(), text, images },
    }
}

#[cfg(test)]
pub(in crate::model) mod tests {
    /// A past read from a file is a task's alone: a session's conversation reads its file as
    /// a watched one, never as a task's past.
    #[test]
    fn only_a_task_takes_a_past_from_its_file() {
        use crate::transcript::{Event, Text};
        let mut m = Model::default();
        let session = crate::talk::Subject::Session { runner: "claude".into(), id: "s".into() };
        let past = [Event::WatchFromStart, Event::UserText { text: Text::new("made-up"), images: Vec::new() }];
        assert!(!m.past_wanted(&session));
        m.chat_past(&session, &past);
        assert!(m.chat(&session).is_none());
        let assign = crate::tasks::Assign::default();
        let state = crate::tasks::State::NeedsYou;
        m.update(Action::TaskAdd { title: "made-up".into(), priority: 2, state, tab: None, assign });
        let task = crate::talk::Subject::Task(1);
        assert!(m.past_wanted(&task));
        m.chat_past(&task, &past);
        assert!(m.chat(&task).is_some_and(|chat| chat.transcript.past && chat.transcript.items().len() == 1));
        assert!(!m.past_wanted(&task), "shown once, not read again");
    }

    use crate::model::chat::Key;
    use crate::model::tests::started;
    use crate::model::{Action, Effect, Model, Origin};
    use crate::talk::Subject;
    use crate::tasks::State;
    use crate::transcript::{Entry, Event, Outcome, Status, Text, View};

    /// A model with two tasks whose Claude agents run natively, the first shown.
    fn add(m: &mut Model, title: &str) {
        let assign = crate::tasks::Assign::default();
        m.update(Action::TaskAdd { title: title.into(), priority: 3, state: State::Triaged, tab: None, assign });
    }

    pub(in crate::model) fn two_live() -> Model {
        let mut m = Model::default();
        for title in ["fix login", "write docs"] {
            add(&mut m, title);
        }
        let ids: Vec<u32> = m.tasks.list.iter().map(|task| task.id).collect();
        for id in ids.iter().rev() {
            started(&mut m, Action::TaskTalk { id: *id });
            let started = Action::AgentStarted { task: Subject::Task(*id), session: None, at: 1 };
            m.update(started.sent_by(Origin::System));
        }
        // The first prompts' turns are over.
        for id in ids {
            events(&mut m, &Subject::Task(id), vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        }
        m
    }

    fn first(m: &Model) -> Subject {
        Subject::Task(m.tasks.list[0].id)
    }

    pub(in crate::model) fn second(m: &Model) -> Subject {
        Subject::Task(m.tasks.list[1].id)
    }

    pub(in crate::model) fn events(m: &mut Model, subject: &Subject, events: Vec<Event>) -> Vec<Effect> {
        m.update(Action::AgentEvents { task: subject.clone(), events, at: 5 }.sent_by(Origin::System))
    }

    /// The words of `subject`'s queued messages, in order.
    pub(in crate::model) fn texts(m: &Model, subject: &Subject) -> Vec<String> {
        m.queue_of(subject).iter().map(|queued| queued.text.clone()).collect()
    }

    pub(in crate::model) fn typed(m: &mut Model, text: &str) {
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Replace { range: None, text: text.into() } });
    }

    pub(in crate::model) fn card(ticket: u64, cut: bool) -> Event {
        let (tool, label, detail) = ("Bash".into(), "git".into(), Text::new("command: git"));
        Event::Permission { ticket, tool, label, detail, len: 12, cut, claim: Text::default(), questions: Vec::new() }
    }

    /// A face's click shows that sub-agent's own calls; its own sub-agents are faces there, and
    /// their list opens; Esc goes up one level at a time. Only the user drills, and only into a
    /// sub-agent the transcript has.
    #[test]
    fn the_user_drills_into_a_sub_agent_and_esc_goes_back_up() {
        use crate::activity::Station;
        let mut m = two_live();
        let one = first(&m);
        let start = |id: &str, parent: Option<&str>, tool: &str| Event::ToolStart {
            id: id.into(),
            parent: parent.map(String::from),
            tool: tool.into(),
            station: if tool == "Agent" { Station::Agents } else { Station::Shell },
            label: "tests".into(),
            detail: Text::default(),
            diff: None,
            gist: None,
        };
        let calls = vec![
            Event::TurnStarted,
            start("a", None, "Agent"),
            start("n", Some("a"), "Agent"),
            start("x", Some("a"), "Bash"),
        ];
        events(&mut m, &one, calls);
        let depth = |m: &Model| m.chat(&one).map(super::Chat::depth);
        let drill = |id: &str| Action::TalkDrill { id: id.into() };
        for theirs in [drill("a"), Action::TalkBack, Action::TalkFaces { open: true }] {
            assert_eq!(m.refusal(&theirs, Origin::Socket), Some(super::DRILL_USERS));
        }
        m.update(drill("zz"));
        assert_eq!(depth(&m), Some(0), "no such sub-agent");
        m.update(drill("a"));
        assert_eq!(depth(&m), Some(1));
        // Its own sub-agent is a face here; the list opens on it.
        m.update(Action::TalkFaces { open: true });
        assert!(m.chat(&one).is_some_and(|chat| chat.switcher));
        m.update(drill("n"));
        assert_eq!((depth(&m), m.chat(&one).map(|chat| chat.switcher)), (Some(2), Some(false)));
        m.update(Action::TalkEscape);
        assert_eq!(depth(&m), Some(1), "Esc: up one level");
        m.update(Action::TalkFaces { open: true });
        m.update(Action::TalkEscape);
        assert_eq!(depth(&m), Some(1), "Esc closes the list first");
        m.update(Action::TalkBack);
        assert_eq!(depth(&m), Some(0));
        // At the agent's level Esc is the turn's again: one Esc stops it.
        assert_eq!(m.update(Action::TalkEscape), [Effect::AgentInterrupt { task: one.clone() }]);
    }

    /// Found in review: Esc leaves a sub-agent's view before it declines a question; a call its
    /// own parent (or a second start of one id) makes no loop; the list closes once none of its
    /// sub-agents runs; the agent's exit shows the agent's view again.
    #[test]
    fn a_drill_never_loops_never_declines_a_question_and_ends_with_its_agent() {
        use crate::activity::Station;
        let mut m = two_live();
        let one = first(&m);
        let agent = |id: &str, parent: Option<&str>| Event::ToolStart {
            id: id.into(),
            parent: parent.map(String::from),
            tool: "Agent".into(),
            station: Station::Agents,
            label: "tests".into(),
            detail: Text::default(),
            diff: None,
            gist: None,
        };
        events(&mut m, &one, vec![Event::TurnStarted, agent("a", Some("a")), agent("a", None), agent("b", None)]);
        m.update(Action::TalkDrill { id: "a".into() });
        assert_eq!(m.chat(&one).map(super::Chat::depth), Some(1), "its own parent: no loop");
        // A question waits: Esc goes back, nothing is answered.
        events(&mut m, &one, vec![ask(5)]);
        let none = crate::keys::Mods::default();
        assert_eq!(m.chat(&one).map(|chat| chat.key("escape", none)), Some(Key::Act(Action::TalkEscape)));
        assert_eq!(m.update(Action::TalkEscape), []);
        assert_eq!(m.chat(&one).map(super::Chat::depth), Some(0));
        // The list closes once none of it runs, and does not come back by itself.
        m.update(Action::TalkFaces { open: true });
        let end = |id: &str| Event::ToolEnd { id: id.into(), failed: false, output: None };
        events(&mut m, &one, vec![end("a"), end("b")]);
        assert!(m.chat(&one).is_some_and(|chat| !chat.switcher));
        events(&mut m, &one, vec![agent("c", None)]);
        assert!(m.chat(&one).is_some_and(|chat| !chat.switcher));
        // Its agent ends: the agent's view.
        m.update(Action::TalkDrill { id: "c".into() });
        events(&mut m, &one, vec![Event::Exited { code: Some(0), signal: None, details: false }]);
        assert_eq!(m.chat(&one).map(|chat| (chat.depth(), chat.switcher)), Some((0, false)));
    }

    /// The dial follows its agent's calls and the user's message; it is open while the agent
    /// runs and collapsed once it ended, unless the user left it otherwise.
    #[test]
    fn a_dial_follows_calls_and_folds_away_once_its_agent_ended() {
        use crate::activity::{Pulse, Station};
        let mut m = two_live();
        let one = first(&m);
        let call = |id: &str, station| Event::ToolStart {
            id: id.into(),
            parent: None,
            tool: "Bash".into(),
            station,
            label: "cargo test".into(),
            detail: Text::default(),
            diff: None,
            gist: None,
        };
        let run = vec![
            Event::TurnStarted,
            call("a", Station::Shell),
            Event::ToolEnd { id: "a".into(), failed: true, output: None },
        ];
        events(&mut m, &one, [run, vec![Event::Hook, call("b", Station::Network)]].concat());
        let dial = m.chat(&one).map(|chat| chat.transcript.dial(6)).unwrap();
        let count = |s| dial.spot(s).map(|spot| (spot.calls, spot.failing, spot.lit));
        assert_eq!([count(Station::Shell), count(Station::Network)], [Some((1, 1, false)), Some((1, 0, true))]);
        assert_eq!((count(Station::Hooks), count(Station::You)), (Some((1, 0, false)), Some((1, 0, false))));
        assert_eq!((dial.pulse, dial.failed, dial.lit), (Pulse::Running, true, true));
        assert!(!m.dial_collapsed(&one), "open while it runs");
        // The user's next message clears the red.
        events(&mut m, &one, vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        typed(&mut m, "again");
        m.update(Action::TalkSend);
        assert!(!m.chat(&one).map(|chat| chat.transcript.dial(7)).unwrap().failed);
        // Toggled: the user's alone, until toggled again; an ended one is collapsed by default.
        assert_eq!(m.refusal(&Action::DialToggle, Origin::Socket), Some(super::DIAL_USERS));
        m.update(Action::DialToggle);
        assert!(m.dial_collapsed(&one));
        m.update(Action::AgentExited { task: second(&m) }.sent_by(Origin::System));
        assert!(m.dial_collapsed(&second(&m)), "ended: collapsed");
        m.update(Action::DialToggle);
        assert!(!m.dial_collapsed(&one) && m.dial_collapsed(&second(&m)), "only the shown one");
    }

    /// The chip is there only while the selected space's conversation is closed and nothing
    /// else is in the drawer's place; it says what the agent does, and that it needs the user.
    #[test]
    fn the_agent_chip_says_what_the_agent_of_a_closed_conversation_does() {
        use crate::activity::{Pulse, Station};
        let mut m = two_live();
        let one = first(&m);
        let chip = |m: &Model| m.agent_chip().map(|chip| (chip.state, chip.line));
        let said = |state, line: &str| Some((state, line.to_string()));
        assert_eq!(chip(&m), None, "open: no chip");
        m.update(Action::TalkToggle);
        // The box its emptied place opened put aside.
        m.update(Action::ComposeEscape);
        // Its turn over, its task under Needs you: the next word is the user's.
        assert_eq!(chip(&m), said(Pulse::NeedsYou, "Needs you"));
        assert_eq!(m.agent_chip().map(|chip| chip.task), Some(one.clone()));
        // A turn: the call it waits on, cleaned and cut; then the turn alone.
        let label = format!("cargo\u{1b}[31m test {}", "x".repeat(100));
        let call = Event::ToolStart {
            id: "a".into(),
            parent: None,
            tool: "Bash".into(),
            station: Station::Shell,
            label,
            detail: Text::default(),
            diff: None,
            gist: None,
        };
        events(&mut m, &one, vec![Event::TurnStarted, call]);
        let (state, line) = chip(&m).unwrap();
        assert!(state == Pulse::Running && line.starts_with("Working · cargo test xx"), "{line:?}");
        assert_eq!(line.chars().count(), "Working · ".chars().count() + crate::talk::CHIP_LABEL);
        events(&mut m, &one, vec![Event::ToolEnd { id: "a".into(), failed: false, output: None }]);
        assert_eq!(chip(&m), said(Pulse::Running, "Working"));
        // A request waits: needs you, with what it asks for.
        events(&mut m, &one, vec![card(1, false)]);
        assert_eq!(chip(&m), said(Pulse::NeedsYou, "Needs you · git"));
        // The new task in the drawer's place: no chip under it.
        m.update(Action::OpenCompose { text: String::new() });
        assert_eq!(chip(&m), None);
        m.update(Action::CloseCompose);
        assert_eq!(chip(&m), said(Pulse::NeedsYou, "Needs you · git"));
        // Its process gone: ended. Workspace has no conversation: no chip.
        m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        assert_eq!(chip(&m).map(|(_, line)| line), Some("Ended".to_string()));
        m.update(Action::SpaceOpen { space: crate::model::spaces::Owner::Home });
        assert_eq!((chip(&m), m.talk.as_ref()), (None, None));
    }

    /// A running task's row: while no call runs it thinks (its turn's start, for the verb), and
    /// its line sweeps; a call is not thinking; a task that needs you neither thinks nor sweeps.
    #[test]
    fn a_running_rows_line_thinks_and_sweeps_and_one_that_needs_you_does_not() {
        use crate::activity::Station;
        let mut m = two_live();
        let (one, id) = (first(&m), m.tasks.list[0].id);
        let row = |m: &Model| {
            let rows = m.task_sections(9).into_iter().flat_map(|section| section.rows);
            let row = rows.into_iter().find(|row| row.id == id);
            row.map(|row| (row.thinking, row.live, row.shimmer, m.working_sweeps(&one))).unwrap_or_default()
        };
        events(&mut m, &one, vec![Event::TurnStarted]);
        m.update(Action::TaskSetState { id, state: State::Running }.sent_by(Origin::System));
        assert_eq!(row(&m), (Some(5), None, true, true), "the turn's start");
        let call = |id: &str, label: &str| Event::ToolStart {
            id: id.into(),
            parent: None,
            tool: "Bash".into(),
            station: Station::Shell,
            label: label.into(),
            detail: Text::default(),
            diff: None,
            gist: None,
        };
        // Two calls; the newer ends first: the turn waits on the other, not on the model.
        events(&mut m, &one, vec![call("a", "cargo test"), call("b", "git status")]);
        assert_eq!(row(&m), (None, Some("git status".into()), true, true), "a call runs: not thinking");
        events(&mut m, &one, vec![Event::ToolEnd { id: "b".into(), failed: false, output: None }]);
        assert_eq!(row(&m), (None, Some("cargo test".into()), true, true));
        events(&mut m, &one, vec![Event::ToolEnd { id: "a".into(), failed: false, output: None }]);
        assert_eq!(row(&m), (Some(5), None, true, true));
        // A call with a blank label says nothing: thinking.
        events(&mut m, &one, vec![call("c", " \n ")]);
        assert_eq!(row(&m).0, Some(5));
        // A card waits while its task is still Running: neither sweeps.
        events(&mut m, &one, vec![card(1, false)]);
        m.update(Action::TaskSetState { id, state: State::Running }.sent_by(Origin::System));
        assert_eq!((row(&m).2, row(&m).3), (false, false));
        m.update(Action::TaskSetState { id, state: State::NeedsYou }.sent_by(Origin::System));
        assert_eq!(row(&m), (None, None, false, false), "needs you: it says what it needs");
    }

    /// A task not started shows as a conversation: its line as the user's, then Paused, nothing
    /// sent. What is written in its composer goes once Start (or ↵) starts it, after its task.
    #[test]
    fn a_task_not_started_previews_its_message_and_starts_with_what_is_written() {
        use crate::transcript::{Entry, Notice};
        let mut m = Model::default();
        add(&mut m, "fix login");
        add(&mut m, "write docs");
        let (one, id) = (first(&m), m.tasks.list[0].id);
        let entries = |m: &Model, s: &Subject| -> Vec<Entry> {
            m.chat(s).map(|chat| chat.transcript.items().map(|i| i.entry.clone()).collect()).unwrap_or_default()
        };
        let effects = m.update(Action::TaskTalk { id });
        assert!(
            !effects.iter().any(|e| matches!(e, Effect::StartAgent { .. } | Effect::AgentSend { .. })),
            "{effects:?}"
        );
        let user = |text: &str| Entry::User { text: Text::new(text), images: Vec::new() };
        assert_eq!(entries(&m, &one), [user("fix login"), Entry::Notice(Notice::Paused)]);
        assert!(m.chat(&one).is_some_and(|chat| chat.transcript.preview && !chat.transcript.live));
        assert_eq!(m.composer_button(), Some(super::Primary::Start));
        // Another task shown: the untouched preview goes; it is no transcript.
        m.update(Action::TaskTalk { id: m.tasks.list[1].id });
        assert!(m.chat(&one).is_none());
        m.update(Action::TaskTalk { id });
        m.update(Action::TalkKeys { on: true });
        typed(&mut m, "use the staging db");
        assert!(matches!(&m.update(Action::TalkStart)[..], [.., Effect::StartAgent { .. }]));
        assert_eq!(m.chat(&one).map(|chat| chat.draft.text().to_string()), Some(String::new()));
        let effects =
            m.update(Action::AgentStarted { task: one.clone(), session: None, at: 1 }.sent_by(Origin::System));
        assert_eq!(entries(&m, &one), [user("fix login"), user("use the staging db")]);
        assert!(effects.iter().any(|e| matches!(e, Effect::AgentSend { text, .. } if text == "use the staging db")));
        assert!(m.chat(&one).is_some_and(|chat| !chat.transcript.preview));
    }

    /// A start that fails with nothing written gives the keyboard back: Not running has no composer.
    #[test]
    fn a_failed_start_with_nothing_written_gives_the_keyboard_back() {
        let mut m = Model::default();
        add(&mut m, "fix login");
        let (one, id) = (first(&m), m.tasks.list[0].id);
        m.update(Action::TaskTalk { id });
        m.update(Action::TalkStart);
        assert!(m.talk.as_ref().is_some_and(|talk| talk.keys));
        m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        assert!(m.talk.as_ref().is_some_and(|talk| !talk.keys));
        assert_eq!(m.refusal(&Action::SelectTab { index: 0 }, Origin::Socket), None);
        // With words written, the composer stays, and the keyboard in it.
        m.update(Action::TalkKeys { on: true });
        typed(&mut m, "use the staging db");
        m.update(Action::TalkStart);
        m.update(Action::AgentExited { task: one }.sent_by(Origin::System));
        assert!(m.talk.as_ref().is_some_and(|talk| talk.keys));
    }

    /// An empty ↵ in a task not started starts it; its preview is kept, cleared, until it runs.
    #[test]
    fn an_empty_enter_starts_a_task_not_started() {
        let mut m = Model::default();
        add(&mut m, "fix login");
        let (one, id) = (first(&m), m.tasks.list[0].id);
        m.update(Action::TaskTalk { id });
        m.update(Action::TalkKeys { on: true });
        assert!(matches!(&m.update(Action::TalkSend)[..], [.., Effect::StartAgent { .. }]));
        assert!(m.chat(&one).is_some_and(|chat| !chat.transcript.preview && chat.transcript.items().len() == 0));
    }

    /// With no transcript of its own (in a terminal), the chip goes by the task and its process.
    #[test]
    fn the_agent_chip_of_a_conversation_in_a_terminal_goes_by_its_task() {
        use crate::activity::Pulse;
        let mut m = Model::default();
        m.update(Action::SetAgents {
            claude: Some(vec![]),
            codex: Some(vec![]),
            default: None,
            effort: None,
            shows: View::Terminal,
        });
        add(&mut m, "fix login");
        let (one, id) = (first(&m), m.tasks.list[0].id);
        let chip = |m: &Model| m.agent_chip().map(|chip| (chip.state, chip.line));
        let said = |state, line: &str| Some((state, line.to_string()));
        m.update(Action::TaskTalk { id });
        m.update(Action::TalkToggle);
        // The box its emptied place opened put aside.
        m.update(Action::ComposeEscape);
        assert_eq!(chip(&m), said(Pulse::Ended, "Ended"), "not started");
        m.update(Action::TalkToggle);
        m.update(Action::TalkStart);
        m.update(Action::AgentStarted { task: one.clone(), session: None, at: 1 }.sent_by(Origin::System));
        m.update(Action::TalkToggle);
        // The box its emptied place opened put aside.
        m.update(Action::ComposeEscape);
        m.update(Action::TaskSetState { id, state: State::Triaged }.sent_by(Origin::System));
        assert_eq!(chip(&m), said(Pulse::Idle, "Idle"));
        m.update(Action::TaskSetState { id, state: State::Running }.sent_by(Origin::System));
        assert_eq!(chip(&m), said(Pulse::Running, "Working"));
        m.update(Action::TaskSetState { id, state: State::NeedsYou }.sent_by(Origin::System));
        assert_eq!(chip(&m), said(Pulse::NeedsYou, "Needs you"));
    }

    /// The user's click on the selected space (or the chip) opens its closed conversation, as
    /// ⌘⇧R does. A client's click only selects, and so does a click on another space.
    #[test]
    fn a_click_on_the_selected_space_opens_its_closed_conversation() {
        let mut m = two_live();
        let open = |m: &Model| m.talk.as_ref().map(|talk| (talk.task.clone(), talk.open, talk.keys));
        let (one, two) = (first(&m), second(&m));
        m.update(Action::TalkToggle);
        // The box its emptied place opened put aside.
        m.update(Action::ComposeEscape);
        let at = m.agent_chip().and_then(|chip| chip.space).unwrap();
        assert_eq!(m.shown_spaces()[at].of, crate::model::spaces::Owner::of(&one));
        for origin in [Origin::Socket, Origin::System] {
            assert_eq!(m.update(Action::SpaceClick { index: at }.sent_by(origin)), []);
            assert_eq!(open(&m), Some((one.clone(), false, false)), "{origin:?}'s click opens nothing");
        }
        // The user's: open, the keyboard in it, exactly as the key.
        let mut key = two_live();
        key.update(Action::TalkToggle);
        key.update(Action::TalkToggle);
        m.update(Action::SpaceClick { index: at });
        assert_eq!(open(&m), Some((one.clone(), true, true)));
        assert_eq!(format!("{m:?}"), format!("{key:?}"));
        // Open already: a click changes nothing. It closes nothing.
        m.update(Action::SpaceClick { index: at });
        assert_eq!(format!("{m:?}"), format!("{key:?}"));
        // Another space: selected, its conversation in its pane as left there, the keyboard not in it.
        let other = m.shown_spaces().iter().position(|space| space.of == crate::model::spaces::Owner::of(&two));
        m.update(Action::TalkToggle);
        m.update(Action::SpaceClick { index: other.unwrap() });
        assert_eq!(open(&m), Some((two.clone(), true, false)));
        // Under the user's keys in the chat a client's click on another space waits, as its select.
        m.update(Action::TalkKeys { on: true });
        assert_eq!(open(&m), Some((two, true, true)));
        let theirs = Action::SpaceClick { index: at };
        assert_eq!(m.refusal(&theirs, Origin::Socket), Some(crate::model::spaces::CHAT_TYPING));
        let before = format!("{m:?}");
        m.update(theirs.sent_by(Origin::Socket));
        assert_eq!(format!("{m:?}"), before);
    }

    #[test]
    fn both_runners_default_to_native_and_respect_terminal() {
        let read = |m: &mut Model, text: &str| {
            m.update(Action::SettingsRead { text: text.into(), written: false }.sent_by(Origin::System));
        };
        let mut m = Model::default();
        add(&mut m, "fix login");
        let one = first(&m);
        assert_eq!(m.talk_view(&one), View::Native, "no settings read yet");
        read(&mut m, "{}");
        assert_eq!(m.talk_view(&one), View::Native, "no key: Claude Code natively");
        read(&mut m, r#"{"default_agent": "codex"}"#);
        assert_eq!(m.talk_view(&one), View::Native, "no key: Codex natively");
        assert!(!m.can_deny_note(&one));
        read(&mut m, r#"{"default_agent": "codex", "conversation_view": "terminal"}"#);
        assert_eq!(m.talk_view(&one), View::Terminal, "named: respected");
        read(&mut m, "{}");
        assert_eq!(m.talk_view(&one), View::Native, "the key removed: native again");
    }

    #[test]
    fn a_claude_conversation_is_native_unless_the_setting_or_the_user_says_terminal() {
        let mut m = two_live();
        let one = first(&m);
        assert_eq!(m.talk_view(&one), View::Native);
        assert!(m.chat(&one).is_some_and(|chat| chat.transcript.live));
        m.update(Action::SetAgents {
            claude: Some(vec![]),
            codex: Some(vec![]),
            default: Some("codex".into()),
            effort: None,
            shows: View::Native,
        });
        add(&mut m, "codex one");
        let codex = Subject::Task(m.tasks.list.last().map(|task| task.id).unwrap_or_default());
        assert_eq!(m.talk_view(&codex), View::Native);
        m.update(Action::SetAgents {
            claude: Some(vec![]),
            codex: Some(vec![]),
            default: None,
            effort: None,
            shows: View::Terminal,
        });
        assert_eq!(m.talk_view(&second(&m)), View::Terminal);
    }

    /// Stop is at the composer while a turn runs. The agent stopped: nothing can be started on
    /// its session until its process is gone (no Resume, no "cannot"), then Resume is the
    /// composer's button, and its end is the user's, not an error.
    #[test]
    fn a_stopped_agent_is_resumed_only_once_gone_and_its_end_is_no_error() {
        use super::Primary;
        let mut m = two_live();
        let one = first(&m);
        assert_eq!(m.composer_button(), None, "no turn: no Stop anywhere");
        typed(&mut m, "go on");
        m.update(Action::TalkSend);
        assert!(m.turn_stops(&one) && m.composer_button().is_none());
        // The agent asked to stop: until its process exits, nothing to start and nothing to say.
        assert_eq!(m.update(Action::TaskStop { id: one.clone() }), [Effect::StopAgent { task: one.clone() }]);
        assert!(m.is_ending(&one));
        assert_eq!((m.composer_button(), m.talk_resumes(), m.talk_note()), (None, None, None));
        // While it stops: no switch of view (it would start it again there), nothing typed or sent.
        assert!(!m.talk_switchable());
        assert_eq!(m.update(Action::TalkView { shows: View::Terminal }), []);
        assert_eq!(m.update(Action::TalkSend), [], "an empty composer sends nothing");
        let exited = m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        assert!(!exited.iter().any(|e| matches!(e, Effect::StartAgent { .. })), "the stop stands: {exited:?}");
        assert!(!m.is_ending(&one));
        let link = m.tasks.get(one.task().unwrap_or_default()).and_then(|task| task.session.clone());
        let resumes = link.is_some();
        let primary = if resumes { Primary::Resume } else { Primary::Start };
        assert_eq!((m.composer_button(), m.talk_note()), (Some(primary), None));
        let end = m.chat(&one).and_then(|chat| chat.transcript.items().last()).map(|item| item.entry.clone());
        let by_user = matches!(
            end,
            Some(crate::transcript::Entry::Notice(crate::transcript::Notice::Ended { by_user: true, .. }))
        );
        assert!(by_user, "{end:?}");
    }

    /// The user's report: Stop, then at once a message and ↵. Nothing is refused or said
    /// against it; nothing reaches the process stopping; once it is gone the session is gone on
    /// with, once, and the message is sent to that agent, once.
    #[test]
    fn a_message_right_after_stop_resumes_once_with_no_refusal() {
        let mut m = Model::default();
        add(&mut m, "plan the week");
        let one = first(&m);
        started(&mut m, Action::TaskTalk { id: 1 });
        let id = "8f14e45f-ceea-467f-a8d3-0242ac130003";
        m.update(Action::AgentStarted { task: one.clone(), session: Some(id.into()), at: 1 }.sent_by(Origin::System));
        events(&mut m, &one, vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        m.update(Action::TaskStop { id: one.clone() });
        typed(&mut m, "go on");
        assert_eq!(m.update(Action::TalkSend), [], "never to the process that stops");
        assert_eq!((m.talk_note(), m.talk_resumes()), (None, None), "no 'cannot', and no second start yet");
        let exited = m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        let starts = |effects: &[Effect]| {
            effects.iter().filter(|e| matches!(e, Effect::StartAgent { .. } | Effect::ReadSession { .. })).count()
        };
        assert_eq!(starts(&exited), 1, "gone on with once: {exited:?}");
        assert_eq!(m.talk_note(), None);
        // Not listed: where it started is read first; then it starts, and gets the message once.
        let read = Action::SessionRead { runner: "claude".into(), id: id.into(), found: None, past: Vec::new() };
        let read = m.update(read.sent_by(Origin::System));
        let resumed = matches!(&exited[..], [Effect::StartAgent { start: crate::agents::Start::Resume { .. }, .. }])
            || matches!(&read[..], [Effect::StartAgent { start: crate::agents::Start::Resume { .. }, .. }]);
        assert!(resumed, "{exited:?} {read:?}");
        let again = m.update(Action::AgentStarted { task: one.clone(), session: None, at: 2 }.sent_by(Origin::System));
        assert_eq!(again, [Effect::AgentSend { task: one.clone(), text: "go on".into() }]);
        assert_eq!(m.update(Action::TalkSend), [], "sent once");
    }

    /// Files dropped on the conversation: their paths go into the message, quoted; a client's drop,
    /// or a name with a line break, puts nothing there.
    #[test]
    fn a_dropped_file_goes_into_the_message_as_its_path() {
        let mut m = two_live();
        let one = first(&m);
        let drop =
            |paths: &[&str]| Action::TalkDrop { paths: paths.iter().map(|p| p.to_string()).collect(), unreadable: 0 };
        m.update(drop(&["/tmp/a.png"]).sent_by(Origin::Socket));
        assert_eq!(m.chat(&one).map(|chat| chat.draft.text()), Some(""));
        typed(&mut m, "look at ");
        m.update(drop(&["/tmp/a.png", "/tmp/it's"]));
        assert_eq!(m.chat(&one).map(|chat| chat.draft.text()), Some("look at '/tmp/a.png' '/tmp/it'\\''s' "));
        m.update(drop(&["/tmp/a\nb"]));
        assert_eq!(m.chat(&one).map(|chat| chat.draft.text()), Some("look at '/tmp/a.png' '/tmp/it'\\''s' "));
        assert_eq!(m.clip.as_ref().map(|clip| clip.text.as_str()), Some(crate::clip::DROP_REFUSED));
        // No room for the whole quoted path: nothing goes in, never part of it.
        let before = m.chat(&one).map(|chat| chat.draft.text().to_string());
        let long = format!("/tmp/{}", "x".repeat(super::MAX_DRAFT));
        m.update(Action::TalkDrop { paths: vec![long], unreadable: 0 });
        assert_eq!(m.chat(&one).map(|chat| chat.draft.text().to_string()), before);
        assert_eq!(m.clip.as_ref().map(|clip| clip.text.as_str()), Some(crate::clip::DROP_NO_ROOM));
    }

    #[test]
    fn the_composer_sends_once_per_turn_and_only_the_users() {
        let mut m = two_live();
        let one = first(&m);
        assert!(m.talk_typing() && m.field().is_some_and(|(of, _)| of == "talk"));
        // A client writes nothing the user would send.
        let edit = Action::FieldEdit { edit: crate::edit::Edit::Replace { range: None, text: "rm -rf ~".into() } };
        assert_eq!(m.refusal(&edit, Origin::Socket), Some(super::USERS_ALONE));
        m.update(edit.sent_by(Origin::Socket));
        assert_eq!(m.chat(&one).map(|chat| chat.draft.text()), Some(""));
        // A line break typed or pasted is kept: the composer holds lines.
        typed(&mut m, "two\nlines");
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Paste("\r\nand\tmore".into()) });
        assert_eq!(m.chat(&one).map(|chat| chat.draft.text()), Some("two\nlines\nand    more"));
        m.update(Action::FieldEdit { edit: crate::edit::Edit::SelectAll });
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Cut });
        typed(&mut m, "hello");
        let sent = m.update(Action::TalkSend.sent_by(Origin::Socket));
        assert!(sent.is_empty() && m.refusal(&Action::TalkSend, Origin::Socket).is_some());
        assert_eq!(m.update(Action::TalkSend), [Effect::AgentSend { task: one.clone(), text: "hello".into() }]);
        assert_eq!(m.tasks.get(one.task().unwrap_or_default()).map(|t| t.state), Some(State::Running));
        typed(&mut m, "more");
        assert_eq!(m.update(Action::TalkSend), [], "a turn runs: ↵ queues it");
        assert_eq!(texts(&m, &one), ["more"]);
        let ended = events(&mut m, &one, vec![Event::TurnStarted, Event::TurnFinished { outcome: Outcome::Completed }]);
        assert_eq!(ended, [Effect::AgentSend { task: one.clone(), text: "more".into() }], "sent once the turn ends");
        assert_eq!(m.tasks.get(one.task().unwrap_or_default()).map(|t| t.state), Some(State::Running));
    }

    /// While a turn runs ↵ queues; each queued message is a turn of its own, in order, once the
    /// conversation is idle; a card (a question) comes first; the user's Stop holds the queue
    /// until their ↵; ⌘↵ sends now, stopping the turn where the runner takes nothing mid-turn, and
    /// on an empty composer sends the whole queue as one message;
    /// the queue is kept with the task; only the user queues, edits, removes or sends now.
    #[test]
    fn messages_queue_while_a_turn_runs_and_go_in_order() {
        let mut m = two_live();
        let one = first(&m);
        let id = one.task().unwrap_or_default();
        let turn = |m: &mut Model, events| super::tests::events(m, &one, events);
        let done = || vec![Event::TurnFinished { outcome: Outcome::Completed }];
        let queue = |m: &Model| texts(m, &one);
        typed(&mut m, "first");
        m.update(Action::TalkSend);
        for text in ["second", "third"] {
            typed(&mut m, text);
            assert_eq!(m.update(Action::TalkSend), []);
        }
        assert_eq!(queue(&m), ["second", "third"]);
        // A task serialised (the state, the inbox, a socket reply) has their count, never their
        // words; only its file has them, and reads them back.
        let state = serde_json::to_string(&m.tasks).unwrap_or_default();
        let task = m.tasks.get(id).cloned().unwrap_or_else(|| panic!("task {id}"));
        let json = serde_json::json!(task).to_string();
        assert!(state.contains("\"queued\":2") && !state.contains("second") && !json.contains("second"), "{json}");
        let file = task.file_json();
        let words: Vec<&str> =
            file["queued"].as_array().into_iter().flatten().filter_map(|q| q["text"].as_str()).collect();
        assert_eq!(words, ["second", "third"]);
        let back: crate::tasks::Task = serde_json::from_value(file).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(back.queued, task.queued);
        let counted: crate::tasks::Task = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}"));
        assert!(counted.queued.is_empty(), "a count brings no words back");
        // A client queues, edits, removes and sends nothing.
        for theirs in
            [Action::TalkSendNow, Action::QueueRemove { id: 1 }, Action::QueueEdit { id: 1 }, Action::QueueSendAll]
        {
            assert_eq!(m.refusal(&theirs, Origin::Socket), Some(super::USERS_ALONE));
        }
        // A card first: what is queued waits behind the question.
        assert_eq!(turn(&mut m, vec![card(4, false)]), []);
        assert_eq!(queue(&m).len(), 2);
        m.update(Action::TalkAnswer { card: m.card_id(&one, 4), allow: false });
        // The turn ends: the next goes, alone; then the next.
        assert_eq!(turn(&mut m, done()), [Effect::AgentSend { task: one.clone(), text: "second".into() }]);
        assert_eq!(turn(&mut m, done()), [Effect::AgentSend { task: one.clone(), text: "third".into() }]);
        assert!(queue(&m).is_empty());
        // The user's Stop holds the queue; their ↵ on an empty composer sends the next.
        typed(&mut m, "fourth");
        m.update(Action::TalkSend);
        m.update(Action::TalkInterrupt);
        assert_eq!(turn(&mut m, done()), [], "held after the user's stop");
        assert_eq!(m.update(Action::TalkSend), [Effect::AgentSend { task: one.clone(), text: "fourth".into() }]);
        // Edit puts it back in the composer; remove drops it.
        for text in ["fifth", "sixth"] {
            typed(&mut m, text);
            m.update(Action::TalkSend);
        }
        let ids: Vec<u64> = m.queue_of(&one).iter().map(|queued| queued.id).collect();
        m.update(Action::QueueEdit { id: ids[1] });
        m.update(Action::QueueRemove { id: ids[0] });
        assert_eq!((queue(&m), m.chat(&one).map(|chat| chat.draft.text().to_string())), (vec![], Some("sixth".into())));
        // ⌘↵ while a turn runs: Claude Code takes it into the turn, no stop.
        assert!(!m.send_now_stops(&one));
        assert_eq!(m.update(Action::TalkSendNow), [Effect::AgentSend { task: one.clone(), text: "sixth".into() }]);
        assert!(queue(&m).is_empty());
        // Send now with several queued: one message, all of them; ⌘↵ on an empty composer too.
        for text in ["seventh", "eighth"] {
            typed(&mut m, text);
            m.update(Action::TalkSend);
        }
        let all = Effect::AgentSend { task: one.clone(), text: "seventh\n\neighth".into() };
        assert_eq!(m.update(Action::TalkSendNow), [all]);
        assert!(queue(&m).is_empty());
        assert_eq!(m.update(Action::QueueSendAll), [], "nothing queued: nothing sent");
        // ⌘↵ with words written and some queued: all of them, the words last, as one message.
        for text in ["ninth", "tenth"] {
            typed(&mut m, text);
            m.update(Action::TalkSend);
        }
        typed(&mut m, "eleventh");
        let all = Effect::AgentSend { task: one.clone(), text: "ninth\n\ntenth\n\neleventh".into() };
        assert_eq!(m.update(Action::TalkSendNow), [all]);
        assert_eq!((queue(&m), m.chat(&one).map(|chat| chat.draft.text().to_string())), (vec![], Some("".into())));
    }

    /// ↑ on an empty composer edits the last queued message; with words written or another key,
    /// ↑ is the field's.
    #[test]
    fn up_on_an_empty_composer_edits_the_last_queued() {
        let mut m = two_live();
        let one = first(&m);
        let up = crate::keys::Mods::default();
        typed(&mut m, "first");
        m.update(Action::TalkSend);
        assert_eq!(m.queue_key("up", up), None, "nothing queued");
        for text in ["second", "third"] {
            typed(&mut m, text);
            m.update(Action::TalkSend);
        }
        let ids: Vec<u64> = m.queue_of(&one).iter().map(|queued| queued.id).collect();
        assert_eq!(m.queue_key("up", up), Some(Action::QueueEdit { id: ids[1] }));
        assert_eq!(m.queue_key("up", crate::keys::Mods { shift: true, ..up }), None);
        assert_eq!(m.queue_key("down", up), None);
        m.update(Action::QueueEdit { id: ids[1] });
        assert_eq!(m.chat(&one).map(|chat| chat.draft.text().to_string()), Some("third".into()));
        assert_eq!(m.queue_key("up", up), None, "words written: ↑ is the field's");
        m.update(Action::FieldEdit { edit: crate::edit::Edit::SelectAll });
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Cut });
        assert_eq!(m.queue_key("up", up), Some(Action::QueueEdit { id: ids[0] }));
    }

    /// Found in review: a card waiting keeps "send now" behind the question (no stop); a full queue
    /// leaves the message in the box and says so; a queue read back waits for the user's ↵.
    #[test]
    fn the_queue_waits_for_a_question_has_a_limit_and_is_held_after_a_restart() {
        let mut m = two_live();
        let one = first(&m);
        let id = one.task().unwrap_or_default();
        typed(&mut m, "go");
        m.update(Action::TalkSend);
        typed(&mut m, "now");
        events(&mut m, &one, vec![card(4, false)]);
        assert_eq!(m.update(Action::TalkSendNow), [], "no stop while a question waits");
        assert_eq!(texts(&m, &one), ["now"]);
        m.update(Action::TalkAnswer { card: m.card_id(&one, 4), allow: false });
        typed(&mut m, &"x".repeat(super::MAX_QUEUE));
        let full = m.update(Action::TalkSend);
        assert_eq!(full, [Effect::Notice { text: super::QUEUE_FULL.into() }]);
        assert_eq!(m.chat(&one).map(|chat| chat.draft.text().chars().count()), Some(super::MAX_QUEUE));
        // Read back after a restart: held until the user's empty ↵.
        let queued = m.tasks.get(id).map(|task| task.queued.clone()).unwrap_or_default();
        let mut fresh = Model::default();
        add(&mut fresh, "fix login");
        let again = fresh.tasks.list[0].id;
        fresh.tasks.set_queued(again, queued);
        started(&mut fresh, Action::TaskTalk { id: again });
        let subject = Subject::Task(again);
        let up =
            fresh.update(Action::AgentStarted { task: subject.clone(), session: None, at: 1 }.sent_by(Origin::System));
        assert!(fresh.chat(&subject).is_some_and(|chat| chat.held), "{up:?}");
        assert_eq!(texts(&fresh, &subject), ["now"]);
    }

    /// Bug: "enter does nothing and no resume": a queue read back at a restart, its agent not
    /// running. An empty ↵ goes on with the session, and the queue goes once it is up. While another
    /// program has the session, the queue says so and ↵ starts nothing.
    #[test]
    fn an_empty_enter_resumes_an_ended_agent_and_sends_its_queue() {
        let mut m = Model::default();
        add(&mut m, "fix login");
        let one = first(&m);
        let id = one.task().unwrap_or_default();
        started(&mut m, Action::TaskTalk { id });
        let session = "8f14e45f-ceea-467f-a8d3-0242ac130003";
        let up = Action::AgentStarted { task: one.clone(), session: Some(session.into()), at: 1 };
        m.update(up.sent_by(Origin::System));
        events(&mut m, &one, vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        let queued = m.queued("yes".into(), Vec::new());
        m.tasks.set_queued(id, vec![queued]);
        let when = |m: &Model| m.chat(&one).and_then(|chat| crate::chat_page::queue(m, chat)).and_then(|q| q.when);
        if let Some(chat) = m.chat_mut(&one) {
            (chat.held, chat.transcript.watched) = (true, true);
        }
        assert_eq!(when(&m), Some("waiting for you: take over here first".into()));
        assert_eq!(m.update(Action::TalkSend), []);
        assert_eq!(texts(&m, &one), ["yes"]);
        if let Some(chat) = m.chat_mut(&one) {
            chat.transcript.watched = false;
        }
        assert_eq!(when(&m), Some("waiting for you: ↵ on an empty box sends the next".into()));
        // An image pasted: the box is not empty, and the queue stays.
        let image = crate::tasks::Pasted::new("0123456789abcdef", "png").unwrap();
        m.chat_mut(&one).unwrap().images.push(image);
        assert_eq!((m.update(Action::TalkSend), texts(&m, &one)), (vec![], vec!["yes".to_string()]));
        m.chat_mut(&one).unwrap().images.clear();
        // Not listed: where it started is read first.
        let mut up = m.update(Action::TalkSend);
        let read = Action::SessionRead { runner: "claude".into(), id: session.into(), found: None, past: Vec::new() };
        up.extend(m.update(read.sent_by(Origin::System)));
        assert!(up.iter().any(|e| matches!(e, Effect::StartAgent { .. })), "{up:?}");
        let sent = m.update(Action::AgentStarted { task: one.clone(), session: None, at: 1 }.sent_by(Origin::System));
        assert!(sent.contains(&Effect::AgentSend { task: one.clone(), text: "yes".into() }), "{sent:?}");
        assert!(texts(&m, &one).is_empty());
    }

    /// A row names its message by id: the turn ending between the row's draw and the click sends
    /// the first; the click on the row drawn first then acts on nothing, never on the next one.
    /// A message whose write failed (its agent had ended) is back first in the queue, held.
    #[test]
    fn a_row_acts_on_its_own_message_and_an_undelivered_one_comes_back_first() {
        let mut m = two_live();
        let one = first(&m);
        typed(&mut m, "go");
        m.update(Action::TalkSend);
        for text in ["alpha", "beta"] {
            typed(&mut m, text);
            m.update(Action::TalkSend);
        }
        let drawn: Vec<u64> = m.queue_of(&one).iter().map(|queued| queued.id).collect();
        // The turn ends: alpha goes. The user's click was on alpha's row, drawn before.
        let sent = events(&mut m, &one, vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        assert_eq!(sent, [Effect::AgentSend { task: one.clone(), text: "alpha".into() }]);
        m.update(Action::QueueRemove { id: drawn[0] });
        assert_eq!(texts(&m, &one), ["beta"], "beta stays: the click was alpha's");
        // alpha was never written: first again, held for the user.
        let back = Action::AgentSendFailed { task: one.clone(), text: "alpha".into(), images: Vec::new() };
        assert_eq!(m.refusal(&back, Origin::Socket), Some(super::RUNNERS_ALONE));
        m.update(back.clone());
        assert_eq!(texts(&m, &one), ["beta"], "the user's report is nothing: only the runner's");
        m.update(back.sent_by(Origin::System));
        assert_eq!(texts(&m, &one), ["alpha", "beta"]);
        assert!(m.chat(&one).is_some_and(|chat| chat.held));
        let ids: Vec<u64> = m.queue_of(&one).iter().map(|queued| queued.id).collect();
        assert!(!drawn.contains(&ids[0]), "a new id: an old row's click is not this message's");
    }

    /// The composer's 💬: comment mode for the shown conversation; the block clicked is asked as a
    /// picture with a note (the app, its pid, the tree's text under it, fenced) and joins the draft
    /// as a comment's image, sent with the message. Only the shell keeps the picture.
    #[test]
    fn the_composers_comment_joins_its_draft_as_a_picture_with_its_note() {
        use crate::ax::{Frame, Node};
        use crate::model::comment::ScreenWindow;
        use crate::tasks::Pasted;
        let mut m = two_live();
        let one = first(&m);
        // The user's 💬, a point over a made-up chat window, its tree, a click.
        let take = |m: &mut Model| {
            let start =
                Action::CommentStart { draft: "d1".into(), word: "k3f9a2c41b7d".into(), images: true, chat: true };
            assert_eq!(m.update(start), [Effect::CommentOverlay { on: true }]);
            let source = crate::capture::Source::App { name: "Chat".into(), bundle: None, title: "#general".into() };
            let frame = Frame::new(100., 100., 800., 600.);
            let window = ScreenWindow {
                id: 7,
                pid: 501,
                frame,
                source,
                ignored: false,
                family: crate::ax_mode::Family::AppKit,
                live: false,
                own: false,
            };
            m.update(Action::CommentPoint { at: [150., 120.], window: Some(window) });
            let text = Node {
                role: "AXStaticText".into(),
                value: Some("made-up words".into()),
                frame: Some(Frame::new(110., 110., 200., 14.)),
                ..Node::default()
            };
            let group = Node {
                role: "AXGroup".into(),
                frame: Some(Frame::new(110., 110., 400., 40.)),
                children: vec![text],
                ..Node::default()
            };
            let root = Node { role: "AXWindow".into(), frame: Some(frame), children: vec![group], ..Node::default() };
            m.update(Action::CommentTree { window: 7, read: 1, root, truncated: false }.sent_by(Origin::System));
            m.update(Action::CommentTake)
        };
        // Pictures not kept (`capture.keep_images`): no comment starts, and the user is told why.
        let off = Action::CommentStart { draft: "d1".into(), word: "k3f9a2c41b7d".into(), images: false, chat: true };
        assert_eq!(m.update(off), [Effect::Notice { text: crate::model::comment::NO_PICTURES.into() }]);
        assert!(m.comment.is_none());
        let taken = take(&mut m);
        let Some(Effect::CommentPicture { chat, window: 7, rect, note, .. }) = taken.get(1) else {
            panic!("{taken:?}")
        };
        assert_eq!((chat, rect.map(|v| (v * 100.).round())), (&one, [1., 2., 50., 7.]));
        for said in [
            "from the app: Chat",
            "window: #general",
            "pid: 501",
            "AXStaticText \"made-up words\"",
            "<<<end k3f9a2c41b7d>>>",
        ] {
            assert!(note.contains(said), "{said} in {note}");
        }
        assert!(m.comment.is_none(), "the mode ended");
        // ↵ while its picture is kept: nothing goes, the words stay; it would join the next message.
        typed(&mut m, "look");
        assert_eq!(m.update(Action::TalkSend), [Effect::Notice { text: super::COMMENT_PENDING.into() }]);
        // None could be kept: the draft sends, as it is.
        m.update(Action::CommentPictured { chat: one.clone(), image: None }.sent_by(Origin::System));
        assert!(m.chat(&one).is_some_and(|chat| chat.commenting == 0 && chat.images.is_empty()));
        take(&mut m);
        let image = Pasted::comment("00000000000000c1", "png").unwrap_or_else(|| unreachable!());
        let pictured = Action::CommentPictured { chat: one.clone(), image: Some(image.clone()) };
        assert_eq!(m.refusal(&pictured, Origin::Socket), Some(crate::model::comment::SHELLS_ALONE));
        m.update(pictured.clone());
        assert!(m.chat(&one).is_some_and(|chat| chat.images.is_empty()), "the user's is nothing: only the shell's");
        m.update(pictured.sent_by(Origin::System));
        let sent = m.update(Action::TalkSend);
        assert_eq!(sent, [Effect::AgentSendWith { task: one, text: "look".into(), images: vec![image] }]);
    }

    /// A pasted image joins the message being written: the composer's goes with its message and
    /// shows under it; a client pastes nothing; one nothing holds any more has its file dropped,
    /// once; the state counts a task's, never names them.
    #[test]
    fn a_pasted_image_goes_with_its_message_and_shows_under_it() {
        use crate::tasks::Pasted;
        let mut m = two_live();
        let one = first(&m);
        let image = |n: u8| Pasted::new(&format!("{n:016x}"), "png").unwrap_or_else(|| panic!("{n}"));
        let paste = |n: u8| Action::ImagePaste { id: image(n).id().into(), kind: "png".into() };
        assert_eq!(m.refusal(&paste(1), Origin::Socket), Some(super::USERS_ALONE));
        // Not a name the shell makes: nothing.
        assert_eq!(m.update(Action::ImagePaste { id: "../../etc".into(), kind: "png".into() }), []);
        m.update(paste(1));
        typed(&mut m, "look");
        let sent = m.update(Action::TalkSend);
        let with = Effect::AgentSendWith { task: one.clone(), text: "look".into(), images: vec![image(1)] };
        // Sent, the message shows it under its words: its file stays while the transcript does.
        assert_eq!(sent, [with]);
        let shown = m.chat(&one).and_then(|chat| chat.transcript.items().last().map(|item| item.entry.clone()));
        assert!(matches!(&shown, Some(Entry::User { images, .. }) if *images == [image(1)]), "{shown:?}");
        assert!(m.holds_image(&image(1)));
        // Too many: the sixth is refused, said, its file dropped.
        for n in 2..7 {
            m.update(paste(n));
        }
        let sixth = m.update(paste(7));
        assert_eq!(
            sixth,
            [Effect::Notice { text: super::TOO_MANY_IMAGES.into() }, Effect::ImagesDrop { images: vec![image(7)] }]
        );
        // × on a chip: gone, and its file.
        assert_eq!(
            m.update(Action::ImageRemove { id: image(2).id().into() }),
            [Effect::ImagesDrop { images: vec![image(2)] }]
        );
    }

    /// A message's images stay while its transcript shows them: a queued one's go with it, and
    /// its task gone, they are dropped, once.
    #[test]
    fn a_messages_images_are_kept_while_its_transcript_shows_them() {
        use crate::tasks::{Pasted, Queued};
        let mut m = two_live();
        let one = first(&m);
        let image = |n: u8| Pasted::new(&format!("{n:016x}"), "png").unwrap_or_else(|| panic!("{n}"));
        if let Some(queue) = m.queue_mut(&one) {
            *queue = vec![Queued {
                id: 1,
                text: "a".into(),
                images: vec![image(1), image(2)],
                device: false,
                draft: None,
                calls: Vec::new(),
            }];
        }
        m.update(Action::Tick { now: 10 }.sent_by(Origin::System));
        assert!(m.holds_image(&image(1)));
        let sent = m.update(Action::QueueSendAll);
        assert!(!sent.iter().any(|effect| matches!(effect, Effect::ImagesDrop { .. })), "{sent:?}");
        let user = |m: &Model| {
            let chat = m.chat(&first(m))?;
            chat.transcript.items().rev().find_map(|item| match &item.entry {
                Entry::User { images, .. } => Some(images.clone()),
                _ => None,
            })
        };
        assert_eq!(user(&m), Some(vec![image(1), image(2)]));
        let id = one.task().unwrap_or_default();
        m.tasks.list.retain(|task| task.id != id);
        let gone = m.update(Action::Tick { now: 20 }.sent_by(Origin::System));
        let dropped: Vec<&Effect> = gone.iter().filter(|e| matches!(e, Effect::ImagesDrop { .. })).collect();
        assert_eq!(dropped, [&Effect::ImagesDrop { images: vec![image(1), image(2)] }]);
        assert!(!m.holds_image(&image(1)));
    }

    /// A watched file's message with images shows them, and holds their files.
    #[test]
    fn a_watched_message_shows_its_images() {
        use crate::tasks::Pasted;
        let mut m = Model::default();
        let task = crate::talk::Subject::Task(1);
        let assign = crate::tasks::Assign::default();
        let state = crate::tasks::State::NeedsYou;
        m.update(Action::TaskAdd { title: "made-up".into(), priority: 2, state, tab: None, assign });
        let image = Pasted::new("00000000000000ab", "jpeg").unwrap_or_else(|| panic!("a name"));
        let said = Event::UserText { text: Text::new("this one"), images: vec![image.clone()] };
        m.chat_past(&task, &[Event::WatchFromStart, said, Event::CaughtUp]);
        m.update(Action::Tick { now: 10 }.sent_by(Origin::System));
        let chat = m.chat(&task).unwrap_or_else(|| panic!("its chat"));
        assert_eq!(chat.transcript.images().collect::<Vec<_>>(), [&image]);
        assert!(m.holds_image(&image));
    }

    /// Send now takes queued messages from the front while their images fit one message: the
    /// rest stay queued, in order.
    #[test]
    fn send_all_stops_where_images_would_not_fit_one_message() {
        use crate::tasks::{Pasted, Queued};
        let mut m = two_live();
        let one = first(&m);
        let image = |n: u8| Pasted::new(&format!("{n:016x}"), "png").unwrap_or_else(|| panic!("{n}"));
        let queued = |id: u64, text: &str, images: Vec<Pasted>| Queued {
            id,
            text: text.into(),
            images,
            device: false,
            draft: None,
            calls: Vec::new(),
        };
        let three = |from: u8| (from..from + 3).map(image).collect::<Vec<_>>();
        if let Some(queue) = m.queue_mut(&one) {
            *queue = vec![queued(1, "a", three(1)), queued(2, "b", vec![]), queued(3, "c", three(4))];
        }
        let sent = m.update(Action::QueueSendAll);
        let with = Effect::AgentSendWith { task: one.clone(), text: "a\n\nb".into(), images: three(1) };
        assert_eq!(sent.first(), Some(&with), "{sent:?}");
        assert_eq!(texts(&m, &one), ["c"]);
    }

    /// ⌘↵ on an empty box sends the queue while it would go now; with a card waiting or the agent
    /// gone it neither sends nor merges the rows, and ⌘↵ is left to Done.
    #[test]
    fn send_all_waits_for_a_card_and_a_live_agent() {
        use crate::tasks::Queued;
        let mut m = two_live();
        let one = first(&m);
        if let Some(queue) = m.queue_mut(&one) {
            *queue = ["a", "b"]
                .iter()
                .zip(1..)
                .map(|(text, id)| Queued {
                    id,
                    text: (*text).into(),
                    images: vec![],
                    device: false,
                    draft: None,
                    calls: Vec::new(),
                })
                .collect();
        }
        assert!(m.talk_sends(), "an empty box with a queue: ⌘↵ sends it");
        events(&mut m, &one, vec![card(9, false)]);
        assert!(!m.talk_sends());
        assert!(m.update(Action::QueueSendAll).is_empty());
        assert_eq!(texts(&m, &one), ["a", "b"], "not merged while a card waits");
        let mut gone = two_live();
        if let Some(queue) = gone.queue_mut(&one) {
            *queue =
                vec![Queued { id: 1, text: "a".into(), images: vec![], device: false, draft: None, calls: Vec::new() }];
        }
        gone.chat_exited(&one);
        assert!(!gone.talk_sends());
        assert!(gone.update(Action::QueueSendAll).is_empty());
    }

    /// ⌘↵ with words written and a queue, idle too: all as one message (not Done); words that
    /// would not fit one message with the queue (images, length) go alone, first.
    #[test]
    fn send_now_with_words_takes_the_queue_while_all_fit() {
        use crate::tasks::{Pasted, Queued};
        let image = |n: u8| Pasted::new(&format!("{n:016x}"), "png").unwrap_or_else(|| panic!("{n}"));
        let queued = |text: &str, images: Vec<Pasted>| Queued {
            id: 1,
            text: text.into(),
            images,
            device: false,
            draft: None,
            calls: Vec::new(),
        };
        let three = |from: u8| (from..from + 3).map(image).collect::<Vec<_>>();
        let setup = |text: &str, images: Vec<Pasted>| {
            let mut m = two_live();
            let one = first(&m);
            if let Some(queue) = m.queue_mut(&one) {
                *queue = vec![queued(text, images)];
            }
            (m, one)
        };
        let (mut m, one) = setup("a", vec![]);
        typed(&mut m, "b");
        assert!(m.talk_sends(), "idle, a queue and words: ⌘↵ sends, never Done");
        assert_eq!(m.update(Action::TalkSendNow), [Effect::AgentSend { task: one.clone(), text: "a\n\nb".into() }]);
        assert!(texts(&m, &one).is_empty());
        // Six images in all: the words and theirs go alone.
        let (mut m, one) = setup("a", three(1));
        typed(&mut m, "b");
        if let Some(chat) = m.chat_mut(&one) {
            chat.images = three(4);
        }
        let with = Effect::AgentSendWith { task: one.clone(), text: "b".into(), images: three(4) };
        assert_eq!(m.update(Action::TalkSendNow).first(), Some(&with));
        assert_eq!(texts(&m, &one), ["a"]);
        // Past `MAX_QUEUE` together: the words alone.
        let (mut m, one) = setup(&"a".repeat(super::MAX_QUEUE / 2 + 1), vec![]);
        let words = "b".repeat(super::MAX_QUEUE / 2);
        typed(&mut m, &words);
        assert_eq!(m.update(Action::TalkSendNow), [Effect::AgentSend { task: one.clone(), text: words }]);
        assert_eq!(texts(&m, &one).len(), 1);
    }

    /// A stopped agent's call cut mid-run ends when the stop lands, not at 0s.
    #[test]
    fn a_call_cut_by_a_stop_ends_at_its_stop() {
        let mut m = two_live();
        let one = first(&m);
        let start = Event::ToolStart {
            id: "a".into(),
            parent: None,
            tool: "Bash".into(),
            station: crate::activity::Station::Shell,
            label: "ls".into(),
            detail: Text::default(),
            diff: None,
            gist: None,
        };
        events(&mut m, &one, vec![Event::TurnStarted, start]);
        m.now = 40_005;
        m.chat_exited(&one);
        let took = m.chat(&one).and_then(|chat| chat.transcript.items().find_map(|item| item.entry.took(0)));
        assert_eq!(took, Some((40_000, false)));
    }

    /// A runner that takes a message mid-turn gets "send now" in the turn: both do (probes).
    #[test]
    fn send_now_stops_only_where_the_runner_takes_nothing_mid_turn() {
        use crate::runner::RunnerId;
        assert!(RunnerId::Claude.spec().structured.mid_turn);
        assert!(RunnerId::Codex.spec().structured.mid_turn);
    }

    /// Only the shell's runner reports what an agent said: a user's or a client's report is nothing.
    #[test]
    fn events_come_from_the_runner_alone() {
        let mut m = two_live();
        let one = first(&m);
        for origin in [Origin::User, Origin::Socket] {
            m.update(Action::AgentEvents { task: one.clone(), events: vec![card(9, false)], at: 1 }.sent_by(origin));
            assert!(m.chat(&one).is_some_and(|chat| chat.transcript.cards.is_empty()), "{origin:?}");
        }
        // A turn that starts and ends in one report leaves the task waiting for the user.
        let turn = vec![Event::TurnStarted, Event::TurnFinished { outcome: Outcome::Completed }];
        m.tasks.set_state(one.task().unwrap_or_default(), State::Running);
        events(&mut m, &one, turn);
        assert_eq!(m.tasks.get(one.task().unwrap_or_default()).map(|t| t.state), Some(State::NeedsYou));
    }

    /// A task whose own agent runs follows its events, not its session's file: a long quiet run
    /// stays Running, a question keeps it under Needs you while the file is written (task 151).
    /// An idle one, gone on with and nothing sent, needs you at once.
    #[test]
    fn a_running_agents_session_file_moves_its_task_only_when_idle_and_quiet() {
        const MINUTE: u64 = 60_000;
        let mut m = two_live();
        let one = first(&m);
        let id = one.task().unwrap_or_default();
        let link = crate::sessions::Link { runner: "claude".into(), id: "s1".into(), state: Some(State::Running) };
        m.tasks.link(id, link);
        let seen = |m: &mut Model, now: u64, ago: u64| {
            m.update(Action::Tick { now }.sent_by(Origin::System));
            let (runner, id) = ("claude".to_string(), "s1".to_string());
            let seen = vec![crate::sessions::Seen { runner, id, last_activity: now - ago, active: ago <= 30_000 }];
            m.update(Action::SessionsSeen { seen }.sent_by(Origin::System));
        };
        let state = |m: &Model| m.tasks.get(id).map(|t| t.state);
        // A long background run: the turn goes on, the file quiet for four minutes.
        events(&mut m, &one, vec![Event::TurnStarted]);
        seen(&mut m, 10 * MINUTE, 4 * MINUTE);
        assert_eq!(state(&m), Some(State::Running), "its agent says it works");
        // It asks: the user's, also while the file is written.
        events(&mut m, &one, vec![ask(1)]);
        seen(&mut m, 11 * MINUTE, 0);
        assert_eq!(state(&m), Some(State::NeedsYou));
        // Gone on with, nothing sent: the user's, also while the file is written.
        m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        m.starting.push((one.clone(), None));
        m.update(Action::AgentStarted { task: one.clone(), session: None, at: 2 }.sent_by(Origin::System));
        seen(&mut m, 12 * MINUTE, 0);
        assert_eq!(state(&m), Some(State::NeedsYou));
        seen(&mut m, 16 * MINUTE, 4 * MINUTE);
        assert_eq!(state(&m), Some(State::NeedsYou));
    }

    /// A turn that ends with a background shell still running is not the user's yet: the agent
    /// goes on when the shell ends.
    #[test]
    fn a_turn_over_with_a_background_task_running_still_runs_until_it_ends() {
        let mut m = two_live();
        let one = first(&m);
        let state = |m: &Model| m.tasks.get(one.task().unwrap_or_default()).map(|t| t.state);
        let started = Event::Subtask { id: Some("bg".into()), description: Text::new("wait for reviewers") };
        let over = Event::TurnFinished { outcome: Outcome::Completed };
        events(&mut m, &one, vec![Event::TurnStarted, started.clone(), over.clone()]);
        assert_eq!(state(&m), Some(State::Running));
        // Its row says why, its dot breathing, its words still; the task's own words are not in it.
        let row = |m: &Model| m.task_sections(9).into_iter().flat_map(|s| s.rows).find(|r| Some(r.id) == one.task());
        let said = |m: &Model| row(m).map(|r| (r.live, r.shimmer, r.waits));
        assert_eq!(said(&m), Some((Some("waiting on a background task".into()), false, true)));
        // Still at work: the header's Done stops it.
        assert!(m.finish(&one).is_some_and(|b| b.done && b.snooze));
        let ended =
            Event::SubtaskEnded { id: Some("bg".into()), status: Status::Completed, summary: Text::new("done") };
        events(&mut m, &one, vec![ended]);
        assert_eq!(state(&m), Some(State::NeedsYou));
        assert_eq!(said(&m), Some((None, false, false)));
        // One its process never ended ends with it: a resumed agent does not wait on it.
        events(&mut m, &one, vec![Event::TurnStarted, started, over]);
        events(&mut m, &one, vec![Event::Exited { code: Some(0), signal: None, details: false }]);
        let chat = m.chat(&one);
        assert!(chat.is_some_and(|chat| !chat.transcript.waits_on_subtasks()));
    }

    /// An agent that wakes itself 5 minutes on or more sleeps: its own group, its time as the fact,
    /// not counted at work or needing the user. Judged as its turn ends: the time nearing moves nothing.
    #[test]
    fn an_agent_that_wakes_itself_later_sleeps_and_a_short_nap_stays_running() {
        use crate::tasks::{Group, Heading};
        const MIN: u64 = 60_000;
        let mut m = two_live();
        let one = first(&m);
        let id = one.task().unwrap_or_default();
        let at = |m: &mut Model, at: u64, events: Vec<Event>| {
            m.update(Action::Tick { now: at }.sent_by(Origin::System));
            m.update(Action::AgentEvents { task: one.clone(), events, at }.sent_by(Origin::System))
        };
        let sleep = |wake: u64| {
            let reason = Text::new("made-up reason");
            let wakes = Event::Wakes { slot: "wakeup".into(), at: wake, reason };
            vec![Event::TurnStarted, wakes, Event::TurnFinished { outcome: Outcome::Completed }]
        };
        let row = |m: &Model, now: u64| {
            let of = |s: crate::tasks::TaskSection| {
                s.rows.into_iter().find(|r| r.id == id).map(|r| (s.heading, r.fact, r.live))
            };
            m.task_sections(now).into_iter().find_map(of)
        };
        let asleep = |fact: &str| Some((Heading::Sleeping, Some(fact.to_string()), None));
        // What `config.ts` is told of it.
        let told = |m: &Model, now: u64| {
            let all = m.own_list(&crate::model::config_ts::Ask::Tasks, now, &Default::default()).unwrap();
            all.as_array().unwrap().iter().find(|task| task["id"] == id).unwrap().clone()
        };
        at(&mut m, MIN, sleep(13 * MIN));
        let own = told(&m, MIN);
        assert_eq!((&own["group"], &own["wakes"]), (&"sleeping".into(), &(13 * MIN).into()));
        assert_eq!(row(&m, MIN), asleep("wakes in 12m"));
        assert_eq!((m.tasks.needs_you(), m.agents().working), (1, 0), "the other task's alone");
        assert!(!format!("{:?}", m.task_sections(MIN)).contains("made-up"), "its words are the page's alone");
        assert!(m.finish(&one).is_some_and(|b| b.done && b.snooze), "Done stops it");
        // A minute left: where it was.
        m.update(Action::Tick { now: 12 * MIN }.sent_by(Origin::System));
        assert_eq!(row(&m, 12 * MIN), asleep("wakes in 1m"));
        assert_eq!(told(&m, 12 * MIN), own, "the time going on changes no row");
        // A phone says it sleeps too.
        let remote = |m: &Model| m.remote_agents().into_iter().find(|r| r.task == Some(id)).map(|r| r.state);
        assert_eq!(remote(&m), Some(crate::model::remote_agents::Presence::Sleeping));
        // It fires: at work, never needing the user in between.
        at(&mut m, 13 * MIN, vec![Event::WakeOver { slot: Some("wakeup".into()) }]);
        assert_eq!(m.tasks.get(id).and_then(|t| t.group()), Some(Group::Running));
        // A nap: under Running, saying when.
        at(&mut m, 14 * MIN, sleep(17 * MIN));
        let nap = row(&m, 14 * MIN).map(|(heading, _, live)| (heading, live));
        assert_eq!(nap, Some((Heading::Running, Some("wakes in 3m".into()))));
        let own = told(&m, 14 * MIN);
        assert_eq!((&own["group"], &own["wakes"]), (&"running".into(), &(17 * MIN).into()));
        assert_eq!(remote(&m), Some(crate::model::remote_agents::Presence::Working));
        // A background task runs too, a card waits, a turn failed: those say more.
        let bg = Event::Subtask { id: Some("bg".into()), description: Text::new("made up") };
        let mut both = sleep(40 * MIN);
        both.insert(1, bg);
        at(&mut m, 15 * MIN, both);
        assert_eq!(m.tasks.get(id).and_then(|t| t.group()), Some(Group::Running));
        let done = Event::SubtaskEnded { id: Some("bg".into()), status: Status::Completed, summary: Text::default() };
        at(&mut m, 15 * MIN, vec![done]);
        assert_eq!(m.tasks.get(id).and_then(|t| t.group()), Some(Group::Sleeping));
        at(&mut m, 16 * MIN, vec![Event::TurnStarted, ask(1)]);
        assert_eq!(m.tasks.get(id).and_then(|t| t.group()), Some(Group::NeedsYou));
        assert!(told(&m, 16 * MIN)["wakes"].is_null());
        let failed = Event::TurnFinished { outcome: Outcome::Failed { kind: "rate_limit".into() } };
        at(&mut m, 17 * MIN, vec![failed]);
        assert_eq!(m.tasks.get(id).and_then(|t| t.group()), Some(Group::NeedsYou));
    }

    /// A wake that does not come, or whose process ends first, is the user's: never asleep for good.
    /// Wake now is theirs alone, and only while it sleeps.
    #[test]
    fn a_missed_or_lost_wake_needs_the_user_and_wake_now_sends_it_on() {
        use crate::tasks::Group;
        use crate::transcript::{LATE_MS, Notice};
        const MIN: u64 = 60_000;
        let mut m = two_live();
        let one = first(&m);
        let group = |m: &Model| m.tasks.get(one.task().unwrap_or_default()).and_then(|t| t.group());
        let tick = |m: &mut Model, now: u64| m.update(Action::Tick { now }.sent_by(Origin::System));
        let sleep = |m: &mut Model, now: u64, wake: u64| {
            tick(m, now);
            let wakes = Event::Wakes { slot: "wakeup".into(), at: wake, reason: Text::default() };
            let events = vec![Event::TurnStarted, wakes, Event::TurnFinished { outcome: Outcome::Completed }];
            m.update(Action::AgentEvents { task: one.clone(), events, at: now }.sent_by(Origin::System));
        };
        let last = |m: &Model| m.chat(&one).and_then(|c| c.transcript.items().last().map(|i| i.entry.clone()));
        sleep(&mut m, MIN, 11 * MIN);
        assert_eq!(m.wake_due(), Some(11 * MIN), "asks for its tick");
        // The Mac slept past it: its own timer still has its time.
        tick(&mut m, 60 * MIN);
        assert_eq!((group(&m), m.wake_due()), (Some(Group::Sleeping), Some(60 * MIN + LATE_MS)));
        tick(&mut m, 60 * MIN + LATE_MS);
        assert_eq!(group(&m), Some(Group::NeedsYou));
        assert_eq!(last(&m), Some(Entry::Notice(Notice::NoWake { ended: false })));
        assert!(!m.due(60 * MIN + LATE_MS));
        // One of two missed: the other does not keep it asleep.
        let cron = Event::Wakes { slot: "cron".into(), at: 600 * MIN, reason: Text::default() };
        sleep(&mut m, 62 * MIN, 68 * MIN);
        events(&mut m, &one, vec![cron]);
        assert!(m.awake_due() == Some(68 * MIN));
        tick(&mut m, 68 * MIN);
        assert_eq!(m.awake_due(), Some(68 * MIN), "the Mac held awake while it may still come");
        tick(&mut m, 68 * MIN + LATE_MS);
        assert_eq!((group(&m), m.awake_due()), (Some(Group::NeedsYou), None));
        // Wake now: only the user's.
        sleep(&mut m, 70 * MIN, 90 * MIN);
        assert!(
            !m.update(Action::TalkWake.sent_by(Origin::Socket)).iter().any(|e| matches!(e, Effect::AgentSend { .. }))
        );
        let sent = m.update(Action::TalkWake);
        assert!(sent.iter().any(|e| matches!(e, Effect::AgentSend { task, .. } if *task == one)), "{sent:?}");
        assert_eq!(group(&m), Some(Group::Running));
        assert!(!m.update(Action::TalkWake).iter().any(|e| matches!(e, Effect::AgentSend { .. })), "awake already");
        // Its process ends asleep.
        sleep(&mut m, 71 * MIN, 90 * MIN);
        events(&mut m, &one, vec![Event::Exited { code: Some(1), signal: None, details: false }]);
        assert_ne!(group(&m), Some(Group::Sleeping));
        let lost = m
            .chat(&one)
            .is_some_and(|c| c.transcript.items().any(|i| i.entry == Entry::Notice(Notice::NoWake { ended: true })));
        assert!(lost);
    }

    /// The chip, and a remote device's list, of an agent waiting on a background task: working, not
    /// idle. What needs the user, or a turn that failed, still shows.
    #[test]
    fn a_wait_on_a_background_task_reads_as_working_unless_it_failed_or_needs_you() {
        use crate::activity::Pulse;
        use crate::model::remote_agents::Presence;
        let mut m = two_live();
        let one = first(&m);
        m.update(Action::TalkToggle);
        m.update(Action::ComposeEscape);
        let chip = |m: &Model| m.agent_chip().map(|chip| chip.state);
        let remote = |m: &Model| m.remote_agents().into_iter().find(|r| r.task == one.task()).map(|r| r.state);
        let started = Event::Subtask { id: Some("bg".into()), description: Text::new("made up") };
        let over = |outcome| Event::TurnFinished { outcome };
        events(&mut m, &one, vec![Event::TurnStarted, started, over(Outcome::Completed)]);
        assert_eq!((chip(&m), remote(&m)), (Some(Pulse::Running), Some(Presence::Working)));
        let id = one.task().unwrap_or_default();
        m.update(Action::TaskSetState { id, state: State::NeedsYou }.sent_by(Origin::System));
        assert_eq!(chip(&m), Some(Pulse::NeedsYou));
        m.update(Action::TaskSetState { id, state: State::Running }.sent_by(Origin::System));
        events(&mut m, &one, vec![Event::TurnStarted, over(Outcome::Failed { kind: "rate_limit".into() })]);
        assert_eq!((chip(&m), remote(&m)), (Some(Pulse::Error), Some(Presence::Waiting)));
    }

    #[test]
    fn on_a_card_enter_does_nothing_and_letters_answer() {
        use super::{CardId, Key, key};
        use crate::keys::Mods;
        let (none, shift) = (Mods::default(), Mods { shift: true, ..Mods::default() });
        let cmd = Mods { cmd: true, ..Mods::default() };
        let of = Subject::Task(1);
        let on = CardId { of, run: 1, ticket: 4 };
        let card = Some(&on);
        assert_eq!(key("enter", none, card), Key::Swallow, "no reflex Allow");
        assert_eq!(key("a", none, card), Key::Act(Action::TalkAnswer { card: on.clone(), allow: true }));
        assert_eq!(key("A", shift, card), Key::Swallow);
        assert_eq!(key("d", none, card), Key::Act(Action::TalkAnswer { card: on.clone(), allow: false }));
        assert_eq!(key("s", none, card), Key::Act(Action::TalkExpand { card: on.clone() }));
        assert_eq!(key("m", none, card), Key::Act(Action::TalkDenyNote { card: on.clone() }));
        assert_eq!(key("x", none, card), Key::Swallow);
        assert_eq!(key("escape", none, card), Key::Act(Action::TalkEscape));
        assert_eq!(key("enter", none, None), Key::Act(Action::TalkSend));
        assert_eq!(key("enter", shift, None), Key::Newline);
        assert_eq!(key("enter", Mods { alt: true, ..Mods::default() }, None), Key::Newline);
        assert_eq!((key("a", none, None), key("l", cmd, card)), (Key::Field, Key::Pass));
        let ctrl = Mods { ctrl: true, ..Mods::default() };
        let edit = Key::Act(Action::EditorOpen);
        assert_eq!((key("g", ctrl, None), key("g", ctrl, card)), (edit.clone(), edit));
    }

    #[test]
    fn a_question_card_has_its_own_keys() {
        use super::{CardId, Key, ask_key};
        use crate::ask::Act;
        use crate::keys::Mods;
        let (none, shift) = (Mods::default(), Mods { shift: true, ..Mods::default() });
        let on = CardId { of: Subject::Task(1), run: 1, ticket: 4 };
        let act = |act| Key::Act(Action::TalkAsk { card: on.clone(), act });
        let keys = |typing| {
            ["up", "k", "down", "j", "space", "3", "0", "enter", "escape", "a"].map(|k| ask_key(k, none, &on, typing))
        };
        let (down, up) = (act(Act::Move { down: true }), act(Act::Move { down: false }));
        let (submit, decline) = (act(Act::Submit), act(Act::Decline));
        assert_eq!(
            keys(false),
            [
                up.clone(),
                up.clone(),
                down.clone(),
                down.clone(),
                act(Act::Toggle),
                act(Act::Number { n: 3 }),
                Key::Swallow,
                submit.clone(),
                decline.clone(),
                Key::Swallow
            ]
        );
        // On "Other…": letters, digits and space are its words; arrows, ↵ and Esc are still the card's.
        let field = Key::Field;
        assert_eq!(
            keys(true),
            [
                up,
                field.clone(),
                down,
                field.clone(),
                field.clone(),
                field.clone(),
                field.clone(),
                submit,
                decline,
                field
            ]
        );
        assert_eq!(ask_key("enter", shift, &on, false), Key::Swallow);
        assert_eq!(ask_key("tab", none, &on, true), act(Act::Tab { forward: true }));
        assert_eq!(ask_key("tab", shift, &on, false), act(Act::Tab { forward: false }));
        assert_eq!(ask_key("q", Mods { cmd: true, ..none }, &on, false), Key::Pass);
    }

    #[test]
    fn pane_picker_only_moves_on_the_users_choice() {
        use crate::ask::Act;
        use crate::model::Kind;
        let mut m = two_live();
        let one = first(&m);
        let id = one.task().unwrap();
        let mut panes = Vec::new();
        for title in ["GitHub", "Docs"] {
            let kind = Kind::App {
                name: "Browser".into(),
                title: title.into(),
                window: 100 + panes.len() as u32,
                bundle: None,
            };
            m.update(Action::Split { axis: crate::Axis::Right, kind });
            panes.push(m.focused.unwrap());
        }
        events(&mut m, &one, vec![Event::TurnStarted]);
        assert!(m.pane_question(id, vec![panes[0], panes[0]]).is_err());
        assert!(m.pane_question(id, vec![99999]).is_err());
        let question = m.pane_question(id, panes.clone()).unwrap();
        assert!(question.question.options[0].label.text().contains("GitHub"));
        m.update(Action::TaskDecision { id, ticket: 3, question: Box::new(question) }.sent_by(Origin::Socket));
        assert_eq!(m.focused, Some(panes[1]));
        m.update(Action::TaskTalk { id });
        let pick = Action::TalkAsk { card: m.card_id(&one, 3), act: Act::Submit };
        m.update(pick.clone().sent_by(Origin::Socket));
        assert_eq!(m.chat(&one).unwrap().transcript.cards.front().map(|card| card.ticket), Some(3));
        assert!(m.remote_cards().is_empty());
        assert!(!m.chat(&one).unwrap().form().unwrap().summary().contains("GitHub"));
        m.update(pick);
        assert_eq!(m.focused, Some(panes[0]));
        assert!(m.chat(&one).unwrap().transcript.cards.is_empty());

        let question = m.pane_question(id, vec![panes[1]]).unwrap();
        m.update(Action::TaskDecision { id, ticket: 4, question: Box::new(question) }.sent_by(Origin::Socket));
        m.update(Action::TaskTalk { id });
        m.agent.panes.get_mut(&panes[1]).unwrap().level = crate::agent_mode::Level::Off;
        let before = m.focused;
        let effects = m.update(Action::TalkAsk { card: m.card_id(&one, 4), act: Act::Submit });
        assert!(effects.iter().any(|e| matches!(e, Effect::AgentAnswer { allow: false, .. })));
        assert_eq!(m.focused, before);
    }

    #[test]
    fn a_handoff_is_its_tasks_alone_supersedes_the_last_and_survives_its_file() {
        use crate::handoff::Given;
        let mut m = two_live();
        let (one, two) = (first(&m).task().unwrap(), second(&m).task().unwrap());
        let given = |summary: &str| Given { summary: summary.into(), open: vec!["ship it".into()], ..Given::default() };
        let save = |id, summary, at| Action::TaskHandoff { id, given: Box::new(given(summary)), at };
        m.update(save(two, "first", 5).sent_by(Origin::System));
        assert!(m.tasks.get(two).unwrap().handoff.is_none(), "an agent's words, never a timer's");
        m.update(save(two, "first", 5).sent_by(Origin::Socket));
        m.update(save(two, "second", 9).sent_by(Origin::Socket));
        m.update(save(two, " ", 11).sent_by(Origin::Socket));
        let task = m.tasks.get(two).unwrap();
        let handoff = task.handoff.as_ref().unwrap();
        assert_eq!((handoff.given.summary.as_str(), handoff.at, handoff.replaced), ("second", 9, 1));
        assert!(handoff.runner.is_some());
        assert!(m.tasks.get(one).unwrap().handoff.is_none(), "another task's is untouched");
        // The state has when, whose and how many; never the words. The file has them, and reads back.
        let state = serde_json::to_string(task).unwrap();
        assert!(state.contains(r#""handoff":{"at":9,"#) && !state.contains("second") && !state.contains("ship it"));
        let read: crate::tasks::Task = serde_json::from_value(task.file_json()).unwrap();
        assert_eq!(&read, task);
        let from_state: crate::tasks::Task = serde_json::from_str(&state).unwrap();
        assert!(from_state.handoff.is_none(), "a state's copy brings no words back");
    }

    #[test]
    fn a_handoff_continues_with_the_other_runner_on_the_users_word_alone() {
        use crate::{agents, handoff::Given, runner::RunnerId};
        let mut m = two_live();
        let (one, two) = (first(&m), second(&m));
        let id = two.task().unwrap();
        assert_eq!(m.handoff_next(id), None, "no handoff: nothing to continue");
        let given = Given { summary: "tests pass".into(), open: vec!["docs".into()], ..Given::default() };
        m.update(Action::TaskHandoff { id, given: Box::new(given), at: 1 }.sent_by(Origin::Socket));
        assert_eq!(m.handoff_next(id), Some(RunnerId::Codex));
        // Done, it offers no Continue.
        let was = std::mem::replace(&mut m.tasks.list[1].state, State::Done);
        assert_eq!(m.handoff_next(id), None);
        m.tasks.list[1].state = was;
        assert_eq!(
            m.update(Action::HandoffContinue { id, agent: None }.sent_by(Origin::Socket)),
            [],
            "a client's: refused"
        );
        // Its agent runs: it ends first, one writer at a time; then the next runner starts.
        assert_eq!(m.update(Action::HandoffContinue { id, agent: None }), [Effect::StopAgent { task: two.clone() }]);
        // Its block: one agent to the next, which has not started.
        let block = |m: &Model| {
            let mut rows = Vec::new();
            m.dispatch_rows(&Subject::Task(id), &Default::default(), &mut rows);
            let [crate::chat_page::Row::Board { board, .. }] = &rows[..] else { panic!("{rows:?}") };
            let lines: Vec<String> = board.lines.iter().map(|line| line.text.clone()).collect();
            (board.what[0].0.clone(), lines, board.lines[0].body.clone())
        };
        let (what, lines, body) = block(&m);
        assert_eq!((what.as_str(), lines), ("claude → codex", vec!["tests pass".to_string()]));
        assert_eq!(body.as_deref(), Some("Summary: tests pass\nOpen:\n- docs"));
        let effects = m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        let new = effects.iter().find_map(|effect| match effect {
            Effect::StartAgent { start: agents::Start::New(launch), .. } => Some(launch),
            _ => None,
        });
        let launch = new.unwrap_or_else(|| panic!("{effects:?}"));
        assert_eq!(launch.runner, RunnerId::Codex);
        assert_eq!(block(&m).1, ["tests pass", "codex started with it"]);
        let body = launch.body.as_deref().unwrap();
        let fenced = "<handoff>\nSummary: tests pass\nOpen:\n- docs\n</handoff>";
        assert!(body.contains(fenced) && body.contains(crate::handoff::WARNING), "{body}");
        // Its runner before its session is known, though the default is another.
        assert_eq!(m.runner_of(&two), Some(RunnerId::Codex));
        m.update(Action::AgentStarted { task: two.clone(), session: None, at: 2 }.sent_by(Origin::System));
        assert_eq!(m.runner_of(&two), Some(RunnerId::Codex));
        assert!(m.continuing.is_empty(), "the next start is its own session's");
        assert_eq!(m.runner_of(&one), Some(RunnerId::Claude), "another task's is untouched");
        // Idle: Continue starts the next at once, and back.
        m.update(Action::TaskStop { id: two.clone() });
        m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        assert_eq!(m.handoff_next(id), Some(RunnerId::Claude));
        let effects = m.update(Action::HandoffContinue { id, agent: None });
        assert!(
            effects.iter().any(|effect| matches!(effect,
                Effect::StartAgent { start: agents::Start::New(launch), .. } if launch.runner == RunnerId::Claude)),
            "{effects:?}"
        );
    }

    /// The model menu's agents: the worker and the saved ones (never the dispatcher or the briefer),
    /// listed first; a pick goes on with that agent, on its own runner, at the user's next message.
    #[test]
    fn an_agent_picked_in_the_model_menu_takes_the_task_at_the_next_message() {
        use crate::model::personas::WORKER;
        use crate::row_menu::{Item, MenuOf};
        use crate::{agents, handoff::Given, runner::RunnerId};
        let mut m = two_live();
        let saved = vec![agents::Saved::new("bob".into(), Some("codex"), None, "Be Bob.")];
        m.update(Action::SetSavedAgents { saved, dir: None }.sent_by(Origin::System));
        let two = second(&m);
        let id = two.task().unwrap();
        m.update(Action::TaskTalk { id });
        // The worker (its own) and Bob first, then Codex's models, each named with its runner.
        let all = m.talk_agents(&two);
        assert!(all.iter().any(|to| to.key.starts_with("codex-") && to.name.starts_with("codex · ")));
        let keys: Vec<&str> = all.iter().take(2).map(|to| to.key.as_str()).collect();
        assert_eq!(keys, [WORKER, "@bob"]);
        assert!(m.handover_own(id, WORKER) && !m.handover_own(id, "@bob"));
        let menu = |m: &mut Model| {
            m.update(Action::RowMenu { row: MenuOf::Model(two.clone()), dots: None, keys: true });
            m.row_menu().map(|(_, items)| items).unwrap_or_default()
        };
        let items = menu(&mut m);
        assert_eq!(items[..2], [Item::Persona(0), Item::Persona(1)], "the agents first");
        let bob = items.iter().position(|item| *item == Item::Persona(1)).unwrap();
        // Picked: nothing stops; Bob waits for the user's next message.
        assert!(m.update(Action::RowMenuChoose { index: Some(bob) }).is_empty());
        let items = menu(&mut m);
        assert_eq!(m.menu_label(items[bob]), "bob · next message");
        assert_eq!(m.model_chip(&two, "opus-5.5"), "worker · opus-5.5 → bob");
        // The next message (⌘↵ as ↵): held; its agent is asked for a handoff first.
        typed(&mut m, "fix the made-up tests");
        let asked = m.update(Action::TalkSendNow);
        assert!(matches!(&asked[..], [Effect::AgentSend { text, .. }] if text.contains("task_handoff")), "{asked:?}");
        assert_eq!(texts(&m, &two), ["fix the made-up tests"]);
        // Its turn over with none saved: said, still waiting.
        let none = events(&mut m, &two, vec![Event::TurnStarted, Event::TurnFinished { outcome: Outcome::Completed }]);
        assert!(none.iter().any(|e| matches!(e, Effect::Notice { .. })), "{none:?}");
        assert_eq!(texts(&m, &two), ["fix the made-up tests"]);
        // Saved, its turn over: the agent ends; Bob starts on Codex, told it; then the message.
        let given = Given { summary: "tests pass".into(), ..Given::default() };
        let stop = m.update(Action::TaskHandoff { id, given: Box::new(given), at: 1 }.sent_by(Origin::Socket));
        assert_eq!(stop, [Effect::StopAgent { task: two.clone() }]);
        assert_eq!(m.task_agent_key(id).as_deref(), Some("@bob"));
        assert_eq!(m.model_chip(&two, "opus-5.5"), "opus-5.5", "never Bob on the outgoing model");
        let effects = m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        let launch = effects.iter().find_map(|effect| match effect {
            Effect::StartAgent { start: agents::Start::New(launch), .. } => Some(launch),
            _ => None,
        });
        let launch = launch.unwrap_or_else(|| panic!("{effects:?}"));
        assert_eq!(launch.runner, RunnerId::Codex);
        assert!(launch.body.as_deref().is_some_and(|body| body.contains("<handoff>")));
        assert!(m.handing(id).is_none());
        assert!(m.chat(&two).is_some_and(|chat| !chat.held), "the message goes on to Bob");
        assert!(m.chat(&two).is_some_and(|c| c.transcript.model.is_none() && c.transcript.mode.is_none()));
        // Bob's, also while he is the default; the plain worker's task stays the worker's.
        m.default_agent = Some("bob".into());
        assert_eq!(m.model_chip(&two, "gpt-6-astra"), "bob · gpt-6-astra");
        m.tasks.set_persona(id, None);
        m.tasks.set_agent(id, "claude".into());
        assert_eq!(m.model_chip(&two, "opus-5.5"), "worker · opus-5.5");
        m.default_agent = None;
        m.tasks.set_agent(id, "bob".into());
        // A pick of its own agent takes a waiting one back.
        m.update(Action::HandoffContinue { id, agent: Some(WORKER.into()) });
        assert!(m.handing(id).is_some());
        m.update(Action::HandoffContinue { id, agent: Some("@bob".into()) });
        assert!(m.handing(id).is_none());
        // The dispatcher is never offered: nothing.
        m.update(Action::HandoffContinue { id, agent: Some("dispatcher".into()) });
        assert!(m.handing(id).is_none());
    }

    #[test]
    fn a_handover_holds_the_users_message_alone_and_a_stop_ends_it() {
        use crate::{agents, handoff::Given};
        let mut m = two_live();
        let saved = vec![agents::Saved::new("bob".into(), Some("codex"), None, "Be Bob.")];
        m.update(Action::SetSavedAgents { saved, dir: None }.sent_by(Origin::System));
        let two = second(&m);
        let id = two.task().unwrap();
        m.update(Action::TaskTalk { id });
        let turn = |m: &mut Model| {
            events(m, &two, vec![Event::TurnStarted, Event::TurnFinished { outcome: Outcome::Completed }])
        };
        // A message queued before the pick goes to its agent as ever: no ask, no handover.
        m.update(Action::TalkSend);
        events(&mut m, &two, vec![Event::TurnStarted]);
        typed(&mut m, "before");
        m.update(Action::TalkSend);
        m.update(Action::HandoffContinue { id, agent: Some("@bob".into()) });
        let sent = events(&mut m, &two, vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        assert_eq!(sent, [Effect::AgentSend { task: two.clone(), text: "before".into() }]);
        turn(&mut m);
        // One after it: held, the ask sent; Send now sends none of it.
        typed(&mut m, "after");
        assert!(
            m.update(Action::TalkSend)
                .iter()
                .any(|e| matches!(e, Effect::AgentSend { text, .. } if text.contains("task_handoff")))
        );
        assert!(!m.queue_sends(&two));
        assert!(m.update(Action::QueueSendAll).is_empty());
        // Saved mid-turn, its turn then over: the agent stops; the message goes to none of it.
        events(&mut m, &two, vec![Event::TurnStarted]);
        let given = || Box::new(Given { summary: "tests pass".into(), ..Given::default() });
        assert!(m.update(Action::TaskHandoff { id, given: given(), at: 5 }.sent_by(Origin::Socket)).is_empty());
        let ended = events(&mut m, &two, vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        assert_eq!(ended, [Effect::StopAgent { task: two.clone() }], "never sent to the outgoing agent");
        assert_eq!(texts(&m, &two), ["after"]);
        // Again, stopped by the user before its handoff: no handover after the stop.
        let mut m = two_live();
        let saved = vec![agents::Saved::new("bob".into(), Some("codex"), None, "Be Bob.")];
        m.update(Action::SetSavedAgents { saved, dir: None }.sent_by(Origin::System));
        m.update(Action::TaskTalk { id });
        m.update(Action::TaskHandoff { id, given: given(), at: 9 }.sent_by(Origin::Socket));
        m.update(Action::HandoffContinue { id, agent: Some("@bob".into()) });
        typed(&mut m, "go");
        m.update(Action::TalkSend);
        // An older handoff is no answer to the ask.
        m.update(Action::TaskHandoff { id, given: given(), at: 3 }.sent_by(Origin::Socket));
        assert!(m.handing(id).is_some_and(|handing| handing.asked.is_some()));
        m.update(Action::TaskStop { id: two.clone() });
        assert!(m.handing(id).is_none());
    }

    /// A turn over with no handoff asks again at the user's next ↵; Stop and a model pick take the
    /// handover back.
    #[test]
    fn a_handover_asks_again_and_stop_or_a_model_pick_ends_it() {
        use crate::{agents, handoff::Given};
        let fresh = || {
            let mut m = two_live();
            let saved = vec![agents::Saved::new("bob".into(), Some("codex"), None, "Be Bob.")];
            m.update(Action::SetSavedAgents { saved, dir: None }.sent_by(Origin::System));
            let two = second(&m);
            let id = two.task().unwrap();
            m.update(Action::TaskTalk { id });
            m.update(Action::HandoffContinue { id, agent: Some("@bob".into()) });
            typed(&mut m, "go");
            m.update(Action::TalkSend);
            (m, two, id)
        };
        let asks = |effects: &[Effect]| {
            effects.iter().any(|e| matches!(e, Effect::AgentSend { text, .. } if text.contains("task_handoff")))
        };
        // No handoff: held, asked again at the next ↵.
        let (mut m, two, id) = fresh();
        events(&mut m, &two, vec![Event::TurnStarted, Event::TurnFinished { outcome: Outcome::Completed }]);
        assert!(m.handing(id).is_some_and(|handing| handing.again));
        assert!(asks(&m.update(Action::TalkSend)));
        // Saved mid-turn, then the user's Stop: nothing switches.
        let (mut m, two, id) = fresh();
        events(&mut m, &two, vec![Event::TurnStarted]);
        let given = Box::new(Given { summary: "tests pass".into(), ..Given::default() });
        m.update(Action::TaskHandoff { id, given, at: 5 }.sent_by(Origin::Socket));
        m.update(Action::TalkInterrupt);
        assert!(m.handing(id).is_none());
        let ended = events(&mut m, &two, vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        assert!(!ended.iter().any(|e| matches!(e, Effect::StopAgent { .. })), "{ended:?}");
        // A model of its own runner picked after: the handover is taken back.
        let (mut m, two, id) = fresh();
        events(&mut m, &two, vec![Event::TurnStarted, Event::TurnFinished { outcome: Outcome::Completed }]);
        m.update(Action::TalkModel { model: "claude-haiku-5-5".into() });
        assert!(m.handing(id).is_none());
        assert!(!asks(&m.update(Action::TalkSend)));
    }

    /// Queued before the pick, then one after: the first goes to the outgoing agent, then the ask.
    #[test]
    fn a_message_queued_before_the_pick_goes_to_the_outgoing_agent_first() {
        use crate::agents;
        let mut m = two_live();
        let saved = vec![agents::Saved::new("bob".into(), Some("codex"), None, "Be Bob.")];
        m.update(Action::SetSavedAgents { saved, dir: None }.sent_by(Origin::System));
        let two = second(&m);
        let id = two.task().unwrap();
        m.update(Action::TaskTalk { id });
        events(&mut m, &two, vec![Event::TurnStarted]);
        typed(&mut m, "early");
        m.update(Action::TalkSend);
        m.update(Action::HandoffContinue { id, agent: Some("@bob".into()) });
        typed(&mut m, "late");
        m.update(Action::TalkSend);
        let sent = events(&mut m, &two, vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        assert_eq!(sent, [Effect::AgentSend { task: two.clone(), text: "early".into() }]);
        let asked = events(&mut m, &two, vec![Event::TurnStarted, Event::TurnFinished { outcome: Outcome::Completed }]);
        assert!(asked.iter().any(|e| matches!(e, Effect::AgentSend { text, .. } if text.contains("task_handoff"))));
        assert_eq!(texts(&m, &two), ["late"]);
    }

    #[test]
    fn the_worker_is_a_saved_default_and_a_runner_named_file_is_never_offered() {
        use crate::agents;
        use crate::model::personas::WORKER;
        let mut m = two_live();
        let two = second(&m);
        let id = two.task().unwrap();
        // The worker is Bob while Bob is the default: a Bob task's own.
        let saved = vec![agents::Saved::new("bob".into(), Some("codex"), None, "Be Bob.")];
        m.update(Action::SetSavedAgents { saved, dir: None }.sent_by(Origin::System));
        m.tasks.set_agent(id, "bob".into());
        m.default_agent = Some("bob".into());
        assert!(m.handover_own(id, WORKER));
        // A file named for a runner (`claude.md`) starts the runner, not the file: never offered.
        let saved = vec![agents::Saved::new("claude".into(), Some("codex"), None, "Not Claude.")];
        m.update(Action::SetSavedAgents { saved, dir: None }.sent_by(Origin::System));
        assert!(!m.talk_agents(&two).iter().any(|to| to.key == "@claude"));
    }

    #[test]
    fn a_continue_leaves_a_live_session_alone_and_a_stop_takes_it_back() {
        use crate::{handoff::Given, sessions::Link, tasks::State};
        let mut m = two_live();
        let two = second(&m);
        let id = two.task().unwrap();
        let given = Given { summary: "tests pass".into(), ..Given::default() };
        m.update(Action::TaskHandoff { id, given: Box::new(given), at: 1 }.sent_by(Origin::Socket));
        // A model picked mid-turn is the outgoing runner's: it never tags the task back.
        m.chat_mut(&two).unwrap().model_next = Some("claude-haiku-5-5".into());
        m.update(Action::HandoffContinue { id, agent: None });
        assert!(m.chat(&two).unwrap().model_next.is_none());
        // Stopped before it exited: no switch, and nothing left armed for a later one.
        m.update(Action::TaskStop { id: two.clone() });
        assert!(m.continuing.is_empty());
        let effects = m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        assert!(!effects.iter().any(|effect| matches!(effect, Effect::StartAgent { .. })), "{effects:?}");
        // Its session at work in a terminal of the user's: no Continue, one writer at a time.
        m.tasks.link(id, Link { runner: "claude".into(), id: "s1".into(), state: Some(State::Running) });
        assert_eq!(m.handoff_next(id), None);
        assert!(m.update(Action::HandoffContinue { id, agent: None }).is_empty());
    }

    #[test]
    fn a_handoff_card_comes_folded_and_only_the_users_click_opens_it() {
        use crate::handoff::Given;
        let mut m = two_live();
        let (one, two) = (first(&m).task().unwrap(), second(&m).task().unwrap());
        m.update(Action::HandoffFold { id: two });
        assert!(m.handoffs_open.is_empty(), "no card: nothing to open");
        let given = Given { summary: "tests pass".into(), files: vec!["src/a.rs".into()], ..Given::default() };
        let now = m.now();
        m.update(Action::TaskHandoff { id: two, given: Box::new(given), at: now }.sent_by(Origin::Socket));
        let card = crate::chat_page::handoff(&m, two).unwrap();
        assert_eq!(
            (card.open, card.when.as_str(), card.files.as_slice()),
            (false, "now", ["src/a.rs".to_string()].as_slice())
        );
        assert!(crate::chat_page::handoff(&m, one).is_none());
        m.update(Action::HandoffFold { id: two }.sent_by(Origin::Socket));
        assert_eq!(m.refusal(&Action::HandoffFold { id: two }, Origin::Socket), Some(crate::handoff::USERS_ALONE));
        assert!(!crate::chat_page::handoff(&m, two).unwrap().open, "a client's click opens nothing");
        m.update(Action::HandoffFold { id: two });
        assert!(crate::chat_page::handoff(&m, two).unwrap().open);
        m.update(Action::HandoffFold { id: two });
        assert!(!crate::chat_page::handoff(&m, two).unwrap().open);
        // Opened, then replaced: the new one comes folded; an older one says how long ago.
        m.update(Action::HandoffFold { id: two });
        let given = Given { summary: "docs left".into(), ..Given::default() };
        m.update(Action::TaskHandoff { id: two, given: Box::new(given), at: now }.sent_by(Origin::Socket));
        m.update(Action::Tick { now: now + 2 * 3_600_000 }.sent_by(Origin::System));
        let card = crate::chat_page::handoff(&m, two).unwrap();
        assert_eq!((card.open, card.when.as_str(), card.replaced), (false, "2h ago", 1));
    }

    /// `task_decision`'s `proof`: up to two pieces the task kept, drawn on its card, a before
    /// and its after one tile; old or gone said on the tile, a gone copy not opened.
    #[test]
    fn a_task_decision_carries_the_proof_it_names() {
        use crate::ask::task_question;
        use crate::evidence::{Kind, Proof, Role};
        let mut m = two_live();
        let two = second(&m);
        let id = two.task().unwrap();
        let piece = |kind, subject: &str, role| Proof {
            task: id,
            n: 0,
            kind,
            summary: format!("the {subject}"),
            name: format!("{subject}.{}", if kind == Kind::Html { "html" } else { "png" }),
            file: format!("{subject}"),
            commit: Some("abc".into()),
            dirty: false,
            tree: Some("t1".into()),
            at: 5,
            created: None,
            subject: Some(subject.into()),
            role,
            verdict: None,
            text: None,
            there: None,
        };
        for p in [
            piece(Kind::Screenshot, "chart", Some(Role::Before)),
            piece(Kind::Html, "paths", None),
            piece(Kind::Screenshot, "chart", Some(Role::After)),
        ] {
            m.update(Action::EvidenceAdd { proof: Box::new(p) }.sent_by(Origin::Socket));
        }
        let q =
            || task_question("Honor Retry-After?", "They differ", "Honor it", vec!["Yes".into(), "No".into()], false);
        let asked = |m: &Model, proof: Vec<u32>| m.proof_question(id, q().unwrap(), proof).map(|q| q.proof);
        assert_eq!(asked(&m, vec![1, 2, 3]), Err("proof: 3 named, at most 2".into()));
        assert_eq!(asked(&m, vec![2, 2]), Err("proof: piece 2 named twice".into()));
        assert!(asked(&m, vec![9]).unwrap_err().contains("piece 9"));
        assert_eq!(asked(&m, vec![]), Ok(vec![]), "none: the card as before");
        events(&mut m, &two, vec![Event::TurnStarted]);
        let question = m.proof_question(id, q().unwrap(), vec![2, 1]).unwrap();
        let effects =
            m.update(Action::TaskDecision { id, ticket: 1, question: Box::new(question) }.sent_by(Origin::Socket));
        assert!(effects.iter().any(|e| matches!(e, Effect::CheckEvidence { .. })), "its pieces looked at again");
        let shelf = crate::chat_page::card_shelf(&m, id).expect("its proof");
        let tiles: Vec<_> = shelf.tiles.iter().map(|t| (t.n, t.before, t.old, t.gone)).collect();
        assert_eq!(tiles, [(2, None, false, false), (3, Some(1), false, false)], "the before named: its after's tile");
        assert_eq!(shelf.glyphs, "▤ ◧");
        // Code changed since: the page is old; a before always counts as current, its after not.
        let check = |m: &mut Model, tree: &str, gone: Vec<u32>| {
            let check = m.evidence.checks;
            m.update(Action::EvidenceChecked { task: id, check, tree: Some(tree.into()), gone }.sent_by(Origin::System))
        };
        check(&mut m, "t2", vec![]);
        let old: Vec<_> = crate::chat_page::card_shelf(&m, id).unwrap().tiles.iter().map(|t| t.old).collect();
        assert_eq!(old, [true, true]);
        check(&mut m, "t1", vec![1]);
        let gone: Vec<_> = crate::chat_page::card_shelf(&m, id).unwrap().tiles.iter().map(|t| t.gone).collect();
        assert_eq!(gone, [false, true], "the pair's before, named, gone");
        let said: Vec<_> = crate::chat_page::card_shelf(&m, id).unwrap().tiles.iter().map(|t| t.said.clone()).collect();
        assert_eq!(said, [None, Some("its copy is gone".into())]);
        assert!(m.proof_question(id, q().unwrap(), vec![1]).is_err(), "a gone copy is no proof");
    }

    #[test]
    fn task_decision_waits_once_for_the_user_without_switching_chats() {
        use crate::ask::{Act, task_question};
        let mut m = two_live();
        let one = first(&m);
        let two = second(&m);
        let id = two.task().unwrap();
        let question = task_question("Ship?", "Checks failed", "Wait", vec![], true).unwrap();
        assert!(question.question.question.text().starts_with("Critical"));
        assert_eq!(question.question.options[0].label.text(), "Acknowledge");
        let ask =
            |ticket| Action::TaskDecision { id, ticket, question: Box::new(question.clone()) }.sent_by(Origin::Socket);
        m.update(ask(1));
        assert!(m.chat(&two).unwrap().transcript.cards.is_empty(), "idle");
        events(&mut m, &two, vec![Event::TurnStarted]);
        m.update(ask(2));
        m.update(ask(3));
        assert_eq!(m.chat(&two).unwrap().transcript.cards.len(), 1);
        assert_eq!(m.tasks.get(id).unwrap().state, State::NeedsYou);
        assert_eq!(m.talk.as_ref().unwrap().task, one);
        m.update(m.next_needs_you());
        assert_eq!(m.talk.as_ref().unwrap().task, two, "⌘J: its conversation");
        let send = Action::TalkAsk { card: m.card_id(&two, 2), act: Act::Submit };
        assert!(m.update(send.clone().sent_by(Origin::Socket)).is_empty());
        assert!(matches!(&m.update(send)[..], [Effect::AgentAnswers { ticket: 2, .. }]));
        assert_eq!(m.tasks.get(id).unwrap().state, State::Running);
        m.update(Action::TaskSnooze { id, until: 100_000 });
        m.update(ask(4));
        assert!(m.chat(&two).unwrap().transcript.cards.is_empty());
    }

    fn ask(ticket: u64) -> Event {
        use crate::ask::tests::question;
        let (tool, label) = ("AskUserQuestion".to_string(), "AskUserQuestion".to_string());
        let questions = vec![question(2, false), question(2, true)];
        Event::Permission {
            ticket,
            tool,
            label,
            detail: Text::default(),
            len: 0,
            cut: false,
            claim: Text::default(),
            questions,
        }
    }

    /// Each answer of the user's marks its row, further into the run; a task that asks more counts
    /// none; the last one clears all, once, and the next starts a run.
    #[test]
    fn answers_in_a_row_count_what_they_clear_and_the_last_clears_all() {
        let mut m = two_live();
        let one = first(&m);
        let two = m.tasks.all().map(|t| Subject::Task(t.id)).find(|s| *s != one).unwrap();
        for (task, tickets) in [(&one, vec![1, 2]), (&two, vec![3])] {
            events(&mut m, task, vec![Event::TurnStarted]);
            for ticket in tickets {
                events(&mut m, task, vec![card(ticket, false)]);
            }
        }
        assert_eq!(m.needs_you(), 2);
        let answer = |m: &mut Model, subject: &Subject, ticket| {
            if let Some(id) = subject.task() {
                m.update(Action::TaskTalk { id });
            }
            m.update(Action::TalkAnswer { card: m.card_id(subject, ticket), allow: true }.sent_by(Origin::Socket));
            let was = m.wins.clone();
            assert!(!m.update(Action::TalkAnswer { card: m.card_id(subject, ticket), allow: true }).is_empty());
            assert_ne!(was, m.wins, "a client's answer marks nothing");
            let win = m.wins.last.clone().unwrap();
            assert_eq!(Some(win.item), m.chat(subject).and_then(|c| c.transcript.items().last()).map(|i| i.id));
            (win.nth, win.count, m.wins.clears)
        };
        assert_eq!(answer(&mut m, &one, 1), (1, None, 0), "its task asks more");
        assert_eq!(answer(&mut m, &one, 2), (2, Some((1, 2)), 0));
        assert_eq!(answer(&mut m, &two, 3), (3, Some((2, 2)), 1), "all clear");
        // Alone: a run of its own, no count, clear again.
        events(&mut m, &one, vec![card(4, false)]);
        assert_eq!(answer(&mut m, &one, 4), (1, None, 2));
        // Snoozed, not answered: nothing clears.
        events(&mut m, &one, vec![card(5, false)]);
        m.update(Action::TaskSnooze { id: one.task().unwrap(), until: 900_000 });
        assert_eq!((m.needs_you(), m.wins.clears), (0, 2));
        // A question declined is an answer; a session's card, which no list counts, still waits.
        events(&mut m, &two, vec![ask(6)]);
        let session = Subject::Session { runner: "claude".into(), id: "s".into() };
        let mut chat = super::Chat::new(session.clone());
        chat.transcript.started(false);
        chat.transcript.fold(card(7, false), 5);
        m.chats.push(chat);
        assert_eq!((m.needs_you(), m.waiting_on_user()), (1, 2));
        m.update(Action::TaskTalk { id: two.task().unwrap() });
        m.update(Action::TalkAsk { card: m.card_id(&two, 6), act: crate::ask::Act::Decline });
        assert_eq!(m.wins.last.as_ref().map(|win| (win.nth, win.count)), Some((1, Some((1, 2)))));
        assert_eq!((m.needs_you(), m.wins.clears), (0, 2), "not all clear");
        let row = m.chat(&two).and_then(|chat| chat.transcript.items().last()).map(|item| item.id);
        assert_eq!(m.wins.last.as_ref().map(|win| win.item), row);
    }

    /// The user picks, types under "Other…" and sends with ↵: one answer per question, by index
    /// and in their own words, never allowed as it came. A client moves, picks, types or sends
    /// nothing. The state has the card's shape alone.
    #[test]
    fn a_question_card_is_answered_by_the_user_alone() {
        use crate::ask::{Act, Chosen};
        let mut m = two_live();
        let one = first(&m);
        typed(&mut m, "go");
        m.update(Action::TalkSend);
        events(&mut m, &one, vec![Event::TurnStarted, ask(1)]);
        let shape = |m: &Model| m.chat(&one).map(|chat| serde_json::to_value(chat.transcript.summary().cards).unwrap());
        let ask_of = |m: &Model| shape(m).map(|cards| cards[0]["ask"].clone());
        assert_eq!(
            ask_of(&m),
            Some(serde_json::json!({"questions": [{"options": 2, "multi": false, "picked": [], "answered": false},
                {"options": 2, "multi": true, "picked": [], "answered": false}], "cursor": [0, 0], "tabs": 3}))
        );
        let on = m.card_id(&one, 1);
        let act = |act| Action::TalkAsk { card: on.clone(), act };
        assert_eq!(m.refusal(&act(Act::Submit), Origin::Socket), Some(super::USERS_ALONE));
        for act in [act(Act::Number { n: 2 }), act(Act::Submit), act(Act::Decline)] {
            assert_eq!(m.update(act.sent_by(Origin::Socket)), []);
        }
        assert_eq!(
            m.update(Action::TalkAnswer { card: m.card_id(&one, 1), allow: true }),
            [],
            "never allowed as it came"
        );
        let none = crate::keys::Mods::default();
        assert_eq!(m.chat(&one).map(|chat| chat.key("enter", none)), Some(Key::Act(act(Act::Submit))));
        m.update(act(Act::Number { n: 2 }));
        // ↵ on the first of two: answered, nothing goes, the second shows.
        assert_eq!(m.update(act(Act::Submit)), []);
        assert_eq!(ask_of(&m).map(|a| a["cursor"].clone()), Some(serde_json::json!([1, 0])));
        m.update(act(Act::Toggle));
        m.update(act(Act::Move { down: true }));
        m.update(act(Act::Move { down: true }));
        assert!(m.talk_typing() && m.field().is_some_and(|(of, _)| of == "talk"), "typing on Other…");
        let edit = Action::FieldEdit { edit: crate::edit::Edit::Insert("big one".into()) };
        assert_eq!(m.refusal(&edit, Origin::Socket), Some(super::USERS_ALONE));
        m.update(edit.clone().sent_by(Origin::Socket));
        m.update(edit);
        assert_eq!(m.chat(&one).map(|chat| chat.draft.text()), Some(""), "Other's words are not the draft");
        let said = shape(&m).map(|cards| cards.to_string()).unwrap_or_default();
        assert!(said.contains(r#""picked":[0,2]"#) && !said.contains("big"), "{said}");
        let answers =
            vec![Chosen { options: vec![1], other: None }, Chosen { options: vec![0], other: Some("big one".into()) }];
        // ↵ on the last question: Review; ↵ there sends.
        assert_eq!(m.update(act(Act::Submit)), []);
        assert_eq!(ask_of(&m).map(|a| a["cursor"].clone()), Some(serde_json::json!([2, 0])));
        assert_eq!(m.update(act(Act::Submit)), [Effect::AgentAnswers { task: one.clone(), ticket: 1, answers }]);
        let t = m.chat(&one).map(|chat| chat.transcript.summary());
        assert!(t.as_ref().is_some_and(|t| t.cards.is_empty()), "answered once");
        let last = t.and_then(|t| t.entries.last().cloned());
        let note = crate::transcript::NoteKind::Answered { answered: 2, of: 2 };
        assert_eq!(last, Some(crate::transcript::Shape::Note { note, bytes: "H: o1 · H: o0, big one".len() }));
        assert_eq!(m.tasks.get(one.task().unwrap_or_default()).map(|t| t.state), Some(State::Running));
        assert_eq!(m.update(act(Act::Submit)), []);
    }

    /// A task waiting on cards lists them under its row: a question and how far in, or a
    /// permission; past two, how many more. Kinds and counts only.
    #[test]
    fn a_tasks_row_lists_its_waiting_cards() {
        use crate::ask::Act;
        use crate::tasks::Pending;
        let mut m = two_live();
        let one = first(&m);
        typed(&mut m, "go");
        m.update(Action::TalkSend);
        events(&mut m, &one, vec![Event::TurnStarted, ask(1), card(2, false), card(3, false), card(4, false)]);
        let row = |m: &Model| {
            let sections = m.task_sections(10);
            let rows = sections.iter().flat_map(|s| s.rows.clone());
            rows.into_iter().find(|row| Some(row.id) == one.task()).map(|row| (row.pending, row.more))
        };
        let question = |shown| Pending::Question { shown, of: 2 };
        assert_eq!(row(&m), Some((vec![question(1), Pending::Permission], 2)));
        m.update(Action::TalkAsk { card: m.card_id(&one, 1), act: Act::Tab { forward: true } });
        assert_eq!(row(&m), Some((vec![question(2), Pending::Permission], 2)));
        m.update(Action::TalkAsk { card: m.card_id(&one, 1), act: Act::Tab { forward: true } });
        assert_eq!(row(&m).map(|(p, _)| p[0]), Some(question(2)), "on Review, the last");
        m.update(Action::TalkAsk { card: m.card_id(&one, 1), act: Act::Decline });
        assert_eq!(row(&m), Some((vec![Pending::Permission, Pending::Permission], 1)));
        // A line's click: that card first, nothing answered; a client's moves nothing.
        assert_eq!(m.update(Action::TaskCard { id: 1, ticket: Some(3) }.sent_by(Origin::Socket)), []);
        let order =
            |m: &Model| m.chat(&one).map(|chat| chat.transcript.cards.iter().map(|c| c.ticket).collect::<Vec<_>>());
        assert_eq!(order(&m), Some(vec![2, 3, 4]));
        let effects = m.update(Action::TaskCard { id: one.task().unwrap_or_default(), ticket: Some(3) });
        assert!(!effects.iter().any(|e| matches!(e, Effect::AgentAnswer { .. } | Effect::AgentAnswers { .. })));
        assert_eq!(order(&m), Some(vec![3, 2, 4]));
        m.update(Action::TaskCard { id: one.task().unwrap_or_default(), ticket: None });
        assert_eq!(order(&m), Some(vec![3, 2, 4]));
        let said = serde_json::to_string(&m.task_sections(10)).unwrap();
        assert!(said.contains(r#""pending":[{"kind":"permission"},{"kind":"permission"}],"more":1"#), "{said}");
    }

    /// Esc declines: a Deny with fixed words, so the agent goes on.
    #[test]
    fn a_declined_question_card_tells_the_agent() {
        use crate::ask::Act;
        let mut m = two_live();
        let one = first(&m);
        typed(&mut m, "go");
        m.update(Action::TalkSend);
        events(&mut m, &one, vec![Event::TurnStarted, ask(2)]);
        let none = crate::keys::Mods::default();
        let Some(Key::Act(decline)) = m.chat(&one).map(|chat| chat.key("escape", none)) else { panic!() };
        let message = Some(crate::ask::DECLINED.to_string());
        assert_eq!(m.update(decline), [Effect::AgentAnswer { task: one.clone(), ticket: 2, allow: false, message }]);
        let last = m.chat(&one).and_then(|chat| chat.transcript.summary().entries.last().cloned());
        assert_eq!(last, Some(crate::transcript::Shape::Notice(crate::transcript::Notice::Declined)));
        // A permission card is not declined by it.
        events(&mut m, &one, vec![card(3, false)]);
        assert_eq!(m.update(Action::TalkAsk { card: m.card_id(&one, 3), act: Act::Decline }), []);
    }

    /// The owner: "learn which models are available at startup, and a command to recheck". The
    /// CLI's list replaces the built-in one in the menu and `@`; one not read keeps the last; the
    /// user's recheck says what was read, the start's says nothing; an older ask's answer is
    /// dropped; an open model menu closes on a new list; `agent_models` wins.
    #[test]
    fn the_models_the_cli_offers_replace_the_built_in_ones() {
        use crate::row_menu::{Item, MenuOf};
        use crate::runner::RunnerId::{Claude, Codex};
        let mut m = two_live();
        let one = first(&m);
        let read = |m: &mut Model, asked: u64, claude: &[&str]| {
            let claude = claude.iter().map(|id| crate::agents::Found::from(*id)).collect();
            let models = vec![(Claude, claude), (Codex, Vec::new())];
            m.update(Action::ModelsRead { asked, models }.sent_by(Origin::System))
        };
        let labels = |m: &mut Model| {
            m.update(Action::RowMenu { row: MenuOf::Model(one.clone()), dots: None, keys: true });
            let items = m.row_menu().map(|(_, items)| items).unwrap_or_default();
            // Its own runner's models (the agents and Codex's are `Persona`s).
            let labels: Vec<String> =
                items.iter().filter(|item| matches!(item, Item::Model(_))).map(|item| m.menu_label(*item)).collect();
            m.update(Action::RowMenuClose);
            labels
        };
        // The `@` names as the shell read them: the built-in lists, and a saved agent.
        let names =
            crate::compose::Names { agents: crate::agents::names(&m.models, vec!["ana".into()]), skills: vec![] };
        let line = String::new();
        m.update(Action::SetKnown { line, typing: None, names: Some(names), paths: vec![], entries: vec![] });
        // At start: every runner asked, under its account switch; nothing told.
        let ask = Action::RecheckModels { told: true }.sent_by(Origin::System);
        assert_eq!(m.update(ask), [Effect::ReadModels { asked: 1, runners: vec![(Claude, None), (Codex, None)] }]);
        // The menu open meanwhile closes: its rows would name other models.
        m.update(Action::RowMenu { row: MenuOf::Model(one.clone()), dots: None, keys: true });
        assert_eq!(read(&mut m, 1, &["claude-opus-5-6", "claude-fable-5-2"]), []);
        assert_eq!(m.row_menu(), None);
        assert_eq!(labels(&mut m), ["claude · opus-5.6", "claude · fable-5.2"]);
        assert_eq!(m.known.names.agents[..4], ["claude", "opus", "fable", "claude-opus-5-6"]);
        assert_eq!(m.known.names.agents.last().map(String::as_str), Some("ana"));
        // The user's recheck is told; a list not read keeps the last; the older ask's answer is dropped.
        m.update(Action::RecheckModels { told: false });
        assert_eq!(read(&mut m, 1, &["claude-opus-5-5"]), []);
        let told = Effect::Told { text: "Models: Claude Code not read · Codex not read".into() };
        assert_eq!(read(&mut m, 2, &[]), [told]);
        assert_eq!(labels(&mut m), ["claude · opus-5.6", "claude · fable-5.2"]);
        // A client's list is refused.
        let forged = Action::ModelsRead { asked: 2, models: vec![(Claude, vec!["made-up".into()])] };
        assert_eq!(m.update(forged.sent_by(Origin::Socket)), []);
        assert_eq!(labels(&mut m), ["claude · opus-5.6", "claude · fable-5.2"]);
        // The settings' list wins.
        let named = Some(vec!["claude-haiku-5-5".into()]);
        m.update(Action::SetAgents { claude: named, codex: None, default: None, effort: None, shows: View::Native });
        assert_eq!(labels(&mut m), ["claude · haiku-5.5"]);
    }

    /// The foot's model menu lists the runner's models, its current one checked; a pick asks
    /// the agent to go on with it. A client's pick, or a model not listed, asks nothing.
    #[test]
    fn the_model_menu_switches_a_running_agents_model() {
        use crate::row_menu::{Item, MenuOf};
        let mut m = two_live();
        let one = first(&m);
        let model = Some("claude-opus-5-5".into());
        events(&mut m, &one, vec![Event::Started { session: None, model, mode: None }]);
        m.update(Action::RowMenu { row: MenuOf::Model(one.clone()), dots: None, keys: true });
        let items = m.row_menu().map(|(_, items)| items).unwrap_or_default();
        // The worker first (its own, checked), then its runner's models, then Codex's, named so.
        assert_eq!(items[..5], [Item::Persona(0), Item::Model(0), Item::Model(1), Item::Model(2), Item::Model(3)]);
        let labels: Vec<String> = items.iter().map(|item| m.menu_label(*item)).collect();
        assert_eq!(
            labels[..5],
            ["✓ worker", "claude · fable-5.2", "✓ claude · opus-5.5", "claude · sonnet-5.5", "claude · haiku-5.5"]
        );
        assert!(labels[5].starts_with("codex · "));
        let task = one.clone();
        let haiku = Effect::AgentSetModel { task, model: "claude-haiku-5-5".into() };
        assert_eq!(m.update(Action::RowMenuChoose { index: Some(4) }), [haiku.clone()]);
        assert_eq!(m.row_menu(), None);
        // The client's own: refused, menu or not.
        let pick = Action::TalkModel { model: "claude-haiku-5-5".into() };
        assert_eq!(m.update(pick.clone().sent_by(Origin::Socket)), []);
        let open = Action::RowMenu { row: MenuOf::Model(one.clone()), dots: None, keys: true };
        assert_eq!(m.update(open.sent_by(Origin::Socket)), []);
        assert_eq!(m.row_menu(), None);
        assert_eq!(m.update(Action::TalkModel { model: "gpt-6-astra".into() }), [], "not Claude's");
        // The one it runs on, its 1M window too: nothing asked, the window kept.
        let model = Some("claude-opus-5-5[1m]".into());
        events(&mut m, &one, vec![Event::Started { session: None, model, mode: None }]);
        assert_eq!(m.update(Action::TalkModel { model: "claude-opus-5-5".into() }), []);
        // Another conversation's menu does not open over this one.
        let two = Subject::Task(m.tasks.list[1].id);
        m.update(Action::RowMenu { row: MenuOf::Model(two), dots: None, keys: true });
        assert_eq!(m.row_menu(), None);
        assert_eq!(m.update(pick.clone()), [haiku]);
        // Its agent ended: nothing to switch, no menu.
        m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        assert_eq!(m.update(pick), []);
        // Its resume runs on the last pick, kept in its tag.
        let id = m.tasks.list[0].id;
        assert_eq!(m.tasks.get(id).and_then(|task| task.agent.as_deref()), Some("claude-haiku-5-5"));
        let session = "8f14e45f-ceea-467f-a8d3-0242ac130003".to_string();
        m.tasks.link(id, crate::sessions::Link { runner: "claude".into(), id: session.clone(), state: None });
        let resume = crate::agents::Start::Resume {
            runner: crate::runner::RunnerId::Claude,
            session,
            model: Some("claude-haiku-5-5".into()),
            effort: None,
            permission: None,
        };
        assert_eq!(m.agent_start(&one).map(|(start, _)| start), Some(resume));
        // Ended: no model to switch in place; the handovers alone.
        m.update(Action::RowMenu { row: MenuOf::Model(one.clone()), dots: None, keys: true });
        let items = m.row_menu().map(|(_, items)| items).unwrap_or_default();
        assert!(!items.is_empty() && items.iter().all(|item| matches!(item, Item::Persona(_))), "{items:?}");
    }

    /// The mode chip's menu switches the agent at once, also mid-turn; the pick, or the mode the agent
    /// went on to after it, is what a resume starts in. Never `bypass`, never a client's.
    #[test]
    fn the_mode_menu_switches_the_agent_now_and_a_resume_keeps_it() {
        use crate::agents::Permission;
        use crate::row_menu::{Item, MenuOf};
        let mut m = two_live();
        let one = first(&m);
        let id = m.tasks.list[0].id;
        let says = |m: &mut Model, mode: &str| {
            events(m, &one, vec![Event::Started { session: None, model: None, mode: Some(mode.into()) }]);
        };
        assert_eq!(m.mode_chip(&one).as_deref(), Some("mode"), "not said yet");
        says(&mut m, "auto");
        assert_eq!((m.mode_chip(&one).as_deref(), m.tasks.get(id).unwrap().permission), (Some("auto"), None));
        events(&mut m, &one, vec![Event::TurnStarted]);
        let open = Action::RowMenu { row: MenuOf::Permission(one.clone()), dots: None, keys: true };
        assert_eq!(m.refusal(&open, Origin::Socket), Some(super::USERS_ALONE));
        m.update(open);
        let items = m.row_menu().map(|(_, items)| items).unwrap_or_default();
        assert_eq!(items, (0..4).map(Item::Permission).collect::<Vec<_>>());
        let labels: Vec<String> = items.iter().map(|item| m.menu_label(*item)).collect();
        assert_eq!(labels, ["manual", "accept edits", "plan", "✓ auto"]);
        let page = crate::chat_page::model_menu(&m, &one).expect("the page's menu");
        assert_eq!((page.head, page.rows[3].name.as_str(), page.rows[3].on), ("Mode", "auto", true));
        // Mid-turn: at once.
        let set = |mode| Effect::AgentSetPermission { task: one.clone(), mode };
        assert_eq!(m.update(Action::RowMenuChoose { index: Some(2) }), [set(Permission::Plan)]);
        let pick = Action::TalkPermission { mode: Permission::Plan };
        assert_eq!(m.refusal(&pick, Origin::Socket), Some(super::USERS_ALONE));
        // Kept once the CLI is in it: one refused is not a resume's.
        assert_eq!(m.tasks.get(id).unwrap().permission, None);
        says(&mut m, "plan");
        assert_eq!(m.tasks.get(id).unwrap().permission, Some(Permission::Plan));
        // Taken back before its answer: sent too, and the last one is kept.
        assert_eq!(m.update(Action::TalkPermission { mode: Permission::Auto }), [set(Permission::Auto)]);
        assert_eq!(m.update(pick), [set(Permission::Plan)]);
        says(&mut m, "auto");
        says(&mut m, "plan");
        let resumes = |m: &mut Model| {
            let session = "8f14e45f-ceea-467f-a8d3-0242ac130003".to_string();
            m.tasks.link(id, crate::sessions::Link { runner: "claude".into(), id: session, state: None });
            match m.agent_start(&one) {
                Some((crate::agents::Start::Resume { permission, .. }, _)) => permission,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(resumes(&mut m), Some(Permission::Plan));
        // The plan approved, the agent leaves plan: a resume does not go back to it.
        says(&mut m, "acceptEdits");
        assert_eq!(
            (resumes(&mut m), m.mode_chip(&one).as_deref()),
            (Some(Permission::AcceptEdits), Some("accept edits"))
        );
        says(&mut m, "default");
        assert_eq!((resumes(&mut m), m.mode_chip(&one).as_deref()), (Some(Permission::Manual), Some("manual")));
        // One that asks nothing (a routine's) is said, never kept nor offered.
        says(&mut m, "bypassPermissions");
        assert_eq!((resumes(&mut m), m.mode_chip(&one).as_deref()), (Some(Permission::Manual), Some("bypass")));
        // On its way out (a handover, a restart): none for the next one to start in.
        m.switching.push(one.clone());
        assert_eq!((m.mode_chip(&one), m.update(Action::TalkPermission { mode: Permission::Auto })), (None, vec![]));
        m.switching.clear();
        // An adopted session's pick is its task's.
        let session = Subject::Session { runner: "claude".into(), id: "s".into() };
        m.keep_permission(&session, Permission::Plan);
        m.chat_moves(&session, &one);
        assert_eq!((m.picked_permission(&one), m.picked_permission(&session)), (Some(Permission::Plan), None));
        // Its agent ended: nothing to switch.
        m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        assert_eq!((m.mode_chip(&one), m.update(Action::TalkPermission { mode: Permission::Auto })), (None, vec![]));
    }

    /// A Codex turn ends in the mode it began in: the chip says what waits. The pick is kept at once.
    #[test]
    fn a_codex_agents_mode_picked_mid_turn_waits_for_its_next() {
        use crate::agents::Permission::{Auto, Plan};
        let mut m = two_live();
        let (one, id) = (first(&m), m.tasks.list[0].id);
        m.tasks.link(id, crate::sessions::Link { runner: "codex".into(), id: "s".into(), state: None });
        assert_eq!(m.runner_of(&one), Some(crate::runner::RunnerId::Codex));
        let says = |m: &mut Model, mode: &str| {
            events(m, &one, vec![Event::Started { session: None, model: None, mode: Some(mode.into()) }]);
        };
        says(&mut m, "auto");
        events(&mut m, &one, vec![Event::TurnStarted]);
        let set = |mode| vec![Effect::AgentSetPermission { task: one.clone(), mode }];
        assert_eq!(m.update(Action::TalkPermission { mode: Plan }), set(Plan));
        assert_eq!(
            (m.mode_chip(&one).as_deref(), m.tasks.get(id).unwrap().permission),
            (Some("auto → plan"), Some(Plan))
        );
        // What it says of older picks is not it.
        says(&mut m, "plan");
        says(&mut m, "auto");
        assert_eq!(m.tasks.get(id).unwrap().permission, Some(Plan));
        m.update(Action::TalkPermission { mode: Plan });
        m.update(Action::RowMenu { row: crate::row_menu::MenuOf::Permission(one.clone()), dots: None, keys: true });
        let page = crate::chat_page::model_menu(&m, &one).expect("the page's menu");
        let marks: Vec<_> = page.rows.iter().map(|row| (row.on, row.next)).collect();
        assert_eq!(marks, [(false, false), (false, false), (false, true), (true, false)]);
        assert_eq!(page.foot, "From the next turn");
        assert_eq!(page.rows[2].name, "plan");
        assert_eq!(m.menu_label(crate::row_menu::Item::Permission(2)), "plan · next turn");
        // Taken back: nothing waits.
        assert_eq!(m.update(Action::TalkPermission { mode: Auto }), set(Auto));
        assert_eq!(m.mode_chip(&one).as_deref(), Some("auto"));
        m.update(Action::TalkPermission { mode: Plan });
        says(&mut m, "plan");
        events(&mut m, &one, vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        assert_eq!((m.mode_chip(&one).as_deref(), m.tasks.get(id).unwrap().permission), (Some("plan"), Some(Plan)));
    }

    /// The owner: "specify effort in ottospace". The effort menu beside the model's: the task keeps
    /// the level; idle on its session, its agent goes on at it now; mid-turn, from its next start.
    #[test]
    fn the_effort_menu_keeps_a_level_and_its_agent_goes_on_at_it() {
        use crate::row_menu::{Item, MenuOf};
        let mut m = two_live();
        let one = first(&m);
        let id = m.tasks.list[0].id;
        let levels = ["low", "medium", "high", "xhigh", "max"];
        assert_eq!(
            (m.talk_efforts(&one), m.effort_chip(&one)),
            (levels.map(String::from).to_vec(), Some("effort".into()))
        );
        m.update(Action::RowMenu { row: MenuOf::Effort(one.clone()), dots: None, keys: true });
        let items = m.row_menu().map(|(_, items)| items).unwrap_or_default();
        assert_eq!(items, (0..6).map(Item::Effort).collect::<Vec<_>>());
        let labels: Vec<String> = items.iter().map(|item| m.menu_label(*item)).collect();
        assert_eq!(labels, ["✓ Default · the CLI's", "low", "medium", "high", "xhigh", "max"]);
        // The page draws it as the native menu, its foot when a pick takes effect.
        let page = crate::chat_page::model_menu(&m, &one).expect("the page's menu");
        assert_eq!(
            (page.head, page.rows[0].name.as_str(), page.rows[0].on, page.foot),
            ("Effort", "Default · the CLI's", true, "From its next start")
        );
        // No session yet: kept for its start, nothing ended.
        assert_eq!(m.update(Action::RowMenuChoose { index: Some(2) }), []);
        assert_eq!(
            (m.tasks.get(id).and_then(|t| t.effort.clone()), m.effort_chip(&one)),
            (Some("medium".into()), Some("default → medium".into()))
        );
        // A client's, or a level its model does not take: nothing.
        let high = Action::TalkEffort { effort: Some("high".into()) };
        assert_eq!(m.refusal(&high, Origin::Socket), Some(super::USERS_ALONE));
        assert_eq!(m.update(Action::TalkEffort { effort: Some("ultra".into()) }), []);
        // On its session and idle: it ends, then goes on with it at the level.
        let session = "8f14e45f-ceea-467f-a8d3-0242ac130003".to_string();
        m.tasks.link(id, crate::sessions::Link { runner: "claude".into(), id: session.clone(), state: None });
        // A terminal's turn is not seen: from its next start, never a stop.
        let live = |m: &mut Model, on: bool| m.chat_mut(&one).map(|chat| chat.transcript.live = on);
        live(&mut m, false);
        assert!(!m.effort_now(&one));
        live(&mut m, true);
        assert_eq!(m.update(high), [Effect::StopAgent { task: one.clone() }]);
        let resumed = m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        let effort = |start: &crate::agents::Start| start.effort().map(String::from);
        let started: Vec<_> = resumed
            .iter()
            .filter_map(|e| match e {
                Effect::StartAgent { start, .. } => Some(effort(start)),
                _ => None,
            })
            .collect();
        assert_eq!(started, [Some("high".to_string())]);
        // Default again: the worker's level (`default_effort`).
        m.update(Action::SetAgents {
            claude: None,
            codex: None,
            default: None,
            effort: Some("max".into()),
            shows: View::Native,
        });
        m.update(Action::TalkEffort { effort: None });
        assert_eq!(m.agent_start(&one).map(|(start, _)| effort(&start)), Some(Some("max".into())));
    }

    /// #1340: a level picked mid-turn, picked again once idle, is gone on at; one that already runs
    /// restarts nothing. The chip says the level that runs, then the one its next start takes.
    #[test]
    fn an_effort_pick_is_held_against_the_level_the_agent_runs_at() {
        let mut m = two_live();
        let one = first(&m);
        let id = m.tasks.list[0].id;
        let session = "8f14e45f-ceea-467f-a8d3-0242ac130003".to_string();
        m.tasks.link(id, crate::sessions::Link { runner: "claude".into(), id: session, state: None });
        let pick = |level: Option<&str>| Action::TalkEffort { effort: level.map(String::from) };
        let turn = |m: &mut Model, on: bool| {
            let over = Event::TurnFinished { outcome: Outcome::Completed };
            events(m, &one, vec![if on { Event::TurnStarted } else { over }]);
        };
        let chip = |m: &Model| m.effort_chip(&one).unwrap_or_default();
        let stop = [Effect::StopAgent { task: one.clone() }];
        assert_eq!(chip(&m), "effort");
        turn(&mut m, true);
        assert_eq!((m.update(pick(Some("high"))), chip(&m)), (vec![], "default → high".into()));
        // The same level again, now idle: it goes on at it.
        turn(&mut m, false);
        assert_eq!(m.update(pick(Some("high"))), stop);
        m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        m.update(Action::AgentStarted { task: one.clone(), session: None, at: 2 }.sent_by(Origin::System));
        assert_eq!(chip(&m), "high");
        assert_eq!(m.update(pick(Some("high"))), [], "it runs at it");
        // Another mid-turn, then the one that runs: taken back, nothing stopped.
        turn(&mut m, true);
        m.update(pick(None));
        assert_eq!(chip(&m), "high → default");
        turn(&mut m, false);
        assert_eq!((m.update(pick(Some("high"))), chip(&m)), (vec![], "high".into()));
        // A model waiting for the turn's end that does not take the level picked: the chip says what
        // its next start is given.
        turn(&mut m, true);
        m.update(pick(Some("max")));
        let found = |id: &str, efforts: &[&str]| crate::agents::Found {
            id: id.into(),
            efforts: efforts.iter().map(|level| level.to_string()).collect(),
        };
        let claude =
            vec![found("claude-opus-5-6", &["low", "high", "max"]), found("claude-sonnet-5-6", &["low", "high"])];
        let read =
            Action::ModelsRead { asked: m.models_asked, models: vec![(crate::runner::RunnerId::Claude, claude)] };
        m.update(read.sent_by(Origin::System));
        assert_eq!(chip(&m), "high → max");
        m.update(Action::TalkModel { model: "claude-sonnet-5-6".into() });
        assert_eq!(chip(&m), "high → default");
        let exited = m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        assert_eq!(exited, []);
        assert_eq!(m.agent_start(&one).and_then(|(start, _)| start.effort().map(String::from)), None);
    }

    /// A model picked for a saved agent's task rewrites its tag; its persona keeps its row and
    /// instructions. A task filed before personas were kept gets its saved agent as its persona.
    #[test]
    fn a_model_pick_keeps_a_saved_agents_task_its_persona() {
        let mut m = two_live();
        let saved = vec![crate::agents::Saved::new("bob".into(), Some("claude"), None, "Be Bob.")];
        m.update(Action::SetSavedAgents { saved, dir: None }.sent_by(Origin::System));
        let one = first(&m);
        let id = m.tasks.list[0].id;
        // As filed before personas were kept: `@bob`, no persona.
        m.tasks.set_agent(id, "bob".into());
        let model = Some("claude-opus-5-5".into());
        events(&mut m, &one, vec![Event::Started { session: None, model, mode: None }]);
        m.update(Action::TalkModel { model: "claude-haiku-5-5".into() });
        let task = m.tasks.get(id).expect("the task");
        assert_eq!((task.agent.as_deref(), task.persona.as_deref()), (Some("claude-haiku-5-5"), Some("bob")));
        assert_eq!(m.task_instructions(id).as_deref(), Some("Be Bob."));
        // A new session (its file gone) starts on the pick, with Bob's instructions.
        match m.agent_start(&one).map(|(start, _)| start) {
            Some(crate::agents::Start::New(launch)) => {
                assert_eq!(
                    (launch.model.as_deref(), launch.instructions.as_deref()),
                    (Some("claude-haiku-5-5"), Some("Be Bob."))
                )
            }
            other => panic!("a new session, not {other:?}"),
        }
        let bob = m.personas().into_iter().find(|p| p.name == "bob").expect("bob's row");
        assert_eq!(bob.tasks, [id]);
    }

    /// A model picked while a turn runs waits for its end: the turn goes on as it began, and the
    /// agent switches before the next message goes.
    #[test]
    fn a_model_picked_mid_turn_switches_at_the_turns_end() {
        let mut m = two_live();
        let one = first(&m);
        let model = Some("claude-opus-5-5".into());
        events(&mut m, &one, vec![Event::Started { session: None, model, mode: None }]);
        typed(&mut m, "go");
        m.update(Action::TalkSend);
        events(&mut m, &one, vec![Event::TurnStarted]);
        let haiku = "claude-haiku-5-5".to_string();
        assert_eq!(m.update(Action::TalkModel { model: haiku.clone() }), [], "not mid-turn");
        assert_eq!(m.chat(&one).and_then(|chat| chat.model_next.clone()), Some(haiku.clone()));
        // The menu says it waits: the page's foot, the native label.
        m.update(Action::RowMenu { row: crate::row_menu::MenuOf::Model(one.clone()), dots: None, keys: true });
        let menu = crate::chat_page::model_menu(&m, &one).expect("the menu");
        // After the worker's row.
        assert_eq!((menu.foot, menu.rows[4].next, menu.rows[2].on), ("From the next turn", true, true));
        assert_eq!(m.menu_label(crate::row_menu::Item::Model(3)), "claude · haiku-5.5 · next turn");
        m.update(Action::RowMenuClose);
        typed(&mut m, "next");
        m.update(Action::TalkSend);
        let ended = events(&mut m, &one, vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        let switched = Effect::AgentSetModel { task: one.clone(), model: haiku };
        assert_eq!(ended, [switched, Effect::AgentSend { task: one.clone(), text: "next".into() }]);
        assert_eq!(m.chat(&one).and_then(|chat| chat.model_next.clone()), None);
    }

    /// A pick mid-turn: taken back by the one it runs on; switched by an end with the next start in
    /// its batch; kept for the resume when the agent ends first.
    #[test]
    fn a_model_picked_mid_turn_is_taken_back_switched_once_or_kept_for_the_resume() {
        let mut m = two_live();
        let one = first(&m);
        let model = Some("claude-opus-5-5".into());
        events(&mut m, &one, vec![Event::Started { session: None, model, mode: None }]);
        let (opus, haiku) = ("claude-opus-5-5".to_string(), "claude-haiku-5-5".to_string());
        let id = m.tasks.list[0].id;
        let tag = |m: &Model| m.tasks.get(id).and_then(|task| task.agent.clone());
        let before = tag(&m);
        let turn = |m: &mut Model| drop(events(m, &one, vec![Event::TurnStarted]));
        let end = Event::TurnFinished { outcome: Outcome::Completed };
        turn(&mut m);
        m.update(Action::TalkModel { model: haiku.clone() });
        assert_eq!(m.model_chip(&one, "opus-5.5"), "worker · opus-5.5 → haiku-5.5");
        assert_eq!(m.update(Action::TalkModel { model: opus.clone() }), []);
        assert_eq!((m.chat(&one).and_then(|chat| chat.model_next.clone()), tag(&m)), (None, before.clone()));
        assert_eq!(events(&mut m, &one, vec![end.clone()]), [], "taken back");
        turn(&mut m);
        m.update(Action::TalkModel { model: haiku.clone() });
        let switched = Effect::AgentSetModel { task: one.clone(), model: haiku.clone() };
        assert_eq!(events(&mut m, &one, vec![end.clone(), Event::TurnStarted]), [switched]);
        assert_eq!(tag(&m), Some(haiku.clone()));
        let sonnet = "claude-sonnet-5-5".to_string();
        m.update(Action::TalkModel { model: sonnet.clone() });
        m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        assert_eq!((m.chat(&one).and_then(|chat| chat.model_next.clone()), tag(&m)), (None, Some(sonnet)));
    }

    #[test]
    fn a_new_session_shows_its_first_prompt() {
        let m = two_live();
        let shapes = m.chat(&first(&m)).map(|chat| chat.transcript.summary().entries);
        assert!(matches!(shapes.as_deref(), Some([crate::transcript::Shape::User { .. }])), "{shapes:?}");
    }

    #[test]
    fn esc_interrupts_a_turn_and_leaves_an_idle_one() {
        let mut m = two_live();
        let one = first(&m);
        typed(&mut m, "go");
        m.update(Action::TalkSend);
        assert_eq!(m.update(Action::TalkEscape), [Effect::AgentInterrupt { task: one.clone() }]);
        assert_eq!(m.update(Action::TalkInterrupt.sent_by(Origin::Socket)), []);
        assert_eq!(m.update(Action::TalkInterrupt), [Effect::AgentInterrupt { task: one.clone() }]);
        events(&mut m, &one, vec![Event::TurnFinished { outcome: Outcome::Interrupted }]);
        m.update(Action::TalkEscape);
        assert!(m.talk.as_ref().is_some_and(|talk| !talk.keys), "idle: Esc leaves to the workspace");
    }

    /// A held key goes on through a question's rows and tabs, and answers nothing.
    #[test]
    fn only_a_questions_cursor_and_tabs_repeat() {
        let card = super::CardId { of: Subject::Task(1), run: 0, ticket: 1 };
        let repeats = |key: &str| {
            let held = |what| matches!(what, Key::Act(action) if action.repeats());
            (
                held(super::ask_key(key, Default::default(), &card, false)),
                held(super::key(key, Default::default(), Some(&card))),
            )
        };
        for go in ["up", "down", "j", "k", "tab"] {
            assert_eq!(repeats(go), (true, false), "{go}");
        }
        for once in ["enter", "space", "1", "escape", "a", "d", "s", "m"] {
            assert_eq!(repeats(once), (false, false), "{once}");
        }
    }

    /// A card blocks its own conversation's composer only; answers go to the one shown; a cut
    /// card is not allowed until opened; a Deny may carry the user's words.
    #[test]
    fn a_card_belongs_to_its_conversation() {
        let mut m = two_live();
        let (one, two) = (first(&m), second(&m));
        typed(&mut m, "go");
        m.update(Action::TalkSend);
        events(&mut m, &one, vec![Event::TurnStarted, card(1, true)]);
        assert!(!m.talk_typing(), "the card has the keys");
        assert_eq!(m.tasks.get(one.task().unwrap_or_default()).map(|t| t.state), Some(State::NeedsYou));
        // The other conversation, shown mid-stream: its composer is free, and answers are its own.
        m.update(Action::TaskTalk { id: m.tasks.list[1].id });
        m.update(Action::TalkKeys { on: true });
        assert!(m.talk_typing());
        assert_eq!(m.update(Action::TalkAnswer { card: m.card_id(&two, 1), allow: false }), [], "no card here");
        typed(&mut m, "draft two");
        events(&mut m, &one, vec![Event::TextDelta { text: Text::new("more") }]);
        m.update(Action::TaskTalk { id: m.tasks.list[0].id });
        m.update(Action::TalkKeys { on: true });
        assert_eq!(m.chat(&two).map(|chat| chat.draft.text()), Some("draft two"), "its draft is kept");
        assert_eq!(m.update(Action::TalkAnswer { card: m.card_id(&one, 1), allow: true }), [], "cut: Show all first");
        assert_eq!(m.update(Action::TalkExpand { card: m.card_id(&one, 1) }.sent_by(Origin::Socket)), []);
        assert_eq!(m.update(Action::TalkAnswer { card: m.card_id(&one, 1), allow: true }.sent_by(Origin::Socket)), []);
        // Show all and Allow for another card than the one shown do nothing.
        assert_eq!(m.update(Action::TalkExpand { card: m.card_id(&one, 2) }), []);
        // Opened whole, a key waits for its paint; one never cut is drawn whole already (below).
        let look = |m: &Model| m.chat(&one).and_then(super::Chat::card_look);
        assert_eq!(look(&m), Some((m.card_id(&one, 1), false)));
        m.update(Action::TalkExpand { card: m.card_id(&one, 1) });
        assert_eq!(look(&m), Some((m.card_id(&one, 1), true)));
        let allowed = Effect::AgentAnswer { task: one.clone(), ticket: 1, allow: true, message: None };
        assert_eq!(m.update(Action::TalkAnswer { card: m.card_id(&one, 1), allow: true }), [allowed]);
        assert_eq!(m.update(Action::TalkAnswer { card: m.card_id(&one, 1), allow: true }), [], "answered once");
        typed(&mut m, "half a thought");
        events(&mut m, &one, vec![card(2, false)]);
        m.update(Action::TalkExpand { card: m.card_id(&one, 2) });
        assert_eq!(m.chat(&one).and_then(super::Chat::card_look), Some((m.card_id(&one, 2), false)));
        m.update(Action::TalkDenyNote { card: m.card_id(&one, 2) });
        assert!(m.talk_typing());
        typed(&mut m, "use git diff");
        assert!(m.field_hidden(), "the Deny's words are never in the state");
        let denied =
            Effect::AgentAnswer { task: one.clone(), ticket: 2, allow: false, message: Some("use git diff".into()) };
        assert_eq!(m.update(Action::TalkAnswer { card: m.card_id(&one, 2), allow: false }), [denied]);
        // The Deny's words were the card's: the composer's draft is as it was.
        assert_eq!(m.chat(&one).map(|chat| (chat.draft.text(), chat.deny)), Some(("half a thought", false)));
    }

    /// A card the CLI withdrew takes its answer and its Deny's message with it: the next card gets neither.
    #[test]
    fn an_answer_for_a_withdrawn_card_reaches_no_other() {
        let mut m = two_live();
        let one = first(&m);
        typed(&mut m, "go");
        m.update(Action::TalkSend);
        events(&mut m, &one, vec![card(1, false), card(2, false)]);
        m.update(Action::TalkDenyNote { card: m.card_id(&one, 1) });
        typed(&mut m, "not that");
        events(&mut m, &one, vec![Event::PermissionClosed { ticket: 1 }]);
        assert!(m.chat(&one).is_some_and(|chat| !chat.deny), "the message was for the withdrawn card");
        assert_eq!(m.update(Action::TalkAnswer { card: m.card_id(&one, 1), allow: true }), []);
        assert_eq!(m.chat(&one).map(|chat| chat.transcript.cards.len()), Some(1));
    }

    /// The bug of 0.1.0: "plan my week ~/notes folder" was filed as "plan my week folder", and
    /// the agent was asked that alone. The `/path` stays in the title it is asked (#131).
    #[test]
    fn a_path_the_line_names_is_in_what_the_agent_is_asked() {
        let mut m = Model::default();
        m.update(Action::SetAgents {
            claude: Some(vec![]),
            codex: Some(vec![]),
            default: None,
            effort: None,
            shows: View::Native,
        });
        let found = crate::compose::PathFound { typed: "~/notes".into(), resolved: "/Users/me/notes".into() };
        let known = crate::compose::Known { paths: vec![found], ..Default::default() };
        let line = "plan my week ~/notes folder".to_string();
        m.update(Action::TaskFromLine { line, known, open: false, body: None, by: None });
        let task = m.tasks.list[0].id;
        assert_eq!(m.tasks.list[0].title, "plan my week ~/notes folder");
        // The user's checkout of ottospace: the guidance names it.
        let facts = crate::bug::RepoFacts { path: "/code/ottospace".into(), exists: true, git: true };
        m.update(Action::BugRepo { facts: Some(facts) }.sent_by(Origin::System));
        let effects = started(&mut m, Action::TaskTalk { id: task });
        let launch = effects.iter().find_map(|effect| match effect {
            Effect::StartAgent { start: crate::agents::Start::New(launch), .. } => Some(launch),
            _ => None,
        });
        let Some(launch) = launch else { panic!("{effects:?}") };
        assert_eq!(launch.title, "plan my week ~/notes folder");
        m.update(Action::AgentStarted { task: Subject::Task(task), session: None, at: 1 }.sent_by(Origin::System));
        let shown = m.chat(&Subject::Task(task)).and_then(|chat| chat.transcript.items().next().cloned());
        let asked = shown.and_then(|item| match item.entry {
            crate::transcript::Entry::User { text, .. } => Some(text.text().to_string()),
            _ => None,
        });
        assert_eq!(asked.as_deref(), Some("plan my week ~/notes folder"), "the user's own words");
        let added = m.chat(&Subject::Task(task)).and_then(|chat| chat.added.clone()).expect("what Taloplex added");
        assert_eq!(
            (added.via, added.tools.len(), added.briefed),
            (crate::agents::Via::Server, crate::agents::MCP_TOOLS.len(), false)
        );
        assert_eq!(added.guidance, Some(crate::agents::mcp_instructions(Some("/code/ottospace"))));
    }

    /// The bug of 0.1.0: each click on an ended task started it again, its prompt and "ended"
    /// added each time. A click shows it; Resume session (`TalkStart`) goes on with it once: a
    /// session never written starts afresh with its prompt, once; one written is resumed with none.
    #[test]
    fn selecting_an_ended_conversation_only_shows_it_and_resume_is_explicit() {
        let mut m = two_live();
        let one = first(&m);
        let id = one.task().unwrap_or_default();
        let link = crate::sessions::Link {
            runner: "claude".into(),
            id: "8f14e45f-ceea-467f-a8d3-0242ac130003".into(),
            state: None,
        };
        m.tasks.link(id, link.clone());
        events(&mut m, &one, vec![Event::Exited { code: Some(0), signal: None, details: false }]);
        m.update(Action::SessionMissing { task: id, id: link.id.clone() }.sent_by(Origin::System));
        m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        let entries = |m: &Model| m.chat(&one).map(|chat| chat.transcript.items().len());
        let before = entries(&m);
        for _ in 0..3 {
            assert_eq!(m.update(Action::TaskTalk { id }), []);
            assert_eq!(m.update(Action::TaskTalk { id: m.tasks.list[1].id }), []);
            assert_eq!(m.update(Action::TaskTalk { id: m.tasks.list[0].id }), []);
        }
        assert_eq!((entries(&m), m.agent_runs(&one), m.talk_resumes()), (before, false, Some(false)));
        // Never written: a new session, its prompt once.
        let effects = m.update(Action::TalkStart);
        assert!(
            matches!(&effects[..], [Effect::StartAgent { start: crate::agents::Start::New(_), .. }]),
            "{effects:?}"
        );
        assert_eq!(m.update(Action::TalkStart.sent_by(Origin::Socket)), []);
        m.update(Action::AgentStarted { task: one.clone(), session: None, at: 2 }.sent_by(Origin::System));
        assert_eq!(entries(&m), before.map(|n| n + 1), "the prompt, once");
        // Written: resumed, nothing sent again.
        let link_id = link.id.clone();
        m.tasks.link(id, link);
        events(&mut m, &one, vec![Event::Exited { code: Some(0), signal: None, details: false }]);
        m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        assert_eq!(m.talk_resumes(), Some(true));
        // Not listed: where it started is read first, then it is gone on with.
        assert!(matches!(&m.update(Action::TalkStart)[..], [Effect::ReadSession { .. }]));
        let read = Action::SessionRead { runner: "claude".into(), id: link_id.clone(), found: None, past: Vec::new() };
        let effects = m.update(read.sent_by(Origin::System));
        assert!(matches!(&effects[..], [Effect::StartAgent { start: crate::agents::Start::Resume { .. }, .. }]));
        let shown = entries(&m);
        m.update(Action::AgentStarted { task: one.clone(), session: None, at: 3 }.sent_by(Origin::System));
        let users = m
            .chat(&one)
            .map(|c| c.transcript.items().filter(|i| matches!(i.entry, crate::transcript::Entry::User { .. })).count());
        // Its end gives way to one divider that it resumed, its turns above; no prompt again.
        assert_eq!((entries(&m), users), (shown, Some(2)), "one divider in place of the end, no prompt");
        let last = m.chat(&one).and_then(|c| c.transcript.items().last()).map(|i| i.entry.clone());
        let divider = crate::transcript::Notice::Resumed {
            here: true,
            ended: Some(crate::transcript::End { code: Some(0), signal: None, by_user: false }),
        };
        assert_eq!(last, Some(crate::transcript::Entry::Notice(divider)));
    }

    /// The bug of 0.1.0: "say hello" after the agent ended went nowhere (the composer took no
    /// keys). Now ↵ goes on with the session and sends the message once it runs; a start that
    /// fails gives the message back; only the user's ↵.
    #[test]
    fn enter_in_an_ended_conversation_resumes_and_sends() {
        let mut m = two_live();
        let one = first(&m);
        let id = one.task().unwrap_or_default();
        let link = crate::sessions::Link {
            runner: "claude".into(),
            id: "8f14e45f-ceea-467f-a8d3-0242ac130003".into(),
            state: None,
        };
        m.tasks.link(id, link);
        m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        m.update(Action::TalkKeys { on: true });
        assert!(m.talk_typing() && m.field().is_some_and(|(of, _)| of == "talk"), "the composer takes keys");
        typed(&mut m, "say hello");
        assert_eq!(m.update(Action::TalkSend.sent_by(Origin::Socket)), []);
        assert!(matches!(&m.update(Action::TalkSend)[..], [Effect::ReadSession { .. }]));
        let read = Action::SessionRead {
            runner: "claude".into(),
            id: "8f14e45f-ceea-467f-a8d3-0242ac130003".into(),
            found: None,
            past: Vec::new(),
        };
        assert!(matches!(&m.update(read.sent_by(Origin::System))[..], [Effect::StartAgent { .. }]));
        // A start that failed: the words come back.
        m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        assert_eq!(m.chat(&one).map(|chat| chat.draft.text()), Some("say hello"));
        // The same when its read finds it at work elsewhere, or Stop comes first.
        m.update(Action::TalkSend);
        m.update(Action::TaskStop { id: one.clone() });
        assert_eq!(m.chat(&one).map(|chat| (chat.draft.text(), chat.queued.is_some())), Some(("say hello", false)));
        // Once it runs, the message goes.
        m.update(Action::TalkSend);
        let read = Action::SessionRead {
            runner: "claude".into(),
            id: "8f14e45f-ceea-467f-a8d3-0242ac130003".into(),
            found: None,
            past: Vec::new(),
        };
        m.update(read.sent_by(Origin::System));
        let sent = m.update(Action::AgentStarted { task: one.clone(), session: None, at: 3 }.sent_by(Origin::System));
        assert_eq!(sent, [Effect::AgentSend { task: one.clone(), text: "say hello".into() }]);
        assert!(m.chat(&one).is_some_and(|chat| chat.draft.text().is_empty() && chat.transcript.turn.is_some()));
    }

    /// A turn failed on the account's limit: Restart, the user's alone, ends the process, then the
    /// session goes on in a new one (where `agent_commands` picks an account). Not offered for
    /// another failure, once something was said since, nor while it stops.
    #[test]
    fn a_turn_failed_on_its_limit_restarts_its_session_in_a_new_process() {
        let mut m = two_live();
        let one = first(&m);
        let id = "8f14e45f-ceea-467f-a8d3-0242ac130003";
        let link = crate::sessions::Link { runner: "claude".into(), id: id.into(), state: None };
        m.tasks.link(one.task().unwrap_or_default(), link);
        let fail = |kind: &str| vec![Event::TurnFinished { outcome: Outcome::Failed { kind: kind.into() } }];
        events(&mut m, &one, fail("rate_limit"));
        assert!(!m.restart_offered(&one), "one account: nothing to switch to");
        assert!(m.restart_unset(&one), "says how to switch");
        m.account_switch.insert(crate::runner::RunnerId::Claude, "ja".into());
        events(&mut m, &one, fail("overloaded"));
        assert!(!m.restart_offered(&one), "not the account's limit");
        assert_eq!(m.update(Action::TalkRestart), []);
        events(&mut m, &one, fail("rate_limit"));
        assert!(m.restart_offered(&one));
        assert!(!m.restart_unset(&one), "offered, not explained");
        assert!(!m.restart_offered(&Subject::Task(m.tasks.list[1].id)), "only the one that failed");
        assert_eq!(m.update(Action::TalkRestart.sent_by(Origin::Socket)), [], "the user's alone");
        assert_eq!(m.update(Action::TalkRestart), [Effect::StopAgent { task: one.clone() }]);
        assert!(!m.restart_offered(&one), "once");
        assert_eq!(m.update(Action::TalkRestart), []);
        let resumed = m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        let again = matches!(&resumed[..], [Effect::StartAgent { start: crate::agents::Start::Resume { session, .. }, command: Some(command), .. }] if session == id && command == "ja claude");
        assert!(again, "{resumed:?}");
        assert_eq!(m.talk_view(&one), View::Native, "in the same view");
        m.update(Action::AgentStarted { task: one.clone(), session: None, at: 2 }.sent_by(Origin::System));
        assert!(!m.restart_offered(&one), "a new process has not failed");
        // A later turn that answered: no offer.
        events(&mut m, &one, fail("rate_limit"));
        let said = Event::Text { text: crate::transcript::Text::new("ok") };
        events(&mut m, &one, vec![said, Event::TurnFinished { outcome: Outcome::Completed }]);
        assert!(!m.restart_offered(&one), "answered since");
        // Failed again, then the user writes: the offer goes, the message is theirs to send.
        events(&mut m, &one, fail("rate_limit"));
        typed(&mut m, "go on");
        m.update(Action::TalkSend);
        assert!(!m.restart_offered(&one), "said since");
    }

    /// The shown conversation's limits are read at once, then every 2 minutes, by the clock alone;
    /// each conversation keeps its own process's reading, gone with that process.
    #[test]
    fn the_shown_conversations_limits_are_read_by_the_clock_and_are_its_own() {
        use crate::limits::{AGAIN_MS, EVERY_MS, STALE_MS, Window};
        let mut m = two_live();
        let one = m.talk.as_ref().map(|talk| talk.task.clone()).expect("one shown");
        let read = Effect::AgentReadLimits { task: one.clone() };
        let ask = |m: &mut Model, now, origin| m.update(Action::LimitsAsk { now }.sent_by(origin));
        let figures = |m: &Model, now| -> Vec<String> {
            m.limits_shown(now).iter().flat_map(|s| &s.bars).map(|bar| bar.figure()).collect()
        };
        assert_eq!(figures(&m, 1), ["–", "–"], "both windows' places are held");
        assert_eq!(ask(&mut m, 1, Origin::User), []);
        assert_eq!(ask(&mut m, 1, Origin::Socket), []);
        assert_eq!(ask(&mut m, 1, Origin::System), [read.clone()]);
        assert_eq!(ask(&mut m, EVERY_MS, Origin::System), [], "not due");
        let window = |used| Window { mins: 300, used, resets: None };
        events(&mut m, &one, vec![Event::Windows { windows: vec![window(38)], whole: true }]);
        assert_eq!(figures(&m, 1), ["38%"]);
        assert_eq!(ask(&mut m, 1 + EVERY_MS, Origin::System), [read]);
        assert!(m.limits_shown(STALE_MS * 2).is_some_and(|shown| shown.stale));
        // Another conversation's reading is not this one's.
        let other = m.chats.iter().map(|chat| chat.subject.clone()).find(|s| *s != one).expect("two");
        events(&mut m, &other, vec![Event::Windows { windows: vec![window(90)], whole: true }]);
        assert_eq!(figures(&m, 1), ["38%"]);
        // Away and back: read again on show, but not when it was just read.
        m.update(Action::PaneTabNew.sent_by(Origin::User));
        for (back, reads) in [(EVERY_MS + AGAIN_MS, 0), (EVERY_MS + 2 * AGAIN_MS, 1)] {
            assert_eq!(m.limits_shown(back), None, "behind its pane's new tab");
            assert_eq!(ask(&mut m, back, Origin::System), []);
            m.update(Action::PaneTabStep { delta: 1 }.sent_by(Origin::User));
            assert_eq!(ask(&mut m, back, Origin::System).len(), reads);
            m.update(Action::PaneTabStep { delta: 1 }.sent_by(Origin::User));
        }
        m.update(Action::PaneTabStep { delta: 1 }.sent_by(Origin::User));
        // A new process, perhaps another account.
        m.chat_started(&one, false, &mut Vec::new());
        assert_eq!(figures(&m, 1), ["–", "–"]);
    }

    /// A turn on a worker whose link drops is not shown working: its row, sweep and chip say the machine
    /// is away; back, they say its work again. A task here is unmoved.
    #[test]
    fn a_turn_whose_machine_is_away_is_not_shown_working() {
        use crate::activity::Pulse;
        use crate::tasks::Group;
        use crate::workers::{Link, Worker, WorkerId};
        let mut m = two_live();
        let one = m.talk.as_ref().map(|talk| talk.task.clone()).expect("one shown");
        let id = one.task().expect("a task");
        m.update(Action::TalkToggle.sent_by(Origin::User));
        // The box its emptied place opened put aside.
        m.update(Action::ComposeEscape);
        events(&mut m, &one, vec![Event::TurnStarted]);
        let row = |m: &Model| m.task_row(m.tasks.get(id).unwrap(), Group::Running, 120_000);
        let was = row(&m);
        assert!(was.shimmer && m.working_sweeps(&one));
        m.workers = vec![Worker { id: WorkerId(9), ..crate::model::tests::sample_worker() }];
        m.workers[0].link = Link::Lost { since: 0 };
        assert!(m.working_sweeps(&one), "it runs here");
        m.tasks.set_machine(id, Some(WorkerId(9)));
        let topic = |m: &Model| m.remote_digest().into_iter().find(|(t, _)| *t == format!("conversation/{id}"));
        let phone = topic(&m);
        let away = row(&m);
        assert_eq!((away.live.as_deref(), away.thinking, away.shimmer), (Some("offline · 2m"), None, false));
        assert!(!m.working_sweeps(&one));
        assert_eq!(m.agent_chip().map(|c| (c.state, c.line)), Some((Pulse::Idle, "Waiting for atlas".into())));
        m.workers[0].link = Link::Up;
        assert_ne!(topic(&m), phone, "an open phone reads it again");
        assert_eq!((row(&m).thinking, row(&m).shimmer), (was.thinking, true));
    }

    /// A reply keeps that it was made on a machine, and the newest piece there was; one made here since does not.
    #[test]
    fn a_reply_keeps_where_it_was_made() {
        let mut m = two_live();
        let one = m.talk.as_ref().map(|talk| talk.task.clone()).expect("one shown");
        let id = one.task().expect("a task");
        let say = |m: &mut Model| {
            events(m, &one, vec![Event::Text { text: Text::new("said") }]);
            m.chat(&one).and_then(|chat| chat.transcript.items().last()).expect("a reply").there
        };
        assert_eq!(say(&mut m), None);
        m.tasks.set_machine(id, Some(crate::workers::WorkerId(9)));
        assert_eq!(say(&mut m), None, "the process here still speaks");
        m.chat_started(&one, true, &mut Vec::new());
        assert_eq!(say(&mut m), Some(0));
        m.tasks.set_machine(id, None);
        assert_eq!(say(&mut m), Some(0), "refused there: its last words are the machine's");
        m.chat_started(&one, true, &mut Vec::new());
        assert_eq!(say(&mut m), None);
        let made: Vec<_> = m.chat(&one).expect("its chat").transcript.items().map(|item| item.there).collect();
        assert!(made.contains(&Some(0)), "{made:?}");
    }

    /// A worker's conversation says its machine; it is asked only with its link up, by one new enough.
    #[test]
    fn a_workers_conversation_says_its_machine_and_is_asked_while_its_link_is_up() {
        use crate::workers::{Link, Worker, WorkerId};
        let mut m = two_live();
        let one = m.talk.as_ref().map(|talk| talk.task.clone()).expect("one shown");
        m.tasks.set_machine(one.task().expect("a task"), Some(WorkerId(9)));
        let atlas = Worker { id: WorkerId(9), name: "atlas".into(), ..crate::model::tests::sample_worker() };
        for (link, limits, asks, older) in
            [(Link::Lost { since: 1 }, true, 0, false), (Link::Up, false, 0, true), (Link::Up, true, 1, false)]
        {
            m.workers = vec![Worker { link, limits, ..atlas.clone() }];
            assert_eq!(m.update(Action::LimitsAsk { now: 1 }.sent_by(Origin::System)).len(), asks, "{link:?} {limits}");
            let shown = m.limits_shown(1).expect("its place is held");
            assert_eq!((shown.machine.as_deref(), shown.older), (Some("atlas"), older));
        }
        // It cannot say but by its turns: not asked again, until a new link, which needs one ask.
        events(&mut m, &one, vec![Event::Windows { windows: Vec::new(), whole: true }]);
        let ask = |m: &mut Model| m.update(Action::LimitsAsk { now: u64::MAX }.sent_by(Origin::System)).len();
        assert_eq!(ask(&mut m), 0);
        let hello = crate::workers::Said::Hello {
            access: Default::default(),
            levels: true,
            raises: None,
            moves: false,
            gives: true,
            os: atlas.os,
            arch: atlas.arch,
            runners: atlas.runners,
            aliases: atlas.aliases,
            policy_rev: 1,
            offline_limit: 0,
            limits: true,
        };
        let worker = WorkerId(9);
        m.update(Action::WorkerSaid { worker, said: hello }.sent_by(Origin::Worker(worker)));
        assert_eq!((ask(&mut m), ask(&mut m)), (1, 0));
    }

    /// A turn its limit refused, the reset known: Resume, the user's alone, sends `continue` a minute
    /// after the reset, once, as the system. Cancel, a message of the user's or another account
    /// drops it; with no reading, none is offered.
    #[test]
    fn a_turn_failed_on_its_limit_resumes_after_the_reset() {
        let mut m = two_live();
        let one = first(&m);
        let link = crate::sessions::Link {
            runner: "claude".into(),
            id: "8f14e45f-ceea-467f-a8d3-0242ac130003".into(),
            state: None,
        };
        m.tasks.link(one.task().unwrap_or_default(), link);
        let fail = || Event::TurnFinished { outcome: Outcome::Failed { kind: "rate_limit".into() } };
        let tick = |m: &mut Model, now: u64| m.update(Action::Tick { now }.sent_by(Origin::System));
        let continued = |effects: &[Effect]| {
            effects.iter().filter(|e| matches!(e, Effect::AgentSend { text, .. } if text == "continue")).count()
        };
        events(&mut m, &one, vec![fail()]);
        assert_eq!(m.resume_offered(&one), None, "no reading: no time to resume at");
        events(&mut m, &one, vec![Event::Limit { resets: Some(1_000_000) }, fail()]);
        assert_eq!(m.resume_offered(&one), Some(1_000_000));
        m.update(Action::TalkResume { on: true }.sent_by(Origin::Socket));
        assert_eq!(m.resuming(&one), None, "the user's alone");
        m.update(Action::TalkResume { on: true });
        assert_eq!((m.resuming(&one), m.resume_offered(&one)), (Some(1_060_000), None));
        m.update(Action::TalkResume { on: false });
        assert_eq!((m.resuming(&one), m.resume_offered(&one)), (None, Some(1_000_000)), "cancelled");
        m.update(Action::TalkResume { on: true });
        assert_eq!(continued(&tick(&mut m, 1_059_999)), 0, "not yet");
        assert!(m.due(1_060_000) && m.next_due().is_some_and(|at| at <= 1_060_000), "the shell's clock wakes for it");
        let read = m.update(Action::Tick { now: 1_060_000 }.sent_by(Origin::Socket));
        assert_eq!(continued(&read), 0, "a client's tick sends nothing");
        assert_eq!(continued(&tick(&mut m, 1_060_000)), 1);
        assert_eq!(continued(&tick(&mut m, 1_070_000)), 0, "once");
        assert_eq!(m.resuming(&one), None);
        // Limited again with no reading of its own: the old one's reset is not offered.
        events(&mut m, &one, vec![Event::TurnStarted, fail()]);
        assert_eq!(m.resume_offered(&one), None, "the last limit's reading");
        // Limited again; the user writes before the reset: their message goes, the resume does not.
        events(&mut m, &one, vec![Event::TurnStarted, Event::Limit { resets: Some(2_000_000) }, fail()]);
        m.update(Action::TalkResume { on: true });
        assert!(m.resuming(&one).is_some());
        typed(&mut m, "go on");
        m.update(Action::TalkSend);
        assert_eq!(continued(&tick(&mut m, 2_100_000)), 0, "said since");
        // Limited again; another account: no resume on this one's reset.
        events(&mut m, &one, vec![Event::TurnStarted, Event::Limit { resets: Some(3_000_000) }, fail()]);
        m.account_switch.insert(crate::runner::RunnerId::Claude, "ja".into());
        m.update(Action::TalkResume { on: true });
        assert!(m.resuming(&one).is_some());
        m.update(Action::TalkRestart);
        assert_eq!(m.resuming(&one), None);
        // The new process, perhaps another account: the old reading is not its.
        m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        m.update(Action::AgentStarted { task: one.clone(), session: None, at: 3 }.sent_by(Origin::System));
        events(&mut m, &one, vec![Event::TurnStarted, fail()]);
        assert_eq!(m.resume_offered(&one), None);
    }

    /// A message written while Restart's process ends is the new process's, sent once.
    #[test]
    fn a_message_during_a_restart_goes_to_the_new_process_once() {
        let mut m = two_live();
        let one = first(&m);
        let link = crate::sessions::Link {
            runner: "claude".into(),
            id: "8f14e45f-ceea-467f-a8d3-0242ac130003".into(),
            state: None,
        };
        m.tasks.link(one.task().unwrap_or_default(), link);
        m.account_switch.insert(crate::runner::RunnerId::Claude, "ja".into());
        events(&mut m, &one, vec![Event::TurnFinished { outcome: Outcome::Failed { kind: "rate_limit".into() } }]);
        assert_eq!(m.update(Action::TalkRestart), [Effect::StopAgent { task: one.clone() }]);
        typed(&mut m, "go on");
        assert_eq!(m.update(Action::TalkSend), [], "never to the process that stops");
        let exited = m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        let starts =
            exited.iter().filter(|e| matches!(e, Effect::StartAgent { .. } | Effect::ReadSession { .. })).count();
        assert_eq!(starts, 1, "{exited:?}");
        let again = m.update(Action::AgentStarted { task: one.clone(), session: None, at: 2 }.sent_by(Origin::System));
        assert_eq!(again, [Effect::AgentSend { task: one.clone(), text: "go on".into() }]);
    }

    /// Stop while a switch waits for the process to end: nothing starts after.
    #[test]
    fn a_stop_during_a_switch_starts_nothing_after() {
        let mut m = two_live();
        let one = first(&m);
        let link = crate::sessions::Link {
            runner: "claude".into(),
            id: "8f14e45f-ceea-467f-a8d3-0242ac130003".into(),
            state: None,
        };
        m.tasks.link(one.task().unwrap_or_default(), link);
        assert_eq!(m.update(Action::TalkView { shows: View::Terminal }), [Effect::StopAgent { task: one.clone() }]);
        m.update(Action::TaskStop { id: one.clone() });
        assert_eq!(m.update(Action::AgentExited { task: one }.sent_by(Origin::System)), []);
    }

    /// Chat → Terminal ends the native process first; the session goes on in the terminal once it is gone.
    #[test]
    fn a_switch_stops_one_process_then_resumes_in_the_other() {
        let mut m = two_live();
        let one = first(&m);
        let id = "8f14e45f-ceea-467f-a8d3-0242ac130003";
        let task = one.task().unwrap_or_default();
        // A task's own session id: as `AgentStarted` of a new Claude session links it.
        let link = crate::sessions::Link { runner: "claude".into(), id: id.into(), state: None };
        m.tasks.link(task, link);
        typed(&mut m, "go");
        m.update(Action::TalkSend);
        assert_eq!(m.update(Action::TalkView { shows: View::Terminal }), [], "not while a turn runs");
        events(&mut m, &one, vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        assert_eq!(m.update(Action::TalkView { shows: View::Terminal }.sent_by(Origin::Socket)), []);
        assert_eq!(m.update(Action::TalkView { shows: View::Terminal }), [Effect::StopAgent { task: one.clone() }]);
        let resumed = m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        assert!(
            matches!(&resumed[..], [Effect::StartAgent { start: crate::agents::Start::Resume { session, .. }, .. }] if session == id),
            "{resumed:?}"
        );
        assert_eq!(m.talk_view(&one), View::Terminal);
        m.update(Action::AgentStarted { task: one.clone(), session: None, at: 2 }.sent_by(Origin::System));
        assert!(m.chat(&one).is_some_and(|chat| !chat.transcript.live), "the terminal has it now");
        assert_eq!(m.update(Action::AgentExited { task: one }.sent_by(Origin::System)), [], "no switch: no restart");
    }
}
