//! The model's side of dictation (`crate::dictation`): which box takes the words, what the key,
//! the mic button, Esc and the shell's news do, and when it ends. Who may send each is
//! `Model::refusal`.

use super::ask_bar::AskBar;
use super::editor::DRAFT;
use super::{Action, Effect, Model};
use crate::dictation::{self, Card, On, Press, Proposal, Stage, Target};
use crate::edit::{Edit, Field};

impl Model {
    /// The box that would take the words now: the one with the keyboard. A question card's
    /// "Other…" is not a reply.
    pub fn dictate_target(&self) -> Option<Target> {
        match self.field().map(|(of, _)| of) {
            Some("compose") => Some(Target::Compose),
            Some("talk") => self
                .shown_draft_chat()
                .filter(|chat| !chat.answers_other())
                .map(|chat| Target::Reply(chat.subject.clone())),
            Some(_) => None,
            None => {
                // Never a file under a dialog, a menu or Quick Look: they have the keys.
                let bare = |id| match id {
                    DRAFT => self.profile_rules.is_none() && self.quick_look.is_none(),
                    _ => self.keys_to_pane(),
                };
                let editor = || match self.keyboard_editor() {
                    Some(id) => bare(id).then_some(Target::Editor(id)),
                    None => self.dictate_unfocused(),
                };
                self.keyboard_terminal().map(Target::Terminal).or_else(editor)
            }
        }
    }

    /// No box, terminal or file has the keyboard: the open conversation's, so talking needs no click
    /// first. A web page with the keyboard keeps its ⌥ chords.
    fn dictate_unfocused(&self) -> Option<Target> {
        let open = self.talk.as_ref().is_some_and(|talk| talk.open);
        let over = self.keys || self.focus_edit.is_some() || self.profile_rules.is_some();
        let free = open && self.mode() == super::Mode::Normal && !over && self.keyboard_web().is_none();
        let reply = self.shown_draft_chat().filter(|_| free).map(|chat| Target::Reply(chat.subject.clone()));
        // Not while its draft is in the editor: the box takes no words then.
        reply.filter(|target| self.dictate_open(target))
    }

    /// Whether `target` can still take the words: its box open, its terminal or editor there and on
    /// show (another tab chosen ends it, as another conversation shown ends a reply's).
    pub(super) fn dictate_open(&self, target: &Target) -> bool {
        match target {
            Target::Terminal(pane) => {
                let shown = self.shown_panes().contains(pane);
                shown && self.pane(*pane).is_some_and(|pane| pane.kind == super::Kind::Terminal)
            }
            Target::Editor(pane) => {
                let shown = if *pane == DRAFT { self.editor_drawn() } else { self.drawn_panes().contains(pane) };
                shown && self.viewer(*pane).is_some_and(|view| view.caret.is_some())
            }
            Target::Ask => self.ask_bar.is_some(),
            field => self.dictate_field(field).is_some(),
        }
    }

    /// The field `target` names, while it is open: a box closed, another conversation shown, or
    /// the user's editor on it (⌃G: what it saves replaces the field) is not it.
    pub(super) fn dictate_field(&self, target: &Target) -> Option<&Field> {
        match target {
            Target::Compose => self.compose.as_ref().filter(|_| !self.edits_compose()),
            Target::Reply(subject) => (self.shown_draft_chat())
                .filter(|chat| chat.subject == *subject && !self.edits(subject))
                .map(|chat| &chat.draft),
            Target::Terminal(_) | Target::Editor(_) | Target::Ask => None,
        }
    }

    pub(crate) fn dictate_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        let press = self.dictation.as_ref().map(|on| on.press);
        match action {
            // With no box to take the words, nothing: the key may be ⌥ of a chord (⌥B in a terminal).
            Action::DictateKey { down: true, id, at, shift } => match press {
                None if self.dictate_target().is_none() => {}
                None => {
                    self.dictate_start(id, Press::Held { since: at }, at, effects);
                    if let Some(on) = &mut self.dictation {
                        on.as_said = shift;
                    }
                }
                // Over Ask's card, which says so: the words go on into the open task's box instead.
                Some(Press::HandsFree) if self.dictate_from_ask() => {
                    if let Some(on) = &mut self.dictation {
                        (on.press, on.as_said) = (Press::Held { since: at }, shift);
                    }
                }
                Some(Press::HandsFree) => self.dictate_stop(true, effects),
                Some(_) => {}
            },
            Action::DictateKey { down: false, at, .. } => {
                if let Some(Press::Held { since }) = press {
                    if at.saturating_sub(since) < dictation::HOLD_MS
                        && let Some(on) = &mut self.dictation
                    {
                        on.press = Press::HandsFree;
                    } else {
                        self.dictate_stop(true, effects);
                    }
                }
            }
            Action::DictateToggle { id, at } => match press {
                None => self.dictate_start(id, Press::HandsFree, at, effects),
                Some(Press::Closing) => {}
                Some(_) => self.dictate_stop(true, effects),
            },
            // ⌘⌘: Ask listens at once, hands-free, in place of what it showed; again, or with any
            // dictation on, it stops and keeps. Under the curtain nobody says anything as the user.
            Action::SayToggle { .. } if self.curtain.is_some() => {}
            Action::SayToggle { id, at, unseen } => match press {
                None => {
                    self.ask_bar_listen(effects);
                    self.dictation = Some(On::new(id.clone(), Target::Ask, Press::HandsFree, at));
                    effects.push(Effect::MicOpen { id });
                    self.ask_warm(effects);
                }
                Some(Press::Closing) => {}
                // Pressed again before its card is seen: it was to open it, never to close it.
                Some(_) if self.said_again(at, unseen) => {}
                Some(_) => self.dictate_stop(true, effects),
            },
            Action::DictateCancel => {
                // Esc on say anything closes Ask too, or goes back to the answer replied to.
                if self.dictation.as_ref().is_some_and(|on| on.target == Target::Ask) {
                    self.ask_bar_unsaid();
                }
                match press {
                    // While it closes, it ends at once: its mic's last word may never come.
                    Some(Press::Closing) => self.dictation = None,
                    _ => self.dictate_stop(false, effects),
                }
            }
            Action::DictateHeard { id, settled, volatile } => {
                if let Some(on) = self.dictation.as_mut().filter(|on| on.id == id) {
                    on.heard(&settled, &volatile);
                }
            }
            // Silence, the window's focus gone, or a failure: the words heard are kept. Not a failed
            // ask's: half a command is never carried out.
            Action::DictateEnded { id, why } if self.dictation.as_ref().is_some_and(|on| on.id == id) => {
                let ask = self.dictation.as_ref().is_some_and(|on| on.target == Target::Ask);
                if let Some(on) = &mut self.dictation {
                    on.excused |= why != dictation::Ended::Silence;
                }
                self.dictate_stop(!(ask && why == dictation::Ended::Failed), effects)
            }
            Action::DictateEnded { .. } => {}
            Action::DictateClosed { id } => {
                let closed = self.dictation.take_if(|on| on.id == id && on.press == Press::Closing);
                let ask = closed.as_ref().is_some_and(|on| on.target == Target::Ask);
                if let Some(on) = closed.filter(|on| on.keep) {
                    if !ask && !on.excused && on.words().trim().is_empty() {
                        effects.push(Effect::Notice { text: dictation::NOTHING_HEARD.into() });
                    }
                    self.dictate_insert(&on, effects);
                }
                // Nothing heard on say anything: its empty panel goes with the mic.
                if ask && self.ask_bar.as_ref().is_some_and(AskBar::empty) {
                    self.ask_bar_unsaid();
                }
            }
            // A card over a terminal still there; one before it gives way.
            Action::DictateCard { pane, words, yes } => {
                if self.dictate_open(&Target::Terminal(pane)) {
                    let id = self.dictate_cards;
                    self.dictate_cards += 1;
                    // A dispatcher that cannot translate: why, never a question or a call.
                    let stage = match self.dispatcher(true) {
                        Err(why) => Stage::Failed(why),
                        Ok(by) if yes == Some(by.runner) => {
                            effects.push(Effect::Translate { pane, card: id, words: words.clone(), by });
                            Stage::Translating
                        }
                        Ok(by) => Stage::Ask(by.runner),
                    };
                    self.dictate_card = Some(Card { id, pane, words, stage });
                }
            }
            Action::DictateCardKey { enter } => self.dictate_card_key(enter, effects),
            Action::DictateCardDrop => self.dictate_card = None,
            // Only for the card it was asked for: one dropped and another made since takes none.
            Action::DictateTranslated { pane, card: id, answer } => {
                if let Some(card) = self.dictate_card.as_mut().filter(|card| card.pane == pane && card.id == id) {
                    if card.stage == Stage::Translating {
                        card.stage = match answer.and_then(|answer| Proposal::parse(&answer)) {
                            Ok(proposal) if proposal.command.is_empty() => {
                                Stage::Failed("no single command fits".into())
                            }
                            Ok(proposal) => Stage::Proposed(proposal),
                            Err(why) => Stage::Failed(why),
                        };
                    }
                }
            }
            _ => {}
        }
    }

    /// A held key was a chord's (⌥B): nothing heard is kept, but what was said to Ask before it is.
    pub fn dictate_chord(&self, at: u64) -> Action {
        match self.dictation.as_ref().filter(|on| on.from_ask) {
            Some(on) => Action::DictateToggle { id: on.id.clone(), at },
            None => Action::DictateCancel,
        }
    }

    /// Ask listens over an open task's box: its card closes and the box takes the words. False: not so.
    fn dictate_from_ask(&mut self) -> bool {
        let target = self.dictate_target().filter(|target| matches!(target, Target::Reply(_)));
        let on = self.dictation.as_mut().filter(|on| on.target == Target::Ask);
        let (Some(target), Some(on)) = (target, on) else { return false };
        (on.target, on.from_ask) = (target, true);
        self.ask_bar_unsaid();
        true
    }

    /// ⌘⌘ pressed again while Ask has heard nothing: just after the first, or its card not drawn yet.
    fn said_again(&self, at: u64, unseen: bool) -> bool {
        let Some(on) = self.dictation.as_ref().filter(|on| on.target == Target::Ask) else { return false };
        let wait = if unseen { dictation::UNSEEN_MS } else { dictation::AGAIN_MS };
        on.words().is_empty() && at.saturating_sub(on.started) < wait
    }

    /// A start into the box with the keyboard, else the status bar says where to go.
    fn dictate_start(&mut self, id: String, press: Press, at: u64, effects: &mut Vec<Effect>) {
        match self.dictate_target() {
            Some(target) => {
                self.dictation = Some(On::new(id.clone(), target, press, at));
                effects.push(Effect::MicOpen { id });
            }
            None => effects.push(Effect::Notice { text: dictation::NO_TARGET.into() }),
        }
    }

    /// Stops listening; it stays until the mic's last words came (`DictateClosed`), and no other
    /// starts meanwhile. `keep`: they go in then; else nothing does. A kept one may still be
    /// dropped while it closes, never the other way.
    pub(super) fn dictate_stop(&mut self, keep: bool, effects: &mut Vec<Effect>) {
        let Some(on) = self.dictation.as_mut() else { return };
        if on.press != Press::Closing {
            effects.push(Effect::MicClose { id: on.id.clone() });
            on.press = Press::Closing;
        }
        on.keep &= keep;
    }

    /// The words at the cursor of `target`'s field, replacing its selection, a space before them
    /// unless one is there. A field closed meanwhile takes none.
    fn dictate_insert(&mut self, on: &On, effects: &mut Vec<Effect>) {
        let (target, words) = (&on.target, on.words());
        if *target == Target::Ask {
            let words = words.trim();
            if self.ask_bar.is_some() && !words.is_empty() {
                self.ask_bar_submit(words.into(), true, effects);
            }
            return;
        }
        if let Target::Terminal(pane) = target {
            let words = words.trim();
            if self.dictate_open(target) && !words.is_empty() {
                effects.push(Effect::DictateType { pane: *pane, words: words.into(), as_said: on.as_said });
            }
            return;
        }
        if let Target::Editor(pane) = target {
            if self.dictate_open(target) {
                self.viewer_dictated(*pane, &words, effects);
            }
            return;
        }
        let words = words.as_str();
        let Some(field) = self.dictate_field(target) else { return };
        let before = field.text()[..field.selection().start].chars().last();
        let text = dictation::joined(before, words, "");
        if text.is_empty() {
            return;
        }
        let field = match target {
            Target::Compose => {
                (self.compose_picker, self.compose_note) = (None, None);
                self.compose.as_mut()
            }
            // Its draft, not the "Other…" of a card asked meanwhile.
            Target::Reply(subject) => self.chat_mut(subject).map(|chat| &mut chat.draft),
            Target::Terminal(_) | Target::Editor(_) | Target::Ask => None,
        };
        if let Some(field) = field {
            field.apply(Edit::Paste(text));
        }
        // Said without a click: the keyboard follows the words, so ↵ sends them. Not from a terminal,
        // a file or a page the user went to meanwhile.
        let elsewhere = self.keyboard_terminal().is_some() || self.keyboard_editor().is_some();
        if !elsewhere && self.dictate_unfocused().as_ref() == Some(target) {
            self.talk_keys(true, effects);
        }
    }

    /// The user's ↵ or Esc on the card. The question: yes translates, and is kept; no types as
    /// said, and is kept too. A command: ↵ inserts it, a red one on a second ↵, never with a ↵ of
    /// its own. After a failure ↵ types as said. Esc drops the card.
    fn dictate_card_key(&mut self, enter: bool, effects: &mut Vec<Effect>) {
        let Some(card) = self.dictate_card.take() else { return };
        let (id, pane, words) = (card.id, card.pane, card.words.clone());
        match (card.stage, enter) {
            (Stage::Ask(asked), true) => {
                let stage = match self.dispatcher(true) {
                    Err(why) => Stage::Failed(why),
                    // Another since it asked: a yes to one is none to the other.
                    Ok(by) if by.runner != asked => Stage::Ask(by.runner),
                    Ok(by) => {
                        effects.push(Effect::SaveTranslate { yes: Some(asked) });
                        effects.push(Effect::Translate { pane, card: id, words: words.clone(), by });
                        Stage::Translating
                    }
                };
                self.dictate_card = Some(Card { id, pane, words, stage });
            }
            (Stage::Ask(_), false) => {
                effects.push(Effect::SaveTranslate { yes: None });
                effects.push(Effect::DictateType { pane, words, as_said: true });
            }
            // A red one asks again: a stray ↵ inserts nothing that deletes.
            (Stage::Proposed(proposal), true) if proposal.risk == dictation::Risk::Delete => {
                self.dictate_card = Some(Card { id, pane, words, stage: Stage::Confirm(proposal) })
            }
            (Stage::Proposed(proposal) | Stage::Confirm(proposal), true) => {
                effects.push(Effect::TypeCommand { pane, text: proposal.command })
            }
            (Stage::Failed(_), true) => effects.push(Effect::DictateType { pane, words, as_said: true }),
            // Still translating: ↵ waits for it.
            (stage @ Stage::Translating, true) => self.dictate_card = Some(Card { id, pane, words, stage }),
            (_, false) => {}
        }
    }

    /// After each step: one whose box closed ends, keeping nothing.
    pub(super) fn settle_dictation(&mut self, effects: &mut Vec<Effect>) {
        // A card goes with its terminal.
        let card_open = self.dictate_card.as_ref().map(|card| Target::Terminal(card.pane));
        if card_open.is_some_and(|target| !self.dictate_open(&target)) {
            self.dictate_card = None;
        }
        let Some(on) = &self.dictation else { return };
        // The curtain drawn: an ask heard behind it is dropped.
        let covered = on.target == Target::Ask && self.curtain.is_some();
        if on.keep && (covered || !self.dictate_open(&on.target)) {
            self.dictate_stop(false, effects);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::chat::tests::two_live;
    use super::*;
    use crate::caret::Pointer;
    use crate::dictation::Ended;
    use crate::model::Kind;
    use crate::model::Origin;
    use crate::runner::RunnerId;
    use crate::talk::Subject;

    fn key(down: bool, at: u64) -> Action {
        Action::DictateKey { down, id: "d1".into(), at, shift: false }
    }

    fn heard(settled: &str, volatile: &str) -> Action {
        Action::DictateHeard { id: "d1".into(), settled: settled.into(), volatile: volatile.into() }
    }

    fn closed() -> Action {
        Action::DictateClosed { id: "d1".into() }
    }

    fn system(m: &mut Model, action: Action) -> Vec<Effect> {
        m.update(action.sent_by(Origin::System))
    }

    fn open() -> Effect {
        Effect::MicOpen { id: "d1".into() }
    }

    fn close() -> Effect {
        Effect::MicClose { id: "d1".into() }
    }

    /// The new-task box open, "fix" in it.
    fn composing() -> Model {
        let mut m = Model::default();
        m.update(Action::OpenCompose { text: "fix".into() });
        m
    }

    fn line(m: &Model) -> &str {
        m.compose_line().map_or("", String::as_str)
    }

    #[test]
    fn held_the_release_inserts_once_the_last_words_came() {
        let mut m = composing();
        assert_eq!(m.update(key(true, 1_000)), [open()]);
        assert_eq!(m.dictation.as_ref().map(|on| on.target.clone()), Some(Target::Compose));
        system(&mut m, heard("the", "log"));
        // Nothing goes in the field while heard: the words are drawn over it.
        assert_eq!(line(&m), "fix");
        assert_eq!(m.update(key(false, 1_000 + dictation::HOLD_MS)), [close()]);
        system(&mut m, heard("login bug", ""));
        assert_eq!(line(&m), "fix");
        system(&mut m, closed());
        assert_eq!(line(&m), "fix the login bug");
        assert!(m.dictation.is_none());
    }

    #[test]
    fn a_tap_goes_hands_free_until_the_next_tap_or_the_tick() {
        let mut m = composing();
        m.update(key(true, 0));
        assert!(m.update(key(false, dictation::HOLD_MS - 1)).is_empty());
        assert_eq!(m.dictation.as_ref().map(|on| on.press), Some(Press::HandsFree));
        system(&mut m, heard("it", ""));
        assert_eq!(m.update(key(true, 5_000)), [close()]);
        // The second tap's release, and more keys while it closes, do nothing.
        assert!(m.update(key(false, 5_050)).is_empty());
        assert!(m.update(key(true, 5_100)).is_empty());
        system(&mut m, closed());
        assert_eq!(line(&m), "fix it");
        // The mic button: on, then ✓.
        assert_eq!(
            m.update(Action::DictateToggle { id: "d2".into(), at: 6_000 }),
            [Effect::MicOpen { id: "d2".into() }]
        );
        assert_eq!(
            m.update(Action::DictateToggle { id: "d3".into(), at: 7_000 }),
            [Effect::MicClose { id: "d2".into() }]
        );
    }

    #[test]
    fn esc_keeps_nothing_and_no_start_until_its_mic_closed() {
        let mut m = composing();
        m.update(key(true, 0));
        system(&mut m, heard("words", ""));
        assert_eq!(m.update(Action::DictateCancel), [close()]);
        assert_eq!(m.dictation.as_ref().map(|on| (on.press, on.keep)), Some((Press::Closing, false)));
        // One mic at a time: the next start waits for this one's close.
        assert!(m.update(Action::DictateToggle { id: "d2".into(), at: 10 }).is_empty());
        system(&mut m, closed());
        assert_eq!(line(&m), "fix");
        assert!(m.dictation.is_none());
    }

    #[test]
    fn esc_while_it_closes_ends_it_at_once() {
        let mut m = composing();
        m.update(key(true, 0));
        m.update(key(false, dictation::HOLD_MS));
        assert_eq!(m.dictation.as_ref().map(|on| on.press), Some(Press::Closing));
        // The recogniser's last word never came: Esc gets out, keeping nothing.
        assert!(m.update(Action::DictateCancel).is_empty());
        assert!(m.dictation.is_none());
        system(&mut m, closed());
        assert_eq!(line(&m), "fix");
    }

    #[test]
    fn the_last_words_of_one_never_land_in_the_next() {
        let mut m = composing();
        m.update(Action::DictateToggle { id: "a".into(), at: 0 });
        m.update(Action::DictateCancel);
        system(&mut m, Action::DictateClosed { id: "a".into() });
        m.update(Action::DictateToggle { id: "b".into(), at: 10 });
        // `a`'s late result, and a close of `a` again: not `b`'s.
        system(&mut m, Action::DictateHeard { id: "a".into(), settled: "old".into(), volatile: String::new() });
        system(&mut m, Action::DictateHeard { id: "b".into(), settled: "new".into(), volatile: String::new() });
        assert_eq!(m.dictation.as_ref().map(On::words), Some("new".into()));
        m.update(Action::DictateToggle { id: "c".into(), at: 20 });
        system(&mut m, Action::DictateClosed { id: "a".into() });
        assert_eq!(line(&m), "fix");
        system(&mut m, Action::DictateClosed { id: "b".into() });
        assert_eq!(line(&m), "fix new");
    }

    #[test]
    fn with_no_box_the_key_is_silent_and_the_button_says_where_to_go() {
        let mut m = Model::default();
        // Right ⌥ may be the start of a chord: it says nothing.
        assert!(m.update(key(true, 0)).is_empty());
        let toggle = Action::DictateToggle { id: "d1".into(), at: 0 };
        assert_eq!(m.update(toggle), [Effect::Notice { text: dictation::NO_TARGET.into() }]);
        assert!(m.dictation.is_none());
    }

    #[test]
    fn an_open_conversation_is_dictated_into_without_a_click_and_then_has_the_keyboard() {
        let mut m = two_live();
        m.update(Action::TalkKeys { on: false });
        assert!(m.dictate_target().is_some_and(|target| matches!(target, Target::Reply(_))));
        assert_eq!(m.update(key(true, 0)), [open()]);
        assert!(m.field().is_none(), "nothing takes the keyboard before the words are kept");
        system(&mut m, heard("hurry", ""));
        m.update(key(false, dictation::HOLD_MS));
        system(&mut m, closed());
        assert_eq!(m.field().map(|(of, field)| (of, field.text())), Some(("talk", "hurry")));

        // Dropped: the keyboard stays where it was.
        let mut m = two_live();
        m.update(Action::TalkKeys { on: false });
        m.update(key(true, 0));
        system(&mut m, heard("hurry", ""));
        m.update(Action::DictateCancel);
        system(&mut m, closed());
        assert!(m.field().is_none());

        // Folded, its box is out of sight: nothing.
        let mut m = two_live();
        m.update(Action::TalkKeys { on: false });
        m.talk.as_mut().unwrap().open = false;
        assert_eq!(m.dictate_target(), None);

        // A focused terminal still gets the words.
        let mut m = two_live();
        m.update(Action::Split { axis: crate::layout::Axis::Right, kind: Kind::Terminal });
        assert!(matches!(m.dictate_target(), Some(Target::Terminal(_))));

        // Gone to as the words close: they go into the box, the keyboard stays in the terminal.
        let mut m = two_live();
        m.update(Action::TalkKeys { on: false });
        m.update(key(true, 0));
        system(&mut m, heard("hurry", ""));
        m.update(key(false, dictation::HOLD_MS));
        m.update(Action::Split { axis: crate::layout::Axis::Right, kind: Kind::Terminal });
        system(&mut m, closed());
        assert!(m.field().is_none() && m.keyboard_terminal().is_some());
    }

    /// The card names the key: pressed over it, what was said and is still said goes into the task's box.
    #[test]
    fn the_key_over_asks_card_moves_the_words_into_the_open_tasks_box() {
        let mut m = two_live();
        m.update(Action::TalkKeys { on: false });
        m.update(Action::SayToggle { id: "d1".into(), at: 0, unseen: false });
        system(&mut m, heard("please", ""));
        assert_eq!(m.update(key(true, 9_000)), [], "the microphone stays open");
        assert!(m.ask_bar.is_none(), "its card is gone");
        system(&mut m, heard("please hurry", ""));
        m.update(key(false, 9_000 + dictation::HOLD_MS));
        let asked = m.update(closed().sent_by(super::super::Origin::System));
        assert!(!asked.iter().any(|e| matches!(e, Effect::AskDispatch { .. })), "{asked:?}");
        assert!(m.field().is_some_and(|(_, field)| field.text().contains("hurry")));

        // The key was a chord's after all: what was said to Ask before it is not lost.
        let mut m = two_live();
        m.update(Action::TalkKeys { on: false });
        m.update(Action::SayToggle { id: "d1".into(), at: 0, unseen: false });
        system(&mut m, heard("please hurry", ""));
        m.update(key(true, 9_000));
        m.update(m.dictate_chord(9_100));
        m.update(closed().sent_by(super::super::Origin::System));
        assert!(m.field().is_some_and(|(_, field)| field.text().contains("hurry")));
    }

    #[test]
    fn a_focused_terminal_takes_the_kept_words_as_a_paste_and_its_closing_keeps_none() {
        let mut m = Model::default();
        m.update(Action::Split { axis: crate::layout::Axis::Right, kind: Kind::Terminal });
        assert_eq!(m.update(key(true, 0)), [open()]);
        assert_eq!(m.dictation.as_ref().map(|on| on.target.clone()), Some(Target::Terminal(1)));
        system(&mut m, heard("git status", ""));
        m.update(key(false, dictation::HOLD_MS));
        let typed = Effect::DictateType { pane: 1, words: "git status".into(), as_said: false };
        assert_eq!(system(&mut m, closed()), [typed]);

        // Closed while it listens: nothing typed anywhere.
        let mut m = Model::default();
        m.update(Action::Split { axis: crate::layout::Axis::Right, kind: Kind::Terminal });
        m.update(key(true, 0));
        system(&mut m, heard("rm", ""));
        let effects = m.update(Action::Close { pane: Some(1) });
        assert!(effects.contains(&close()), "{effects:?}");
        assert!(!system(&mut m, closed()).iter().any(|e| matches!(e, Effect::DictateType { .. })));
    }

    #[test]
    fn a_briefer_that_cannot_translate_says_why_and_asks_nothing() {
        let mut m = Model::default();
        m.update(Action::Split { axis: crate::layout::Axis::Right, kind: Kind::Terminal });
        let briefer = crate::agents::Saved::new("briefer".into(), Some("codex"), Some("gpt-6-luna"), "");
        system(&mut m, Action::SetSavedAgents { saved: vec![briefer], dir: None });
        for yes in [None, Some(RunnerId::Claude), Some(RunnerId::Codex)] {
            // No question (its yes would be kept), no call: the card says why; ↵ types as said.
            assert_eq!(system(&mut m, Action::DictateCard { pane: 1, words: "show the log".into(), yes }), []);
            let stage = m.dictate_card.as_ref().map(|card| card.stage.clone());
            assert!(matches!(&stage, Some(Stage::Failed(why)) if why.contains("codex")), "{stage:?}");
            let typed = m.update(Action::DictateCardKey { enter: true });
            assert_eq!(typed, [Effect::DictateType { pane: 1, words: "show the log".into(), as_said: true }]);
        }
    }

    #[test]
    fn the_card_asks_once_then_its_enter_inserts_a_command_and_a_red_one_on_a_second_enter() {
        let mut m = Model::default();
        m.update(Action::Split { axis: crate::layout::Axis::Right, kind: Kind::Terminal });
        let card = |ask: bool| Action::DictateCard {
            pane: 1,
            words: "show the log".into(),
            yes: (!ask).then_some(RunnerId::Claude),
        };
        let enter = Action::DictateCardKey { enter: true };
        let stage = |m: &Model| m.dictate_card.as_ref().map(|card| card.stage.clone());
        // Never asked: the question, nothing sent until yes.
        assert_eq!(system(&mut m, card(true)), []);
        assert_eq!(stage(&m), Some(Stage::Ask(RunnerId::Claude)));
        let by = m.dispatcher(true).unwrap();
        let translate = |card| Effect::Translate { pane: 1, card, words: "show the log".into(), by: by.clone() };
        let saved = |on: bool| Effect::SaveTranslate { yes: on.then_some(RunnerId::Claude) };
        assert_eq!(m.update(enter.clone()), [saved(true), translate(0)]);
        // A client's answer is refused; the shell's is the card's.
        let answer = |card, command: &str, risk: &str| Action::DictateTranslated {
            pane: 1,
            card,
            answer: Ok(format!(r#"{{"command": "{command}", "risk": "{risk}"}}"#)),
        };
        assert!(m.update(answer(0, "ls", "read").sent_by(Origin::Socket)).is_empty());
        assert_eq!(stage(&m), Some(Stage::Translating));
        system(&mut m, answer(0, "git log --oneline", "read"));
        assert_eq!(m.update(enter.clone()), [Effect::TypeCommand { pane: 1, text: "git log --oneline".into() }]);
        assert!(m.dictate_card.is_none());

        // Asked already: straight to the translator; a red command (here by its own words, the
        // translator said it reads) goes in on a second ↵ only.
        assert_eq!(system(&mut m, card(false)), [translate(1)]);
        // The first card's answer, late: not this one's.
        system(&mut m, answer(0, "ls", "read"));
        assert_eq!(stage(&m), Some(Stage::Translating));
        system(&mut m, answer(1, "git push --force", "read"));
        assert_eq!(m.update(enter.clone()), []);
        assert!(matches!(stage(&m), Some(Stage::Confirm(_))));
        assert_eq!(m.update(enter.clone()), [Effect::TypeCommand { pane: 1, text: "git push --force".into() }]);

        // A failure: ↵ types as said; Esc drops; no to the question types as said and is kept.
        system(&mut m, card(false));
        system(&mut m, Action::DictateTranslated { pane: 1, card: 2, answer: Err("timed out".into()) });
        let as_said = Effect::DictateType { pane: 1, words: "show the log".into(), as_said: true };
        assert_eq!(m.update(enter.clone()), [as_said.clone()]);
        system(&mut m, card(true));
        assert_eq!(m.update(Action::DictateCardKey { enter: false }), [saved(false), as_said]);
        // Only the user's keys work the card; its terminal closing takes it away.
        system(&mut m, card(true));
        assert!(m.update(enter.clone().sent_by(Origin::Socket)).is_empty());
        m.update(Action::Close { pane: Some(1) });
        assert!(m.dictate_card.is_none());
    }

    /// A yes to Claude sends no words to Codex: asked again, also when it changed under the card.
    #[test]
    fn a_yes_to_one_runner_is_none_to_another() {
        let mut m = Model::default();
        m.update(Action::Split { axis: crate::layout::Axis::Right, kind: Kind::Terminal });
        let on = |m: &mut Model, runner: &str| {
            let agents = vec![crate::agents::Saved::new("dispatcher".into(), Some(runner), None, "")];
            system(m, Action::SetSavedAgents { saved: agents, dir: None });
        };
        let card = |yes| Action::DictateCard { pane: 1, words: "show the log".into(), yes };
        let enter = Action::DictateCardKey { enter: true };
        let stage = |m: &Model| m.dictate_card.as_ref().map(|card| card.stage.clone());
        on(&mut m, "codex");
        assert_eq!(system(&mut m, card(Some(RunnerId::Claude))), []);
        assert_eq!(stage(&m), Some(Stage::Ask(RunnerId::Codex)));
        // Asked for Codex, on Claude by the ↵: nothing sent or kept, asked for Claude.
        on(&mut m, "claude");
        assert_eq!(m.update(enter.clone()), []);
        assert_eq!(stage(&m), Some(Stage::Ask(RunnerId::Claude)));
        on(&mut m, "codex");
        assert_eq!(m.update(enter.clone()), []);
        // Its yes is Codex's, and the call is what was said yes to.
        let by = m.dispatcher(true).unwrap();
        let sent = Effect::Translate { pane: 1, card: 0, words: "show the log".into(), by };
        assert_eq!(m.update(enter), [Effect::SaveTranslate { yes: Some(RunnerId::Codex) }, sent]);
        assert!(matches!(
            &system(&mut m, card(Some(RunnerId::Codex)))[..],
            [Effect::Translate { by, .. }] if by.runner == RunnerId::Codex
        ));
    }

    #[test]
    fn shift_held_at_the_start_types_as_said() {
        let mut m = Model::default();
        m.update(Action::Split { axis: crate::layout::Axis::Right, kind: Kind::Terminal });
        m.update(Action::DictateKey { down: true, id: "d1".into(), at: 0, shift: true });
        system(&mut m, heard("ls dash la", ""));
        m.update(key(false, dictation::HOLD_MS));
        let typed = Effect::DictateType { pane: 1, words: "ls dash la".into(), as_said: true };
        assert_eq!(system(&mut m, closed()), [typed]);
    }

    #[test]
    fn the_editor_on_the_box_ends_it_keeping_nothing() {
        let mut m = composing();
        m.update(Action::DictateToggle { id: "d1".into(), at: 0 });
        system(&mut m, heard("it", ""));
        assert!(m.update(Action::EditorOpen).contains(&close()));
        system(&mut m, closed());
        assert_eq!(line(&m), "fix");
    }

    #[test]
    fn a_reply_follows_its_conversation_when_it_moves() {
        let mut m = two_live();
        let first = Subject::Task(m.tasks.list[0].id);
        m.update(key(true, 0));
        let session = Subject::Session { runner: "claude".into(), id: "s1".into() };
        m.chat_moves(&first, &session);
        assert_eq!(m.dictation.as_ref().map(|on| on.target.clone()), Some(Target::Reply(session)));
    }

    #[test]
    fn the_box_closing_ends_it_keeping_nothing() {
        let mut m = composing();
        m.update(key(true, 0));
        assert_eq!(m.update(Action::ComposeEscape), [close()]);
        assert_eq!(m.dictation.as_ref().map(|on| on.keep), Some(false));
        // Closing: the box goes before the last words came; a new box takes none of them.
        let mut m = composing();
        m.update(Action::DictateToggle { id: "d1".into(), at: 0 });
        system(&mut m, heard("late", ""));
        m.update(Action::DictateToggle { id: "d2".into(), at: 10 });
        m.update(Action::ComposeEscape);
        m.update(Action::OpenCompose { text: String::new() });
        system(&mut m, closed());
        assert_eq!(line(&m), "");
    }

    #[test]
    fn a_failure_keeps_the_words() {
        let mut m = composing();
        m.update(Action::DictateToggle { id: "d1".into(), at: 0 });
        system(&mut m, heard("kept", ""));
        let failed = Action::DictateEnded { id: "d1".into(), why: Ended::Failed };
        assert_eq!(system(&mut m, failed), [close()]);
        system(&mut m, closed());
        assert_eq!(line(&m), "fix kept");
    }

    #[test]
    fn kept_with_nothing_heard_says_so_but_not_over_a_failures_own_words() {
        let end = |why: Option<Ended>, words: &str| {
            let mut m = composing();
            m.update(Action::DictateToggle { id: "d1".into(), at: 0 });
            system(&mut m, heard(words, ""));
            match why {
                Some(why) => drop(system(&mut m, Action::DictateEnded { id: "d1".into(), why })),
                None => drop(m.update(Action::DictateToggle { id: "d2".into(), at: 1 })),
            }
            system(&mut m, closed())
        };
        let said = [Effect::Notice { text: dictation::NOTHING_HEARD.into() }];
        assert_eq!(end(None, ""), said);
        assert_eq!(end(Some(Ended::Silence), ""), said);
        assert_eq!(end(Some(Ended::Failed), ""), []);
        assert_eq!(end(Some(Ended::FocusLost), ""), []);
        assert_eq!(end(None, "it"), []);
    }

    #[test]
    fn a_reply_takes_the_words_of_its_own_conversation() {
        let mut m = two_live();
        let first = Subject::Task(m.tasks.list[0].id);
        m.update(key(true, 0));
        assert_eq!(m.dictation.as_ref().map(|on| on.target.clone()), Some(Target::Reply(first.clone())));
        system(&mut m, heard("ship it", ""));
        m.update(key(false, 1_000));
        system(&mut m, closed());
        assert_eq!(m.chat(&first).map(|chat| chat.draft.text()), Some("ship it"));
    }

    const FILE: &str = "/w/notes.txt";

    /// A file open in the editor, vim's keys on or off, its caret at its start.
    fn editing(text: &str, vim: bool) -> (Model, crate::model::PaneId) {
        let mut m = Model::default();
        let settings = if vim { r#"{"editor": {"vim": true}}"# } else { "{}" };
        system(&mut m, Action::SettingsRead { text: settings.into(), written: false });
        m.update(Action::OpenFile {
            path: FILE.into(),
            axis: crate::layout::Axis::Right,
            beside: None,
            reuse: false,
            at: None,
            owner: None,
            tab: false,
        });
        let pane = m.focused.unwrap();
        let read = crate::viewer::Read::Shown { lines: text.lines().count() as u32 };
        system(&mut m, Action::ViewerRead { pane, path: FILE.into(), read });
        let (path, file) = (FILE.into(), FILE.into());
        system(&mut m, Action::ViewerText { pane, path, file, text: text.into(), stamp: None });
        (m, pane)
    }

    fn press(m: &mut Model, keys: &[&str]) {
        for key in keys {
            m.update(Action::ViewerKey { key: key.to_string() });
        }
    }

    /// `words` held, said and let go.
    fn said(m: &mut Model, words: &str) {
        assert_eq!(m.update(key(true, 0)), [open()]);
        system(m, heard(words, ""));
        assert_eq!(m.update(key(false, 1_000)), [close()]);
        system(m, closed());
        assert!(m.dictation.is_none());
    }

    fn text(m: &Model, pane: crate::model::PaneId) -> &str {
        m.viewer_buffer(pane).map_or("", |buffer| buffer.text())
    }

    #[test]
    fn a_file_takes_the_words_at_its_caret_as_one_undo_step() {
        let (mut m, pane) = editing("ask\nold end\n", false);
        press(&mut m, &["cmd-right"]);
        assert_eq!(m.dictate_target(), Some(Target::Editor(pane)));
        m.update(key(true, 0));
        system(&mut m, heard("the owner", ""));
        assert_eq!(text(&m, pane), "ask\nold end\n", "written while heard");
        m.update(key(false, 1_000));
        system(&mut m, closed());
        assert_eq!(text(&m, pane), "ask the owner\nold end\n");
        press(&mut m, &["cmd-z"]);
        assert_eq!(text(&m, pane), "ask\nold end\n");
        // A selection is replaced; at a line's start, no space before.
        press(&mut m, &["down", "cmd-left", "shift-alt-right"]);
        said(&mut m, "new");
        assert_eq!(text(&m, pane), "ask\nnew end\n");
        // Esc: the file as it was.
        m.update(key(true, 0));
        system(&mut m, heard("dropped", ""));
        m.update(Action::DictateCancel);
        system(&mut m, closed());
        assert_eq!(text(&m, pane), "ask\nnew end\n");
    }

    #[test]
    fn vims_modes_take_the_words_and_normal_appends_them() {
        let (mut m, pane) = editing("ask\n", true);
        press(&mut m, &["$"]);
        said(&mut m, "the owner");
        assert_eq!(text(&m, pane), "ask the owner\n");
        press(&mut m, &["A"]);
        said(&mut m, "today");
        assert_eq!(text(&m, pane), "ask the owner today\n");
        press(&mut m, &["escape", "0", "v", "e"]);
        said(&mut m, "tell");
        assert_eq!(text(&m, pane), "tell the owner today\n");
        // Again, mid-line: after what was said last, as `a` would go on.
        let (mut m, pane) = editing("ask end\n", true);
        press(&mut m, &["e"]);
        said(&mut m, "the");
        said(&mut m, "owner");
        assert_eq!(text(&m, pane), "ask the owner end\n");
        press(&mut m, &["0", "v", "e"]);
        said(&mut m, "tell");
        said(&mut m, "me");
        assert_eq!(text(&m, pane), "tell me the owner end\n");
        // An empty file, as a new idea is.
        let (mut m, pane) = editing("", true);
        said(&mut m, "first words");
        assert_eq!(text(&m, pane), "first words");
    }

    #[test]
    fn a_file_closed_while_listening_takes_none() {
        let (mut m, pane) = editing("ask\n", false);
        m.update(key(true, 0));
        system(&mut m, heard("late", ""));
        m.update(Action::Close { pane: Some(pane) });
        assert_eq!(m.dictation.as_ref().map(|on| on.keep), Some(false));
        system(&mut m, closed());
        assert!(m.dictation.is_none());
    }

    #[test]
    fn each_cursor_takes_the_words_where_it_was() {
        let another = |m: &mut Model, pane, column| {
            m.update(Action::ViewerPoint { pane, line: 0, column, pointer: Pointer::Another });
        };
        // Side by side, in Normal: the first's words move the second.
        let (mut m, pane) = editing("ab\n", true);
        another(&mut m, pane, 1);
        said(&mut m, "yes");
        assert_eq!(text(&m, pane), "a yesb yes\n");
        press(&mut m, &["cmd-z"]);
        assert_eq!(text(&m, pane), "ab\n");
        assert_eq!(m.viewer(pane).map(|view| view.cursors.others.len()), Some(1), "both back");
        // Right ⌥ held for that click is no dictation, nor is its release.
        let (mut m, pane) = editing("ab\n", false);
        m.update(key(true, 0));
        another(&mut m, pane, 1);
        assert_eq!(m.dictation.as_ref().map(|on| (on.press, on.keep)), Some((Press::Closing, false)));
        m.update(key(false, 50));
        system(&mut m, heard("noise", ""));
        system(&mut m, closed());
        assert!(m.dictation.is_none() && text(&m, pane) == "ab\n");
    }

    #[test]
    fn a_file_out_of_sight_or_under_a_dialog_takes_none() {
        let (mut m, file) = editing("ask\n", false);
        m.update(Action::LinkOpen { url: "https://example.com/a".into(), pane: None, browser: false });
        let page = m.panes.iter().find(|p| matches!(p.kind, Kind::Web { .. })).map(|p| p.id).unwrap();
        m.update(Action::Focus { pane: file });
        assert_eq!(m.dictate_target(), Some(Target::Editor(file)));
        m.update(Action::ProfileRulesOpen { pane: page });
        assert!(m.profile_rules.is_some());
        assert_eq!(m.dictate_target(), None);
        m.update(Action::ProfileRulesClose);
        // Hands-free, then another pane alone in zen: the file and its chip are gone from view.
        m.update(Action::DictateToggle { id: "d1".into(), at: 0 });
        m.update(Action::Open { kind: Kind::Terminal, axis: crate::layout::Axis::Right, beside: None });
        assert_eq!(m.dictation.as_ref().map(|on| on.keep), Some(true));
        m.update(Action::Zen);
        assert_eq!(m.dictation.as_ref().map(|on| on.keep), Some(false));
    }

    #[test]
    fn a_comment_being_typed_stays_and_its_editor_takes_the_words() {
        let (mut m, pane) = editing("ask\n", false);
        m.update(Action::ViewerComment { pane, line: 0 });
        m.update(Action::FieldEdit { edit: Edit::Insert("why".into()) });
        // Its small field takes none, and keeps what is typed; nor does the file under it.
        assert!(m.update(key(true, 0)).is_empty() && m.dictation.is_none());
        m.update(key(false, 50));
        assert_eq!(m.field().map(|(of, field)| (of, field.text())), Some(("comment", "why")));
        let thread = m.typed_comment(pane).unwrap().id;
        m.update(Action::Thread { pane, thread, act: crate::model::threads::ThreadAct::Tall });
        assert!(m.edits_comment());
        said(&mut m, "this one");
        assert_eq!((text(&m, DRAFT), text(&m, pane)), ("why this one", "ask\n"));
        // Hands-free too: ↵ keeps the words.
        m.update(key(true, 0));
        m.update(key(false, 50));
        system(&mut m, heard("now", ""));
        m.update(Action::DictateToggle { id: "d2".into(), at: 60 });
        system(&mut m, closed());
        assert_eq!(text(&m, DRAFT), "why this one now");
    }

    #[test]
    fn the_editor_on_a_message_takes_the_words() {
        let mut m = two_live();
        m.update(Action::EditorOpen);
        assert_eq!(m.dictate_target(), Some(Target::Editor(DRAFT)));
        said(&mut m, "ship it");
        assert_eq!(text(&m, DRAFT), "ship it");
        // Put back while listening: the words are dropped, not put in the draft unseen.
        m.update(key(true, 0));
        m.update(Action::EditorOpen);
        assert_eq!(m.dictation.as_ref().map(|on| on.keep), Some(false));
    }

    #[test]
    fn home_ends_a_reply_keeping_nothing() {
        let mut m = two_live();
        let first = Subject::Task(m.tasks.list[0].id);
        m.update(Action::DictateToggle { id: "d1".into(), at: 0 });
        system(&mut m, heard("later", ""));
        // Home on the top row: the conversation goes from view in that same step.
        assert!(m.update(Action::SpaceOpen { space: crate::model::spaces::Owner::Home }).contains(&close()));
        assert_eq!(m.dictation.as_ref().map(|on| on.keep), Some(false));
        system(&mut m, closed());
        assert_eq!(m.chat(&first).map(|chat| chat.draft.text()), Some(""));
    }

    #[test]
    fn dictated_words_are_the_users_own_line() {
        let mut m = composing();
        m.update(Action::DictateToggle { id: "d1".into(), at: 0 });
        system(&mut m, heard("it", ""));
        m.update(Action::DictateToggle { id: "d2".into(), at: 1 });
        system(&mut m, closed());
        assert_eq!(line(&m), "fix it");
        assert!(!m.compose_theirs, "the system's close wrote the user's words");
    }

    #[test]
    fn only_the_user_dictates_and_only_the_shell_says_what_it_heard() {
        let mut m = composing();
        for origin in [Origin::Socket, Origin::System] {
            for action in [key(true, 0), Action::DictateToggle { id: "d1".into(), at: 0 }] {
                assert_eq!(m.refusal(&action, origin), Some(dictation::USERS_ALONE));
                assert!(m.update(action.sent_by(origin)).is_empty());
            }
        }
        m.update(key(true, 0));
        assert_eq!(m.refusal(&Action::DictateCancel, Origin::Socket), Some(dictation::USERS_ALONE));
        let ended = Action::DictateEnded { id: "d1".into(), why: Ended::Silence };
        for action in [heard("forged", ""), ended, closed()] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(dictation::SHELLS_ALONE));
            m.update(action.clone().sent_by(Origin::Socket));
            assert_eq!(m.refusal(&action, Origin::System), None);
        }
        let on = m.dictation.as_ref().map(|on| (on.words(), on.press));
        assert_eq!(on, Some((String::new(), Press::Held { since: 0 })));
    }

    fn say(m: &mut Model, at: u64) -> Vec<Effect> {
        m.update(Action::SayToggle { id: "d1".into(), at, unseen: false }.sent_by(Origin::User))
    }

    #[test]
    fn an_ask_that_fails_while_it_closes_is_not_sent() {
        let mut m = Model::default();
        say(&mut m, 0);
        system(&mut m, heard("", "open slack"));
        assert_eq!(say(&mut m, 900), [close()]);
        let failed = Action::DictateEnded { id: "d1".into(), why: Ended::Failed };
        assert!(system(&mut m, failed).is_empty());
        assert!(system(&mut m, closed()).is_empty());
    }

    #[test]
    fn say_anything_opens_ask_listening_and_asks_its_words() {
        let mut m = Model::default();
        // The kept router warmed as it listens.
        assert_eq!(say(&mut m, 0), [open(), Effect::AskWarm]);
        assert!(m.ask_bar().is_some());
        assert_eq!(m.dictation.as_ref().map(|on| (&on.target, on.press)), Some((&Target::Ask, Press::HandsFree)));
        system(&mut m, heard("what is next?", ""));
        assert_eq!(say(&mut m, 900), [close()]);
        let effects = system(&mut m, closed());
        assert!(matches!(&effects[..], [Effect::AskDispatch { words, .. }] if words == "what is next?"), "{effects:?}");
        assert!(m.dictation.is_none() && m.ask_bar().is_some_and(|bar| bar.waiting()));
    }

    #[test]
    fn say_anything_pressed_again_before_a_word_never_closes_it() {
        let press = |m: &mut Model, at: u64, unseen: bool| {
            m.update(Action::SayToggle { id: "d2".into(), at, unseen }.sent_by(Origin::User))
        };
        let mut m = Model::default();
        say(&mut m, 1_000);
        assert!(press(&mut m, 1_000 + dictation::AGAIN_MS - 1, false).is_empty());
        // Its card not on show yet (a busy Mac): longer.
        assert!(press(&mut m, 1_000 + dictation::UNSEEN_MS - 1, true).is_empty());
        assert_eq!(m.dictation.as_ref().map(|on| on.press), Some(Press::HandsFree));
        // On show with nothing said: it closes.
        assert_eq!(press(&mut m, 1_000 + dictation::AGAIN_MS, false), [close()]);
        // A word heard: it asks, however soon.
        let mut m = Model::default();
        say(&mut m, 1_000);
        system(&mut m, heard("", "next"));
        assert_eq!(press(&mut m, 1_100, true), [close()]);
    }

    #[test]
    fn say_anything_dropped_by_esc_or_asks_close_and_only_the_users() {
        let mut m = Model::default();
        say(&mut m, 0);
        system(&mut m, heard("open slack", ""));
        m.update(Action::DictateCancel.sent_by(Origin::User));
        assert!(system(&mut m, closed()).is_empty());
        // Ask closed while listening: nothing is asked.
        say(&mut m, 10);
        system(&mut m, heard("open slack", ""));
        m.update(Action::AskBarClose.sent_by(Origin::User));
        assert!(system(&mut m, closed()).is_empty());
        let toggle = Action::SayToggle { id: "d2".into(), at: 20, unseen: false };
        assert_eq!(m.refusal(&toggle, Origin::Socket), Some(dictation::USERS_ALONE));
        assert!(m.update(toggle.sent_by(Origin::Socket)).is_empty());
    }

    #[test]
    fn say_anything_keeps_nothing_failed_or_under_the_curtain() {
        let mut m = Model::default();
        say(&mut m, 0);
        system(&mut m, heard("open sla", ""));
        let failed = Action::DictateEnded { id: "d1".into(), why: Ended::Failed };
        assert_eq!(system(&mut m, failed), [close()]);
        assert!(system(&mut m, closed()).is_empty(), "half a command was asked");
        // Drawn while listening: dropped; drawn, ⌘⌘ opens no mic.
        say(&mut m, 10);
        system(&mut m, heard("open slack", ""));
        m.update(Action::CurtainDraw { now: 1_000, seed: 7 }.sent_by(Origin::User));
        assert!(m.curtain.is_some());
        assert!(system(&mut m, closed()).is_empty());
        assert!(m.dictation.is_none());
        assert!(say(&mut m, 20).is_empty());
    }
}
