//! Zen (⌘⇧↵): the focused pane alone, over the whole display. A view: the split tree is untouched,
//! and what is hidden runs on. In the editor on a message (⌃G), that editor alone. The user's alone.
//! Design: `docs/ai/zen.md`.

use serde::Serialize;

use super::{Action, Effect, Left, Mode, Model, Origin, PaneId};
use crate::inline_input::InlineInput;

/// Why a client's zen is refused: it hides the user's other panes and fills their display.
pub const USERS_ALONE: &str = "only the user starts or ends zen";
/// ⌘⇧↵ on Home or an empty tab.
pub const NO_PANE: &str = "No pane to show alone";
/// ⌘⇧↵ while a capture's draft is open: zen would hide it.
pub const CAPTURING: &str = "Finish the capture first";

/// Why a client's step that would cover zen, or hide it, waits.
pub const IN_ZEN: &str = "the user is in zen";

/// A client's step that would end zen or take the keyboard from its pane.
pub(super) fn intrudes(action: &Action) -> bool {
    matches!(
        action,
        Action::Enter { .. }
            | Action::OpenCompose { .. }
            | Action::ToggleSection { .. }
            | Action::ListSection { .. }
            | Action::FocusList
    )
}

/// Zen while it is on.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Zen {
    /// The pane shown alone: the focused one.
    pub pane: PaneId,
}

/// What was open before a step, to tell what the step opened.
pub(super) struct Before {
    tab: u32,
    panes: usize,
    on_left: Option<Left>,
    live: Option<PaneId>,
    code: bool,
}

impl Model {
    /// A pane, or the editor, is alone on the display.
    pub fn in_zen(&self) -> bool {
        self.zen.is_some() || self.editor_zen
    }

    /// The panes ottospace's window draws: the zen one alone, none under the code view or the editor alone, else
    /// every one of the tab on show but the one on the rail's display (`stage`).
    pub fn drawn_panes(&self) -> Vec<PaneId> {
        if self.code_here() || self.editor_zen {
            return Vec::new();
        }
        let mut drawn = self.zen.as_ref().map_or_else(|| self.shown_panes(), |zen| vec![zen.pane]);
        drawn.retain(|pane| Some(*pane) != self.stage());
        drawn
    }

    /// ⌘⇧↵: the focused pane alone, or every pane back. In the editor on a message, that editor.
    pub(super) fn zen_toggle(&mut self, effects: &mut Vec<Effect>) {
        if self.editor_zen {
            return self.editor_zen_end(effects);
        }
        // A comment's editor stays in its diff, beside the lines it is about.
        if self.editor_keys() && self.editor_shown() && !self.editor_away() {
            self.close_overlay_sidebar();
            self.zen_fill(effects);
            self.editor_zen = true;
            return;
        }
        if self.zen.is_some() {
            return self.zen_end(effects);
        }
        let Some(pane) = self.focused else {
            return effects.push(Effect::Notice { text: NO_PANE.into() });
        };
        if self.capture.is_some() {
            return effects.push(Effect::Notice { text: CAPTURING.into() });
        }
        self.close_overlay_sidebar();
        self.fold_drawer(effects);
        self.rail_focus = None;
        self.zen_fill(effects);
        self.zen = Some(Zen { pane });
    }

    /// "Leave zen" pressed: out of the one on show, never into the editor's (⌃G open in the zen pane).
    pub(super) fn zen_leave(&mut self, effects: &mut Vec<Effect>) {
        match self.editor_zen {
            true => self.editor_zen_end(effects),
            false => self.zen_end(effects),
        }
    }

    pub(super) fn zen_end(&mut self, effects: &mut Vec<Effect>) {
        self.zen = None;
        self.zen_unfill(effects);
    }

    fn editor_zen_end(&mut self, effects: &mut Vec<Effect>) {
        self.editor_zen = false;
        self.zen_unfill(effects);
    }

    fn zen_fill(&mut self, effects: &mut Vec<Effect>) {
        if !self.fill_display {
            self.zen_filled = true;
            self.fill_window(effects);
        }
    }

    /// The last zen over puts back the window zen filled.
    fn zen_unfill(&mut self, effects: &mut Vec<Effect>) {
        if !self.in_zen() && std::mem::take(&mut self.zen_filled) {
            self.fill_ended(effects);
        }
    }

    /// ⌘⇧↵ in the editor is its conversation's pane's: that pane is on the rail's display, or in zen already.
    pub fn editor_away(&self) -> bool {
        let zen = self.zen.as_ref().map(|zen| zen.pane);
        let in_zen = || self.talk.as_ref().is_some_and(|talk| zen.is_some() && self.talk_pane(&talk.task) == zen);
        !self.edits_compose() && (self.stage_talks() || in_zen())
    }

    /// After a step: a pane's zen and the editor's end at what they would hide.
    pub(super) fn settle_zens(&mut self, before: Option<Before>, origin: Origin, effects: &mut Vec<Effect>) {
        let user = before.as_ref().filter(|_| origin == Origin::User);
        let sidebar = user.is_some_and(|b| b.on_left != self.on_left);
        // ⌘⇧L on a pinned sidebar zen hid: it shows again, not closes unseen.
        if let Some(was) = user.filter(|_| sidebar && self.on_left.is_none()) {
            self.on_left = was.on_left;
        }
        let moved = user.is_some_and(|b| b.tab != self.tabs[self.active].id || !b.code && self.code_here());
        self.settle_zen(before, sidebar, origin, effects);
        self.settle_editor_zen(sidebar || moved, effects);
    }

    /// After a step: the editor is alone no more once it closed, the keyboard went under it, the user
    /// opened what it hides, or the window left the display.
    fn settle_editor_zen(&mut self, opened: bool, effects: &mut Vec<Effect>) {
        if !self.editor_zen {
            return;
        }
        // What shows over it has the keyboard for now; anything else that has it is hidden.
        let over = matches!(
            self.mode(),
            Mode::Pick | Mode::Palette | Mode::Clone | Mode::Sneak | Mode::Confirm | Mode::Annotate
        );
        let under = !self.editor_keys() && !over;
        if !self.editor_shown() || self.editor_away() || under || opened || !self.fill_display {
            self.editor_zen_end(effects);
        }
    }

    pub(super) fn zen_before(&self) -> Option<Before> {
        let tab = self.tabs[self.active].id;
        self.in_zen().then(|| Before {
            tab,
            panes: self.shown_panes().len(),
            on_left: self.on_left,
            live: self.live,
            code: self.code_here(),
        })
    }

    /// After a step: zen follows the user's focus, and ends once it would hide what they opened (a
    /// split, the sidebar, the drawer) or the window left the display. Another's new pane opens behind it.
    fn settle_zen(&mut self, before: Option<Before>, sidebar: bool, origin: Origin, effects: &mut Vec<Effect>) {
        let Some(zen) = self.zen.as_ref().map(|zen| zen.pane) else { return };
        // Another's new pane or tab goes behind it: its focus, and its app's keyboard, stay.
        if origin != Origin::User && self.live.is_none() && self.focused != Some(zen) {
            self.reveal(zen, effects);
            if self.shown_panes().contains(&zen) {
                self.focused = Some(zen);
                // Nor does a conversation brought up behind it keep the keyboard.
                if self.talk.as_ref().is_some_and(|talk| self.talk_pane(&talk.task) != Some(zen)) {
                    self.talk.iter_mut().for_each(|talk| talk.keys = false);
                }
                if before.as_ref().is_some_and(|b| b.live == Some(zen)) {
                    self.live = Some(zen);
                    effects.retain(|effect| *effect != Effect::Parked(zen));
                }
                // Back from an empty tab: no arrival left for the next step to take in (seed 577).
                self.settle_place_box(origin, false, effects);
                // The other tab's slots offer nothing now it is hidden again (seed 236).
                self.settle_slots(effects);
            }
        }
        let shown = self.shown_panes();
        let user = before.filter(|_| origin == Origin::User);
        let split = user.as_ref().is_some_and(|b| b.tab == self.tabs[self.active].id && shown.len() > b.panes);
        let drawer = self.drawer_reads() || self.capture.is_some();
        // A name typed on the top row or in the sidebar, which zen hides (Rename Tab).
        let named = self.inline_input.as_ref().is_some_and(|input| {
            let in_pane = matches!(
                input,
                InlineInput::Address { .. }
                    | InlineInput::File { .. }
                    | InlineInput::Comment { .. }
                    | InlineInput::Design { .. }
                    | InlineInput::Packet { .. }
                    | InlineInput::Board { .. }
                    | InlineInput::Rename { .. }
            );
            !in_pane
        });
        let hidden_keys = self.list.is_some() || self.rail_focus.is_some() || named;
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
    fn a_clients_tab_goes_behind_it() {
        let (mut m, _, right) = two();
        m.update(Action::Zen);
        m.update(Action::NewTab.sent_by(Origin::Socket));
        assert!(m.stack_shown(right).is_some_and(|stack| stack.tabs.len() == 2), "a tab of its pane");
        assert_eq!((zen(&m), m.focused), (Some(right), Some(right)));
        // The user's own shows.
        m.update(Action::NewTab);
        assert!(zen(&m).is_some_and(|pane| pane != right));
    }

    #[test]
    fn a_clients_split_leaves_a_live_app_its_keyboard() {
        let (mut m, ..) = two();
        let kind = Kind::App { window: 7, title: "w".into(), bundle: None, name: "app".into() };
        m.update(Action::Open { kind, axis: Axis::Right, beside: None });
        let app = m.focused.unwrap();
        m.update(Action::Enter { pane: app });
        m.update(Action::Zen);
        assert_eq!((zen(&m), m.live), (Some(app), Some(app)));
        let effects = m.update(split().sent_by(Origin::Socket));
        assert!(!effects.contains(&Effect::Parked(app)), "{effects:?}");
        assert_eq!((zen(&m), m.live, m.focused), (Some(app), Some(app), Some(app)));
    }

    #[test]
    fn a_client_can_neither_end_it_nor_cover_it() {
        let (mut m, left, right) = two();
        m.update(Action::Zen);
        for theirs in [
            Action::FocusList,
            Action::ToggleSection { section: Section::Repos },
            Action::OpenCompose { text: String::new() },
            Action::Enter { pane: left },
        ] {
            assert_eq!(m.refusal(&theirs, Origin::Socket), Some(IN_ZEN), "{theirs:?}");
            m.update(theirs.sent_by(Origin::Socket));
            assert_eq!((zen(&m), m.on_left, m.compose.is_none()), (Some(right), None, true));
        }
    }

    #[test]
    fn a_name_typed_where_it_hides_ends_it() {
        let (mut m, ..) = two();
        m.update(Action::Zen);
        let tab = m.tabs[m.active].id;
        m.update(Action::TabEdit { tab: Some(tab) });
        assert!(m.inline_input.is_some() && zen(&m).is_none());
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
