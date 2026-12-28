//! The code view in ottospace's own window (`side_rail` flag): with no second display, the top row's Code
//! button turns a workspace's panes over to the side rail's code view (`side_rail`, `rail_review`), and
//! back. A view, as zen: the panes are as they were. Design: `docs/ai/side-rail/plan.md`.

use super::city::At;
use super::rail_review::RAIL;
use super::side_rail::{Act, Side};
use super::{Action, Effect, Envelope, Mode, Model, Origin};
use crate::Node;
use crate::features::Feature;
use crate::marks::MarkInput;
use crate::review::Listing;

/// Why a client's step that would take the keyboard to a hidden app waits.
pub const IN_CODE: &str = "the user is reading the code view";

/// The top row's Code button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeButton {
    /// The code view is open: here, or on the rail's display.
    pub on: bool,
    /// The lines of the workspace's change, once read.
    pub lines: Option<(u32, u32)>,
}

/// What was on show before a step, to tell what the step opened.
pub(super) struct Before {
    space: super::spaces::Owner,
    tab: u32,
    focused: Option<super::PaneId>,
    layout: Option<Node>,
    /// The step goes to a pane, be it the one focused already.
    goes: bool,
}

impl Model {
    /// The code view is in place of the panes on show.
    pub fn code_here(&self) -> bool {
        self.side_rail.here.contains(self.space()) && self.code_may_flip()
    }

    /// No rail's display to show it on.
    fn code_may_flip(&self) -> bool {
        self.features.on(Feature::SideRail)
            && self.curtain.is_none()
            && self.zen.is_none()
            && self.zoom.is_none()
            && !self.side_rail_placed()
    }

    /// The code view is open: on the rail's display, or here.
    pub fn code_open(&self) -> bool {
        self.side_rail_code_frame().is_some() || self.code_here()
    }

    /// The side its files are away from.
    pub fn code_side(&self) -> Option<Side> {
        let rail = self.side_rail().filter(|rail| rail.code).map(|rail| rail.side);
        rail.or_else(|| self.code_here().then_some(Side::Right))
    }

    /// The top row's button; none with the flag off.
    pub fn code_button(&self) -> Option<CodeButton> {
        if !self.features.on(Feature::SideRail) {
            return None;
        }
        let change = self.own_folder(At::Rail).and_then(|root| self.changes.get(root));
        let lines = change.and_then(|change| match &change.listing {
            Listing::Read { files, .. } => Some(files.iter().fold((0u32, 0u32), |(added, removed), file| {
                (added.saturating_add(file.added), removed.saturating_add(file.removed))
            })),
            _ => None,
        });
        Some(CodeButton { on: self.code_open(), lines: lines.filter(|lines| *lines != (0, 0)) })
    }

    /// Turns the workspace on show over to its code, or back.
    pub(super) fn code_flip(&mut self, effects: &mut Vec<Effect>) {
        if self.code_here() {
            return self.code_back();
        }
        if self.capture.is_some() {
            return effects.push(Effect::Notice { text: super::zen::CAPTURING.into() });
        }
        if self.zen.is_some() {
            self.zen_toggle(effects);
        }
        self.code_keys(effects);
        let space = self.space().clone();
        if !self.side_rail.here.contains(&space) {
            self.side_rail.here.push(space);
        }
    }

    fn code_back(&mut self) {
        let space = self.space().clone();
        self.side_rail.here.retain(|of| *of != space);
    }

    /// The keyboard to the code view: from a live app, a list, a conversation.
    pub(super) fn code_keys(&mut self, effects: &mut Vec<Effect>) {
        self.leave(effects);
        self.visual = None;
        self.close_overlay_sidebar();
        (self.list, self.rail_focus) = (None, None);
    }

    /// Its diff has the keyboard: nothing over it does but a comment on it.
    pub(super) fn code_reads(&self) -> bool {
        let comment = || matches!(self.mark_input, Some(MarkInput::Comment { pane: RAIL, .. }));
        self.code_here() && !self.keys && (comment() || self.mode() == Mode::Code)
    }

    /// Esc in it: from a file to the whole city, else back to the panes.
    pub fn code_escape(&self) -> Act {
        let map = super::rail_review::Page::Files { map: true };
        match self.rail_page() == Some(map) {
            true => Act::Review(super::rail_review::Step::Expand),
            false => Act::Code,
        }
    }

    /// The user's ⌘W closes the code view, not a pane they cannot see.
    pub(super) fn code_close(&self, sent: Envelope) -> Envelope {
        let closes = sent.origin == Origin::User && matches!(sent.action, Action::Close { pane: None });
        if closes && self.code_here() { Action::SideRail(Act::Code).sent_by(Origin::User) } else { sent }
    }

    pub(super) fn code_before(&self, sent: &Envelope) -> Option<Before> {
        let goes = sent.origin == Origin::User
            && matches!(sent.action, Action::Focus { .. } | Action::TaskGo { .. } | Action::SessionOpen { .. });
        self.code_here().then(|| Before {
            space: self.space().clone(),
            tab: self.tabs[self.active].id,
            focused: self.focused,
            layout: self.layout.clone(),
            goes,
        })
    }

    /// After a step: the panes are back once the user opened, moved or went to one, or an app is live.
    /// What another opens waits behind.
    pub(super) fn settle_code(&mut self, before: Option<Before>, origin: Origin) {
        let open: Vec<_> = self.spaces.iter().map(|space| space.of.clone()).collect();
        self.side_rail.here.retain(|of| *of == super::spaces::Owner::Home || open.contains(of));
        let Some(before) = before.filter(|before| before.space == *self.space()) else { return };
        let moved = self.tabs[self.active].id != before.tab
            || self.focused != before.focused
            || self.layout != before.layout
            || before.goes;
        let over = self.zen.is_some() || self.zoom.is_some();
        if over || self.live.is_some() || origin == Origin::User && moved {
            self.code_back();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ax::Frame;
    use crate::model::rail_review::{Page, Step};
    use crate::model::{Kind, PaneId};
    use crate::review::{File, Status};
    use crate::{Axis, Dir};

    const APP: &str = "/code/app";

    fn user(m: &mut Model, action: Action) -> Vec<Effect> {
        m.update(action.sent_by(Origin::User))
    }

    fn flip(m: &mut Model) {
        user(m, Action::SideRail(Act::Code));
    }

    fn display(uid: &str, x: f64) -> crate::model::displays::Display {
        crate::model::displays::Display {
            uid: uid.into(),
            frame: Frame::new(x, 0., 1512., 982.),
            scale: 2.,
            visible: None,
        }
    }

    fn displays(m: &mut Model, displays: &[crate::model::displays::Display]) {
        let main = Some(displays[0].uid.clone());
        m.update(Action::SetDisplays { displays: displays.to_vec(), main }.sent_by(Origin::System));
    }

    /// One display, `/code/app`'s terminal on show, a change of two files read.
    fn laptop() -> (Model, PaneId) {
        let mut m = Model::default();
        let repo = |path: &str| crate::repos::Repo {
            name: crate::repos::name_of(path).into(),
            path: path.into(),
            branch: None,
            worktrees: vec![],
        };
        m.update(Action::SetRepos { repos: vec![repo(APP), repo("/code/other")] }.sent_by(Origin::System));
        displays(&mut m, &[display("built-in", 0.)]);
        user(&mut m, Action::RepoClick { path: APP.into(), axis: Axis::Right });
        user(&mut m, Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        let pane = m.focused.unwrap();
        listed(&mut m);
        (m, pane)
    }

    fn listed(m: &mut Model) {
        let file = |path: &str| File {
            path: path.into(),
            from: None,
            status: Status::Modified,
            added: 3,
            removed: 1,
            commits: 0,
            seen: "1".into(),
            binary: false,
        };
        let asked = m.changes_asked().iter().find(|(of, ..)| *of == APP).map(|(_, bases, _)| bases.to_vec()).unwrap();
        let files = Some(vec![file("src/a.rs"), file("src/b.rs")]);
        let read =
            Action::ReviewListed { root: APP.into(), asked, base: Some("main".into()), files, cut: false, head: None };
        m.update(read.sent_by(Origin::System));
    }

    fn read(m: &mut Model, id: &str) {
        user(m, Action::CityDiff { at: At::Rail, id: id.into(), hunk: None });
    }

    #[test]
    fn with_one_display_the_panes_turn_over_to_the_code_and_back_as_they_were() {
        let (mut m, pane) = laptop();
        let layout = m.layout.clone();
        assert_eq!(m.code_button(), Some(CodeButton { on: false, lines: Some((6, 2)) }));
        flip(&mut m);
        assert!(m.code_here() && m.code_button().unwrap().on);
        assert_eq!((m.drawn_panes(), m.rail_page(), m.empty_places()), (vec![], Some(Page::City), vec![At::Rail]));
        assert_eq!((m.mode(), m.keyboard_terminal(), m.behind_tab()), (Mode::Code, None, None), "no key to a pane");
        flip(&mut m);
        assert_eq!((m.code_here(), m.drawn_panes(), m.focused), (false, vec![pane], Some(pane)));
        assert_eq!((m.mode(), &m.layout), (Mode::Normal, &layout));
    }

    #[test]
    fn with_a_second_display_the_button_opens_it_there() {
        let (mut m, pane) = laptop();
        displays(&mut m, &[display("built-in", 0.), display("desk", 1512.)]);
        flip(&mut m);
        assert_eq!((m.code_here(), m.drawn_panes()), (false, vec![pane]));
        assert!(m.side_rail_code_frame().is_some() && m.code_button().unwrap().on);
        read(&mut m, "src/b.rs");
        // Unplugged: the panes stay, and the button has the same file here.
        displays(&mut m, &[display("built-in", 0.)]);
        assert!(!m.code_open());
        flip(&mut m);
        assert_eq!(m.rail_diff().map(|(path, _)| path), Some("src/b.rs"));
        // Plugged in, it is no longer here, nor once unplugged again.
        displays(&mut m, &[display("built-in", 0.), display("desk", 1512.)]);
        displays(&mut m, &[display("built-in", 0.)]);
        assert!(!m.code_here());
    }

    #[test]
    fn its_diff_has_the_keys_and_esc_goes_back_a_step_at_a_time() {
        let (mut m, _) = laptop();
        flip(&mut m);
        assert_eq!(m.keyboard_viewer(), None);
        read(&mut m, "src/a.rs");
        assert_eq!(m.keyboard_viewer(), Some(RAIL));
        user(&mut m, Action::PaletteOpen);
        assert_ne!(m.keyboard_viewer(), Some(RAIL), "the palette is over it");
        user(&mut m, Action::ClosePalette);
        assert_eq!(m.code_escape(), Act::Review(Step::Expand));
        let act = m.code_escape();
        user(&mut m, Action::SideRail(act));
        assert_eq!((m.rail_page(), m.code_escape()), (Some(Page::City), Act::Code));
    }

    #[test]
    fn what_the_user_opens_or_goes_to_brings_the_panes_back() {
        let split = || Action::Split { axis: Axis::Right, kind: Kind::Terminal };
        for opens in [split(), Action::NewTab, Action::FocusDir { dir: Dir::Left }, Action::Zen] {
            let (mut m, _) = laptop();
            user(&mut m, split());
            flip(&mut m);
            user(&mut m, opens.clone());
            assert!(!m.code_here(), "{opens:?}");
        }
        let (mut m, pane) = laptop();
        flip(&mut m);
        user(&mut m, Action::Focus { pane });
        assert!(!m.code_here(), "the one focused already too");
        flip(&mut m);
        m.update(split().sent_by(Origin::Socket));
        assert!(m.code_here(), "an agent's waits behind it");
    }

    #[test]
    fn close_closes_it_and_no_hidden_pane() {
        let (mut m, pane) = laptop();
        flip(&mut m);
        user(&mut m, Action::Close { pane: None });
        assert!(!m.code_here() && m.pane(pane).is_some());
    }

    #[test]
    fn each_workspace_is_turned_over_by_itself() {
        let (mut m, _) = laptop();
        flip(&mut m);
        let app = m.space().clone();
        user(&mut m, Action::RepoClick { path: "/code/other".into(), axis: Axis::Right });
        assert!(*m.space() != app && !m.code_here());
        let at = m.shown_spaces().iter().position(|space| space.of == app).unwrap();
        user(&mut m, Action::SpaceSelect { index: at });
        assert!(m.code_here(), "back there, as it was left");
    }

    #[test]
    fn only_the_user_turns_it_over_and_no_flag_no_button() {
        let (mut m, _) = laptop();
        m.update(Action::SideRail(Act::Code).sent_by(Origin::Socket));
        assert!(!m.code_here());
        let off = m.features.clone().with(Feature::SideRail, false);
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        assert_eq!(m.code_button(), None);
    }
}
