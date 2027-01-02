//! A waiting agent's card beside it in a code city (`docs/ai/code-city/answer-card.md`): a shortcut to
//! the card its conversation shows. It names a task, never a request: what it draws and answers is the
//! front card of that task's chat, so an answer in either place resolves both.

use super::chat::{self, CardId, Key};
use super::city::{At, Who};
use super::{Action, Effect, Model};
use crate::ask::Act;
use crate::edit::Edit;
use crate::talk::Subject;
use crate::tasks::TaskId;

/// The one open card. `keys`: the keyboard is in it, never while it is in the conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CityCard {
    pub at: At,
    pub task: TaskId,
    pub keys: bool,
}

/// What the user does to the card. `card`: the request they saw, as in `TalkAnswer`.
#[derive(Clone, Debug, PartialEq)]
pub enum CardStep {
    Open {
        at: At,
        task: TaskId,
    },
    /// A press on it: it takes the keyboard.
    Keys,
    Answer {
        card: CardId,
        allow: bool,
    },
    Expand {
        card: CardId,
    },
    /// Words for a Deny.
    Note {
        card: CardId,
    },
    Ask {
        card: CardId,
        act: Act,
    },
    /// Out of a Deny's words, else the card closes. It answers nothing, on a question too.
    Esc,
    Close,
}

impl CardStep {
    /// What the conversation's card asks for, as this card's. None: not a card's.
    pub fn of(action: &Action, front: &CardId) -> Option<Self> {
        Some(match action {
            Action::TalkAnswer { card, allow } => Self::Answer { card: card.clone(), allow: *allow },
            Action::TalkExpand { card } => Self::Expand { card: card.clone() },
            Action::TalkDenyNote { card } => Self::Note { card: card.clone() },
            Action::TalkAsk { card, act } => Self::Ask { card: card.clone(), act: *act },
            // ↵ under a Deny's words.
            Action::TalkSend => Self::Answer { card: front.clone(), allow: false },
            _ => return None,
        })
    }

    /// The request it is for, if one.
    pub fn card(&self) -> Option<&CardId> {
        match self {
            Self::Answer { card, .. } | Self::Expand { card } | Self::Note { card } | Self::Ask { card, .. } => {
                Some(card)
            }
            Self::Open { .. } | Self::Keys | Self::Esc | Self::Close => None,
        }
    }
}

/// Space kept between the card, its agent's icon and its place's edges.
const GAP: f32 = 12.;

/// The most a card may measure in a place of `size`: an icon `icon` wide has room beside it.
pub fn most(icon: f32, [w, h]: [f32; 2]) -> [f32; 2] {
    [(w - icon - 3. * GAP).max(1.), (h - 2. * GAP).max(1.)]
}

/// Where in a place of `room` its icon should stand (shares) for a card of `size` right of it, the pair in
/// the middle.
pub fn stand(icon: f32, size: [f32; 2], room: [f32; 2]) -> [f32; 2] {
    let x = (room[0] - icon - GAP - size[0]) / 2. + icon / 2.;
    [x.max(GAP + icon / 2.) / room[0], 0.5]
}

/// Where a card of `size` goes beside `icon` (`[x, y, w, h]`), inside a place of `room`, and whether it leaves the
/// icon clear: right of it, else left, below, above, else as near as its place allows.
pub fn beside(icon: [f32; 4], size: [f32; 2], room: [f32; 2]) -> ([f32; 2], bool) {
    let [x, y, w, h] = icon;
    let [cw, ch] = size;
    let high = [room[0] - GAP - cw, room[1] - GAP - ch];
    // The near edge wins where the card is larger than its place: its top is always read.
    let clamp = |at: [f32; 2]| [at[0].min(high[0]).max(GAP), at[1].min(high[1]).max(GAP)];
    let (mid_x, mid_y) = (x + w / 2. - cw / 2., y + h / 2. - ch / 2.);
    let sides = [[x + w + GAP, mid_y], [x - GAP - cw, mid_y], [mid_x, y + h + GAP], [mid_x, y - GAP - ch]];
    let shown = x >= 0. && y >= 0. && x + w <= room[0] && y + h <= room[1];
    let clears = |at: &[f32; 2]| at[0] + cw <= x || at[0] >= x + w || at[1] + ch <= y || at[1] >= y + h;
    let fits = |at: &[f32; 2]| at[0] <= high[0] && at[1] <= high[1];
    match sides.map(clamp).into_iter().find(|at| clears(at) && fits(at)) {
        Some(at) => (at, shown),
        None => (clamp(sides[0]), false),
    }
}

impl Model {
    pub fn city_card(&self) -> Option<CityCard> {
        self.city_card
    }

    /// The city's card has the keyboard.
    pub(crate) fn city_card_keys(&self) -> bool {
        self.city_card.is_some_and(|card| card.keys)
    }

    /// The conversation whose card the city shows.
    pub fn city_card_chat(&self) -> Option<&chat::Chat> {
        self.chat(&Subject::Task(self.city_card?.task)).filter(|chat| asks(chat))
    }

    fn city_card_chat_mut(&mut self) -> Option<&mut chat::Chat> {
        let task = self.city_card?.task;
        self.chat_mut(&Subject::Task(task)).filter(|chat| asks(chat))
    }

    /// Task `task`'s agent stands in the city at `at`, waiting with a card to answer. Not in the side
    /// rail's backdrop, a window of its own, nor a place too small for a city (`city_small`).
    pub(super) fn city_asks(&self, at: At, task: TaskId) -> bool {
        let stands = |city: super::city::City| city.agents.iter().any(|a| a.who == Who::Task(task) && a.needs);
        !matches!(at, At::Rail | At::Curtain)
            && !matches!(at, At::Pane(id) if self.city_small.contains(&id))
            && self.zoom.is_none()
            && self.chat(&Subject::Task(task)).is_some_and(asks)
            && self.empty_places().contains(&at)
            && self.city_at(at).is_some_and(stands)
    }

    pub(super) fn city_card_act(&mut self, step: CardStep, effects: &mut Vec<Effect>) {
        if let CardStep::Open { at, task } = step {
            if self.city_asks(at, task) {
                self.city_card = Some(CityCard { at, task, keys: false });
                self.city_card_take(effects);
            }
            return;
        }
        if self.city_card.is_none() {
            return;
        }
        match step {
            CardStep::Close => return self.city_card = None,
            CardStep::Esc => {
                if !self.city_card_chat_mut().is_some_and(|chat| std::mem::take(&mut chat.deny)) {
                    self.city_card = None;
                }
                return;
            }
            // Before the answer: one that focuses a pane (`ask_act`) keeps the keyboard there.
            _ => self.city_card_take(effects),
        }
        // Another agent's, its run before's, or one answered since: nothing.
        if step.card().is_some_and(|card| self.city_card_chat().and_then(chat::Chat::card_shown).as_ref() != Some(card))
        {
            return;
        }
        match step {
            CardStep::Answer { card, allow } => self.answer_act(&card, allow, effects),
            CardStep::Ask { card, act } => self.ask_act(&card.of, card.ticket, act, effects),
            CardStep::Expand { card } => {
                if let Some(chat) = self.card_chat_mut(&card) {
                    chat.transcript.expand();
                }
            }
            CardStep::Note { card } => self.deny_note(&card),
            CardStep::Open { .. } | CardStep::Keys | CardStep::Esc | CardStep::Close => {}
        }
    }

    /// The keyboard goes into the card, out of whatever had it.
    pub(super) fn city_card_take(&mut self, effects: &mut Vec<Effect>) {
        if self.annotated().is_some() || self.bug.is_some() {
            return;
        }
        // Another's step puts no keyboard on it (`users_keys`).
        if !self.may_key_request() && !self.city_card_keys() {
            return;
        }
        self.leave(effects);
        self.leave_visual(effects);
        self.list = None;
        if let Some(card) = &mut self.city_card {
            card.keys = true;
        }
    }

    /// What `key` does while the card has the keyboard: the conversation's card's keys, but Esc closes it.
    pub fn city_card_key(&self, key: &str, mods: crate::keys::Mods) -> Key {
        let Some(chat) = self.city_card_chat() else { return Key::Swallow };
        let Some(front) = chat.card_shown() else { return Key::Swallow };
        if key == "escape" && !mods.cmd {
            return Key::Act(Action::CityCard { step: CardStep::Esc });
        }
        let key = match chat.form() {
            Some(form) => chat::ask_key(key, mods, &front, form.on_other()),
            None => chat::key(key, mods, (!chat.deny).then_some(&front)),
        };
        match key {
            Key::Act(act) => {
                CardStep::of(&act, &front).map_or(Key::Swallow, |step| Key::Act(Action::CityCard { step }))
            }
            key => key,
        }
    }

    /// The words typed in the card: a Deny's, or a question's "Other…".
    pub(super) fn city_card_field(&self) -> Option<&crate::edit::Field> {
        self.city_card_chat()?.card_field()
    }

    pub(super) fn city_card_edit(&mut self, edit: Edit) {
        if let Some(chat) = self.city_card_chat_mut() {
            chat.card_edit(edit);
        }
    }

    /// The city pane of the tab on show in which `task`'s agent waits: where ⌘J's card shows.
    fn city_pane_asking(&self, task: TaskId) -> Option<At> {
        let cities = self.shown_panes().into_iter().map(At::Pane).filter(|at| self.dedicated_city(*at));
        cities.into_iter().find(|at| self.city_asks(*at, task))
    }

    /// After every step. ⌘J's card shows where its agent stands, the keyboard left to the conversation. An
    /// open one closes once its agent waits no more there: answered in either place, withdrawn, its agent
    /// ended, or its city gone. The agent's next request, if one waits behind, shows in its place.
    pub(super) fn settle_city_card(&mut self, effects: &mut Vec<Effect>) {
        if let Some(task) = self.city_card_due.take() {
            self.city_card = self.city_pane_asking(task).map(|at| CityCard { at, task, keys: false });
        }
        let Some(card) = self.city_card else { return };
        if self.answered_task() == Some(card.task) {
            effects.push(Effect::CityGlow { at: card.at, task: card.task });
        }
        if !self.city_asks(card.at, card.task) {
            self.city_card = None;
            return;
        }
        let drawing = self.annotated().is_some() || self.bug.is_some();
        let elsewhere = self.live.is_some() || self.list.is_some() || self.visual.is_some() || drawing;
        let talks = self.talk.as_ref().is_some_and(|talk| talk.keys);
        self.city_card = Some(CityCard { keys: card.keys && !elsewhere && !talks, ..card });
    }
}

/// `chat` has a card its running agent waits on.
fn asks(chat: &chat::Chat) -> bool {
    chat.transcript.live && !chat.transcript.cards.is_empty()
}

#[cfg(test)]
mod tests;
