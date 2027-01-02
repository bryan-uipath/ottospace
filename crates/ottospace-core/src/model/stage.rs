//! One pane moved to the side rail's display, in place of the code backdrop (`side_rail`). It keeps its place
//! in its workspace's layout, which ottospace's window draws without it: brought back, all is as it was.
//! Design: `docs/ai/side-rail/plan.md`.

use super::side_rail::Act;
use super::{Effect, Kind, Model, PaneId};
use crate::ax::Frame;
use crate::row_menu::{Item, MenuOf};
use crate::talk::Subject;

pub const NO_DISPLAY: &str = "No second display to move a pane to";
pub const NOT_MOVED: &str = "Only a terminal, a conversation or a web page moves to display two yet";

impl Model {
    /// The pane on the rail's display.
    pub fn stage(&self) -> Option<PaneId> {
        self.side_rail.stage
    }

    /// The panes the user sees: those drawn in ottospace's window, and the one on the rail's display.
    pub fn seen_panes(&self) -> Vec<PaneId> {
        self.drawn_panes().into_iter().chain(self.stage()).collect()
    }

    /// The user sees `pane`, in whichever window draws it.
    pub fn seen(&self, pane: PaneId) -> bool {
        self.stage() == Some(pane) || self.drawn_panes().contains(&pane)
    }

    /// `pane` is on show in its place (zen or the code view may be over it), or on the rail's display.
    pub(crate) fn on_show(&self, pane: PaneId) -> bool {
        self.stage() == Some(pane) || self.shown_panes().contains(&pane)
    }

    /// The pane on show here is on the rail's display: its line in ottospace's window.
    pub fn stage_away(&self) -> Option<PaneId> {
        self.stage().filter(|pane| self.zen.is_none() && self.shown_panes().contains(pane))
    }

    /// What the rail's display draws under the rail, the code or a pane: its whole display.
    pub fn side_rail_backdrop(&self) -> Option<Frame> {
        let rail = self.side_rail().filter(|rail| rail.code || rail.stage.is_some())?;
        Some(self.displays[rail.display].frame)
    }

    /// Its pane has the keyboard, and nothing in ottospace's window does (the palette, a list, a box).
    pub fn stage_keys(&self) -> bool {
        let staged = self.stage().is_some() && self.focused == self.stage() && self.side_rail().is_some();
        let own_menu = || self.row_menu.as_ref().is_none_or(|menu| self.stage_menu(&menu.row));
        let own = match self.mode() {
            super::Mode::Normal => self.field().is_none(),
            super::Mode::Visual => true,
            // Its conversation's composer: typed there.
            super::Mode::Talk => self.stage_talks(),
            // Its page's address, typed in its header.
            super::Mode::Inline => {
                matches!(self.inline_input, Some(super::InlineInput::Address { pane, .. }) if Some(pane) == self.stage())
            }
            _ => false,
        };
        // What ottospace's window has over its panes, of no mode of its own (as `keys_to_pane`).
        let over = self.keys || self.quick_look.is_some() || self.focus_edit.is_some() || self.zoom.is_some();
        let over = over || self.agent.menu.is_some_and(|menu| Some(menu.pane) != self.stage());
        let over = over || self.profile_rules.is_some() || self.speech_compare.is_some();
        staged && own && own_menu() && !over
    }

    /// Its pane is the shown conversation's.
    pub(crate) fn stage_talks(&self) -> bool {
        let stage = self.stage();
        stage.is_some() && self.talk.as_ref().is_some_and(|talk| self.talk_pane(&talk.task) == stage)
    }

    /// `row`'s menu is of its pane: drawn over it.
    pub fn stage_menu(&self, row: &MenuOf) -> bool {
        let Some(stage) = self.stage() else { return false };
        let talks = |subject: &Subject| self.talk_pane(subject) == Some(stage);
        match row {
            MenuOf::Pane(id) | MenuOf::Title(id) | MenuOf::Link(_, Some(id)) => *id == stage,
            MenuOf::Task(id)
            | MenuOf::HeadProject(id)
            | MenuOf::HeadRepo(id)
            | MenuOf::HeadPriority(id)
            | MenuOf::Snooze(id)
            | MenuOf::Start(id, _) => talks(&Subject::Task(*id)),
            MenuOf::Model(subject) | MenuOf::Effort(subject) | MenuOf::Permission(subject) => talks(subject),
            _ => false,
        }
    }

    fn stage_takes(&self, pane: PaneId) -> bool {
        self.pane(pane)
            .is_some_and(|pane| matches!(pane.kind, Kind::Terminal | Kind::Conversation { .. } | Kind::Web { .. }))
    }

    /// The ⋯ menu's row for `pane`: over, or back.
    pub(crate) fn stage_item(&self, pane: PaneId) -> Option<Item> {
        let back = self.stage() == Some(pane);
        (self.side_rail_apart().is_some() && self.stage_takes(pane)).then_some(Item::Stage { back })
    }

    /// As `stage_item`, of task `id`'s conversation.
    pub(crate) fn stage_talk(&self, id: crate::tasks::TaskId) -> Option<Item> {
        self.talk_pane(&Subject::Task(id)).and_then(|pane| self.stage_item(pane))
    }

    /// `Act::Move`: `pane` (default: the focused) goes over, the one there home first; that one comes back.
    pub(super) fn stage_move(&mut self, pane: Option<PaneId>, effects: &mut Vec<Effect>) {
        let Some(pane) = pane.or(self.focused).filter(|pane| self.pane(*pane).is_some()) else {
            return effects.push(Effect::Notice { text: super::zen::NO_PANE.into() });
        };
        if self.stage() == Some(pane) {
            self.side_rail.stage = None;
            return;
        }
        let why = match (self.side_rail_apart().is_some(), self.stage_takes(pane)) {
            (false, _) => Some(NO_DISPLAY),
            (_, false) => Some(NOT_MOVED),
            // A picture being drawn on stays where its tools are.
            _ if self.capture.is_some() => Some(super::zen::CAPTURING),
            _ => None,
        };
        if let Some(why) = why {
            return effects.push(Effect::Notice { text: why.into() });
        }
        self.zen_end(effects);
        self.side_rail.stage = Some(pane);
        self.focus(pane, effects);
    }

    /// The user went to `pane`: on the rail's display, it comes over the apps there.
    pub(super) fn stage_raise(&mut self, pane: PaneId) {
        self.side_rail.code_front |= self.by_user && self.stage() == Some(pane);
    }

    /// After every step: home once it is closed, another tab is shown in its place, a pane is alone (zen), it is
    /// drawn on (a capture's tools are ottospace's window's), or it cannot be there.
    pub(super) fn settle_stage(&mut self) {
        let Some(pane) = self.side_rail.stage else { return };
        let shown = self.shown_of(pane) == pane && self.zen.is_none() && self.annotated().is_none();
        let there = self.features.on(crate::features::Feature::SideRail) && self.side_rail_display().is_some();
        let stays = there && shown && self.stage_takes(pane) && !self.in_closing(pane);
        self.side_rail.stage = stays.then_some(pane);
        // The code under it, if open, keeps its place among the apps.
        self.side_rail.code_front &= stays || self.side_rail.code;
    }
}

/// What its header's Bring back, or a row, sends.
pub fn toggled(pane: PaneId) -> super::Action {
    super::Action::SideRail(Act::Move { pane: Some(pane) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::displays::Display;
    use crate::model::{Action, Origin};
    use crate::{Axis, Node};

    /// A rail on the display left of ottospace's; two terminals side by side, the right one focused.
    fn two() -> (Model, PaneId, PaneId) {
        let mut m = Model::default();
        displays(&mut m, 2);
        let split = || Action::Split { axis: Axis::Right, kind: Kind::Terminal };
        user(&mut m, split());
        let left = m.focused.unwrap();
        user(&mut m, split());
        let right = m.focused.unwrap();
        (m, left, right)
    }

    fn displays(m: &mut Model, count: usize) {
        let all = [("main", 0.), ("side", -1920.)].map(|(uid, x)| Display {
            uid: uid.into(),
            frame: Frame::new(x, 0., 1920., 1080.),
            scale: 1.,
            visible: Some(Frame::new(x, 30., 1920., 1050.)),
        });
        let displays = all[..count].to_vec();
        m.update(Action::SetDisplays { displays, main: Some("main".into()) }.sent_by(Origin::System));
    }

    fn user(m: &mut Model, action: Action) -> Vec<Effect> {
        m.update(action.sent_by(Origin::User))
    }

    fn moves(m: &mut Model, pane: Option<PaneId>) -> Vec<Effect> {
        user(m, Action::SideRail(Act::Move { pane }))
    }

    fn notice(effects: &[Effect]) -> Option<&str> {
        effects.iter().find_map(|e| if let Effect::Notice { text } = e { Some(text.as_str()) } else { None })
    }

    #[test]
    fn it_goes_over_with_the_keyboard_and_comes_back_to_its_place() {
        let (mut m, left, right) = two();
        let layout = m.layout.clone();
        moves(&mut m, None);
        assert_eq!((m.stage(), m.drawn_panes(), m.seen_panes()), (Some(right), vec![left], vec![left, right]));
        assert_eq!((m.focused, m.stage_keys(), &m.layout), (Some(right), true, &layout));
        let rail = m.side_rail().unwrap();
        assert_eq!((rail.stage, rail.code, rail.code_front), (Some(right), false, true));
        assert!(m.side_rail_backdrop().is_some() && m.side_rail_code_room().is_some());
        assert_eq!(m.side_rail_code_frame(), None);
        moves(&mut m, None);
        assert_eq!((m.stage(), m.drawn_panes(), &m.layout), (None, vec![left, right], &layout));
        assert_eq!(m.side_rail_backdrop(), None);
    }

    #[test]
    fn another_moved_sends_the_first_home_and_the_code_button_shows_the_code() {
        let (mut m, left, right) = two();
        moves(&mut m, Some(right));
        moves(&mut m, Some(left));
        assert_eq!((m.stage(), m.drawn_panes()), (Some(left), vec![right]));
        user(&mut m, Action::SideRail(Act::Code));
        let rail = m.side_rail().unwrap();
        assert_eq!((m.stage(), rail.code, rail.code_front), (None, true, true));
        // Moved over the open code, and back: the code is there again.
        moves(&mut m, Some(left));
        assert!(!m.side_rail().unwrap().code && m.rail_page().is_none());
        moves(&mut m, Some(left));
        assert!(m.side_rail().unwrap().code && m.side_rail().unwrap().code_front);
    }

    #[test]
    fn it_stays_as_the_user_changes_workspace_and_going_to_it_brings_its_own_forward() {
        let (mut m, _, right) = two();
        let space = m.space().clone();
        moves(&mut m, None);
        user(&mut m, Action::WorkbookNew { uid: "00000000000000bb".into() });
        assert_ne!(*m.space(), space);
        assert_eq!((m.stage(), m.stage_away(), m.stage_keys()), (Some(right), None, false));
        m.update(Action::SideRail(Act::Covered).sent_by(Origin::System));
        assert!(!m.side_rail().unwrap().code_front);
        user(&mut m, Action::Focus { pane: right });
        assert_eq!((m.space(), m.stage_away()), (&space, Some(right)));
        assert!(m.stage_keys() && m.side_rail().unwrap().code_front);
    }

    /// One app over it, it is not under every other as well; the code is.
    #[test]
    fn an_app_over_it_leaves_it_among_the_windows() {
        let (mut m, ..) = two();
        let covered = |m: &mut Model| {
            m.update(Action::SideRail(Act::Covered).sent_by(Origin::System));
            m.side_rail().map(|rail| (rail.code_front, rail.among()))
        };
        moves(&mut m, None);
        assert_eq!(covered(&mut m), Some((false, true)));
        user(&mut m, Action::SideRail(Act::Code));
        assert_eq!(m.side_rail().map(|rail| (rail.stage, rail.among())), Some((None, true)));
        assert_eq!(covered(&mut m), Some((false, false)));
    }

    #[test]
    fn it_is_home_once_closed_shown_alone_or_with_no_second_display() {
        let (mut m, left, right) = two();
        moves(&mut m, None);
        user(&mut m, Action::Close { pane: Some(right) });
        assert_eq!((m.stage(), m.drawn_panes()), (None, vec![left]));
        moves(&mut m, None);
        assert_eq!((m.stage(), m.drawn_panes(), m.stage_away()), (Some(left), vec![], Some(left)));
        user(&mut m, Action::Zen);
        assert_eq!((m.stage(), m.drawn_panes()), (None, vec![left]));
        // From zen: the panes are back, and it goes over.
        moves(&mut m, None);
        assert_eq!((m.stage(), m.zen.is_none()), (Some(left), true));
        displays(&mut m, 1);
        assert_eq!((m.stage(), m.drawn_panes()), (None, vec![left]));
        assert_eq!(notice(&moves(&mut m, None)), Some(NO_DISPLAY));
        assert_eq!(m.layout, Some(Node::Leaf(left)));
    }

    #[test]
    fn a_new_tab_in_its_place_is_home_and_only_the_user_moves_a_terminal_or_a_conversation() {
        let (mut m, _, right) = two();
        let act = || Action::SideRail(Act::Move { pane: None });
        assert!(m.refusal(&act(), Origin::Socket).is_some() && m.refusal(&act(), Origin::System).is_some());
        moves(&mut m, None);
        user(&mut m, Action::PaneTabNew);
        assert_eq!(m.stage(), None);
        assert_eq!(notice(&moves(&mut m, None)), Some(NOT_MOVED));
        assert_eq!(m.menu_items(&MenuOf::Pane(right)), [Item::Stage { back: false }]);
    }

    #[test]
    fn its_menu_moves_it_over_and_back() {
        let (mut m, _, right) = two();
        for stage in [Some(right), None] {
            user(&mut m, Action::RowMenu { row: MenuOf::Pane(right), dots: None, keys: false });
            let at = m.menu_items(&MenuOf::Pane(right)).iter().position(|item| matches!(item, Item::Stage { .. }));
            user(&mut m, Action::RowMenuChoose { index: at });
            assert_eq!(m.stage(), stage);
        }
    }

    #[test]
    fn another_tab_zen_beside_it_or_its_display_unplugged_sends_it_home() {
        let (mut m, left, right) = two();
        // Two terminals in one place: the other shown there does not take the display.
        user(&mut m, Action::PaneTabNew);
        let tab = m.focused.unwrap();
        user(&mut m, Action::Fill { pane: tab, kind: Kind::Terminal });
        assert!(m.shown_of(right) == tab && tab != right);
        moves(&mut m, Some(tab));
        assert_eq!(m.stage(), Some(tab));
        user(&mut m, Action::PaneTabStep { delta: 1 });
        assert_eq!((m.stage(), m.focused, m.drawn_panes()), (None, Some(right), vec![left, right]));
        // Zen of the pane beside it.
        moves(&mut m, Some(right));
        user(&mut m, Action::Focus { pane: left });
        user(&mut m, Action::Zen);
        assert_eq!((m.stage(), m.drawn_panes()), (None, vec![left]));
        user(&mut m, Action::Zen);
        // A third display is left: not there.
        let display = |uid: &str, x| Display {
            uid: uid.into(),
            frame: Frame::new(x, 0., 1920., 1080.),
            scale: 1.,
            visible: None,
        };
        let all = [display("main", 0.), display("side", -1920.), display("third", 1920.)];
        let set = |m: &mut Model, displays: &[Display]| {
            let main = Some("main".into());
            m.update(Action::SetDisplays { displays: displays.to_vec(), main }.sent_by(Origin::System));
        };
        set(&mut m, &all);
        moves(&mut m, Some(right));
        assert_eq!(m.stage(), Some(right));
        set(&mut m, &[all[0].clone(), all[2].clone()]);
        assert_eq!((m.stage(), m.side_rail().is_some()), (None, true));
    }

    #[test]
    fn a_web_page_there_is_seen_has_the_keys_and_its_address_is_typed_there() {
        let (mut m, left, _) = two();
        user(&mut m, Action::WebNew { axis: Axis::Right });
        let page = m.focused.unwrap();
        user(&mut m, Action::Leave);
        moves(&mut m, Some(page));
        assert_eq!((m.stage(), m.drawn_panes().contains(&page)), (Some(page), false));
        assert!(m.seen(page) && m.web_drawn(page) && m.web_paints(page));
        assert_eq!((m.keyboard_web(), m.stage_keys()), (Some(page), true));
        user(&mut m, Action::WebAddressEdit { pane: page });
        assert_eq!((m.field().map(|f| f.0), m.stage_keys()), (Some("address"), true));
        // Its robot's menu is drawn there, with the keys; another pane's is not.
        user(&mut m, Action::Leave);
        user(&mut m, Action::AgentMenu { pane: Some(page), keys: true });
        assert!(m.agent.menu.is_some() && m.stage_keys());
        user(&mut m, Action::AgentMenu { pane: Some(left), keys: true });
        assert!(m.agent.menu.is_some() && !m.stage_keys());
        user(&mut m, Action::AgentMenuClose);
        // Another workspace in front: it paints on, and is on show, not used behind.
        user(&mut m, Action::Leave);
        user(&mut m, Action::WorkbookNew { uid: "00000000000000bb".into() });
        assert!(m.seen(page) && m.web_paints(page) && !m.seen(left));
        assert_eq!(m.keyboard_web(), None);
    }

    #[test]
    fn a_link_goes_to_the_page_there_before_one_off_show() {
        let (mut m, ..) = two();
        user(&mut m, Action::WebNew { axis: Axis::Right });
        user(&mut m, Action::Leave);
        user(&mut m, Action::WebNew { axis: Axis::Right });
        user(&mut m, Action::Leave);
        let page = m.focused.unwrap();
        moves(&mut m, Some(page));
        user(&mut m, Action::WorkbookNew { uid: "00000000000000bb".into() });
        assert_eq!((m.stage(), m.web_pane(|_| true)), (Some(page), Some(page)));
    }

    /// An agent's next page opens beside, not as a tab over the one the user moved, which would send it home.
    #[test]
    fn an_agents_next_page_leaves_the_one_there() {
        let web = |path: &str| Action::WebOpen { task: 1, url: format!("https://example.com/{path}"), profile: None };
        let file = |path: &str| Action::OpenPage { path: path.into(), beside: None, owner: Some(1), tab: true };
        for next in [&web as &dyn Fn(&str) -> Action, &file] {
            let (mut m, ..) = two();
            let (state, assign) = (crate::tasks::State::Running, Default::default());
            user(&mut m, Action::TaskAdd { title: "plan".into(), priority: 1, state, tab: None, assign });
            user(&mut m, Action::TaskTalk { id: 1 });
            let before = m.shown_panes();
            m.update(next("/a.html").sent_by(Origin::Socket));
            let page = *m.shown_panes().iter().find(|id| !before.contains(id)).unwrap();
            moves(&mut m, Some(page));
            let talk = m.shown_panes()[0];
            user(&mut m, Action::Focus { pane: talk });
            m.update(next("/b.html").sent_by(Origin::Socket));
            assert_eq!((m.stage(), m.shown_panes().len()), (Some(page), before.len() + 2));
        }
    }

    #[test]
    fn its_conversation_is_drawn_from_another_workspace_too() {
        let (mut m, ..) = two();
        user(&mut m, Action::OpenCompose { text: "made up".into() });
        user(&mut m, Action::ComposeWorktree { new: Some(false) });
        user(&mut m, Action::ComposeSubmit { open: true });
        let talk = m.talk.clone().expect("a conversation");
        let pane = m.talk_pane(&talk.task).expect("its pane");
        moves(&mut m, Some(pane));
        assert!(m.stage() == Some(pane) && m.talks_kept().is_empty());
        user(&mut m, Action::WorkbookNew { uid: "00000000000000bb".into() });
        assert_eq!(m.talks_kept(), [(pane, talk.task)]);
    }
}
