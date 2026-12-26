//! Zen (⌘⇧↵): the focused pane alone, over the whole display. A view: the split tree is untouched,
//! and what is hidden runs on. The user's alone. Design: `docs/ai/zen.md`.

use serde::Serialize;

use super::{Effect, Left, Model, Origin, PaneId};

/// Why a client's zen is refused: it hides the user's other panes and fills their display.
pub const USERS_ALONE: &str = "only the user starts or ends zen";
/// ⌘⇧↵ on Home or an empty tab.
pub const NO_PANE: &str = "No pane to show alone";
/// ⌘⇧↵ while a capture's draft is open: zen would hide it.
pub const CAPTURING: &str = "Finish the capture first";

/// Zen while it is on.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Zen {
    /// The pane shown alone: the focused one.
    pub pane: PaneId,
    /// It filled the display itself: its end puts the window back.
    #[serde(skip)]
    pub(crate) filled: bool,
}

/// What was open before a step, to tell what the step opened.
pub(super) struct Before {
    tab: u32,
    panes: usize,
    on_left: Option<Left>,
}

impl Model {
    /// The panes drawn: the zen one alone, else every one of the tab on show.
    pub fn drawn_panes(&self) -> Vec<PaneId> {
        self.zen.as_ref().map_or_else(|| self.shown_panes(), |zen| vec![zen.pane])
    }

    /// ⌘⇧↵: the focused pane alone, or every pane back.
    pub(super) fn zen_toggle(&mut self, effects: &mut Vec<Effect>) {
        if self.zen.is_some() {
            return self.zen_end(effects);
        }
        let Some(pane) = self.focused.filter(|id| self.shown_panes().contains(id)) else {
            return effects.push(Effect::Notice { text: NO_PANE.into() });
        };
        if self.capture.is_some() {
            return effects.push(Effect::Notice { text: CAPTURING.into() });
        }
        self.close_overlay_sidebar();
        self.fold_drawer(effects);
        self.rail_focus = None;
        let filled = !self.fill_display;
        if filled {
            self.fill_window(effects);
        }
        self.zen = Some(Zen { pane, filled });
    }

    fn zen_end(&mut self, effects: &mut Vec<Effect>) {
        if self.zen.take().is_some_and(|zen| zen.filled) {
            self.fill_ended(effects);
        }
    }

    pub(super) fn zen_before(&self) -> Option<Before> {
        let tab = self.tabs[self.active].id;
        self.zen.as_ref().map(|_| Before { tab, panes: self.shown_panes().len(), on_left: self.on_left })
    }

    /// After a step: zen follows the user's focus, and ends once it would hide what they opened (a
    /// split, the sidebar, the drawer) or the window left the display. Another's new pane opens behind it.
    pub(super) fn settle_zen(&mut self, before: Option<Before>, origin: Origin, effects: &mut Vec<Effect>) {
        let Some(zen) = self.zen.as_ref().map(|zen| zen.pane) else { return };
        let shown = self.shown_panes();
        // A client's or a timer's step moves no focus off it.
        if origin != Origin::User && self.live.is_none() && shown.contains(&zen) {
            self.focused = Some(zen);
        }
        let user = before.filter(|_| origin == Origin::User);
        let split = user.as_ref().is_some_and(|b| b.tab == self.tabs[self.active].id && shown.len() > b.panes);
        let sidebar = user.as_ref().is_some_and(|b| b.on_left != self.on_left);
        // ⌘⇧L on a pinned sidebar zen hid: it shows again, not closes unseen.
        if let Some(was) = user.filter(|_| sidebar && self.sidebar_pinned && self.on_left.is_none()) {
            self.on_left = was.on_left;
        }
        let talk = self.talk.as_ref().is_some_and(|talk| talk.open && self.talk_pane(&talk.task).is_none());
        let drawer = self.listen.shown || talk || self.capture.is_some();
        let hidden_keys = self.list.is_some() || self.rail_focus.is_some();
        let over = split || sidebar || drawer || hidden_keys || self.zoom.is_some() || !self.fill_display;
        match self.focused.filter(|id| shown.contains(id) && !over) {
            Some(pane) => self.zen.iter_mut().for_each(|zen| zen.pane = pane),
            None => self.zen_end(effects),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Kind, Section};
    use crate::{Axis, Dir};

    fn split() -> Action {
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }
    }

    /// Two terminals side by side, the right one focused.
    fn two() -> (Model, PaneId, PaneId) {
        let mut m = Model::default();
        m.update(split());
        let left = m.focused.unwrap();
        m.update(split());
        let right = m.focused.unwrap();
        (m, left, right)
    }

    fn zen(m: &Model) -> Option<PaneId> {
        m.zen.as_ref().map(|zen| zen.pane)
    }

    #[test]
    fn it_shows_the_focused_pane_alone_and_puts_all_back() {
        let (mut m, _, right) = two();
        let layout = m.layout.clone();
        assert_eq!(m.update(Action::Zen), [Effect::FillDisplay { on: true }]);
        assert_eq!((zen(&m), m.drawn_panes()), (Some(right), vec![right]));
        assert_eq!(m.update(Action::Zen), [Effect::FillDisplay { on: false }]);
        assert_eq!((zen(&m), m.drawn_panes().len(), &m.layout), (None, 2, &layout));
    }

    #[test]
    fn a_display_filled_before_stays_filled_after() {
        let (mut m, ..) = two();
        m.update(Action::FillDisplay);
        assert_eq!(m.update(Action::Zen), []);
        assert_eq!(m.update(Action::Zen), []);
        assert!(m.fill_display);
    }

    #[test]
    fn it_follows_the_users_focus_and_a_closed_panes_neighbour() {
        let (mut m, left, right) = two();
        m.update(Action::Zen);
        m.update(Action::FocusDir { dir: Dir::Left });
        assert_eq!(zen(&m), Some(left));
        // The hidden rail is no stop.
        m.update(Action::FocusDir { dir: Dir::Left });
        assert_eq!((zen(&m), m.rail_focus), (Some(left), None));
        m.update(Action::FocusCycle { delta: 1 });
        assert_eq!(zen(&m), Some(right));
        m.update(Action::Close { pane: Some(right) });
        assert_eq!(zen(&m), Some(left));
        m.update(Action::Close { pane: Some(left) });
        assert_eq!((zen(&m), m.fill_display), (None, false), "none left");
    }

    #[test]
    fn what_the_user_opens_ends_it() {
        for opens in [
            split(),
            Action::ToggleSection { section: Section::Repos },
            Action::FocusList,
            Action::ZoomOut,
            Action::FillDisplay,
            Action::FillEnded,
        ] {
            let (mut m, ..) = two();
            m.update(Action::Zen);
            m.update(opens.clone());
            assert_eq!((zen(&m), m.fill_display), (None, false), "{opens:?}");
        }
    }

    #[test]
    fn a_pinned_sidebar_it_hid_shows_again_at_its_key() {
        let (mut m, ..) = two();
        m.update(Action::ToggleSection { section: Section::Repos });
        m.update(Action::SidebarPin);
        m.update(Action::Zen);
        assert!(zen(&m).is_some());
        m.update(Action::ToggleSection { section: Section::Repos });
        assert_eq!((zen(&m), m.sidebar()), (None, Some(Section::Repos)));
    }

    #[test]
    fn a_clients_pane_opens_behind_it_and_only_the_user_starts_or_ends_it() {
        let (mut m, _, right) = two();
        for origin in [Origin::Socket, Origin::System] {
            assert_eq!(m.refusal(&Action::Zen, origin), Some(USERS_ALONE));
            assert_eq!(m.update(Action::Zen.sent_by(origin)), []);
        }
        m.update(Action::Zen);
        m.update(split().sent_by(Origin::Socket));
        assert_eq!((zen(&m), m.focused, m.shown_panes().len()), (Some(right), Some(right), 3));
        m.update(Action::Zen.sent_by(Origin::Socket));
        assert_eq!(zen(&m), Some(right));
    }

    #[test]
    fn home_has_no_pane_for_it() {
        let mut m = Model::default();
        assert_eq!(m.update(Action::Zen), [Effect::Notice { text: NO_PANE.into() }]);
        assert!(m.zen.is_none() && !m.fill_display);
    }

    #[test]
    fn the_next_start_is_neither_in_it_nor_filled_by_it() {
        let (mut m, ..) = two();
        m.update(Action::Zen);
        assert!(!m.layout_fill());
        m.update(Action::Zen);
        m.update(Action::FillDisplay);
        m.update(Action::Zen);
        assert!(m.layout_fill(), "the user's own fill is kept");
    }

    #[test]
    fn a_new_task_box_opens_over_it() {
        let (mut m, _, right) = two();
        m.update(Action::Zen);
        m.update(Action::OpenCompose { text: String::new() });
        assert_eq!(zen(&m), Some(right));
    }
}
