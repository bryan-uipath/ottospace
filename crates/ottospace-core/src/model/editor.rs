//! Compose in the editor (⌃G): a conversation's draft, or the new-task box's line, in a file
//! viewer's editor with no pane and no file (`DRAFT`), in the drawer; a comment's words, in its inset. ⌃G or ⌘S puts its text back
//! in that same draft, never sent. Only the user opens it, types in it or closes it.

use super::{Effect, Mode, Model, PaneId, editing};
use crate::caret::Caret;
use crate::inline_input::InlineInput;
use crate::talk::Subject;
use crate::viewer::{Read, Shows, Viewer};

/// Why a client's ⌃G, or its move of the keyboard to or from the editor, is refused.
pub const USERS_ALONE: &str = "only the user opens their editor on a message";
/// Why a client's key reaches nothing while the editor has the keyboard.
pub const TYPES_ALONE: &str = "only the user types into their editor";

/// The editor's place among the viewers: no pane has this id, so what is a pane's (its tab, its
/// comments, its file) finds none.
pub const DRAFT: PaneId = PaneId::MAX;
/// Its text's place among the files' texts: no file's real path is empty.
pub(super) const DRAFT_FILE: &str = "";

/// The fewest terminal columns the drawer has while it shows the editor: narrower, it widens.
pub const COLUMNS: usize = 60;

/// What the editor edits.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A conversation's composer draft.
    Chat(Subject),
    /// The new-task box's line, in the drawer.
    Compose,
    /// The comment being typed (`inline_input`), in its inset.
    Comment,
}

/// The editor that is open, one at a time.
#[derive(Clone, Debug, PartialEq)]
pub struct Editing {
    pub target: Target,
    /// What the editor was given: the same text back changes nothing.
    pub given: String,
    /// What it was given held a btw answer (`Chat::untrusted`) or a client's words
    /// (`Model::compose_theirs`): so does what it gives back.
    pub untrusted: bool,
    /// The box held a task's brief: so does what it gives back.
    brief: Option<super::new_brief::NewBrief>,
}

impl Model {
    /// What ⌃G edits now: the new-task box that has the keyboard, else the shown composer that
    /// takes a message, while no card waits.
    fn editor_target(&self) -> Option<Target> {
        if self.compose_modal() && self.mode() == Mode::Compose {
            return Some(Target::Compose);
        }
        let chat = self.shown_draft_chat().filter(|chat| chat.transcript.cards.is_empty() && !chat.deny)?;
        Some(Target::Chat(chat.subject.clone()))
    }

    /// True if the editor runs on this conversation's draft: its composer takes no typing.
    pub fn edits(&self, subject: &Subject) -> bool {
        self.editing.as_ref().is_some_and(|editing| editing.target == Target::Chat(subject.clone()))
    }

    /// True if the editor runs on the new-task box's line, open in the drawer.
    pub fn edits_compose(&self) -> bool {
        self.compose_modal() && self.editing.as_ref().is_some_and(|editing| editing.target == Target::Compose)
    }

    /// True if the editor runs on the comment being typed.
    pub fn edits_comment(&self) -> bool {
        self.editing.as_ref().is_some_and(|editing| editing.target == Target::Comment)
            && matches!(self.inline_input, Some(InlineInput::Comment { tall: true, .. }))
    }

    /// The editor is drawn: in the drawer, or in a comment's inset.
    pub fn editor_drawn(&self) -> bool {
        self.editor_shown() || self.edits_comment()
    }

    /// The conversation still keeps a draft: its transcript is here, and its task is not dismissed.
    fn keeps_draft(&self, subject: &Subject) -> bool {
        self.chat(subject).is_some() && subject.task().is_none_or(|id| self.tasks.there(id).is_some())
    }

    /// The drawer shows the editor in place of what it edits: the new-task box is open, or the
    /// conversation shown is the one it edits (or its own is gone, so it is not lost from view).
    pub fn editor_shown(&self) -> bool {
        let Some(editing) = &self.editing else { return false };
        match &editing.target {
            Target::Compose => self.compose_modal(),
            Target::Comment => false,
            // The new-task box takes the drawer over any conversation.
            Target::Chat(_) if self.compose.is_some() || self.welcome() => false,
            Target::Chat(subject) => {
                let open = self.talk.as_ref().filter(|talk| talk.open);
                open.is_some_and(|talk| self.lane(&talk.task) == *subject || !self.keeps_draft(subject))
            }
        }
    }

    /// The editor has the keyboard: keys go to it, never to the composer, a card or a comment's field.
    pub fn editor_keys(&self) -> bool {
        let Some(editing) = &self.editing else { return false };
        let mode = match editing.target {
            Target::Compose => Mode::Compose,
            Target::Chat(_) => Mode::Talk,
            Target::Comment => Mode::Inline,
        };
        // The slot dialog's title words take the keys over all else (`Model::field`); the cookie import's filter over it.
        self.editor_drawn() && self.mode() == mode && self.slot_words().is_none() && self.cookie_import.is_none()
    }

    /// What the toast says of the last text the editor gave back, until dismissed (its card's time up too).
    pub fn editor_note(&self) -> Option<&str> {
        self.editor_note.as_ref().map(|(text, _)| text.as_str())
    }

    /// ⌃G: the editor on what the user writes; with the keyboard in it, its text back in the draft.
    /// Open without the keyboard: that goes to it, if the drawer shows it; else the user is told
    /// where it is.
    pub(super) fn editor_open(&mut self, effects: &mut Vec<Effect>) {
        if self.editor_keys() {
            return self.editor_done(effects);
        }
        if self.editing.is_some() {
            if !self.editor_shown() {
                let text = "your editor is open on another message: finish it there first".into();
                return effects.push(Effect::Notice { text });
            }
            if self.editing.as_ref().is_some_and(|editing| matches!(editing.target, Target::Chat(_))) {
                self.talk_keys(true, effects);
            }
            return;
        }
        if let Some(target) = self.editor_target() {
            self.editor_start(target, effects);
        }
    }

    /// Typed in on a comment: on show again, had its file been scrolled off it.
    pub(super) fn editor_typed(&mut self, effects: &mut Vec<Effect>) {
        if self.edits_comment() {
            self.comment_typed(effects);
        }
    }

    /// The comment the editor was on is gone: so is the editor.
    pub(super) fn settle_editor(&mut self, effects: &mut Vec<Effect>) {
        if self.editing.as_ref().is_some_and(|editing| editing.target == Target::Comment) && !self.edits_comment() {
            self.editor_done(effects);
        }
    }

    pub(super) fn editor_start(&mut self, target: Target, effects: &mut Vec<Effect>) {
        let chat = matches!(target, Target::Chat(_));
        // A brief still being written would go under the editor's text, and be lost with it.
        if target == Target::Compose && self.brief_waits() {
            self.brief_from_chat();
        }
        let brief = self.compose_brief.clone().filter(|_| target == Target::Compose);
        let (given, untrusted) = match &target {
            Target::Compose => (self.compose_line().cloned().unwrap_or_default(), self.compose_theirs),
            Target::Chat(subject) => {
                self.chat(subject).map(|chat| (chat.draft.text().to_string(), chat.untrusted)).unwrap_or_default()
            }
            Target::Comment => {
                (self.field_of("comment").map(|field| field.text().to_string()).unwrap_or_default(), false)
            }
        };
        self.editor_view(&given);
        self.editing = Some(Editing { target, given, untrusted, brief });
        self.editor_note = None;
        if chat {
            self.talk_keys(true, effects);
        }
    }

    /// The editor's view on `text`, its caret at the end.
    fn editor_view(&mut self, text: &str) {
        let doc = editing::Doc::new(text, None);
        let view = Viewer {
            shows: Shows::Text,
            read: Read::Shown { lines: editing::counted(&doc.buffer) },
            file: Some(DRAFT_FILE.into()),
            caret: Some(Caret::at(doc.buffer.text().len())),
            ..Viewer::default()
        };
        self.viewers.insert(DRAFT, view);
        self.buffers.insert(DRAFT_FILE.into(), doc);
    }

    /// The editor closes: its text replaces the draft it was opened on, never sent; the same text
    /// leaves the draft as it was. A draft that is gone (its task dismissed): the text goes to the
    /// clipboard, and is said.
    pub(crate) fn editor_done(&mut self, effects: &mut Vec<Effect>) {
        let text = self.viewer_buffer(DRAFT).map(|buffer| buffer.text().to_string());
        let (Some(text), Some(Editing { target, given, untrusted, brief })) = (text, self.editing.take()) else {
            return;
        };
        let text = text.as_str();
        // Back in its small field, where ↵ keeps it.
        let mut comment = None;
        if let (Target::Comment, Some(InlineInput::Comment { tall, text, .. })) = (&target, &mut self.inline_input) {
            *tall = false;
            comment = Some(text);
        }
        let now = self.now;
        let said = |model: &mut Model, text: &str| model.editor_note = Some((text.to_string(), now));
        if text == given {
            return;
        }
        let (field, limit) = match &target {
            // A client's words never become a capture's title: the clipboard has them.
            Target::Compose if untrusted && self.capture.is_some() => (None, 0),
            Target::Compose => (self.compose.as_mut(), crate::tasks::MAX_PROMPT),
            Target::Comment => (comment, super::diff_comments::MAX_COMMENT),
            Target::Chat(subject) if self.keeps_draft(subject) => {
                (self.chat_mut(subject).map(|chat| &mut chat.draft), super::chat::MAX_DRAFT)
            }
            _ => (None, 0),
        };
        let (what, gone) = match target {
            Target::Comment => ("comment", "The comment was left"),
            _ => ("message", "The message's draft is gone"),
        };
        match field.map(|field| field.replace_all(text)) {
            Some(true) => {}
            Some(false) => said(
                self,
                &format!("The editor's text was longer than a {what}: its first {limit} characters are kept"),
            ),
            None => {
                effects.push(Effect::Clip { text: text.to_string() });
                said(self, &format!("{gone}: your text is on the clipboard"));
            }
        }
        // Still a client's words, in a box opened since too.
        if target == Target::Compose && untrusted && self.compose.is_some() && self.capture.is_none() {
            self.compose_theirs = true;
        }
        if brief.is_some() && self.compose.is_some() {
            self.compose_brief = brief;
        }
        // Its chat may be a new one since (the old one dropped): still the model's words.
        if let Target::Chat(subject) = &target
            && let Some(chat) = self.chat_mut(subject).filter(|_| untrusted)
        {
            chat.untrusted = true;
        }
    }

    /// An adopted session's conversation is its task's now: so is the editor's draft.
    pub(super) fn editor_moves(&mut self, from: &Subject, to: &Subject) {
        if let Some(editing) = self.editing.as_mut().filter(|editing| editing.target == Target::Chat(from.clone())) {
            editing.target = Target::Chat(to.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DRAFT, TYPES_ALONE, Target, USERS_ALONE};
    use crate::caret::Input;
    use crate::model::tests::started;
    use crate::model::{Action, Effect, Model, Origin};
    use crate::talk::Subject;
    use crate::tasks::State;
    use crate::transcript::{Event, Outcome, Text};

    /// A task whose Claude agent runs natively, shown, its first turn over.
    fn live() -> (Model, Subject) {
        let mut m = Model::default();
        let assign = crate::tasks::Assign::default();
        m.update(Action::TaskAdd { title: "fix login".into(), priority: 3, state: State::Triaged, tab: None, assign });
        let id = m.tasks.list[0].id;
        let one = Subject::Task(id);
        started(&mut m, Action::TaskTalk { id });
        m.update(Action::AgentStarted { task: one.clone(), session: None, at: 1 }.sent_by(Origin::System));
        events(&mut m, &one, vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        (m, one)
    }

    fn events(m: &mut Model, subject: &Subject, events: Vec<Event>) -> Vec<Effect> {
        m.update(Action::AgentEvents { task: subject.clone(), events, at: 5 }.sent_by(Origin::System))
    }

    fn typed(m: &mut Model, text: &str) {
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Replace { range: None, text: text.into() } });
    }

    fn draft(m: &Model, subject: &Subject) -> String {
        m.chat(subject).map(|chat| chat.draft.text().to_string()).unwrap_or_default()
    }

    fn key(m: &mut Model, key: &str) -> Vec<Effect> {
        m.update(Action::ViewerKey { key: key.into() })
    }

    /// All its text typed over by `text`.
    fn written(m: &mut Model, text: &str) {
        key(m, "cmd-a");
        m.update(Action::ViewerInput { input: Input::Paste { text: text.into() }, at: 1 });
    }

    /// Its text typed over by `text`, and put back.
    fn finished(m: &mut Model, text: &str) -> Vec<Effect> {
        written(m, text);
        key(m, "ctrl-g")
    }

    fn shown(m: &Model) -> &str {
        m.viewer_buffer(DRAFT).map_or("", |buffer| buffer.text())
    }

    /// The editor's own conversation is gone: it is shown over another, whose composer then takes
    /// no typing (both had the keyboard: seed 292).
    #[test]
    fn an_editor_left_by_its_conversation_is_alone_with_the_keyboard() {
        let (mut m, one) = live();
        let assign = crate::tasks::Assign::default();
        m.update(Action::TaskAdd { title: "two".into(), priority: 3, state: State::Triaged, tab: None, assign });
        let two = m.tasks.list.iter().map(|task| task.id).find(|id| one != Subject::Task(*id)).unwrap();
        started(&mut m, Action::TaskTalk { id: two });
        m.update(Action::AgentStarted { task: Subject::Task(two), session: None, at: 1 }.sent_by(Origin::System));
        events(&mut m, &Subject::Task(two), vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        m.update(Action::TaskTalk { id: one.task().unwrap() });
        m.update(Action::EditorOpen);
        m.chats.retain(|chat| chat.subject != one);
        m.update(Action::TaskTalk { id: two });
        assert!(m.editor_shown() && m.editor_keys());
        assert!(!m.talk_typing() && m.field().is_none(), "{:?}", m.field().map(|(of, _)| of));
        // Nor has a question card's "Other…" there.
        let ask = Event::Permission {
            ticket: 1,
            tool: "AskUserQuestion".into(),
            label: "AskUserQuestion".into(),
            detail: Text::default(),
            len: 0,
            cut: false,
            claim: Text::default(),
            questions: vec![crate::ask::tests::question(1, false)],
        };
        events(&mut m, &Subject::Task(two), vec![Event::TurnStarted, ask]);
        m.update(Action::TalkAsk {
            card: m.card_id(&Subject::Task(two), 1),
            act: crate::ask::Act::Move { down: true },
        });
        assert!(m.chat(&Subject::Task(two)).is_some_and(|chat| chat.answers_other()));
        assert!(m.editor_keys() && m.field().is_none(), "{:?}", m.field().map(|(of, _)| of));
    }

    /// ⌃G hands the draft to the editor, its caret at the end; ⌃G there, or ⌘S, puts the text back in the
    /// composer, which has the keyboard again, and nothing is sent. Only the user opens it, types in it or ends it.
    #[test]
    fn the_editor_takes_the_draft_and_gives_it_back_unsent() {
        let (mut m, one) = live();
        typed(&mut m, "fix it");
        for origin in [Origin::Socket, Origin::System] {
            assert_eq!(m.refusal(&Action::EditorOpen, origin), Some(USERS_ALONE));
            assert_eq!(m.update(Action::EditorOpen.sent_by(origin)), []);
        }
        assert_eq!(m.update(Action::EditorOpen), []);
        assert!(m.edits(&one) && m.editor_shown() && m.editor_keys());
        assert_eq!((shown(&m), m.keyboard_editor()), ("fix it", Some(DRAFT)));
        // The composer takes no typing meanwhile, and ↵ sends nothing.
        assert!(!m.talk_typing() && m.field().is_none());
        typed(&mut m, "more");
        assert_eq!((m.update(Action::TalkSend), draft(&m, &one)), (vec![], "fix it".to_string()));
        // A client types nothing there, and neither moves in it nor ends it.
        let paste = || Action::ViewerInput { input: Input::Paste { text: "theirs".into() }, at: 1 };
        let keyed = |key: &str| Action::ViewerKey { key: key.into() };
        for action in [paste(), keyed("ctrl-g"), keyed("cmd-s"), keyed("cmd-up")] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(TYPES_ALONE), "{action:?}");
            m.update(action.sent_by(Origin::Socket));
        }
        assert_eq!((shown(&m), m.edits(&one)), ("fix it", true));
        // Typed at the end, and put back: the composer has the keyboard, cursor at the end.
        m.update(Action::ViewerInput { input: Input::Paste { text: "\nand test it".into() }, at: 1 });
        assert_eq!(draft(&m, &one), "fix it", "the draft waits");
        assert_eq!(key(&mut m, "cmd-s"), []);
        assert_eq!(draft(&m, &one), "fix it\nand test it");
        assert!(
            m.editing.is_none() && m.viewer(DRAFT).is_none() && m.viewer_buffer(DRAFT).is_none() && m.talk_typing()
        );
        assert_eq!(m.field().map(|(of, field)| (of, field.cursor())), Some(("talk", "fix it\nand test it".len())));
        // ⌘Z takes back the whole of it.
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Undo });
        assert_eq!(draft(&m, &one), "fix it");
    }

    /// Vim's keys work there as in a file (`editor.vim`); a message has no comments, and a crash's
    /// recovery never sees it.
    #[test]
    fn a_message_takes_vims_keys_and_no_comment_and_is_no_file() {
        let (mut m, one) = live();
        m.vim = true;
        typed(&mut m, "one two");
        m.update(Action::EditorOpen);
        ["0", "d", "w"].into_iter().for_each(|k| drop(key(&mut m, k)));
        assert_eq!(shown(&m), "two");
        assert_eq!((m.unsaved_texts().count(), m.settled_texts().count()), (0, 0));
        ["g", "m"].into_iter().for_each(|k| drop(key(&mut m, k)));
        assert!(m.inline_input.is_none() && m.editor_keys(), "no comment on a message");
        // Nor the bar of those waiting on files.
        m.diff_comments.push(crate::model::diff_comments::DiffComment {
            id: 1,
            space: m.space().clone(),
            path: "/w/a.rs".into(),
            shown: "a.rs".into(),
            diff: false,
            base: None,
            compared: None,
            rows: [0, 0],
            said: vec!["why?".into()],
            sent: 0,
            agents: vec![],
            asked: None,
            to: crate::model::threads::Audience::Agent,
            folded: false,
            quote: vec!["fn a() {}".into()],
            lines: Some([1, 1]),
            outdated: false,
            tour: false,
            github: None,
            spot: None,
            spots: Vec::new(),
        });
        assert_eq!((m.space_comments().len(), m.viewer_foot(DRAFT)), (1, false));
        m.diff_comments.clear();
        // Undo is its own, and stops at the draft as given.
        ["u", "u"].into_iter().for_each(|k| drop(key(&mut m, k)));
        assert_eq!(shown(&m), "one two");
        // ⌃G puts it back whatever vim waits for.
        ["x", "d"].into_iter().for_each(|k| drop(key(&mut m, k)));
        key(&mut m, "ctrl-g");
        assert_eq!((m.editing.is_none(), draft(&m, &one)), (true, "ne two".into()));
    }

    #[test]
    fn a_long_line_wraps_and_the_caret_goes_by_its_rows() {
        let (mut m, _) = live();
        typed(&mut m, "draft");
        m.update(Action::EditorOpen);
        written(&mut m, "one two three four\nab");
        let wraps = |m: &mut Model, starts: Vec<u32>, edited| {
            let (size, wraps) = ([starts.len() as u32, 2], vec![crate::wraps::Wrap { line: 0, starts, indent: 0 }]);
            m.update(Action::ViewerWraps { pane: DRAFT, wraps, size: Some(size), edited }.sent_by(Origin::System))
        };
        let top = |m: &Model| m.viewer(DRAFT).map(|v| v.top);
        // Just opened, its caret at the end: there, though it was never on show.
        let scrolled = wraps(&mut m, vec![8, 14], false);
        assert_eq!((top(&m), scrolled), (Some(2), vec![Effect::ViewerScroll { pane: DRAFT, top: 2 }]));
        let at = |m: &Model| m.viewer(DRAFT).and_then(|v| v.caret.as_ref()).map(|c| c.head);
        key(&mut m, "cmd-up");
        for (press, head, top) in [("down", 8, 0), ("down", 14, 1), ("down", 19, 2), ("up", 14, 2), ("up", 8, 1)] {
            key(&mut m, press);
            assert_eq!((at(&m), m.viewer(DRAFT).map(|v| v.top)), (Some(head), Some(top)), "{press}");
        }
        key(&mut m, "shift-down");
        assert_eq!(m.viewer_copy(), Some((DRAFT, "three ".into())));
        // Narrower: the caret, on show, stays so, and the shell is told where the view went.
        let scrolled = wraps(&mut m, vec![4, 8, 14], false);
        assert_eq!(scrolled, vec![Effect::ViewerScroll { pane: DRAFT, top: top(&m).unwrap_or_default() }]);
        assert_eq!(m.viewer(DRAFT).map(|v| v.caret_row(m.viewer_buffer(DRAFT).unwrap(), 14)), Some(3));
        assert!(m.viewer(DRAFT).is_some_and(|v| (v.top..v.top + 2).contains(&3)), "{:?}", m.viewer(DRAFT));

        // Scrolled away, a new width leaves the view; typed, the caret comes on show.
        m.update(Action::ViewerScrolled { pane: DRAFT, top: 0, most: 3, page: 2 }.sent_by(Origin::System));
        assert_eq!((wraps(&mut m, vec![4, 8, 14], false), top(&m)), (vec![], Some(0)));
        wraps(&mut m, vec![4, 8, 14], true);
        assert_eq!(top(&m), Some(2));

        // Vim: `j` a line, `gj` and ↓ a row.
        m.vim = true;
        key(&mut m, "escape");
        for (keys, head) in [("g g", 0), ("g j", 4), ("2 g j", 14), ("g k", 8), ("down", 14), ("up", 8), ("j", 19)] {
            keys.split(' ').for_each(|k| drop(key(&mut m, k)));
            assert_eq!(at(&m), Some(head), "{keys}");
        }
    }

    #[test]
    fn an_editor_that_changes_nothing_leaves_the_draft() {
        let (mut m, one) = live();
        typed(&mut m, "keep me");
        m.update(Action::EditorOpen);
        assert_eq!(finished(&mut m, "keep me"), []);
        assert_eq!((draft(&m, &one), m.editor_note()), ("keep me".into(), None));
        // Control characters go as the composer's own paste takes them; a tab is four spaces.
        m.update(Action::EditorOpen);
        finished(&mut m, "a\tb\u{1b}[31mc\u{7}");
        assert_eq!(draft(&m, &one), "a    b[31mc");
    }

    /// Longer than a message: the first part is kept, and the status bar says so.
    #[test]
    fn a_text_too_long_is_cut_and_said() {
        let (mut m, one) = live();
        m.update(Action::EditorOpen);
        finished(&mut m, &"y".repeat(crate::model::chat::MAX_DRAFT + 5));
        assert_eq!(draft(&m, &one).len(), crate::model::chat::MAX_DRAFT);
        assert!(m.editor_note().is_some_and(|note| note.contains("100000")), "{:?}", m.editor_note());
        // It goes with its card's time, not before.
        m.update(Action::Tick { now: m.now + crate::notice::INFO_MS }.sent_by(Origin::System));
        let text = m.editor_note().expect("the note").to_string();
        let kind = crate::notice::Kind::Editor;
        m.update(Action::NoticeDismiss { notice: kind, text }.sent_by(Origin::System));
        assert_eq!(m.editor_note(), None);
    }

    /// The text goes back to the draft it was opened on, wherever the user went; a dismissed
    /// task's goes to the clipboard, said.
    #[test]
    fn the_text_returns_to_its_own_conversation_or_the_clipboard() {
        let (mut m, one) = live();
        let assign = crate::tasks::Assign::default();
        m.update(Action::TaskAdd { title: "write docs".into(), priority: 3, state: State::Triaged, tab: None, assign });
        let two = Subject::Task(m.tasks.list[1].id);
        typed(&mut m, "one's");
        m.update(Action::EditorOpen);
        // Another conversation shown: not the editor; ⌃G there says where it is.
        m.update(Action::TaskTalk { id: two.task().unwrap_or_default() });
        assert!(!m.editor_shown());
        assert!(matches!(&m.update(Action::EditorOpen)[..], [Effect::Notice { .. }]));
        assert_ne!(m.keyboard_editor(), Some(DRAFT), "its keys are the other conversation's");
        m.update(Action::TaskTalk { id: one.task().unwrap_or_default() });
        finished(&mut m, "one's, edited");
        assert_eq!((draft(&m, &one), draft(&m, &two)), ("one's, edited".into(), String::new()));
        // Its task dismissed meanwhile: to the clipboard, and said.
        m.update(Action::TalkKeys { on: true });
        m.update(Action::EditorOpen);
        assert!(m.edits(&one));
        m.update(Action::TaskDismiss { id: one.task().unwrap_or_default() });
        m.update(Action::QuitConfirm);
        assert!(m.tasks.live(one.task().unwrap_or_default()).is_none());
        // It shows over the next conversation opened; ⌃G gives it the keyboard.
        m.update(Action::TaskTalk { id: two.task().unwrap_or_default() });
        assert!(m.editor_shown() && !m.editor_keys());
        m.update(Action::EditorOpen);
        let effects = finished(&mut m, "rescued");
        assert_eq!(effects, [Effect::Clip { text: "rescued".into() }]);
        assert!(m.editor_note().is_some_and(|note| note.contains("clipboard")));
        // Its agent ended meanwhile: still its draft.
        let (mut m, one) = live();
        m.update(Action::EditorOpen);
        events(&mut m, &one, vec![Event::Exited { code: Some(0), signal: None, details: false }]);
        m.update(Action::AgentExited { task: one.clone() }.sent_by(Origin::System));
        finished(&mut m, "after the end");
        assert_eq!(draft(&m, &one), "after the end");
    }

    /// A card that arrives while the editor runs waits: the editor keeps the keyboard, so no
    /// keystroke meant for it answers the card. A client moves no keyboard to it.
    #[test]
    fn a_card_while_editing_waits_and_the_editor_keeps_the_keyboard() {
        let (mut m, one) = live();
        typed(&mut m, "go");
        m.update(Action::TalkSend);
        m.update(Action::EditorOpen);
        let card = Event::Permission {
            ticket: 1,
            tool: "Bash".into(),
            label: "git".into(),
            detail: Text::new("command: git"),
            len: 12,
            cut: false,
            claim: Text::default(),
            questions: Vec::new(),
        };
        events(&mut m, &one, vec![Event::TurnStarted, card]);
        assert!(m.editor_shown() && m.editor_keys(), "the editor keeps the keyboard");
        // `a` is the editor's: it answers nothing.
        assert!(m.chat(&one).is_some_and(|chat| chat.transcript.cards.len() == 1));
        m.update(Action::TalkKeys { on: false });
        // ⌃G: back to the editor, no second one.
        assert_eq!(m.update(Action::EditorOpen), []);
        assert!(m.editor_keys());
        assert_eq!(m.editing.as_ref().map(|e| e.target.clone()), Some(Target::Chat(one.clone())));
        // A question with no options types its answer: only once the editor closed, never in the draft.
        let question = Event::Permission {
            ticket: 2,
            tool: "AskUserQuestion".into(),
            label: "Which?".into(),
            detail: Text::default(),
            len: 0,
            cut: false,
            claim: Text::default(),
            questions: vec![crate::ask::tests::question(0, false)],
        };
        m.update(Action::TalkAnswer { card: m.card_id(&one, 1), allow: false });
        events(&mut m, &one, vec![question]);
        assert!(m.editor_keys() && m.field().is_none());
        let draft = m.chat(&one).map(|chat| chat.draft.text().to_string());
        key(&mut m, "ctrl-g");
        assert_eq!(m.field().map(|(of, _)| of), Some("talk"));
        crate::model::chat::tests::typed(&mut m, "that one");
        assert_eq!(m.field().map(|(_, field)| field.text().to_string()).as_deref(), Some("that one"));
        assert_eq!(m.chat(&one).map(|chat| chat.draft.text().to_string()), draft);
    }

    /// The new-task box: its line in the editor, back with its lines.
    #[test]
    fn the_new_task_box_edits_its_line_in_the_editor() {
        let mut m = Model::default();
        m.update(Action::OpenCompose { text: "fix zoom".into() });
        assert_eq!((m.update(Action::EditorOpen), shown(&m)), (vec![], "fix zoom"));
        assert!(m.editor_shown() && m.editor_keys() && m.field().is_none() && m.dropdown().is_none());
        // Nobody types in the box meanwhile.
        typed(&mut m, "x");
        assert_eq!(m.compose_line().map(String::as_str), Some("fix zoom"));
        finished(&mut m, "fix zoom\nin the canvas");
        // The box keeps lines: the editor's come back as they were.
        assert_eq!(m.compose_line().map(String::as_str), Some("fix zoom\nin the canvas"));
        assert_eq!(m.field().map(|(of, _)| of), Some("compose"));
        // Closed meanwhile: its next opening shows the editor, whose text is that box's.
        m.update(Action::EditorOpen);
        m.update(Action::CloseCompose);
        assert!(!m.editor_shown() && m.editing.is_some());
        m.update(Action::OpenCompose { text: String::new() });
        assert_eq!(finished(&mut m, "kept"), []);
        assert_eq!(m.compose_line().map(String::as_str), Some("kept"));
    }

    /// A client's words given to the editor stay the client's in a box opened since, and never
    /// become a capture's title; the user's own stay theirs.
    #[test]
    fn a_clients_words_stay_theirs_through_the_editor() {
        let edited = |text: &str, origin, then: Vec<crate::model::Envelope>| {
            let mut m = Model::default();
            m.update(Action::Open {
                kind: crate::model::Kind::Terminal,
                axis: crate::model::Axis::Right,
                beside: None,
            });
            m.update(Action::OpenCompose { text: text.into() }.sent_by(origin));
            m.update(Action::EditorOpen);
            m.update(Action::CloseCompose);
            then.into_iter().for_each(|step| drop(m.update(step)));
            let effects = finished(&mut m, "edited");
            (m.compose_line().cloned(), m.compose_theirs, effects)
        };
        let fresh = || vec![Action::OpenCompose { text: String::new() }.sent_by(Origin::User)];
        assert_eq!(edited("theirs", Origin::Socket, fresh()), (Some("edited".into()), true, vec![]));
        assert_eq!(edited("mine", Origin::User, fresh()), (Some("edited".into()), false, vec![]));
        let start = Action::CaptureStart {
            pane: None,
            draft: "d1".into(),
            word: "k3f9a2c41b7d".into(),
            facts: vec![],
            images: true,
        };
        // The drawing over: its title's box is open.
        let titled = Action::AnnotateLeave { title: true }.sent_by(Origin::User);
        let capture = vec![start.sent_by(Origin::User), titled];
        let (line, theirs, effects) = edited("theirs", Origin::Socket, capture);
        assert_eq!((line.as_deref(), theirs), (Some(""), false));
        assert_eq!(effects, [Effect::Clip { text: "edited".into() }]);
    }

    /// ⌘Q while the editor runs asks first: its unsaved text would go with the app.
    #[test]
    fn quitting_with_the_editor_open_asks() {
        let (mut m, _) = live();
        m.update(Action::EditorOpen);
        m.update(Action::TaskStop { id: Subject::Task(m.tasks.list[0].id) });
        m.update(Action::AgentExited { task: Subject::Task(m.tasks.list[0].id) }.sent_by(Origin::System));
        assert_eq!(m.update(Action::QuitAsked { running: Vec::new() }), []);
        assert!(m.confirm.is_some());
    }

    /// ⌘⇧↵ in it: the editor alone on the display; again, or its text put back, all as before.
    #[test]
    fn zen_shows_the_editor_alone_until_it_closes() {
        let (mut m, one) = live();
        m.update(Action::EditorOpen);
        assert_eq!(m.update(Action::Zen), [Effect::FillDisplay { on: true }]);
        assert!(m.editor_zen && m.zen.is_none() && m.editor_keys() && m.drawn_panes().is_empty());
        assert!(!m.layout_fill(), "the next start is not filled by it");
        written(&mut m, "a longer brief");
        assert_eq!(m.update(Action::Zen), [Effect::FillDisplay { on: false }]);
        assert!(!m.editor_zen && m.editor_keys(), "still in the editor");
        m.update(Action::Zen);
        assert!(key(&mut m, "ctrl-g").contains(&Effect::FillDisplay { on: false }));
        assert!(!m.editor_zen && m.editing.is_none());
        assert_eq!(draft(&m, &one), "a longer brief");
    }

    #[test]
    fn zen_shows_the_new_task_editor_alone() {
        let mut m = Model::default();
        m.update(Action::OpenCompose { text: "fix zoom".into() });
        m.update(Action::EditorOpen);
        m.update(Action::Zen);
        assert!(m.editor_zen && m.fill_display && m.edits_compose());
        m.update(Action::Zen.sent_by(Origin::Socket));
        assert!(m.editor_zen, "only the user ends it");
        key(&mut m, "ctrl-g");
        assert!(!m.editor_zen && !m.fill_display && m.composing());
    }

    /// The new-task editor alone, over the zen of the one terminal.
    fn over_a_panes_zen() -> Model {
        let mut m = Model::default();
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::model::Kind::Terminal });
        m.update(Action::ToggleSection { section: crate::model::Section::Repos });
        m.update(Action::SidebarPin);
        m.update(Action::Zen);
        m.update(Action::OpenCompose { text: "fix zoom".into() });
        m.update(Action::EditorOpen);
        m.update(Action::Zen);
        assert!(m.zen.is_some() && m.editor_zen);
        m
    }

    #[test]
    fn the_editor_keeps_the_display_when_the_pane_under_it_closes() {
        let mut m = over_a_panes_zen();
        let pane = m.zen.as_ref().map(|zen| zen.pane);
        m.update(Action::Close { pane }.sent_by(Origin::System));
        assert!(m.zen.is_none() && m.editor_zen && m.fill_display);
        assert_eq!(m.update(Action::Zen), [Effect::FillDisplay { on: false }]);
    }

    #[test]
    fn a_sidebar_asked_for_shows_from_under_both_zens() {
        let mut m = over_a_panes_zen();
        m.update(Action::ToggleSection { section: crate::model::Section::Repos });
        assert!(m.zen.is_none() && !m.editor_zen && !m.fill_display);
        assert_eq!(m.sidebar(), Some(crate::model::Section::Repos));
    }

    /// ⌃G in a conversation's own pane, in zen: the button and ⌘⇧↵ both leave, never into the editor's.
    #[test]
    fn leaving_the_zen_of_the_editors_own_pane_leaves() {
        for leave in [Action::ZenLeave, Action::Zen] {
            let (mut m, one) = live();
            m.update(Action::Zen);
            assert_eq!(m.zen.as_ref().map(|zen| zen.pane), m.talk_pane(&one), "its own pane");
            m.update(Action::EditorOpen);
            assert!(m.zen.is_some() && m.editor_keys() && m.editor_away(), "{:?}", m.zen);
            m.update(leave);
            assert!(m.zen.is_none() && !m.editor_zen && !m.fill_display && m.editor_keys());
        }
    }

    /// The new-task editor in its box over a pane's zen: that pane's "Leave zen" leaves it.
    #[test]
    fn leave_zen_under_the_new_task_editor_leaves() {
        let mut m = over_a_panes_zen();
        m.update(Action::ZenLeave);
        assert!(m.zen.is_some() && !m.editor_zen && m.fill_display, "the editor's first");
        m.update(Action::ZenLeave);
        assert!(m.zen.is_none() && !m.editor_zen && !m.fill_display);
        assert_eq!(m.update(Action::ZenLeave), []);
    }

    /// ⌘B: the new page's address is typed in a field the editor would hide.
    #[test]
    fn a_field_under_the_editor_ends_its_zen() {
        let (mut m, _) = live();
        m.update(Action::EditorOpen);
        m.update(Action::Zen);
        m.update(Action::WebNew { axis: crate::Axis::Right });
        assert!(m.inline_input.is_some(), "no field: {:?}", m.mode());
        assert!(!m.editor_zen && !m.fill_display);
    }

    #[test]
    fn the_editors_zen_ends_at_what_it_would_hide() {
        let section = crate::model::Section::Repos;
        for opens in [Action::ToggleSection { section }, Action::FillDisplay, Action::TalkKeys { on: false }] {
            let (mut m, _) = live();
            m.update(Action::EditorOpen);
            m.update(Action::Zen);
            m.update(opens.clone());
            assert!(!m.editor_zen && !m.fill_display && m.editing.is_some(), "{opens:?}");
        }
        // The palette is over it: closed, the editor is alone still.
        let (mut m, _) = live();
        m.update(Action::EditorOpen);
        m.update(Action::Zen);
        m.update(Action::PaletteOpen);
        assert!(m.editor_zen);
    }

    /// A card waits: ⌃G opens nothing (the composer is not on show).
    #[test]
    fn no_editor_over_a_waiting_card() {
        let (mut m, one) = live();
        let card = Event::Permission {
            ticket: 3,
            tool: "Bash".into(),
            label: "ls".into(),
            detail: Text::new("command: ls"),
            len: 11,
            cut: false,
            claim: Text::default(),
            questions: Vec::new(),
        };
        events(&mut m, &one, vec![Event::TurnStarted, card]);
        assert_eq!(m.update(Action::EditorOpen), []);
        assert!(m.editing.is_none());
    }
}
