//! The new-task box at an empty place's foot (`place_box`): the user who arrives at an empty
//! tab finds it open and typing; Esc puts its line aside and the place shows it blurred, a click
//! or ⌘N away. What fills the place, or moves the view, puts it aside too.

use super::{Action, Effect, Mode, Model, Origin, Owner};
use crate::features::Feature;

impl Model {
    /// The main window's tab, by id, while it is an empty place that keeps the box at its foot:
    /// no pane, or one empty pane alone (⌘T's). Not Home's screen, which has its own line, nor a
    /// first run's, whose box is the drawer's.
    pub fn box_place(&self) -> Option<u32> {
        self.features.on(Feature::PlaceBox).then(|| self.empty_place()).flatten()
    }

    /// `box_place`, flag or not: where the user's open box sits at the foot, clear of the
    /// place's shortcuts (a Repos → into an empty workspace).
    pub fn empty_place(&self) -> Option<u32> {
        if self.welcome() {
            return None;
        }
        let at = self.active;
        let tab = self.tabs.get(at)?;
        let empty = match self.tree_at(at) {
            None => tab.space != Owner::Home,
            Some(_) => {
                self.tab_leaves().get(at).is_some_and(|panes| matches!(panes[..], [pane] if self.lone_empty(pane)))
            }
        };
        // A conversation about to fill it (`settle_talk_pane`, later in the step): a new task's, an
        // undone Done's. Not an empty place, or the box would open over it.
        let filling = self.features.on(Feature::PaneTabs)
            && !matches!(self.space(), Owner::Home | Owner::Decisions)
            && self.talk.as_ref().is_some_and(|talk| talk.open && self.talk_pane(&talk.task).is_none())
            && self.annotated().is_none();
        (empty && !filling).then_some(tab.id)
    }

    /// The line put aside at an empty place's foot, as its blurred box shows it.
    pub fn kept_line(&self) -> Option<&str> {
        self.compose_kept.as_ref().map(|kept| kept.line.text()).filter(|text| !text.is_empty())
    }

    /// The user's box is drawn at the foot of the empty place on show, not centred over the panes.
    /// Only the box opened for this place: one pinned to another (`compose_elsewhere`) stays centred.
    pub fn compose_placed(&self) -> bool {
        self.compose_at_foot() && self.box_place().is_some()
    }

    /// Where the box is drawn alone: `compose_placed`, or with the flag off the same box at the
    /// foot, clear of the place's shortcuts (a Repos → into an empty workspace).
    pub fn compose_at_foot(&self) -> bool {
        // The user's own box, not in the editor: with tabs in panes a client's and ⌃G's are centred too, never placed.
        let own = self.compose_centred && !self.edits_compose();
        let here = || self.empty_place();
        own && self.compose_centred() && self.compose_to.as_ref().is_some_and(|(tab, _)| here() == Some(*tab))
    }

    /// The user's `action` takes the place or the view from the box at its foot (`beside_box`).
    pub(super) fn place_box_gives_way(&self, action: &Action) -> bool {
        let only_bar = matches!(action, Action::ToggleSection { .. } | Action::CloseSidebar);
        let fills = matches!(
            action,
            Action::OpenPicker { .. } | Action::ExplorerOpen { .. } | Action::CityPane { .. } | Action::WebNew { .. }
        );
        (action.for_panes() && !only_bar) || fills
    }

    /// The user arrived at an empty place: its box opens at its foot, with the line put aside
    /// there before. Once per arrival: after Esc it stays blurred until the user asks. True: it
    /// opened the box. `opened`: this step's earlier call did.
    pub(super) fn settle_place_box(&mut self, origin: Origin, opened: bool, effects: &mut Vec<Effect>) -> bool {
        let here = self.box_place();
        if here == self.place_seen {
            return false;
        }
        let left = std::mem::replace(&mut self.place_seen, here);
        // The place filled in the step that opened its box (a conversation's pane, `pane_tabs`): the
        // box is put aside. Not one the user has typed in since, nor one moved away from (pinned).
        let on_show = self.tabs.get(self.active).map(|tab| tab.id);
        if opened && here.is_none() && on_show == left {
            self.put_compose_aside();
        }
        // Only the user's own move takes the keyboard, and only from nothing else holding it.
        let free = self.compose.is_none()
            && self.mode() == Mode::Normal
            && !self.holds_keyboard()
            && self.mark_input.is_none()
            && matches!(self.focus_target(), super::zones::Target::Pane(_) | super::zones::Target::Nothing);
        if here.is_some() && origin == Origin::User && free {
            self.by_user = true;
            self.open_box(String::new(), true, effects);
            self.by_user = false;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Edit;
    use crate::features::Features;
    use crate::model::{Axis, Kind};

    /// A workspace with one terminal, on show.
    fn workspace() -> Model {
        let mut m = Model::default();
        // Top-row tabs: with tabs in panes a new tab is one in a pane.
        m.update(Action::SetFeatures { features: Features::all().with(crate::features::Feature::PaneTabs, false) });
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        assert!(m.box_place().is_none() && m.compose.is_none());
        m
    }

    fn typed(m: &mut Model, text: &str) {
        m.update(Action::FieldEdit { edit: Edit::Replace { range: None, text: text.into() } });
    }

    fn line(m: &Model) -> Option<String> {
        m.compose_line().cloned()
    }

    /// A place filled later (a window arriving, a client's pane): the box the user types in stays.
    #[test]
    fn a_later_fill_leaves_the_box_the_user_types_in() {
        let mut m = workspace();
        m.update(Action::NewEmptyTab);
        typed(&mut m, "half a thought");
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::Socket));
        assert!(m.box_place().is_none(), "filled");
        assert_eq!(line(&m).as_deref(), Some("half a thought"));
        assert!(m.compose.is_some());
    }

    /// The only space on the row: a cycle goes nowhere, and the box at the place's foot keeps its line.
    #[test]
    fn a_cycle_that_goes_nowhere_leaves_the_placed_box() {
        let mut m = workspace();
        m.update(Action::NewEmptyTab);
        typed(&mut m, "half");
        assert_eq!(m.shown_spaces().len(), 1);
        m.update(Action::SpaceCycle { delta: 1 });
        assert_eq!((m.compose_placed(), line(&m)), (true, Some("half".into())));
    }

    /// The user's ⌘T arrives at an empty place: the box is open at its foot, typing.
    #[test]
    fn an_empty_tab_opens_the_box_at_its_foot() {
        let mut m = workspace();
        m.update(Action::NewEmptyTab);
        assert!(m.box_place().is_some());
        assert_eq!((m.compose_placed(), m.mode()), (true, Mode::Compose));
    }

    /// Esc blurs it: the line is kept, and nothing opens it again by itself; ⌘N brings it back.
    #[test]
    fn esc_puts_the_line_aside_until_asked() {
        let mut m = workspace();
        m.update(Action::NewEmptyTab);
        typed(&mut m, "fix the cart");
        m.update(Action::ComposeEscape);
        assert_eq!((m.compose.is_none(), m.mode()), (true, Mode::Normal));
        assert_eq!(m.compose_kept.as_ref().map(|kept| kept.line.text().to_string()), Some("fix the cart".into()));
        m.update(Action::ListMove { delta: 1 });
        assert!(m.compose.is_none(), "no second open on the same arrival");
        m.update(Action::OpenCompose { text: String::new() });
        assert_eq!((m.compose_placed(), line(&m)), (true, Some("fix the cart".into())));
    }

    /// ⌘D fills the place: the box gives way, its line kept; the place empty again reopens it.
    #[test]
    fn a_split_fills_the_place_past_the_box() {
        let mut m = workspace();
        m.update(Action::NewEmptyTab);
        typed(&mut m, "half");
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        assert_eq!((m.compose.is_none(), m.box_place(), m.mode()), (true, None, Mode::Normal));
        m.update(Action::Close { pane: None });
        assert_eq!((m.compose_placed(), line(&m)), (true, Some("half".into())));
    }

    /// ⌘B and ⌘⇧B fill the place past the box, as ⌘D: a web page, its address to type.
    #[test]
    fn a_web_page_fills_the_place_past_the_box() {
        for axis in [Axis::Right, Axis::Down] {
            let mut m = workspace();
            m.update(Action::NewEmptyTab);
            typed(&mut m, "half");
            m.update(Action::WebNew { axis });
            assert_eq!(
                (m.compose.is_none(), m.box_place(), m.field().map(|(of, _)| of)),
                (true, None, Some("address"))
            );
            assert_eq!(m.compose_kept.as_ref().map(|kept| kept.line.text().to_string()), Some("half".into()));
        }
    }

    /// A client's step that leaves a place empty takes no keyboard.
    #[test]
    fn only_the_users_arrival_opens_it() {
        let mut m = workspace();
        m.update(Action::NewEmptyTab.sent_by(Origin::Socket));
        assert!(m.box_place().is_some() && m.compose.is_none());
    }

    /// The flag off: an empty tab opens nothing; ⌘N's box is not the place's, yet is drawn at its
    /// foot, clear of its shortcuts. Over a pane it is centred.
    #[test]
    fn the_flag_off_draws_the_box_at_an_empty_places_foot() {
        let mut m = workspace();
        m.update(Action::SetFeatures { features: Features::all().with(Feature::PlaceBox, false) });
        m.update(Action::NewEmptyTab);
        assert!(m.compose.is_none());
        m.update(Action::OpenCompose { text: String::new() });
        assert_eq!((m.compose_centred(), m.compose_placed(), m.compose_at_foot()), (true, false, true));
        m.update(Action::ComposeEscape);
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::OpenCompose { text: String::new() });
        assert_eq!((m.compose_centred(), m.compose_at_foot()), (true, false));
    }

    /// The flag off: a Repos → into its new, empty workspace draws the box at the foot, under the
    /// place's shortcuts (not on a first run, whose box is the drawer's).
    #[test]
    fn a_repos_arrow_draws_its_box_at_the_empty_workspaces_foot() {
        let mut m = Model::default();
        m.update(Action::SetFeatures { features: Features::all().with(Feature::PlaceBox, false) });
        let repos =
            vec![crate::repos::Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] }];
        m.update(Action::SetRepos { repos }.sent_by(Origin::System));
        m.update(Action::TaskFromLine {
            line: "other".into(),
            known: Default::default(),
            open: false,
            body: None,
            by: None,
        });
        m.update(Action::RepoNewTask { path: "/code/app".into(), axis: Axis::Right });
        assert_eq!((m.panes.len(), m.compose_placed(), m.compose_at_foot()), (0, false, true));
    }

    /// A box pinned to another tab (`compose_elsewhere`), over an empty one, stays centred.
    #[test]
    fn a_box_opened_elsewhere_is_not_the_places() {
        let mut m = workspace();
        m.update(Action::NewEmptyTab);
        assert!(m.compose_placed());
        m.compose_to = Some((999, m.space().clone()));
        assert!(m.compose_centred() && !m.compose_placed());
    }

    /// The arrival at a task's empty tab opens no conversation drawer the user had closed.
    #[test]
    fn arrival_opens_no_drawer() {
        let mut m = workspace();
        m.update(Action::OpenCompose { text: "one".into() });
        m.update(Action::ComposeSubmit { open: true });
        m.update(Action::TalkToggle);
        assert!(!m.drawer_open);
        m.update(Action::NewEmptyTab);
        assert!(m.compose_placed());
        m.update(Action::ComposeEscape);
        assert!(!m.drawer_open && !m.talk.as_ref().is_some_and(|talk| talk.open));
    }

    /// A new pane tab over a task's conversation is an empty place: the box opens at its foot.
    #[test]
    fn a_pane_tab_over_a_conversation_opens_the_box() {
        let mut m = Model::default();
        m.update(Action::SetFeatures { features: Features::all().with(Feature::PlaceBox, true) });
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::OpenCompose { text: "one".into() });
        m.update(Action::ComposeSubmit { open: true });
        assert!(m.compose.is_none(), "its conversation fills its workspace");
        m.update(Action::TalkKeys { on: false });
        m.update(Action::PaneTabNew);
        assert!(m.compose_placed());
    }

    /// Closing the bar changes only the bar: the box keeps its line.
    #[test]
    fn a_bar_only_action_keeps_the_line() {
        let mut m = workspace();
        m.update(Action::NewEmptyTab);
        typed(&mut m, "keep");
        assert_eq!(m.beside_box(&Action::CloseSidebar), Some(false));
    }
}
