//! The code view in ottospace's own window (`side_rail` flag): with no second display, the top row's Code
//! button turns a workspace's panes over to the side rail's code view (`side_rail`, `rail_review`), and
//! back. A view, as zen: the panes are as they were. Design: `docs/ai/side-rail/plan.md`.

use super::city::At;
use super::rail_review::RAIL;
use super::side_rail::{Act, Side};
use super::spaces::Owner;
use super::{Action, Effect, Envelope, Mode, Model, Origin};
use crate::Node;
use crate::features::Feature;
use crate::marks::MarkInput;

/// Why a client's step that would take the keyboard to a hidden app waits.
pub const IN_CODE: &str = "the user is reading the code view";

/// Why another's Review Changes is refused where it opens the code view.
pub const USERS_ALONE: &str = "only the user opens the code view";

/// The top row's Code button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeButton {
    /// The code view is open: here, or on the rail's display.
    pub on: bool,
    /// The lines of the workspace's change, once read; a machine's task's, as last looked at there.
    pub lines: Option<(u32, u32)>,
}

/// What was on show before a step, to tell what the step opened.
pub(super) struct Before {
    space: Owner,
    tab: u32,
    focused: Option<super::PaneId>,
    layout: Option<Node>,
}

impl Model {
    /// The code view is in place of the panes on show.
    pub fn code_here(&self) -> bool {
        self.side_rail.here.contains(self.space())
            && self.features.on(Feature::SideRail)
            && self.curtain.is_none()
            && self.zen.is_none()
            && self.zoom.is_none()
            // No rail's display to show it on.
            && self.side_rail_display().is_none()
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
        // Its own, whatever is picked in the code view; of a task on a machine never the checkout here.
        let task = self.space().task().filter(|id| self.tasks.get(*id).is_some_and(|t| t.machine.is_some()));
        let change = match task {
            Some(id) => self.looks.get(&id).map(|look| &look.shown),
            None => self.own_folder(At::Rail).and_then(|root| self.changes.get(root)),
        };
        let files = change.map_or(&[][..], |change| &change.lit);
        let lines = (files.iter().map(|f| f.added).sum(), files.iter().map(|f| f.removed).sum());
        Some(CodeButton { on: self.code_open(), lines: Some(lines).filter(|lines| *lines != (0, 0)) })
    }

    /// Review Changes opens the code view, not a review list.
    pub fn reviews_in_code(&self) -> bool {
        self.features.on(Feature::SideRail)
    }

    /// The code view is what the user sees: over the apps on the rail's display, or here.
    pub fn code_seen(&self) -> bool {
        self.side_rail_code_seen() || self.code_here()
    }

    /// The code view, on the whole change of the checkout at `root`, its files with the keyboard: opened, never
    /// closed. The user's alone.
    pub(super) fn code_show(&mut self, root: String, effects: &mut Vec<Effect>) {
        if !self.by_user {
            return;
        }
        if !self.code_seen() {
            self.side_rail_act(Act::Code, effects);
        }
        // Not opened: a capture is under way.
        if !self.code_open() {
            return;
        }
        // A new task being written over it would keep the keyboard.
        if self.code_here() && self.compose.is_some() {
            self.put_compose_aside();
        }
        self.rail_show(root);
        self.rail_commit_pick(None, effects);
        self.rail_rows_start();
        effects.push(Effect::CodeKeys);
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
        // The box at an empty place's foot would be typed in unseen.
        if self.compose_placed() {
            self.put_compose_aside();
        }
        self.side_rail.went = false;
        let space = self.space().clone();
        if !self.side_rail.here.contains(&space) {
            self.side_rail.here.push(space);
        }
    }

    fn code_back(&mut self) {
        let space = self.space().clone();
        // With a second display the code view there is not this one.
        if self.side_rail.here.contains(&space) {
            self.rail_rows_end();
        }
        self.side_rail.here.retain(|of| *of != space);
    }

    /// Something its diff led to opens among the panes, with the keyboard: they are back, or their window has it.
    pub(super) fn code_leave(&mut self, effects: &mut Vec<Effect>) {
        if self.code_here() {
            return self.code_back();
        }
        self.rail_keys_told(false, effects);
        self.code_keys(effects);
        if self.compose.is_some() {
            self.put_compose_aside();
        }
        effects.push(Effect::PanesKeys);
    }

    /// The code view again, its diff with the keyboard. False: that is of another checkout than its files are.
    pub(super) fn code_return(&mut self, effects: &mut Vec<Effect>) -> bool {
        let root = self.side_rail.reading.open.as_ref().map(|open| open.root.as_str());
        if root.is_none() || root != self.empty_folder(At::Rail) {
            return false;
        }
        if !self.code_seen() {
            self.side_rail_act(Act::Code, effects);
        }
        if self.code_open() {
            self.rail_rows_end();
            effects.push(Effect::CodeKeys);
        }
        true
    }

    /// The keyboard to the code view: from a live app, a list, a conversation.
    pub(super) fn code_keys(&mut self, effects: &mut Vec<Effect>) {
        self.leave(effects);
        self.leave_visual(effects);
        self.close_overlay_sidebar();
        (self.list, self.rail_focus) = (None, None);
    }

    /// Its diff has the keyboard: nothing over it does but a comment on it.
    pub(super) fn code_reads(&self) -> bool {
        let comment = || matches!(self.mark_input, Some(MarkInput::Comment { pane: RAIL, .. }));
        self.code_here() && !self.keys && (comment() || self.mode() == Mode::Code)
    }

    /// Esc in it: from a diff to the files it was opened from, from a file to the whole city, else back to the panes.
    pub fn code_escape(&self) -> Act {
        if let Some(back) = self.rail_escape() {
            return back;
        }
        let map = super::rail_review::Page::Files { map: true };
        match self.rail_page() == Some(map) {
            true => Act::Review(super::rail_review::Step::Expand),
            false => Act::Code,
        }
    }

    /// The user's ⌘W closes the code view, not a pane they cannot see.
    pub(super) fn code_close(&self, sent: Envelope) -> Envelope {
        let closes = sent.origin == Origin::User && matches!(sent.action, Action::Close { pane: None });
        let waits = || self.waits_for(&sent.action, sent.origin).is_some();
        if closes && self.code_here() && !waits() { Action::SideRail(Act::Code).sent_by(Origin::User) } else { sent }
    }

    /// The user's step goes to a pane, or its conversation: be it the one focused already, or in another
    /// workspace. A workspace selected is no such step.
    pub(super) fn code_went(&mut self) {
        self.side_rail.went |= self.by_user;
    }

    pub(super) fn code_before(&self) -> Option<Before> {
        self.code_here().then(|| Before {
            space: self.space().clone(),
            tab: self.tabs[self.active].id,
            focused: self.focused,
            layout: self.layout.clone(),
        })
    }

    /// After a step: the panes are back once the user opened, moved or went to one, or an app is live.
    /// What another opens waits behind.
    pub(super) fn settle_code(&mut self, before: Option<Before>, origin: Origin) {
        let spaces = &self.spaces;
        self.side_rail.here.retain(|of| *of == Owner::Home || spaces.iter().any(|space| space.of == *of));
        let went = std::mem::take(&mut self.side_rail.went);
        let before = before.filter(|before| before.space == *self.space());
        let moved = before.as_ref().is_some_and(|before| {
            self.tabs[self.active].id != before.tab || self.focused != before.focused || self.layout != before.layout
        });
        let over = before.is_some() && (self.zen.is_some() || self.zoom.is_some());
        if over || went || self.live.is_some() || origin == Origin::User && moved {
            self.code_back();
        }
        // Selected again, its hidden conversation takes no keys (`follow_space` gives it them).
        let hidden = self.code_here() && self.talk.as_ref().is_some_and(|talk| self.talk_pane(&talk.task).is_some());
        if let Some(talk) = self.talk.as_mut().filter(|_| hidden) {
            talk.keys = false;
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
        lists(m, ["src/a.rs", "src/b.rs"]);
    }

    fn lists(m: &mut Model, files: [&str; 2]) {
        let file = |path: &str| File {
            path: path.into(),
            from: None,
            status: Status::Modified,
            added: 3,
            removed: 1,
            commits: 0,
            seen: "1".into(),
            binary: false,
            kept: false,
        };
        let asked = m.changes_asked().iter().find(|(of, ..)| *of == APP).map(|(_, bases, _)| bases.to_vec()).unwrap();
        let files = Some(files.map(file).to_vec());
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

    /// Its repository's checkout here has a change of its own, never counted as the task's.
    #[test]
    fn a_task_on_a_machine_counts_no_lines_of_this_macs_checkout() {
        let (mut m, _) = laptop();
        let id = m.file("fix it".into(), 3, crate::tasks::State::Captured);
        m.tasks.get_mut(id).unwrap().repo = Some(APP.into());
        m.tabs[m.active].space = Owner::Task { id };
        assert_eq!(m.code_button().unwrap().lines, Some((6, 2)), "a task here");
        m.tasks.set_machine(id, Some(crate::workers::WorkerId(9)));
        assert_eq!(m.code_button(), Some(CodeButton { on: false, lines: None }));
        let off = m.features.clone().with(Feature::Workers, false);
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        assert_eq!(m.code_button(), Some(CodeButton { on: false, lines: None }), "the flag off");
    }

    fn code_has_keys(m: &mut Model, on: bool) {
        m.update(Action::SideRail(Act::Review(Step::Keys { on })).sent_by(Origin::System));
    }

    fn asked(second: bool, main: impl FnOnce(&mut Model)) -> (Model, Action) {
        asked_by("f12", second, main)
    }

    /// `key` (F12, ⇧F12) in the code view's diff of `src/a.ts`, on one display or two, with `main` done in ottospace's window first;
    /// and the server's answer to come: in `src/b.ts`.
    fn asked_by(key: &str, second: bool, main: impl FnOnce(&mut Model)) -> (Model, Action) {
        use crate::model::language::{Place, Spot, Step as Asks};
        use crate::viewer::Read;
        let (mut m, _) = laptop();
        let servers = r#"{"typescript":"/ts7/tsc"}"#;
        let set = format!(r#"{{"editor":{{"language_servers":{servers}}},"language_repos":["{APP}"]}}"#);
        m.update(Action::SettingsRead { text: set, written: false }.sent_by(Origin::System));
        let all = [display("built-in", 0.), display("desk", 1512.)];
        displays(&mut m, &all[..1 + usize::from(second)]);
        lists(&mut m, ["src/a.ts", "src/b.ts"]);
        main(&mut m);
        flip(&mut m);
        read(&mut m, "src/a.ts");
        code_has_keys(&mut m, true);
        let system = |m: &mut Model, action: Action| m.update(action.sent_by(Origin::System));
        let (hunks, ends, folds, moved) = (vec![1], vec![1], vec![], vec![]);
        let rows = Read::Diff { rows: 2, hunks, ends, added: 1, removed: 0, cut: false, gone: false, folds, moved };
        let of = m.rail_reads().unwrap();
        system(&mut m, Action::SideRail(Act::Read { of, read: rows }));
        let (path, text) = (format!("{APP}/src/a.ts"), "let a\nlet b\n".to_string());
        let rows = text.trim_end().into();
        let shown =
            Action::ViewerText { pane: RAIL, path: path.clone(), file: path.clone().into(), text: rows, stamp: None };
        system(&mut m, shown);
        let place = Some(Place { repo: APP.into(), checkout: APP.into() });
        system(&mut m, Action::Language(Asks::Placed { file: path.clone(), place }));
        assert_eq!(m.keyboard_viewer(), Some(RAIL));
        let effects = user(&mut m, Action::ViewerKey { key: key.into() });
        let read = effects.iter().find_map(|e| match e {
            Effect::LanguageRead { read, row: Some(_), .. } => Some(*read),
            _ => None,
        });
        let now = Asks::Read { read: read.unwrap(), file: path, text: Some(text), line: Some(1) };
        let ask = system(&mut m, Action::Language(now)).iter().find_map(|e| match e {
            Effect::LanguageAsk { ask, .. } => Some(*ask),
            _ => None,
        });
        let spot = Spot { file: format!("{APP}/src/b.ts"), line: 0, column: 4, utf16: true };
        (m, Action::Language(Asks::Found { ask: ask.unwrap(), said: Ok(Some(spot)) }))
    }

    #[test]
    fn a_definition_asked_in_its_diff_opens_among_the_panes_and_comes_back_to_it() {
        type Main = fn(&mut Model);
        let zen: Main = |m| drop(user(m, Action::Zen));
        let chat: Main = |m| {
            let task = crate::talk::Subject::Task(1);
            (m.talk, m.agents) = (Some(crate::talk::Talk { task: task.clone(), open: true, keys: true }), vec![task]);
        };
        let list: Main = |m| {
            (0..2).for_each(|_| drop(user(m, Action::FocusDir { dir: Dir::Left })));
            assert_eq!(m.mode(), Mode::List);
        };
        let compose: Main = |m| drop(user(m, Action::ComposeEnter));
        let home: Main = |m| drop(user(m, Action::SpaceSelect { index: 0 }));
        let all = [("", false, (|_| ()) as Main), ("", true, |_| ()), ("home", false, home), ("home", true, home)];
        let more = [("zen", true, zen), ("chat", true, chat), ("list", true, list), ("compose", true, compose)];
        for (what, second, main) in all.into_iter().chain(more) {
            let (mut m, found) = asked(second, main);
            let terminals = |m: &Model| {
                let drawn = m.drawn_panes().into_iter();
                drawn.filter(|id| m.pane(*id).unwrap().kind == Kind::Terminal).count()
            };
            let effects = m.update(found.sent_by(Origin::System));
            let to = m.focused.unwrap();
            let at = (m.code_here(), m.code_open(), m.keyboard_viewer());
            assert_eq!(at, (false, second, Some(to)), "{what} {second}: {:?}", m.mode());
            assert_eq!(effects.contains(&Effect::PanesKeys), second);
            assert!(m.drawn_panes().contains(&to) && m.language_back(), "{what}");
            assert!(what == "zen" || terminals(&m) > 0, "{what}: none is covered");
            assert_eq!(m.pane(to).unwrap().kind, Kind::File { path: format!("{APP}/src/b.ts") });
            let effects = user(&mut m, Action::Language(crate::model::language::Step::Back));
            assert!(effects.contains(&Effect::CodeKeys), "{what}");
            code_has_keys(&mut m, true);
            assert_eq!((m.code_here(), m.keyboard_viewer()), (!second, Some(RAIL)), "{what}");
            assert_eq!(m.rail_diff().map(|(path, _)| path), Some("src/a.ts"));
        }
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
    fn its_files_have_the_keys_and_esc_goes_back_to_them_first() {
        let (mut m, _) = laptop();
        let step = |m: &mut Model, step: Step| user(m, Action::SideRail(Act::Review(step)));
        assert_eq!(m.code_key(), Act::Code);
        flip(&mut m);
        assert!(m.rail_rows_keys() && m.code_key() == Act::Code);
        step(&mut m, Step::RowOpen);
        assert_eq!((m.rail_diff().map(|(path, _)| path), m.keyboard_viewer()), (Some("src/a.rs"), Some(RAIL)));
        for (page, rows) in [(Page::Files { map: true }, true), (Page::City, true)] {
            let act = m.code_escape();
            user(&mut m, Action::SideRail(act));
            assert_eq!((m.rail_page(), m.rail_rows_keys()), (Some(page), rows));
        }
        assert_eq!(m.code_escape(), Act::Code);
        user(&mut m, Action::PaletteOpen);
        assert!(!m.rail_rows_keys(), "the palette is over them");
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

    /// The panes' workspace turned over, then another on show.
    fn away() -> (Model, PaneId) {
        let (mut m, pane) = laptop();
        flip(&mut m);
        user(&mut m, Action::RepoClick { path: "/code/other".into(), axis: Axis::Right });
        assert!(!m.code_here());
        (m, pane)
    }

    #[test]
    fn going_to_a_pane_of_a_turned_over_workspace_brings_its_panes_and_selecting_it_does_not() {
        let (mut m, pane) = away();
        user(&mut m, Action::Focus { pane });
        assert_eq!((m.code_here(), m.focused), (false, Some(pane)));
        let (mut m, pane) = away();
        let at = m.shown_spaces().iter().position(|space| {
            m.tabs.iter().any(|t| t.space == space.of && t.layout.as_ref().is_some_and(|l| l.leaves().contains(&pane)))
        });
        user(&mut m, Action::SpaceSelect { index: at.unwrap() });
        assert!(m.code_here() && m.mode() == Mode::Code);
    }

    #[test]
    fn a_terminal_that_fills_the_empty_pane_on_show_is_seen() {
        let (mut m, _) = laptop();
        user(&mut m, Action::Split { axis: Axis::Right, kind: Kind::Empty });
        flip(&mut m);
        let was = (m.focused, m.layout.clone());
        user(&mut m, Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        assert_eq!((m.focused, m.layout.clone()), was, "in place");
        assert!(!m.code_here());
    }

    #[test]
    fn no_key_goes_to_a_hidden_conversation() {
        let mut m = crate::model::chat::tests::two_live();
        displays(&mut m, &[display("built-in", 0.)]);
        user(&mut m, Action::TalkKeys { on: true });
        assert_eq!(m.mode(), Mode::Talk);
        flip(&mut m);
        assert_eq!((m.code_here(), m.mode()), (true, Mode::Code));
        user(&mut m, Action::TalkKeys { on: true });
        assert_eq!((m.code_here(), m.mode()), (false, Mode::Talk), "asked for, it is on show");
    }

    #[test]
    fn the_box_of_an_empty_tab_is_put_aside_and_a_new_one_is_over_the_code() {
        let (mut m, _) = laptop();
        user(&mut m, Action::NewEmptyTab);
        assert!(m.compose_placed());
        flip(&mut m);
        assert_eq!((m.compose.is_some(), m.mode()), (false, Mode::Code));
        user(&mut m, Action::OpenCompose { text: String::new() });
        assert!(m.code_here() && m.compose_centred() && !m.compose_placed());
        // ⌘W waits behind the box, as for a pane.
        user(&mut m, Action::Close { pane: None });
        assert!(m.code_here() && m.compose.is_some());
    }

    #[test]
    fn visual_mode_ends_in_the_terminal_too() {
        let (mut m, pane) = laptop();
        user(&mut m, Action::ToggleVisual);
        assert_eq!(m.visual, Some(pane));
        let effects = user(&mut m, Action::SideRail(Act::Code));
        assert!(effects.iter().any(|e| matches!(e, Effect::Visual { pane: p, on: false } if *p == pane)));
    }

    #[test]
    fn a_clients_close_of_the_focused_pane_waits() {
        let (mut m, pane) = laptop();
        flip(&mut m);
        let close = Action::Close { pane: None };
        assert_eq!(m.refusal(&close, Origin::Socket), Some(IN_CODE));
        m.update(close.sent_by(Origin::Socket));
        assert!(m.code_here() && m.pane(pane).is_some());
    }

    #[test]
    fn on_home_a_clients_pane_waits_behind_too() {
        let mut m = Model::default();
        displays(&mut m, &[display("built-in", 0.)]);
        flip(&mut m);
        assert!(m.code_here());
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::Socket));
        assert!(m.code_here(), "Home stays on show");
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

    /// Review Changes, of the workspace's checkout and another: the code view, never closed by it, no review list.
    #[test]
    fn review_changes_opens_the_code_view() {
        const OTHER: &str = "/code/other";
        let review = |root: Option<&str>| Action::ReviewOpen { root: root.map(String::from) };
        let (mut m, _) = laptop();
        let panes = m.panes.len();
        assert_eq!(m.refusal(&review(None), Origin::Socket), Some(USERS_ALONE));
        for origin in [Origin::Socket, Origin::System] {
            m.update(review(None).sent_by(origin));
            assert!(!m.code_open(), "the user's alone");
        }
        for (root, shows) in [(None, APP), (None, APP), (Some(OTHER), OTHER), (None, OTHER), (Some(APP), APP)] {
            assert!(user(&mut m, review(root)).contains(&Effect::CodeKeys));
            assert_eq!(
                (m.code_here(), m.empty_folder(At::Rail), m.panes.len()),
                (true, Some(shows), panes),
                "{root:?}"
            );
        }
        assert!(m.rail_rows_came(), "its files have the keyboard");
        // Off: the list, as before.
        flip(&mut m);
        let off = m.features.clone().with(Feature::SideRail, false);
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        user(&mut m, review(None));
        assert!(m.panes.iter().any(|pane| pane.kind == Kind::Review { root: APP.into() }));
    }

    /// A new task being written is put aside, its line kept: the files have the keyboard.
    #[test]
    fn review_changes_puts_a_new_task_aside() {
        let (mut m, _) = laptop();
        user(&mut m, Action::OpenCompose { text: String::new() });
        user(&mut m, Action::FieldEdit { edit: crate::edit::Edit::Insert("fix it".into()) });
        user(&mut m, Action::ReviewOpen { root: Some(APP.into()) });
        assert!(m.code_here() && m.compose.is_none() && m.rail_rows_keys());
        user(&mut m, Action::OpenCompose { text: String::new() });
        assert_eq!(m.compose.as_ref().map(|line| line.text()), Some("fix it"));
    }

    /// With a second display: the workspace's checkout, not another picked there; nowhere, nothing is taken.
    #[test]
    fn review_changes_on_a_second_display_is_the_workspaces() {
        let (mut m, _) = laptop();
        displays(&mut m, &[display("built-in", 0.), display("b", 1512.)]);
        user(&mut m, Action::ReviewOpen { root: Some("/code/other".into()) });
        assert_eq!((m.code_here(), m.code_seen(), m.empty_folder(At::Rail)), (false, true, Some("/code/other")));
        user(&mut m, Action::ReviewOpen { root: None });
        assert_eq!(m.empty_folder(At::Rail), Some(APP));
        let home = m.tabs.iter().position(|tab| tab.id == crate::model::HOME_TAB).unwrap();
        user(&mut m, Action::SelectTab { index: home });
        let said = user(&mut m, Action::ReviewOpen { root: None });
        assert!(matches!(said[..], [Effect::Notice { .. }]), "{said:?}");
    }

    #[test]
    fn a_names_uses_asked_in_its_diff_are_listed_by_the_panes_and_closed_it_has_the_keyboard_again() {
        use crate::model::language::Step as Asks;
        type Main = fn(&mut Model);
        let answered = |second, main: Main, then: Main| {
            let (mut m, found) = asked_by("shift-f12", second, main);
            then(&mut m);
            let Action::Language(Asks::Found { ask, said: Ok(Some(at)) }) = found else { panic!() };
            let one = crate::model::references::Reference { at: at.clone(), ends: 5, line: "let b".into() };
            let effects =
                m.update(Action::Language(Asks::Referred { ask, said: Ok(vec![one]) }).sent_by(Origin::System));
            (m, at, effects)
        };
        let compose: Main = |m| drop(user(m, Action::ComposeEnter));
        let (m, ..) = answered(true, compose, |_| ());
        assert_eq!((m.mode(), m.compose.is_none()), (Mode::Palette, true), "put aside");
        // What has the panes' window keeps it.
        let keys: Main = |m| m.keys = true;
        let picker: Main = |m| {
            drop(user(
                m,
                Action::OpenPicker { axis: Axis::Right, new_tab: false, items: vec![crate::model::PickItem::Terminal] },
            ))
        };
        for main in [keys, picker] {
            let (m, _, effects) = answered(true, |_| (), main);
            assert!(m.palette.is_none() && !effects.contains(&Effect::PanesKeys));
            assert!(matches!(m.language_hover().unwrap().shows, crate::model::language::Shows::Past(_)));
        }
        for (second, chosen) in [(false, false), (true, false), (false, true), (true, true)] {
            let (mut m, at, effects) = answered(second, |_| (), |_| ());
            assert_eq!((m.mode(), m.code_open()), (Mode::Palette, true));
            assert_eq!((effects.contains(&Effect::PanesKeys), m.keyboard_viewer()), (second, None));
            if !chosen {
                let effects = user(&mut m, Action::ClosePalette);
                assert_eq!((effects.contains(&Effect::CodeKeys), m.code_open()), (second, true));
                continue;
            }
            user(&mut m, Action::PaletteChoose { index: None });
            let to = m.focused.unwrap();
            assert_eq!((m.code_here(), m.keyboard_viewer()), (false, Some(to)));
            assert_eq!(m.pane(to).unwrap().kind, Kind::File { path: at.file.clone() });
        }
    }
}
