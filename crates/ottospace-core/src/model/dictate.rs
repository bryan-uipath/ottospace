//! The model's side of dictation (`crate::dictation`): which box takes the words, what the key,
//! the mic button, Esc and the shell's news do, and when it ends. Who may send each is
//! `Model::refusal`.

use super::{Action, Effect, Model};
use crate::dictation::{self, Ended, On, Press, Target};
use crate::edit::{Edit, Field};
use crate::features::Feature;

impl Model {
    /// The box that would take the words now: the one with the keyboard.
    fn dictate_target(&self) -> Option<Target> {
        match self.field()?.0 {
            "compose" => Some(Target::Compose),
            "talk" => self.shown_draft_chat().map(|chat| Target::Reply(chat.subject.clone())),
            _ => None,
        }
    }

    /// The field `target` names, while it is open: a box closed, or another conversation shown,
    /// is not it.
    pub(super) fn dictate_field(&self, target: &Target) -> Option<&Field> {
        match target {
            Target::Compose => self.compose.as_ref(),
            Target::Reply(subject) => {
                self.shown_draft_chat().filter(|chat| chat.subject == *subject).and_then(|_| self.talk_draft())
            }
        }
    }

    pub(crate) fn dictate_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        let press = self.dictation.as_ref().map(|on| on.press);
        match action {
            Action::DictateKey { down: true, id, at } => match press {
                None => self.dictate_start(id, Press::Held { since: at }, at, effects),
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
            Action::DictateCancel => self.dictate_stop(false, effects),
            Action::DictateHeard { id, settled, volatile } => {
                if let Some(on) = self.dictation.as_mut().filter(|on| on.id == id) {
                    on.heard(&settled, &volatile);
                }
            }
            Action::DictateEnded { id, why } if self.dictation.as_ref().is_some_and(|on| on.id == id) => {
                if let Ended::Failed(text) = why {
                    effects.push(Effect::Notice { text });
                }
                self.dictate_stop(true, effects);
            }
            Action::DictateEnded { .. } => {}
            Action::DictateClosed { id } => {
                let closed = self.dictation.take_if(|on| on.id == id && on.press == Press::Closing);
                if let Some(on) = closed {
                    self.dictate_insert(&on.target, &on.words());
                }
            }
            _ => {}
        }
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

    /// Stops listening. `keep`: its words go in once the mic's last ones came (`DictateClosed`);
    /// else they go now, and nothing is inserted.
    fn dictate_stop(&mut self, keep: bool, effects: &mut Vec<Effect>) {
        let Some(on) = self.dictation.as_mut() else { return };
        if on.press != Press::Closing {
            effects.push(Effect::MicClose { id: on.id.clone() });
        }
        if keep {
            on.press = Press::Closing;
        } else {
            self.dictation = None;
        }
    }

    /// The words at the cursor of `target`'s field, replacing its selection, a space before them
    /// unless one is there. A field closed meanwhile takes none.
    fn dictate_insert(&mut self, target: &Target, words: &str) {
        let Some(field) = self.dictate_field(target) else { return };
        let before = field.text()[..field.selection().start].chars().last();
        let text = dictation::joined(before, words, "");
        if text.is_empty() {
            return;
        }
        match target {
            Target::Compose => {
                self.compose_picker = None;
                self.compose_note = None;
                if let Some(field) = &mut self.compose {
                    field.apply(Edit::Paste(text));
                }
            }
            Target::Reply(_) => self.talk_edit(Edit::Paste(text)),
        }
    }

    /// After each step: one whose box closed, or whose flag went off, ends, keeping nothing.
    pub(super) fn settle_dictation(&mut self, effects: &mut Vec<Effect>) {
        let Some(on) = &self.dictation else { return };
        if !self.features.on(Feature::Dictation) || self.dictate_field(&on.target).is_none() {
            self.dictate_stop(false, effects);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::chat::tests::two_live;
    use super::*;
    use crate::model::Origin;
    use crate::talk::Subject;

    fn key(down: bool, at: u64) -> Action {
        Action::DictateKey { down, id: "d1".into(), at }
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
    fn esc_keeps_nothing_and_a_late_close_inserts_nothing() {
        let mut m = composing();
        m.update(key(true, 0));
        system(&mut m, heard("words", ""));
        assert_eq!(m.update(Action::DictateCancel), [close()]);
        assert!(m.dictation.is_none());
        system(&mut m, closed());
        assert_eq!(line(&m), "fix");
    }

    #[test]
    fn the_last_words_of_one_never_land_in_the_next() {
        let mut m = composing();
        m.update(Action::DictateToggle { id: "a".into(), at: 0 });
        m.update(Action::DictateCancel);
        m.update(Action::DictateToggle { id: "b".into(), at: 10 });
        // `a`'s late results and close: not `b`'s.
        system(&mut m, Action::DictateHeard { id: "a".into(), settled: "old".into(), volatile: String::new() });
        system(&mut m, Action::DictateClosed { id: "a".into() });
        system(&mut m, Action::DictateHeard { id: "b".into(), settled: "new".into(), volatile: String::new() });
        assert_eq!(m.dictation.as_ref().map(On::words), Some("new".into()));
        m.update(Action::DictateToggle { id: "c".into(), at: 20 });
        system(&mut m, Action::DictateClosed { id: "b".into() });
        assert_eq!(line(&m), "fix new");
    }

    #[test]
    fn with_no_box_the_status_bar_says_where_to_go() {
        let mut m = Model::default();
        assert_eq!(m.update(key(true, 0)), [Effect::Notice { text: dictation::NO_TARGET.into() }]);
        assert!(m.dictation.is_none());
    }

    #[test]
    fn the_box_closing_ends_it_keeping_nothing() {
        let mut m = composing();
        m.update(key(true, 0));
        assert_eq!(m.update(Action::ComposeEscape), [close()]);
        assert!(m.dictation.is_none());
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
    fn the_flag_off_ends_it() {
        let mut m = composing();
        m.update(key(true, 0));
        let features = crate::features::Features::default();
        assert!(m.update(Action::SetFeatures { features }).contains(&close()));
        assert!(m.dictation.is_none());
    }

    #[test]
    fn a_failure_says_why_and_keeps_the_words() {
        let mut m = composing();
        m.update(Action::DictateToggle { id: "d1".into(), at: 0 });
        system(&mut m, heard("kept", ""));
        let failed = Action::DictateEnded { id: "d1".into(), why: Ended::Failed("the microphone stopped".into()) };
        assert_eq!(system(&mut m, failed), [Effect::Notice { text: "the microphone stopped".into() }, close()]);
        system(&mut m, closed());
        assert_eq!(line(&m), "fix kept");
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
        for action in [heard("x", ""), closed()] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(dictation::SHELLS_ALONE));
            assert_eq!(m.refusal(&action, Origin::System), None);
        }
        m.update(heard("forged", "").sent_by(Origin::Socket));
        assert_eq!(m.dictation.as_ref().map(On::words), Some(String::new()));
    }
}
