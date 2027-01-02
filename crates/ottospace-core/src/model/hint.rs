//! A call's parameters, in a card over the line while it is typed: they come as `(` or a `,` is, of a server that is
//! ready, or by ⇧⌘Space, and follow the caret until it is in no call. One question at a time: the caret may move on
//! meanwhile, and is then asked about again.

use super::language::{Hover, Place, Revision, Shows, Want};
use super::{Effect, Model, PaneId};

/// The call the caret is in, as its server says it: `label` is `before`, the parameter typed now, then `after`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Call {
    pub before: String,
    pub part: String,
    pub after: String,
    /// What is said of that parameter, or of all of it.
    pub about: String,
    /// How many other ways it may be called.
    pub others: usize,
}

/// Where the caret is, in which text.
type At = (Revision, usize);

#[derive(Debug)]
pub(super) struct Hint {
    pane: PaneId,
    file: String,
    /// Where the card hangs: where the caret was as it came.
    from: usize,
    /// The question on its way, and of where.
    asked: Option<(u64, At)>,
    /// Where the last answer is of.
    told: Option<At>,
    call: Option<Call>,
}

impl Hint {
    pub(super) fn shown(&self) -> bool {
        self.call.is_some()
    }
}

impl Model {
    /// The call typed in viewer `pane`, and the byte its card hangs at.
    pub fn language_call(&self, pane: PaneId) -> Option<(&Call, usize)> {
        let hint = self.language.hint.as_ref().filter(|hint| hint.pane == pane)?;
        Some((hint.call.as_ref()?, hint.from))
    }

    fn hint_at(&self, pane: PaneId) -> Option<At> {
        Some((self.doc(pane)?.revision(), self.viewer(pane)?.caret.as_ref()?.head))
    }

    /// `text` was typed in viewer `pane`.
    pub(super) fn hint_typed(&mut self, pane: PaneId, text: &str) {
        let asks = self.language.suggests && self.by_user && self.completes(pane) && text.ends_with(['(', ',']);
        let Some(file) = self.language_file(pane).filter(|file| asks && self.language_ready(file)) else { return };
        // One inside another's hangs at its own.
        if self.language.hint.is_none() || text.ends_with('(') {
            self.hint_begins(pane, file);
        }
    }

    fn hint_begins(&mut self, pane: PaneId, file: String) {
        let Some((_, from)) = self.hint_at(pane) else { return };
        // The new question takes the last one's place.
        let call = self.language.hint.take().filter(|hint| hint.pane == pane).and_then(|hint| hint.call);
        self.language.hint = Some(Hint { pane, file, from, asked: None, told: None, call });
    }

    /// ⇧⌘Space: asked as the hover is, which says why none comes. One on show follows the caret already.
    pub(super) fn hint_ask(&mut self, effects: &mut Vec<Effect>) {
        if self.language.hint.as_ref().is_none_or(|hint| !hint.shown()) {
            self.language.hint = None;
            self.hover_ask(Want::Call, effects);
        }
    }

    /// The answer to a `Want::Call`: the key's, or the card's own.
    pub(super) fn hint_told(&mut self, ask: u64, said: Result<Option<Call>, String>) {
        let keyed = |hover: &&mut Hover| (hover.ask, hover.want) == (ask, Want::Call) && hover.shows == Shows::Waiting;
        if let Some(hover) = self.language.hover.as_mut().filter(keyed) {
            let (pane, file) = (hover.pane, hover.file.clone());
            match said {
                Ok(Some(call)) => {
                    self.language.hover = None;
                    self.hint_begins(pane, file);
                    let told = self.hint_at(pane);
                    self.language.hint.iter_mut().for_each(|hint| (hint.call, hint.told) = (Some(call.clone()), told));
                }
                Ok(None) => hover.shows = Shows::Nothing,
                Err(why) => hover.shows = Shows::Failed(why),
            }
            return;
        }
        let Some(hint) = self.language.hint.as_mut() else { return };
        let Some((_, at)) = hint.asked.take_if(|(asked, _)| *asked == ask) else { return };
        (hint.told, hint.call) = (Some(at), said.ok().flatten());
    }

    /// After every step: it goes once the caret is in no call, or types no more; else it is asked where that is now.
    pub(super) fn settle_hint(&mut self, keys: impl Fn(PaneId) -> bool, effects: &mut Vec<Effect>) {
        let Some(hint) = &self.language.hint else { return };
        let (pane, at) = (hint.pane, self.hint_at(hint.pane));
        let stays = keys(pane) && self.completes(pane) && self.language_file(pane).as_ref() == Some(&hint.file);
        let place = self.language.on(&hint.file).filter(|place| self.language_at(&place.repo).is_some());
        let Some((Place { repo, .. }, at)) = place.cloned().zip(at).filter(|_| stays) else {
            return self.language.hint = None;
        };
        let (over, due) = (hint.told == Some(at) && hint.call.is_none(), hint.told != Some(at));
        if over {
            self.language.hint = None;
        } else if due && hint.asked.is_none() {
            self.language.asks += 1;
            let ask = self.language.asks;
            let Some(hint) = &mut self.language.hint else { return };
            hint.asked = Some((ask, at));
            effects.push(Effect::LanguageAsk { ask, want: Want::Call, repo, file: hint.file.clone(), byte: at.1 });
        }
    }
}
