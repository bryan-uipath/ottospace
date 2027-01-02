//! The Changes section in the model: which checkout it is of, its rows in order,
//! and a row opened. Pure parts in `crate::changes`.

use super::{Action, Effect, Kind, Model, PaneId};
use crate::changes::{Area, Changes, Done, Local, Locals, MAX_LOCAL, Row, StateRow};
use crate::explorer::{listable, natural};
use crate::review::{Base, Listing, Status};

impl Model {
    /// The checkout the Changes section is of: the workspace's folder (`workspace_folder`), while
    /// Repos lists it.
    pub fn changes_root(&self) -> Option<&str> {
        self.workspace_folder().filter(|root| crate::viewer::sound(root) && self.repo_listed(root))
    }

    /// The branch's change of the section's checkout, as review lists read it, if read.
    pub fn changes_branch(&self) -> Option<&crate::review::Change> {
        self.changes.get(self.changes_root()?).map(|change| &**change)
    }

    /// The section's files, in order: staged, unstaged, untracked, then the branch's, each area as
    /// its tree (`changes::tree`) lists it.
    pub fn changes_files(&self) -> Vec<(Row, Status)> {
        let locals = match &self.changes_bar.locals {
            Locals::Read(files) if self.changes_bar.root.as_deref() == self.changes_root() => files.as_slice(),
            _ => &[],
        };
        let local = locals.iter().map(|f| ((f.area, f.path.clone()), f.status));
        let files = self.changes_branch().map(crate::review::Change::files).unwrap_or_default();
        let branch = files.iter().map(|f| ((Area::Branch, f.path.clone()), f.status));
        let all: Vec<(Row, Status)> = local.chain(branch).collect();
        let rows: Vec<Row> = all.iter().map(|(row, _)| row.clone()).collect();
        // Each area in its tree's order, as drawn.
        (crate::changes::trees(&rows).into_iter().flat_map(|(_, lines)| lines))
            .filter_map(|line| match line {
                crate::changes::Tree::File { at, .. } => Some(all[at].clone()),
                crate::changes::Tree::Folder { .. } => None,
            })
            .collect()
    }

    /// The file list mode is on, by its place in `changes_files` (`None`: on a heading).
    pub fn changes_selected(&self) -> Option<usize> {
        let Some(crate::list::ListRow::Change(area, path)) = self.list_row() else { return None };
        self.changes_files().iter().position(|(row, _)| *row == (area, path.clone()))
    }

    /// A file of the section is among the list's rows: its area is not folded.
    pub(super) fn changes_drawn(&self) -> bool {
        self.list_rows().iter().any(|row| matches!(row, crate::list::ListRow::Change(..)))
    }

    /// No file drawn, and none listed yet or a read still out: the first drawn takes list mode's selection.
    /// Not once all is read and folded: the user's place on a heading stays.
    pub(super) fn changes_awaited(&self) -> bool {
        let locals = matches!(self.changes_bar.locals, Locals::Reading)
            || self.changes_bar.root.as_deref() != self.changes_root();
        let branch = self.changes_branch().is_none_or(|b| matches!(b.listing, crate::review::Listing::Reading));
        self.sidebar() == Some(super::Section::Changes)
            && !self.changes_drawn()
            && (locals || branch || self.changes_files().is_empty())
    }

    /// The path a renamed row was renamed from: the hover of its row says it. A copy (`C`, added)
    /// keeps its source for its diff, but was not renamed: none.
    pub fn changes_from(&self, row: &Row) -> Option<&str> {
        let (area, path) = row;
        if *area == Area::Branch {
            let file = self.changes_branch()?.files().iter().find(|f| f.path == *path)?;
            return file.from.as_deref().filter(|_| file.status == Status::Renamed);
        }
        match &self.changes_bar.locals {
            Locals::Read(files) => {
                let file = files.iter().find(|f| (f.area, &f.path) == (*area, path))?;
                file.from.as_deref().filter(|_| file.status == Status::Renamed)
            }
            _ => None,
        }
    }

    /// What each row's change is now (`changes::Done`'s last), by row.
    fn changes_seen(&self) -> impl Iterator<Item = (Area, &str, &str)> {
        let locals = match &self.changes_bar.locals {
            Locals::Read(files) if self.changes_bar.root.as_deref() == self.changes_root() => files.as_slice(),
            _ => &[],
        };
        let branch = self.changes_branch().map(crate::review::Change::files).unwrap_or_default();
        let locals = locals.iter().map(|f| (f.area, f.path.as_str(), f.seen.as_str()));
        locals.chain(branch.iter().map(|f| (Area::Branch, f.path.as_str(), f.seen.as_str())))
    }

    /// Row `row` as a tick of it now is kept.
    fn changes_tick(&self, (area, path): &Row) -> Option<Done> {
        let (_, _, seen) = self.changes_seen().find(|(a, p, _)| (a, *p) == (area, path))?;
        Some((self.changes_root()?.to_string(), *area, path.clone(), seen.to_string()))
    }

    /// Whether the user marked `row` done, its change the same since.
    pub fn changes_done(&self, row: &Row) -> bool {
        !self.done.is_empty() && self.changes_tick(row).is_some_and(|tick| self.done.contains(&tick))
    }

    /// Row `at` of the section done, or not: its box, or Space on it. Nothing opens; a count typed goes.
    pub(crate) fn changes_turn_done(&mut self, at: usize) {
        self.list_keys = Default::default();
        let Some((row, _)) = self.changes_files().into_iter().nth(at) else { return };
        if let Some(tick) = self.changes_tick(&row) {
            self.turn_done(tick);
        }
    }

    /// A change done, or no longer.
    pub(super) fn turn_done(&mut self, tick: Done) {
        if !self.done.remove(&tick) {
            self.done.insert(tick);
        }
    }

    /// The section's rows as the state gives them.
    pub fn changes_rows(&self) -> Vec<StateRow> {
        let root = self.changes_root().unwrap_or_default().to_string();
        let seen: std::collections::HashMap<(Area, &str), &str> =
            self.changes_seen().map(|(area, path, seen)| ((area, path), seen)).collect();
        (self.changes_files().into_iter())
            .map(|((area, path), status)| {
                let now = seen.get(&(area, path.as_str())).map(|now| now.to_string());
                let done = now.is_some_and(|now| self.done.contains(&(root.clone(), area, path, now)));
                StateRow { area, status, done }
            })
            .collect()
    }

    /// The shell read the uncommitted files of `root` (none: git could not). Another checkout's is
    /// taken as the section's now. A local row gone asks the branch's change again: a commit moved it there.
    pub(crate) fn changes_read(&mut self, root: String, files: Option<Vec<Local>>) {
        if self.changes_bar.root.as_deref() != Some(root.as_str()) {
            self.changes_bar = Changes { root: Some(root), ..Default::default() };
        }
        let mut files = files.map(|files| {
            let plain = |f: &Local| {
                !matches!(f.area, Area::Uncommitted | Area::Branch)
                    && !f.path.is_empty()
                    && f.path.split('/').all(listable)
            };
            files.into_iter().filter(plain).take(MAX_LOCAL).collect::<Vec<_>>()
        });
        if let Some(files) = files.as_mut() {
            files.sort_by(|a, b| a.area.cmp(&b.area).then_with(|| natural(&a.path, &b.path)));
            let had = |f: &&Local| files.iter().any(|now| (now.area, &now.path) == (f.area, &f.path));
            let gone = match &self.changes_bar.locals {
                Locals::Read(old) => old.iter().any(|f| !had(&f)),
                _ => false,
            };
            if gone {
                self.changes_opened();
            }
        }
        self.changes_bar.locals = files.map_or(Locals::Unread, Locals::Read);
    }

    /// The section opened: its checkout's branch change read again (it may have moved since).
    pub(crate) fn changes_opened(&mut self) {
        let Some(root) = self.changes_root().map(str::to_string) else { return };
        if let Some(change) = self.changes.get_mut(&root) {
            std::sync::Arc::make_mut(change).asked.clear();
        }
    }

    /// A row of the section, by its place: its file in the viewer beside the focused
    /// pane. A staged change's diff from the last commit (`git diff --cached`), an unstaged one's from
    /// the index (`git diff`), an untracked file as it is, a branch file's diff from the branch's base.
    pub(crate) fn changes_open(&mut self, at: usize, effects: &mut Vec<Effect>) {
        let Some(root) = self.changes_root().map(str::to_string) else { return };
        let Some(((area, path), _)) = self.changes_files().into_iter().nth(at) else { return };
        let full = format!("{}/{path}", root.trim_end_matches('/'));
        // Every row opens beside one pane, so its viewer is reused: a viewer focused by the last
        // row stands for the pane that opened it.
        let opener =
            |id: PaneId| self.viewers.get(&id).and_then(|view| view.opener).filter(|o| self.pane(*o).is_some());
        let anchor = self.focused.map(|id| opener(id).unwrap_or(id));
        match area {
            Area::Untracked => {
                let open = Action::OpenFile {
                    path: full.clone(),
                    axis: crate::layout::Axis::Right,
                    beside: anchor,
                    reuse: true,
                    at: None,
                    owner: None,
                    tab: false,
                };
                self.act(open, effects);
                // The viewer it shows in takes the keyboard, as a diff's does; also one that filled an empty pane.
                let filled = || self.panes.iter().rev().find(|pane| pane.kind == Kind::File { path: full.clone() });
                if let Some(id) = anchor.and_then(|anchor| self.reusable(anchor)).or_else(|| filled().map(|p| p.id)) {
                    self.focus(id, effects);
                }
            }
            // Its staged change alone, or its unstaged one, by its path in the checkout: a removed file has one too.
            Area::Staged | Area::Unstaged => {
                let locals = match &self.changes_bar.locals {
                    Locals::Read(files) => files.as_slice(),
                    _ => &[],
                };
                let local = locals.iter().find(|f| (f.area, &f.path) == (area, &path));
                let from = local.and_then(|f| f.from.clone());
                let base = match area {
                    Area::Staged => crate::review::STAGED,
                    _ if local.is_some_and(|f| f.conflict) => crate::review::CONFLICTED,
                    _ => crate::review::UNSTAGED,
                };
                let base = Base { root, base: base.into(), from, ..Default::default() };
                self.open_diff(full, anchor, Some(base), effects);
            }
            // The code view's own.
            Area::Uncommitted => {}
            Area::Branch => {
                let Some(change) = self.changes_branch() else { return };
                let Listing::Read { base, files, .. } = &change.listing else { return };
                let Some(file) = files.iter().find(|f| f.path == path) else { return };
                let base = change.base_of(&root, base, file);
                self.open_diff(full, anchor, Some(base), effects);
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::changes::Place;
    use crate::features::Feature;
    use crate::layout::Axis;
    use crate::model::{Kind, Origin, Repo, Section};
    use crate::review::File;

    pub(in crate::model) const ROOT: &str = "/code/app";

    /// A listed checkout on show (a terminal in it), the section open, its locals and branch read.
    fn opened() -> Model {
        open_on(Model::default())
    }

    fn open_on(mut m: Model) -> Model {
        // The code view takes the section's place.
        m.features = m.features.with(Feature::SideRail, false);
        let repo = Repo { name: "app".into(), path: ROOT.into(), branch: Some("feature".into()), worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] });
        m.update(Action::OpenRepo { path: ROOT.into(), axis: Axis::Right });
        m.update(Action::ToggleSection { section: Section::Changes });
        assert_eq!(m.sidebar(), Some(Section::Changes));
        let local = |path: &str, area, status| Local {
            path: path.into(),
            area,
            status,
            from: None,
            conflict: false,
            seen: String::new(),
        };
        let files = vec![
            local("src/b.rs", Area::Unstaged, Status::Modified),
            local("src/a.rs", Area::Staged, Status::Added),
            local("notes.md", Area::Untracked, Status::Added),
        ];
        m.update(Action::SetChanges { root: ROOT.into(), locals: Some(files) }.sent_by(Origin::System));
        let (_, asked, _) = m.changes_asked().into_iter().find(|(root, ..)| *root == ROOT).unwrap_or_default();
        let asked = asked.to_vec();
        let file = |path: &str| File {
            path: path.into(),
            from: None,
            status: Status::Modified,
            added: 3,
            removed: 1,
            commits: 0,
            seen: String::new(),
            binary: false,
            kept: false,
        };
        let read = Action::ReviewListed {
            root: ROOT.into(),
            asked,
            base: Some("main".into()),
            files: Some(vec![file("Cargo.lock"), file("src/lib.rs")]),
            cut: false,
            head: None,
        };
        m.update(read.sent_by(Origin::System));
        m
    }

    fn areas(m: &Model) -> Vec<(Area, String)> {
        m.changes_files().into_iter().map(|(row, _)| row).collect()
    }

    #[test]
    fn a_renamed_row_says_what_it_was_renamed_from() {
        let mut m = opened();
        let moved = Local {
            path: "src/new.rs".into(),
            area: Area::Staged,
            status: Status::Renamed,
            from: Some("src/old.rs".into()),
            conflict: false,
            seen: String::new(),
        };
        let copied = Local {
            path: "src/copy.rs".into(),
            area: Area::Staged,
            status: Status::Added,
            from: Some("src/old.rs".into()),
            conflict: false,
            seen: String::new(),
        };
        m.update(Action::SetChanges { root: ROOT.into(), locals: Some(vec![moved, copied]) }.sent_by(Origin::System));
        assert_eq!(m.changes_from(&(Area::Staged, "src/new.rs".into())), Some("src/old.rs"));
        assert_eq!(m.changes_from(&(Area::Staged, "src/copy.rs".into())), None, "a copy was not renamed");
        assert_eq!(m.changes_from(&(Area::Branch, "src/lib.rs".into())), None, "a modified file: none");
    }

    #[test]
    fn the_section_lists_staged_unstaged_untracked_then_the_branch_each_as_its_tree() {
        let m = opened();
        assert_eq!(m.changes_root(), Some(ROOT));
        let want = [
            (Area::Staged, "src/a.rs"),
            (Area::Unstaged, "src/b.rs"),
            (Area::Untracked, "notes.md"),
            (Area::Branch, "src/lib.rs"),
            (Area::Branch, "Cargo.lock"),
        ];
        assert_eq!(areas(&m), want.map(|(a, p)| (a, p.to_string())), "folders first: src/ before Cargo.lock");
        let state = serde_json::to_string(&m).unwrap_or_default();
        assert!(!state.contains("notes.md") && !state.contains("src/a.rs"), "{state}");
    }

    /// A staged file opens its diff from the last commit, an unstaged one its diff from the index; an
    /// untracked one opens as it is; a branch file its diff from the branch's base. None is done by it, all in one viewer.
    #[test]
    fn a_row_opens_its_diff_beside() {
        let mut m = opened();
        let terminal = m.focused.unwrap_or_default();
        let panes = m.panes.len();
        m.update(Action::ChangesOpen { row: 0 });
        let viewer = m.focused.unwrap_or_default();
        assert_ne!(viewer, terminal);
        let view = m.viewer(viewer).cloned().unwrap_or_default();
        let local = Base { root: ROOT.into(), base: crate::review::STAGED.into(), from: None, ..Default::default() };
        assert_eq!((view.diff, view.base), (true, Some(local)));
        assert_eq!(m.pane(viewer).map(|p| p.kind.clone()), Some(Kind::File { path: format!("{ROOT}/src/a.rs") }));
        m.update(Action::ChangesOpen { row: 1 });
        let view = m.viewer(viewer).cloned().unwrap_or_default();
        let unstaged =
            Base { root: ROOT.into(), base: crate::review::UNSTAGED.into(), from: None, ..Default::default() };
        assert_eq!(view.base, Some(unstaged), "the working tree's change from the index");
        m.update(Action::ChangesOpen { row: 3 });
        let view = m.viewer(m.focused.unwrap_or_default()).cloned().unwrap_or_default();
        assert_eq!(view.base, Some(Base { root: ROOT.into(), base: "main".into(), from: None, ..Default::default() }));
        m.update(Action::ChangesOpen { row: 2 });
        assert_eq!(m.focused, Some(viewer), "the untracked file in the same viewer, focused");
        let view = m.viewer(viewer).cloned().unwrap_or_default();
        assert!(!view.diff, "an untracked file has no diff from HEAD");
        assert_eq!(m.panes.len(), panes + 1, "one viewer, reused");
        assert!(m.changes_rows().iter().all(|r| !r.done), "opened is not done");
    }

    /// An untracked file that fills an empty pane takes the keyboard, from the drawer too.
    #[test]
    fn an_untracked_file_in_an_empty_pane_takes_the_keyboard() {
        let mut m = opened();
        let anchor = m.focused.unwrap_or_default();
        if let Some(pane) = m.panes.iter_mut().find(|pane| pane.id == anchor) {
            pane.kind = Kind::Empty;
        }
        let task = crate::talk::Subject::Task(1);
        (m.talk, m.agents) = (Some(crate::talk::Talk { task: task.clone(), open: true, keys: true }), vec![task]);
        m.changes_open(2, &mut Vec::new());
        let notes = Kind::File { path: format!("{ROOT}/notes.md") };
        assert_eq!(m.pane(anchor).map(|p| p.kind.clone()), Some(notes));
        assert_eq!((m.focused, m.talk.as_ref().map(|t| t.keys)), (Some(anchor), Some(false)));
    }

    /// A row marked done is so until cleared, or its change is another: the file saved again, a
    /// commit more on a branch's.
    #[test]
    fn a_row_is_done_until_cleared_or_changed() {
        let mut m = opened();
        let done = |m: &Model| m.changes_rows().iter().map(|r| r.done).collect::<Vec<_>>();
        let panes = m.panes.len();
        m.update(Action::ChangesDone { row: 1 });
        m.update(Action::ChangesDone { row: 3 });
        assert_eq!((done(&m), m.panes.len()), (vec![false, true, false, true, false], panes));
        let Locals::Read(mut files) = m.changes_bar.locals.clone() else { panic!("read") };
        let read = |files: &[Local]| {
            Action::SetChanges { root: ROOT.into(), locals: Some(files.to_vec()) }.sent_by(Origin::System)
        };
        m.update(read(&files));
        assert_eq!(done(&m), [false, true, false, true, false], "read again, the same");
        files.iter_mut().for_each(|file| file.seen = "1".into());
        m.update(read(&files));
        assert_eq!(done(&m), [false, false, false, true, false], "saved again");
        m.update(Action::ChangesDone { row: 1 });
        m.update(Action::ChangesDone { row: 3 });
        assert_eq!(done(&m), [false, true, false, false, false], "marked again, and one cleared");
    }

    /// A local row gone asks the branch again: a commit moved it there. Back as another change, it is not done.
    #[test]
    fn a_row_gone_asks_the_branch_again_and_back_changed_is_not_done() {
        let mut m = opened();
        m.update(Action::ChangesDone { row: 0 });
        let asking = |m: &Model| m.changes.get(ROOT).map(|c| c.asking);
        let before = asking(&m);
        let b = Local {
            path: "src/b.rs".into(),
            area: Area::Unstaged,
            status: Status::Modified,
            from: None,
            conflict: false,
            seen: String::new(),
        };
        m.update(Action::SetChanges { root: ROOT.into(), locals: Some(vec![b]) }.sent_by(Origin::System));
        assert!(m.changes_rows().iter().all(|row| !row.done));
        assert_ne!(asking(&m), before, "the branch's change asked again");
        let a = Local {
            path: "src/a.rs".into(),
            area: Area::Staged,
            status: Status::Added,
            from: None,
            conflict: false,
            seen: "another".into(),
        };
        m.update(Action::SetChanges { root: ROOT.into(), locals: Some(vec![a]) }.sent_by(Origin::System));
        assert!(!m.changes_rows()[0].done, "back, not done");
    }

    /// Another commit checked out than the branch was read at asks it again, its files listed meanwhile.
    #[test]
    fn another_commit_checked_out_asks_the_branch_again() {
        let mut m = opened();
        let asking = |m: &Model| m.changes.get(ROOT).map(|c| c.asking);
        let head = |m: &mut Model, head: &str, listed, origin| {
            let head = (!head.is_empty()).then(|| head.to_string());
            m.update(Action::ReviewHead { root: ROOT.into(), head, listed }.sent_by(origin));
            asking(m)
        };
        let before = asking(&m);
        assert_eq!(head(&mut m, "1", true, Origin::System), before, "read at it");
        assert_eq!(head(&mut m, "1", false, Origin::System), before, "still there");
        assert_eq!(head(&mut m, "2", false, Origin::Socket), before, "a client's is refused");
        let after = head(&mut m, "2", false, Origin::System);
        assert_ne!(after, before, "moved, at the first look since");
        assert_eq!(m.changes_files().len(), 5, "still listed");
        assert_eq!(head(&mut m, "2", true, Origin::System), after, "read at it");
        assert_eq!(head(&mut m, "2", false, Origin::System), after, "once");
        assert_eq!(head(&mut m, "", true, Origin::System), after, "read at one git could not say");
        let again = head(&mut m, "2", false, Origin::System);
        assert_ne!(again, after, "it may be another: read again");
        assert_eq!(head(&mut m, "2", false, Origin::System), again, "once");
    }

    /// A read of another checkout is the section's now: what was done here is again once it is back. A
    /// client says no change, and marks none done.
    #[test]
    fn done_outlives_another_checkouts_read_and_a_client_marks_none() {
        let mut m = opened();
        m.update(Action::ChangesDone { row: 0 }.sent_by(Origin::Socket));
        assert!(m.done.is_empty(), "a client's");
        m.update(Action::ChangesDone { row: 0 });
        let Locals::Read(files) = m.changes_bar.locals.clone() else { panic!("read") };
        let evil = Action::SetChanges { root: ROOT.into(), locals: Some(vec![]) };
        m.update(evil.sent_by(Origin::Socket));
        assert_eq!(m.changes_rows().len(), 5, "a client's read is refused");
        m.update(Action::SetChanges { root: "/code/other".into(), locals: Some(vec![]) }.sent_by(Origin::System));
        let rows = m.changes_rows();
        assert_eq!(rows.len(), 2, "the other checkout is not on show: only the branch's");
        assert!(rows.iter().all(|row| !row.done));
        m.update(Action::SetChanges { root: ROOT.into(), locals: Some(files) }.sent_by(Origin::System));
        assert!(m.changes_rows()[0].done, "back, as it was ticked");
    }

    #[test]
    fn enter_in_list_mode_opens_the_row() {
        let mut m = opened();
        if m.list.is_none() {
            m.update(Action::FocusList);
        }
        // Past the next area's heading.
        m.update(Action::ListMove { delta: 2 });
        assert_eq!((m.sidebar(), m.changes_selected()), (Some(Section::Changes), Some(1)));
        let effects = m.update(Action::ListChoose { axis: Axis::Right });
        assert!(effects.iter().any(|e| matches!(e, Effect::ViewFile { .. })), "{effects:?}");
    }

    /// Each area folds under its heading, by ↵ on it; the branch's is there with no file. A folded area's files
    /// keep their places, so a click on one below still opens it.
    #[test]
    fn enter_on_an_areas_heading_folds_its_files() {
        use crate::list::{ListGroup, ListRow};
        let mut m = opened();
        let heads = |m: &Model| m.list_rows().into_iter().filter(|r| matches!(r, ListRow::Group(_))).count();
        assert_eq!((heads(&m), m.list_rows().len()), (4, 9), "four areas over five files");
        assert_eq!(m.changes_selected(), Some(0), "on the first file, not its heading");
        m.update(Action::ListMove { delta: -1 });
        assert_eq!(m.changes_selected(), None, "on the heading");
        m.update(Action::ListChoose { axis: Axis::Right });
        assert!(m.is_folded(&ListGroup::Changes(Area::Staged)));
        assert_eq!((m.list, m.changes_files().len()), (Some(0), 5));
        m.update(Action::ListMove { delta: 2 });
        assert_eq!(m.changes_selected(), Some(1), "past the next heading, on the second area's file");
        m.update(Action::SetChanges { root: ROOT.into(), locals: Some(vec![]) }.sent_by(Origin::System));
        m.changes.clear();
        assert_eq!(m.list_rows(), [ListRow::Group(ListGroup::Changes(Area::Branch))]);
    }

    /// With Staged folded, its files' read leaves none drawn: the branch's, read after, start list mode on one.
    /// All read, a file that shows up later leaves the user's heading.
    #[test]
    fn the_first_file_drawn_takes_the_selection() {
        use crate::list::ListGroup;
        let mut m = opened();
        m.update(Action::ListMove { delta: -1 });
        m.update(Action::ListChoose { axis: Axis::Right });
        let (Locals::Read(files), branch) = (m.changes_bar.locals.clone(), m.changes[ROOT].clone()) else { panic!() };
        let staged: Vec<_> = files.iter().filter(|f| f.area == Area::Staged).cloned().collect();
        let read = |locals: Vec<Local>| Action::SetChanges { root: ROOT.into(), locals: Some(locals) };
        let listed = Action::ReviewListed {
            root: ROOT.into(),
            asked: branch.asked.clone(),
            base: branch.asked.first().cloned(),
            files: Some(branch.files().to_vec()),
            cut: false,
            head: branch.head.clone(),
        };
        (m.changes_bar.locals, m.list) = (Locals::Reading, Some(0));
        m.changes.clear();
        m.changes.insert(ROOT.into(), crate::review::Change { listing: Listing::Reading, ..(*branch).clone() }.into());
        m.update(read(staged.clone()).sent_by(Origin::System));
        assert_eq!(m.changes_selected(), None, "Staged is folded: no file drawn");
        m.update(listed.sent_by(Origin::System));
        assert_eq!(m.changes_selected(), Some(staged.len()), "the branch's first");
        m.update(Action::GroupFold { group: ListGroup::Changes(Area::Branch) });
        m.list = Some(0);
        m.update(read(files).sent_by(Origin::System));
        assert_eq!((m.list, m.changes_selected()), (Some(0), None), "the user's place stays");
    }

    /// A row the user chose closes the overlay, as any pick does, also into the viewer it reuses.
    #[test]
    fn a_users_pick_closes_the_overlay_each_time() {
        let mut m = opened();
        for row in [0, 3] {
            m.update(Action::ToggleSection { section: Section::Changes }.sent_by(Origin::User));
            if m.sidebar().is_none() {
                m.update(Action::ToggleSection { section: Section::Changes }.sent_by(Origin::User));
            }
            m.update(Action::ChangesOpen { row }.sent_by(Origin::User));
            assert_eq!(m.sidebar(), None, "row {row}");
        }
    }

    /// A conflict's row shows its diff from `HEAD`, markers and all: from the index it has none.
    #[test]
    fn a_conflicts_row_reads_from_head() {
        let mut m = opened();
        let c = Local {
            path: "c.rs".into(),
            area: Area::Unstaged,
            status: Status::Modified,
            from: None,
            conflict: true,
            seen: String::new(),
        };
        m.update(Action::SetChanges { root: ROOT.into(), locals: Some(vec![c]) }.sent_by(Origin::System));
        m.update(Action::ChangesOpen { row: 0 });
        let view = m.viewer(m.focused.unwrap_or_default()).cloned().unwrap_or_default();
        assert_eq!(view.base.map(|b| b.base), Some(crate::review::CONFLICTED.to_string()));
    }

    /// Open pull requests of `o/app`, by number, branch and base.
    fn prs(m: &mut Model, branch: &str, prs: &[(u32, &str, &str)]) {
        prs_at(m, branch, &prs.iter().map(|(n, head, base)| (*n, *head, *base, None)).collect::<Vec<_>>());
    }

    /// `prs` with each one's head commit.
    fn prs_at(m: &mut Model, branch: &str, prs: &[(u32, &str, &str, Option<&str>)]) {
        let branch = crate::prs::Branch {
            path: ROOT.into(),
            name: branch.into(),
            slug: Some("o/app".into()),
            tracked: false,
            upstream: None,
            oid: None,
            prs: None,
        };
        let pr = |(number, head, base, oid): &(u32, &str, &str, Option<&str>)| crate::prs::Pr {
            number: *number,
            head_ref_name: Some(head.to_string()),
            base_ref_name: Some(base.to_string()),
            head_ref_oid: oid.map(String::from),
            head_repository_owner: Some(crate::prs::Login { login: "o".into() }),
            head_repository: Some(crate::prs::Named { name: "app".into() }),
            ..Default::default()
        };
        let set = Action::SetPrs { repo: ROOT.into(), branches: vec![branch], prs: prs.iter().map(pr).collect() };
        m.update(set.sent_by(Origin::System));
    }

    const STACK: [(u32, &str, &str); 4] =
        [(683, "store", "main"), (684, "store-new", "store"), (685, "feature", "store-new"), (686, "docs", "feature")];

    /// `main › #683 › #684 › #685 (this) › #686`: the stack from the open pull requests, and the
    /// bases it offers, this one alone first (vs its parent).
    #[test]
    fn a_stacked_pull_request_offers_each_parent_and_the_whole_stack() {
        let mut m = opened();
        prs(&mut m, "feature", &STACK);
        let chips: Vec<(crate::changes::Place, Option<u32>)> =
            m.stack_at(ROOT).iter().map(|c| (c.place, c.number)).collect();
        use crate::changes::Place::*;
        assert_eq!(
            chips,
            [(Root, None), (Parent, Some(683)), (Parent, Some(684)), (Me, Some(685)), (Child, Some(686))]
        );
        let choices = m.base_choices(ROOT);
        let choices: Vec<(Option<&str>, &str)> =
            choices.iter().map(|c| (c.base.as_deref(), c.label.as_str())).collect();
        assert_eq!(
            choices,
            [
                (None, "This pull request"),
                (Some("store"), "With #684"),
                (Some("main"), "With all under it"),
                (Some(crate::review::LAST_COMMIT), "The last commit"),
            ]
        );
        assert_eq!(m.base_label(ROOT), "vs main", "the rows still read from main");
        let asked = m.changes.get(ROOT).map(|c| c.asked.clone()).unwrap_or_default();
        let read = Action::ReviewListed {
            root: ROOT.into(),
            asked,
            base: Some("store-new".into()),
            files: Some(vec![]),
            cut: false,
            head: None,
        };
        m.update(read.sent_by(Origin::System));
        assert_eq!(m.base_label(ROOT), "vs #684");
        let mut alone = opened();
        assert_eq!(
            alone.base_choices(ROOT).iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
            ["The default branch", "The last commit"]
        );
        prs(&mut alone, "feature", &[(9, "feature", "main"), (9, "feature", "main")]);
        assert!(alone.stack_at(ROOT).is_empty(), "two of one branch: none is surely its");
    }

    /// A loop of bases ends the walk: no hang, the stack's root where it closed.
    #[test]
    fn a_loop_of_bases_ends_the_stack() {
        let mut m = opened();
        prs(&mut m, "feature", &[(1, "a", "feature"), (2, "feature", "a")]);
        let chips: Vec<Option<u32>> = m.stack_at(ROOT).iter().map(|c| c.number).collect();
        assert_eq!(chips, [None, Some(1), Some(2)], "each once, the root its branch");
    }

    fn picked(m: &Model) -> crate::changes::Pick {
        m.change_pick(ROOT).cloned().unwrap_or_default()
    }

    /// A pick reads the checkout's change from its base, for every view of it; the default reads it again.
    #[test]
    fn a_picked_base_is_what_every_view_reads() {
        let mut m = opened();
        prs(&mut m, "feature", &STACK);
        let shared = m.changes.get(ROOT).map(|c| c.asked.clone());
        m.update(Action::ChangesBase { root: ROOT.into(), base: Some("main".into()) });
        let asked = crate::changes::pick_bases("main");
        assert!(m.changes_asked().iter().any(|(root, bases, _)| *root == ROOT && *bases == asked.as_slice()));
        assert_eq!(m.changes_asked().len(), 1, "one read for all");
        assert_eq!(m.changes_rows().iter().filter(|r| r.area == Area::Branch).count(), 0, "reading");
        assert_eq!(m.base_label(ROOT), "vs main");
        let file = |path: &str| File {
            path: path.into(),
            from: None,
            status: Status::Added,
            added: 1,
            removed: 0,
            commits: 0,
            seen: String::new(),
            binary: false,
            kept: false,
        };
        let read = Action::ReviewListed {
            root: ROOT.into(),
            asked,
            base: Some("origin/main".into()),
            files: Some(vec![file("a"), file("b"), file("c")]),
            cut: false,
            head: None,
        };
        m.update(read.sent_by(Origin::System));
        assert_eq!(m.changes_rows().iter().filter(|r| r.area == Area::Branch).count(), 3);
        m.update(Action::ChangesOpen { row: 3 });
        let view = m.viewer(m.focused.unwrap_or_default()).cloned().unwrap_or_default();
        assert_eq!(view.base.map(|b| b.base), Some("origin/main".to_string()), "its diff from the base picked");
        // The pull request's own base, from its strip's chip, is the default: no pick.
        m.update(Action::ChangesBase { root: ROOT.into(), base: Some("store-new".into()) });
        assert_eq!((picked(&m).base, m.changes[ROOT].asked == shared.unwrap_or_default()), (None, true));
        m.update(Action::ChangesBase { root: ROOT.into(), base: Some("elsewhere".into()) });
        assert_eq!(picked(&m).base, None, "no base that is not a choice");
    }

    /// A pick lasts while its branch is checked out; its parent merged (no longer a choice), the
    /// default comes back, and the section says so.
    #[test]
    fn a_pick_goes_with_its_branch_or_its_parent() {
        let mut m = opened();
        prs(&mut m, "feature", &STACK);
        m.update(Action::ChangesBase { root: ROOT.into(), base: Some("store".into()) });
        assert!(picked(&m).base.is_some());
        // gh failed (an empty read): the pick waits for a read.
        let repo = m.prs[0].0.clone();
        m.update(Action::SetPrs { repo, prs: Vec::new(), branches: Vec::new() }.sent_by(Origin::System));
        assert_eq!(picked(&m).base.as_deref(), Some("store"), "a failed read takes none");
        prs(&mut m, "feature", &[(684, "store-new", "main"), (685, "feature", "store-new")]);
        assert_eq!((picked(&m).base.is_none(), picked(&m).gone), (true, true), "#683 merged");
        m.update(Action::ChangesBase { root: ROOT.into(), base: Some(crate::review::LAST_COMMIT.into()) });
        assert!(!picked(&m).gone && picked(&m).base.is_some());
        assert_eq!(m.base_label(ROOT), "vs last commit");
        let repo = Repo { name: "app".into(), path: ROOT.into(), branch: Some("other".into()), worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] });
        assert_eq!((picked(&m).base.is_none(), !picked(&m).gone), (true, true), "another branch: quietly");
    }

    /// The note of a pick gone is its branch's: another checked out in the same place says none.
    #[test]
    fn a_gone_note_stays_with_its_branch() {
        let mut m = opened();
        prs(&mut m, "feature", &STACK);
        m.update(Action::ChangesBase { root: ROOT.into(), base: Some("store".into()) });
        prs(&mut m, "feature", &[(684, "store-new", "main"), (685, "feature", "store-new")]);
        assert!(picked(&m).gone);
        let repo = Repo { name: "app".into(), path: ROOT.into(), branch: Some("other".into()), worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] });
        assert!(!picked(&m).gone);
    }

    /// The pull request's parent's branch not in the checkout: the read fell back to the default
    /// branch, and the button says so, no chip lit as its base.
    #[test]
    fn a_read_past_the_parent_is_said_as_read() {
        let mut m = opened();
        prs(&mut m, "feature", &STACK);
        let asked = m.changes.get(ROOT).map(|c| c.asked.clone()).unwrap_or_default();
        let read = Action::ReviewListed {
            root: ROOT.into(),
            asked,
            base: Some("origin/main".into()),
            files: Some(vec![]),
            cut: false,
            head: None,
        };
        m.update(read.sent_by(Origin::System));
        assert_eq!((m.base_ref(ROOT), m.base_label(ROOT)), (None, "vs origin/main".to_string()));
    }

    /// A fork's pull request: the branch of its name in `origin` is no child of it.
    #[test]
    fn a_forks_pull_request_has_no_children() {
        let me = crate::prs::Pr {
            number: 5,
            head_ref_name: Some("feature".into()),
            base_ref_name: Some("main".into()),
            is_cross_repository: true,
            ..Default::default()
        };
        let other = crate::prs::Pr {
            number: 6,
            head_ref_name: Some("docs".into()),
            base_ref_name: Some("feature".into()),
            ..Default::default()
        };
        let places: Vec<crate::changes::Place> = crate::changes::stack(&[other], &me).iter().map(|c| c.place).collect();
        assert_eq!(places, [crate::changes::Place::Root, crate::changes::Place::Me]);
    }

    /// `b`'s menu: the choices, the one read checked; taking one picks it.
    #[test]
    fn the_base_menu_lists_the_choices_and_picks_one() {
        use crate::row_menu::{Item, MenuOf};
        let mut m = opened();
        prs(&mut m, "feature", &STACK);
        m.update(Action::RowMenu { row: MenuOf::ChangesBase, dots: None, keys: true });
        let items = m.row_menu().map(|(_, items)| items).unwrap_or_default();
        assert_eq!(items, (0..4).map(Item::Base).collect::<Vec<_>>());
        assert_eq!(m.menu_label(Item::Base(0)), "✓ This pull request · vs #684 · default");
        m.update(Action::RowMenuMove { delta: 1 });
        m.update(Action::RowMenuMove { delta: 1 });
        m.update(Action::RowMenuChoose { index: None });
        assert_eq!(picked(&m).base, Some("main".to_string()));
    }

    const OID: &str = "0123456789abcdef0123456789abcdef01234567";

    /// A task in the checkout whose brief names two more of the repository's pull requests: the
    /// section offers the checkout's own and those, and a pick reads the other's change to its
    /// commit, from its base, its rows' diffs too; one off the open list, or none at all, goes back.
    #[test]
    fn the_tasks_other_pull_request_is_read_from_its_commit() {
        let mut m = open_on(crate::model::chat::tests::two_live());
        let id = m.tasks.list[0].id;
        m.tasks.list[0].worktree = Some(ROOT.into());
        assert!(m.stack_prs(ROOT).is_empty(), "none without a brief");
        let listed = [(685, "feature", "main", None), (686, "docs", "store", Some(OID)), (9, "x", "main", Some(OID))];
        prs_at(&mut m, "feature", &listed);
        crate::model::names::tests::briefed(
            &mut m,
            id,
            r##"{"status":"Two fixes","next":"Merge","artifacts":[{"kind":"pr","ref":"#686"},{"kind":"pr","ref":"#7"},{"kind":"issue","ref":"#9"}]}"##,
        );
        let numbers = |m: &Model| m.stack_prs(ROOT).iter().map(|pr| pr.number).collect::<Vec<_>>();
        assert_eq!(numbers(&m), [685, 686], "its own first; #7 is not open here, #9 is an issue");
        assert!(m.strip_others(ROOT).is_empty(), "without the code view, the section's menu has them");
        m.features = m.features.with(Feature::SideRail, true);
        assert_eq!(m.strip_others(ROOT).len(), 2, "no stack: all of them in its menu");
        m.update(Action::ChangesPr { root: ROOT.into(), number: Some(9) });
        assert_eq!(picked(&m).pr, None, "not the task's");
        m.update(Action::ChangesPr { root: ROOT.into(), number: Some(686) });
        assert_eq!(m.shown_pr(ROOT).map(|pr| pr.number), Some(686));
        let own = m.changes[ROOT].clone();
        assert_eq!((own.head.as_deref(), own.asked.first().map(String::as_str)), (Some(OID), Some("origin/store")));
        assert_eq!(m.base_label(ROOT), "vs store");
        let file = File {
            path: "d.md".into(),
            from: None,
            status: Status::Added,
            added: 1,
            removed: 0,
            commits: 0,
            seen: String::new(),
            binary: false,
            kept: false,
        };
        let read = |head: Option<&str>| Action::ReviewListed {
            root: ROOT.into(),
            asked: own.asked.clone(),
            base: Some("store".into()),
            files: Some(vec![file.clone()]),
            cut: false,
            head: head.map(String::from),
        };
        m.update(read(None).sent_by(Origin::System));
        assert_eq!(m.changes_branch().map(|c| c.files().len()), Some(0), "an answer to HEAD is not its");
        m.update(read(Some(OID)).sent_by(Origin::System));
        let rows = m.changes_rows();
        let at = rows.iter().position(|r| r.area == Area::Branch).unwrap_or_default();
        m.update(Action::ChangesOpen { row: at });
        let view = m.viewer(m.focused.unwrap_or_default()).cloned().unwrap_or_default();
        assert_eq!(view.base.and_then(|b| b.head), Some(OID.to_string()), "its diff to the commit");
        m.update(Action::ChangesDone { row: at });
        assert!(m.changes_rows()[at].done);
        // Its own goes back, none of the other's done; so does #686 leaving the open list.
        m.update(Action::ChangesPr { root: ROOT.into(), number: Some(685) });
        assert_eq!((picked(&m).pr, m.changes[ROOT].head.is_none()), (None, true));
        assert!(m.changes_rows().iter().all(|row| !row.done), "another change: not done");
        m.update(Action::ChangesPr { root: ROOT.into(), number: Some(686) });
        prs_at(&mut m, "feature", &listed[..1]);
        assert_eq!((picked(&m).pr, m.shown_pr(ROOT).map(|pr| pr.number)), (None, Some(685)));
    }

    /// A stacked pull request's menu: the stack in order, the task's own lit, others faded; the
    /// button's place `3/4`; another of it read from its commit.
    #[test]
    fn a_stacks_pull_requests_are_the_menus_in_order() {
        use crate::row_menu::{Item, MenuOf};
        let mut m = open_on(crate::model::chat::tests::two_live());
        m.tasks.list[0].worktree = Some(ROOT.into());
        let stack: Vec<(u32, &str, &str, Option<&str>)> =
            STACK.iter().map(|(n, h, b)| (*n, *h, *b, Some(OID))).collect();
        prs_at(&mut m, "feature", &stack);
        let numbers: Vec<u32> = m.stack_prs(ROOT).iter().map(|pr| pr.number).collect();
        assert_eq!(numbers, [683, 684, 685, 686]);
        m.features = m.features.with(Feature::SideRail, true);
        assert!(m.strip_others(ROOT).is_empty(), "the strip shows each");
        let task: Vec<bool> = numbers.iter().map(|n| m.pr_task(ROOT, *n)).collect();
        assert_eq!(task, [false, false, true, false], "only the checkout's is the task's");
        assert_eq!(m.stack_place(ROOT), Some((3, 4)));
        m.update(Action::RowMenu { row: MenuOf::ChangesPr, dots: None, keys: true });
        assert_eq!(m.menu_label(Item::Pr(685)), "✓ #685");
        assert!(m.menu_faded(Item::Pr(683)) && !m.menu_faded(Item::Pr(685)));
        m.update(Action::RowMenuChoose { index: Some(3) });
        assert_eq!((m.shown_pr(ROOT).map(|pr| pr.number), m.stack_place(ROOT)), (Some(686), Some((4, 4))));
        assert_eq!(m.changes[ROOT].head.as_deref(), Some(OID));
    }

    pub(in crate::model) const HEADS: [&str; 4] = [
        "1111111111111111111111111111111111111111",
        "2222222222222222222222222222222222222222",
        "3333333333333333333333333333333333333333",
        "4444444444444444444444444444444444444444",
    ];

    /// The checkout on #685 of `STACK`, each with its commit.
    pub(in crate::model) fn stacked() -> Model {
        let mut m = opened();
        let stack: Vec<_> = STACK.iter().zip(HEADS).map(|((n, h, b), oid)| (*n, *h, *b, Some(oid))).collect();
        prs_at(&mut m, "feature", &stack);
        m
    }

    /// git's answer to what is asked of the checkout now: `paths`, each added.
    fn answer(m: &mut Model, base: &str, paths: &[&str]) {
        let file = |path: &&str| File {
            path: path.to_string(),
            from: None,
            status: Status::Added,
            added: 1,
            removed: 0,
            commits: 0,
            seen: format!("{base}:{path}"),
            binary: false,
            kept: false,
        };
        let change = m.changes[ROOT].clone();
        let read = Action::ReviewListed {
            root: ROOT.into(),
            asked: change.asked.clone(),
            base: Some(base.into()),
            files: Some(paths.iter().map(file).collect()),
            cut: false,
            head: change.head.clone(),
        };
        m.update(read.sent_by(Origin::System));
    }

    fn keys(m: &mut Model, keys: &[&str]) -> Vec<Effect> {
        keys.iter().flat_map(|key| m.update(Action::ViewerKey { key: key.to_string() })).collect()
    }

    fn path(m: &Model, id: PaneId) -> String {
        match &m.pane(id).unwrap().kind {
            Kind::File { path } => path.clone(),
            kind => panic!("{kind:?}"),
        }
    }

    /// The stack goes all the way up from the one checked out, each fork's branch whole.
    #[test]
    fn a_stack_is_found_to_its_top() {
        let mut m = opened();
        let repo = Repo { name: "app".into(), path: ROOT.into(), branch: Some("store".into()), worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] });
        prs(
            &mut m,
            "store",
            &[STACK[0], STACK[1], STACK[2], STACK[3], (687, "docs-b", "feature"), (688, "last", "docs")],
        );
        let numbers: Vec<_> = m.stack_at(ROOT).iter().map(|chip| chip.number).collect();
        assert_eq!(numbers, [None, Some(683), Some(684), Some(685), Some(686), Some(688), Some(687)]);
        assert_eq!(m.stack_place(ROOT), Some((1, 6)));
    }

    /// `]s` and `[s` in a diff a review list opened: the pull request over or under it, everywhere; the
    /// same file stays while that one changes it, else its first file not done.
    #[test]
    fn a_step_of_the_stack_keeps_the_file_on_show() {
        let mut m = stacked();
        m.open_review_list(ROOT);
        let list = m.focused.unwrap();
        answer(&mut m, "origin/store-new", &["a.rs", "both.rs"]);
        m.update(Action::ReviewClick { pane: list, row: 1 });
        let id = m.focused.unwrap();
        assert!(path(&m, id).ends_with("/both.rs"), "{}", path(&m, id));

        keys(&mut m, &["]", "s"]);
        assert_eq!((picked(&m).pr, m.shown_pr(ROOT).map(|pr| pr.number)), (Some(686), Some(686)));
        assert_eq!(m.changes[ROOT].head.as_deref(), Some(HEADS[3]));
        assert_eq!(m.changes_branch().map(|c| c.files().len()), Some(0), "Changes reads it too");
        assert_eq!(m.viewer(id).unwrap().base.as_ref().unwrap().base, "origin/store-new", "the diff waits");
        answer(&mut m, "origin/feature", &["both.rs", "z.rs"]);
        let view = m.viewer(id).unwrap();
        let base = view.base.clone().unwrap();
        assert_eq!((base.base.as_str(), base.head.as_deref()), ("origin/feature", Some(HEADS[3])));
        assert!(view.again && path(&m, id).ends_with("/both.rs"));
        assert_eq!((m.focused, m.panes.iter().filter(|p| matches!(p.kind, Kind::File { .. })).count()), (Some(id), 1));

        // The top: said, nothing moves.
        let said = keys(&mut m, &["]", "s"]);
        assert!(said.contains(&Effect::Notice { text: "#686 is the top of its stack".into() }), "{said:?}");

        // Two down before a read: the diff follows from the one it is still of. Its file is not there.
        keys(&mut m, &["[", "s", "[", "s"]);
        assert_eq!(m.shown_pr(ROOT).map(|pr| pr.number), Some(684));
        answer(&mut m, "origin/store", &["q.rs"]);
        assert!(path(&m, id).ends_with("/q.rs"));
        assert_eq!(m.viewer(id).unwrap().base.as_ref().unwrap().head.as_deref(), Some(HEADS[1]));
        assert_eq!(m.review(list).unwrap().selected, Some(crate::review::Pick::File("q.rs".into())));

        // Back on the one checked out: read to HEAD.
        keys(&mut m, &["]", "s"]);
        assert_eq!((picked(&m).pr, m.changes[ROOT].head.clone()), (None, None));
    }

    /// Two on one: `]s` picks neither. One with no commit known is not shown.
    #[test]
    fn a_step_says_why_it_goes_nowhere() {
        let mut m = opened();
        let two = [(685, "feature", "main", Some(OID)), (686, "a", "feature", Some(OID)), (687, "b", "feature", None)];
        prs_at(&mut m, "feature", &two);
        let mut effects = Vec::new();
        m.stack_step(ROOT, true, &mut effects);
        prs_at(&mut m, "feature", &[two[0], two[2]]);
        m.stack_step(ROOT, true, &mut effects);
        m.stack_step(ROOT, false, &mut effects);
        let said = |text: &str| Effect::Notice { text: text.into() };
        assert_eq!(
            effects,
            [
                said("2 pull requests are on #685: pick one"),
                said("#687 cannot be shown: its commit is not known yet"),
                said("#685 is the bottom of its stack"),
            ]
        );
        assert_eq!(m.change_pick(ROOT), None);
    }

    /// A diff of something else (a staged file's) is no diff of the branch's change: it stays.
    #[test]
    fn a_pick_leaves_other_diffs_alone() {
        let mut m = stacked();
        answer(&mut m, "origin/store-new", &["a.rs"]);
        m.update(Action::ChangesOpen { row: 0 });
        let id = m.focused.unwrap();
        let (was, shown) = (m.viewer(id).unwrap().base.clone(), path(&m, id));
        m.update(Action::ChangesPr { root: ROOT.into(), number: Some(684) });
        answer(&mut m, "origin/store", &["q.rs"]);
        assert_eq!((m.viewer(id).unwrap().base.clone(), path(&m, id)), (was, shown));
    }

    /// A pull request whose commit git does not have says so, and is read again when picked again.
    #[test]
    fn a_pull_request_not_on_this_mac_says_so() {
        let mut m = stacked();
        let pick = Action::ChangesPr { root: ROOT.into(), number: Some(684) };
        m.update(pick.clone());
        let change = m.changes[ROOT].clone();
        let none = Action::ReviewListed {
            root: ROOT.into(),
            asked: change.asked.clone(),
            base: change.asked.first().cloned(),
            files: None,
            cut: false,
            head: change.head.clone(),
        };
        m.update(none.sent_by(Origin::System));
        assert!(m.unread_why(ROOT).starts_with("#684 "), "{}", m.unread_why(ROOT));
        m.update(pick);
        assert!(m.changes[ROOT].asking > change.asking, "asked again");
    }

    /// git could not read what is asked of the checkout now.
    fn unread(m: &mut Model) {
        let change = m.changes[ROOT].clone();
        let (asked, head) = (change.asked.clone(), change.head.clone());
        let base = asked.first().cloned();
        let read = Action::ReviewListed { root: ROOT.into(), asked, base, files: None, cut: false, head };
        m.update(read.sent_by(Origin::System));
    }

    fn pick_of(number: u32) -> Action {
        Action::ChangesPr { root: ROOT.into(), number: Some(number) }
    }

    /// The list and a diff of its first file.
    fn diffed() -> (Model, PaneId) {
        let mut m = stacked();
        m.open_review_list(ROOT);
        answer(&mut m, "origin/store-new", &["a.rs"]);
        let list = m.focused.unwrap();
        m.update(Action::ReviewClick { pane: list, row: 0 });
        let id = m.focused.unwrap();
        assert_eq!(path(&m, id), "/code/app/a.rs");
        (m, id)
    }

    /// A read that failed, or one with no files, leaves the diff: the next that has some turns it.
    #[test]
    fn a_diff_follows_past_a_failed_and_an_empty_read() {
        for empty in [false, true] {
            let (mut m, id) = diffed();
            m.update(pick_of(684));
            if empty {
                answer(&mut m, "origin/store", &[])
            } else {
                unread(&mut m)
            }
            assert_eq!(path(&m, id), "/code/app/a.rs");
            m.update(pick_of(if empty { 686 } else { 684 }));
            answer(&mut m, if empty { "origin/feature" } else { "origin/store" }, &["b.rs"]);
            assert_eq!(path(&m, id), "/code/app/b.rs", "empty: {empty}");
        }
    }

    /// A comment being typed holds the diff; left, the diff follows.
    #[test]
    fn a_comment_being_typed_holds_its_diff() {
        let (mut m, id) = diffed();
        let read = crate::viewer::Read::Diff {
            rows: 3,
            hunks: vec![0],
            ends: vec![0],
            added: 1,
            removed: 0,
            cut: false,
            gone: false,
            folds: Vec::new(),
            moved: Vec::new(),
        };
        m.update(Action::ViewerRead { pane: id, path: path(&m, id), read });
        m.update(Action::ViewerKey { key: "c".into() });
        assert!(m.typed_comment(id).is_some());
        m.update(pick_of(684).sent_by(Origin::System));
        answer(&mut m, "origin/store", &["b.rs"]);
        assert!(m.typed_comment(id).is_some() && path(&m, id) == "/code/app/a.rs");
        m.update(Action::InlineCancel);
        assert_eq!(path(&m, id), "/code/app/b.rs");
    }

    /// Pull requests not read (gh failed) keep what shows; read with none open, the pick is gone and said.
    #[test]
    fn a_failed_read_of_pull_requests_keeps_the_change() {
        let (mut m, _) = diffed();
        m.update(pick_of(684));
        answer(&mut m, "origin/store", &["b.rs"]);
        let was = m.changes[ROOT].clone();
        let repo = m.prs[0].0.clone();
        let branches = m.prs[0].2.clone();
        let said = |branches| Action::SetPrs { repo: repo.clone(), prs: Vec::new(), branches };
        m.update(said(Vec::new()).sent_by(Origin::System));
        assert_eq!(*m.changes[ROOT], *was);
        assert_eq!(m.picked_roots(), [ROOT]);
        m.update(said(branches).sent_by(Origin::System));
        assert!(m.picked_roots().is_empty() && picked(&m).gone);
    }

    fn whole(whole: bool) -> Action {
        Action::ChangesWhole { root: ROOT.into(), whole }
    }

    /// `ga` in a diff: the whole stack from under it to its top, each pull request with its commit, the file kept;
    /// again, the one it came from.
    #[test]
    fn the_whole_stack_is_one_change_and_ga_goes_back() {
        let (mut m, id) = diffed();
        m.update(pick_of(684));
        answer(&mut m, "origin/store", &["a.rs"]);
        keys(&mut m, &["g", "a"]);
        let change = m.changes[ROOT].clone();
        let line: Vec<_> = STACK.iter().zip(HEADS).map(|((n, ..), oid)| (*n, oid.to_string())).collect();
        assert_eq!((change.asked[0].as_str(), change.head.as_deref()), ("origin/main", Some(HEADS[3])));
        assert_eq!((&change.layers, change.pr, m.base_label(ROOT)), (&line, false, "vs main".into()));
        answer(&mut m, "origin/main", &["0.rs", "a.rs"]);
        let base = m.viewer(id).unwrap().base.clone().unwrap();
        let base_was = base.clone();
        assert_eq!((base.layers, path(&m, id)), (line, "/code/app/a.rs".into()));
        assert!(m.stack_strip(ROOT).iter().all(|chip| chip.number.is_none() || chip.place == Place::Me));
        // Nor of one of the same commit, from the same base: nothing is posted from the whole.
        let mut all: Vec<_> = STACK.iter().zip(HEADS).map(|((n, h, b), oid)| (*n, *h, *b, Some(oid))).collect();
        all.push((700, "all", "main", Some(HEADS[3])));
        prs_at(&mut m, "feature", &all);
        for pr in m.prs.iter_mut().flat_map(|(_, open, _)| open) {
            pr.url = Some(format!("https://github.com/o/app/pull/{}", pr.number));
        }
        assert_eq!((m.viewer_pr(id), m.comment_spots(id, None)), (None, Vec::new()));
        m.viewers.get_mut(&id).unwrap().base.as_mut().unwrap().layers.clear();
        assert_eq!(m.viewer_pr(id).map(|of| of.number), Some(700), "alone, it is that one's");
        m.viewers.get_mut(&id).unwrap().base = Some(base_was);
        let said = keys(&mut m, &["]", "s"]);
        let back = "The whole stack shows: ga goes back to one";
        assert!(said.contains(&Effect::Notice { text: back.into() }), "{said:?}");
        // One pushed to: read again, with its commit.
        let mut heads = HEADS;
        heads[0] = OID;
        let stack: Vec<_> = STACK.iter().zip(heads).map(|((n, h, b), oid)| (*n, *h, *b, Some(oid))).collect();
        prs_at(&mut m, "feature", &stack);
        assert!(m.changes[ROOT].layers[0].1 == OID && m.changes[ROOT].asking > change.asking);
        answer(&mut m, "origin/main", &["a.rs"]);
        assert_eq!(m.viewer(id).unwrap().base.as_ref().unwrap().layers[0].1, OID);

        keys(&mut m, &["g", "a"]);
        assert_eq!((m.shown_pr(ROOT).map(|pr| pr.number), m.whole_at(ROOT)), (Some(684), None));
        assert!(m.changes[ROOT].layers.is_empty() && m.changes[ROOT].head.as_deref() == Some(HEADS[1]));
        // A click on one: that one alone.
        m.update(whole(true));
        m.update(pick_of(686));
        assert_eq!((picked(&m).whole, picked(&m).pr), (false, Some(686)));
    }

    /// The whole stack shows each pull request's threads, one of a file since renamed too; an answer is its own's.
    #[test]
    fn the_whole_stack_has_every_pull_requests_threads() {
        use crate::layers::Off;
        use crate::model::pr_comments::{Placed, tests::thread};
        use crate::pr_threads::Thread;
        let (mut m, id) = diffed();
        for pr in m.prs.iter_mut().flat_map(|(_, open, _)| open) {
            pr.url = Some(format!("https://github.com/o/app/pull/{}", pr.number));
        }
        keys(&mut m, &["g", "a"]);
        answer(&mut m, "origin/main", &["a.rs"]);
        let (root, stack) = m.stack_asks(false).pop().unwrap();
        let seen = Action::StackSeen { root, stack, missing: Vec::new(), refs: Vec::new(), behind: vec![1] };
        m.update(seen.sent_by(Origin::System));
        let read = crate::viewer::Read::Diff {
            rows: 40,
            hunks: vec![0],
            ends: vec![],
            added: 3,
            removed: 1,
            cut: false,
            gone: false,
            folds: vec![],
            moved: vec![],
        };
        m.update(Action::ViewerRead { pane: id, path: "/code/app/a.rs".into(), read }.sent_by(Origin::System));
        // Out of step: nothing is posted from here, its threads show.
        assert_eq!(m.viewer_prs(id), []);
        for of in m.prs_viewed() {
            let named = of.number.to_string();
            let of_it = Thread { path: "old.rs".into(), ..thread(&named, false, &["why?"]) };
            let threads = if of.number < 685 { vec![of_it] } else { Vec::new() };
            let read = Action::SetPrThreads { of, threads, mine: false, brief: String::new() };
            let said = m.update(read.sent_by(Origin::System));
            assert!(said.contains(&Effect::CommentsAnchor { pane: id }), "{said:?}");
        }
        let off = Some(Off::Changed(Some(684)));
        let place = |n: &str, row, off| Placed { thread: n.into(), rows: [row; 2], lines: None, off };
        let placed = vec![place("683", 4, off), place("684", 4, None), place("gone", 5, None)];
        m.update(Action::PrThreadsPlaced { pane: id, placed }.sent_by(Origin::System));
        let on = |m: &Model| -> Vec<_> {
            let all = m.viewer_comments(id).into_iter().filter_map(|c| c.github.as_ref());
            all.map(|on| (on.of.number, on.off)).collect()
        };
        assert_eq!(on(&m), [(683, off), (684, None)]);
        let first = m.viewer_comments(id)[0].id;
        m.reply_keep(first, "so");
        let reply = &m.pr_replies[0];
        assert_eq!((reply.of.number, reply.path.as_str()), (683, "old.rs"), "as GitHub has it");
        // From another diff of it, as `ga` leaves them: the same threads, once each, folded as they were.
        let ids = |m: &Model| m.diff_comments.iter().map(|c| (c.id, c.folded)).collect::<Vec<_>>();
        for c in &mut m.diff_comments {
            (c.base, c.folded) = (Some("origin/store".into()), true);
        }
        let had = ids(&m);
        assert_eq!(on(&m), []);
        let placed = vec![place("683", 4, off), place("684", 4, None)];
        m.update(Action::PrThreadsPlaced { pane: id, placed }.sent_by(Origin::System));
        assert_eq!((on(&m), ids(&m)), (vec![(683, off), (684, None)], had));
    }

    /// On the whole stack a comment is for the last pull request that changed its line, another by ⇥, kept or not;
    /// each goes with its own review.
    #[test]
    fn a_comment_on_the_whole_stack_is_for_the_pull_request_of_its_line() {
        use crate::layers::Place as At;
        use crate::model::diff_comments::{Anchored, DiffComment};
        use crate::model::pr_post::On;
        use crate::model::threads::{Audience, ThreadAct};
        use crate::pr_threads::Side;
        let (mut m, id) = diffed();
        for pr in m.prs.iter_mut().flat_map(|(_, open, _)| open) {
            pr.url = Some(format!("https://github.com/o/app/pull/{}", pr.number));
        }
        keys(&mut m, &["g", "a"]);
        answer(&mut m, "origin/main", &["a.rs"]);
        assert_eq!(m.viewer_prs(id), [], "not before git says each has the one it is on");
        let (root, stack) = m.stack_asks(false).pop().unwrap();
        let seen = Action::StackSeen { root, stack, missing: Vec::new(), refs: Vec::new(), behind: Vec::new() };
        let said = m.update(seen.sent_by(Origin::System));
        assert!(said.contains(&Effect::CommentsAnchor { pane: id }), "{said:?}");
        let of = m.viewer_prs(id);
        assert_eq!(of.iter().map(|of| of.number).collect::<Vec<_>>(), [683, 684, 685, 686]);
        assert!(of.iter().all(|of| m.prs_viewed().contains(of)), "each one's threads are read");
        for of in of {
            let mine = of.number == 685;
            let read = Action::SetPrThreads { of, threads: Vec::new(), mine, brief: String::new() };
            m.update(read.sent_by(Origin::System));
        }
        let read = crate::viewer::Read::Diff {
            rows: 40,
            hunks: vec![0],
            ends: vec![],
            added: 3,
            removed: 1,
            cut: false,
            gone: false,
            folds: vec![],
            moved: vec![],
        };
        m.update(Action::ViewerRead { pane: id, path: "/code/app/a.rs".into(), read }.sent_by(Origin::System));
        let write = |m: &mut Model, row: u32, prs: &[u32]| {
            m.viewers.get_mut(&id).unwrap().select = Some([row; 2]);
            keys(m, &["c"]);
            let lines = [(Side::Right, row + 100); 2];
            // Renamed after #683.
            let path = |number: u32| if number == 683 { "old.rs" } else { "a.rs" }.to_string();
            let place = |number: &u32| At { number: *number, path: path(*number), lines, text: "line".into() };
            let on = Some(On::Stack(prs.iter().map(place).collect()));
            let quote = vec!["+row".to_string()];
            let quote = Action::DiffCommentQuote { pane: id, rows: [row; 2], quote, lines: None, on };
            m.update(quote.sent_by(Origin::System));
            m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("hm".into()) });
            m.typed_comment(id).unwrap()
        };
        // Another's: its pull request first. ⇥ goes on to the other that shows the line, then round.
        let typed = write(&mut m, 3, &[684, 683]);
        assert_eq!((typed.to, typed.pr), (Audience::Pr, Some(684)));
        let all = [ThreadAct::To(Audience::Agent), ThreadAct::To(Audience::Me), ThreadAct::Pr(684), ThreadAct::Pr(683)];
        assert_eq!(m.seen_by(id, typed.id), all);
        let next = m.seen_next(id, typed.id, typed.to, typed.pr);
        m.update(Action::Thread { pane: id, thread: typed.id, act: next });
        assert_eq!(m.typed_comment(id).unwrap().pr, Some(683));
        assert_eq!(m.seen_next(id, typed.id, Audience::Pr, Some(683)), all[0]);
        // One it is not in: refused.
        m.update(Action::Thread { pane: id, thread: typed.id, act: ThreadAct::Pr(686) });
        assert_eq!(m.typed_comment(id).unwrap().pr, Some(683));
        m.update(Action::InlineSubmit);
        let going = m.submissions().unwrap().remove(0);
        let fresh = &going.fresh[0];
        assert_eq!((going.of.number, going.of.head.as_str(), fresh.path.as_str()), (683, HEADS[0], "old.rs"));
        assert_eq!((fresh.lines[0].1, fresh.text.as_str()), (103, "line"));
        // Kept, it may still be changed; written again, it stays the one's it was.
        m.update(Action::Thread { pane: id, thread: typed.id, act: ThreadAct::Pr(684) });
        assert_eq!(m.submissions().unwrap().remove(0).of.number, 684);
        m.update(Action::Thread { pane: id, thread: typed.id, act: ThreadAct::Reply });
        assert_eq!(m.typed_comment(id).unwrap().pr, Some(684));
        m.update(Action::InlineSubmit);
        assert_eq!(m.submissions().unwrap().remove(0).of.number, 684);
        // Written again on other lines, not that one's: the one it would be shows before it is kept.
        let typed = write(&mut m, 3, &[683]);
        assert_eq!((typed.to, typed.pr), (Audience::Pr, Some(684)), "the same lines: it stays");
        m.update(Action::InlineCancel);
        let ours = m.diff_comments[0].clone();
        m.diff_comments[0].rows = [2, 3];
        let typed = write(&mut m, 2, &[683]);
        assert_eq!((typed.to, typed.pr), (Audience::Pr, Some(683)));
        assert_eq!(m.seen_by(id, typed.id), [all[0], all[1], ThreadAct::Pr(683)]);
        m.update(Action::InlineCancel);
        m.diff_comments[0].rows = [2, 3];
        assert_eq!(write(&mut m, 2, &[]).to, Audience::Me, "on no pull request's lines");
        m.update(Action::InlineSubmit);
        assert_eq!((m.diff_comments[0].to, m.submissions()), (Audience::Me, Ok(vec![])));
        m.diff_comments[0] = ours;
        // Found again at the same commit: its lines stay as they were, whatever this view makes of them. At
        // another: there. Gone from the whole: still on its own.
        let found = |m: &mut Model, line: u32, prs: &[u32]| {
            let place = |number: &u32| At {
                number: *number,
                path: "a.rs".into(),
                lines: [(Side::Right, line); 2],
                text: "other".into(),
            };
            let on = Some(On::Stack(prs.iter().map(place).collect()));
            let rows = (!prs.is_empty()).then_some([3, 3]);
            let id_ = m.diff_comments[0].id;
            let to = Anchored { id: id_, rows, lines: None, on, quote: Vec::new() };
            m.update(Action::DiffCommentsAnchored { pane: id, moved: vec![to] }.sent_by(Origin::System));
            let fresh = &m.submissions().unwrap().remove(0).fresh[0];
            (fresh.lines[0].1, fresh.text.clone())
        };
        assert_eq!(found(&mut m, 7, &[684, 683]), (103, "line".into()));
        assert_eq!(found(&mut m, 7, &[]), (103, "line".into()));
        assert_eq!(found(&mut m, 7, &[683]), (103, "line".into()));
        // A review of #683 that had gone through after all has it no more: it is #684's now.
        let of = m.viewer_prs(id);
        let mut posted = m.submissions().unwrap().remove(0);
        posted.of = of[0].clone();
        m.posting = vec![posted.clone()];
        m.update(
            Action::ReviewPosted { outcome: crate::model::pr_post::Outcome::Posted(posted) }.sent_by(Origin::System),
        );
        assert_eq!(m.diff_comments.len(), 1);
        // Its own pull request's threads not read yet: none is offered in its place; asked again once they are.
        let read = m.pr_threads.iter().position(|read| read.of.number == 684).unwrap();
        let read = m.pr_threads.remove(read);
        assert_eq!(write(&mut m, 20, &[684, 683]).to, Audience::Agent);
        assert_eq!(m.seen_by(id, m.typed_comment(id).unwrap().id).len(), 2);
        let (of, mine) = (read.of, read.mine);
        let read = Action::SetPrThreads { of, threads: Vec::new(), mine, brief: String::new() };
        let said = m.update(read.sent_by(Origin::System));
        assert!(said.contains(&Effect::CommentQuote { pane: id, rows: [20, 20] }), "{said:?}");
        m.update(Action::InlineCancel);
        let kept_one = m.diff_comments[0].clone();
        // The user's own: the agent's first. In none: no pull request's.
        assert_eq!(write(&mut m, 9, &[685, 684]).to, Audience::Agent);
        m.update(Action::InlineCancel);
        let typed = write(&mut m, 12, &[]);
        assert_eq!((typed.to, m.seen_by(id, typed.id).len()), (Audience::Agent, 2));
        m.update(Action::InlineCancel);
        // Submitted together: one question, one review each, the bottom one first, the next once one ends.
        write(&mut m, 25, &[683]);
        m.update(Action::InlineSubmit);
        write(&mut m, 30, &[683]);
        m.update(Action::InlineSubmit);
        let prs = |all: &[crate::model::pr_post::Submission]| -> Vec<_> {
            all.iter().map(|one| (one.of.number, one.count())).collect()
        };
        m.update(Action::ReviewSubmit);
        let asked = m.confirm.clone().unwrap();
        assert_eq!(
            (prs(&asked.review), asked.title()),
            (vec![(683, 2), (684, 1)], "Submit 3 comments to 2 pull requests?".into())
        );
        // It asks the same wherever the keyboard is by then: Code's diff loses it to the question.
        let on = m.focused.take();
        m.update(Action::ViewerKey { key: "j".into() }.sent_by(Origin::System));
        assert_eq!(m.confirm.as_ref(), Some(&asked));
        m.focused = on;
        let going = |said: &[Effect]| match said {
            [.., Effect::ReviewPost { submission, .. }] => Some(submission.of.number),
            _ => None,
        };
        let all = m.diff_comments.clone();
        assert_eq!(going(&m.update(Action::QuitConfirm)), Some(683));
        assert_eq!(prs(&m.posting), [(683, 2), (684, 1)]);
        // What waits is not the user's to change, but is still kept should ottospace end.
        assert!(m.diff_comments.iter().filter(|c| c.for_pr()).all(|c| m.being_posted(c)));
        let kept: Vec<_> =
            m.comments_that_fit()[0].iter().map(|at| m.diff_comments[*at].spot.clone().unwrap().of.number).collect();
        assert!(!kept.contains(&683) && kept.contains(&684), "{kept:?}");
        let done = |m: &mut Model, went: bool| {
            use crate::model::pr_post::Outcome;
            let now = m.posting[0].clone();
            let outcome = if went { Outcome::Posted(now) } else { Outcome::Failed { why: "no".into(), left: None } };
            m.update(Action::ReviewPosted { outcome }.sent_by(Origin::System))
        };
        // One that fails keeps its comments, says so, and the rest still go.
        let said = done(&mut m, false);
        assert_eq!((said.len(), going(&said)), (1, Some(684)));
        let failed = |text: &str| Effect::Failed { text: format!("{text}. Your comments are kept") };
        let told = Effect::Told { text: "1 comment posted to PR #684".into() };
        assert_eq!(done(&mut m, true), [told, failed("PR #683: no")]);
        assert_eq!((prs(&m.posting), m.diff_comments.len()), (vec![], all.len() - 1));
        // Both refused: each said.
        m.diff_comments = all.clone();
        m.update(Action::ReviewSubmit);
        m.update(Action::QuitConfirm);
        done(&mut m, false);
        assert_eq!(done(&mut m, false), [failed("PR #683: no · PR #684: no")]);
        // One written in another worktree of the repository is of the stack; one of another repository is not.
        let other = |m: &mut Model, root: &str, slug: &str| {
            let of = &mut m
                .diff_comments
                .iter_mut()
                .find_map(|c| c.spot.as_mut().filter(|s| s.of.number == 684))
                .unwrap()
                .of;
            (of.root, of.slug) = (root.into(), slug.into());
        };
        let (root, slug) = all
            .iter()
            .find_map(|c| Some((c.spot.as_ref()?.of.root.clone(), c.spot.as_ref()?.of.slug.clone())))
            .unwrap();
        for (at, repo, n) in [("/code/app-2", slug.as_str(), 2), (root.as_str(), "old/app", 1)] {
            other(&mut m, at, repo);
            assert_eq!(m.review_drafts().len(), n, "{at} {repo}");
        }
        // All of it gone: told once.
        m.diff_comments = all;
        m.update(Action::ReviewSubmit);
        m.update(Action::QuitConfirm);
        assert_eq!(going(&done(&mut m, true)), Some(684));
        assert_eq!(done(&mut m, true), [Effect::Told { text: "3 comments posted to PR #683, #684".into() }]);
        assert!(m.review_drafts().is_empty());
        m.diff_comments = vec![kept_one];
        // By another name before or after a rename: by its name there.
        let kept = m.diff_comments[0].clone();
        (m.diff_comments[0].path, m.diff_comments[0].spot.as_mut().unwrap().path) =
            ("/code/app/old.rs".into(), "old.rs".into());
        assert_eq!(m.viewer_comments(id).len(), 0);
        m.viewers.get_mut(&id).unwrap().base.as_mut().unwrap().from = Some("old.rs".into());
        assert_eq!(m.viewer_comments(id).len(), 1);
        m.diff_comments[0] = DiffComment { path: "/code/app/new.rs".into(), ..kept };
        // In one pull request alone, its own is there still, and only its own.
        for (pr, base, shown) in [(684, "origin/store", 1), (686, "origin/feature", 0)] {
            m.update(pick_of(pr));
            answer(&mut m, base, &["a.rs"]);
            assert_eq!(m.viewer_pr(id).map(|of| of.number), Some(pr));
            assert_eq!(m.viewer_comments(id).len(), shown, "#{pr}");
        }
    }

    /// A file renamed in the stack is the same one, by its new name in the whole and its old one before.
    #[test]
    fn a_renamed_file_is_followed_into_the_whole_stack_and_back() {
        let (mut m, id) = diffed();
        let listed = |m: &mut Model, base: &str, files: &[(&str, Option<&str>)]| {
            let file = |(path, from): &(&str, Option<&str>)| File {
                path: path.to_string(),
                from: from.map(String::from),
                status: Status::Renamed,
                added: 1,
                removed: 0,
                commits: 0,
                seen: path.to_string(),
                binary: false,
                kept: false,
            };
            let (asked, head) = (m.changes[ROOT].asked.clone(), m.changes[ROOT].head.clone());
            let (base, files) = (Some(base.to_string()), Some(files.iter().map(file).collect()));
            let read = Action::ReviewListed { root: ROOT.into(), asked, base, files, cut: false, head };
            m.update(read.sent_by(Origin::System));
        };
        keys(&mut m, &["g", "a"]);
        listed(&mut m, "origin/main", &[("0.rs", None), ("z.rs", Some("a.rs"))]);
        assert_eq!(path(&m, id), "/code/app/z.rs");
        keys(&mut m, &["g", "a"]);
        listed(&mut m, "origin/store-new", &[("0.rs", None), ("a.rs", None)]);
        assert_eq!(path(&m, id), "/code/app/a.rs");
    }

    /// The checkout's own at the top is read to `HEAD`. One merged leaves the whole of the rest; the last two: gone.
    #[test]
    fn the_whole_stack_stays_while_there_is_one() {
        let mut m = stacked();
        let of = |n: usize| STACK[n..].iter().zip(&HEADS[n..]).take(3 - n);
        let set = |m: &mut Model, n: usize| {
            let stack: Vec<_> = of(n).map(|((n, h, b), oid)| (*n, *h, *b, Some(*oid))).collect();
            prs_at(m, "feature", &stack);
        };
        set(&mut m, 0);
        m.update(pick_of(683));
        m.update(whole(true));
        assert_eq!((m.changes[ROOT].head.clone(), m.changes[ROOT].layers.len()), (None, 3));
        set(&mut m, 1);
        assert_eq!((picked(&m).whole, picked(&m).gone, m.changes[ROOT].layers.len()), (true, false, 2));
        set(&mut m, 2);
        assert_eq!((picked(&m).whole, picked(&m).gone, m.changes[ROOT].layers.len()), (false, true, 0));
    }

    /// Two on one: no one line, said; not once one of them is picked. None at all where there is no stack.
    #[test]
    fn a_fork_has_no_whole_stack_until_one_of_it_is_picked() {
        let mut m = opened();
        let on = |number, head, base| (number, head, base, Some(OID));
        let fork =
            [on(684, "store", "main"), on(685, "feature", "store"), on(690, "a", "feature"), on(691, "b", "feature")];
        prs_at(&mut m, "feature", &fork);
        let said = |text: &str| vec![Effect::Notice { text: text.into() }];
        assert_eq!(m.update(whole(true)), said("The stack forks: pick a pull request of one side"));
        m.update(pick_of(691));
        m.update(whole(true));
        let line: Vec<u32> = m.whole_at(ROOT).unwrap().iter().map(|(n, _)| *n).collect();
        assert_eq!(line, [684, 685, 691]);
        let places: Vec<_> = m.stack_strip(ROOT).iter().map(|chip| (chip.number, chip.place)).collect();
        assert!(places.contains(&(Some(690), Place::Child)) && places.contains(&(Some(691), Place::Me)));
        let mut m = opened();
        prs_at(&mut m, "feature", &fork[1..2]);
        assert_eq!(m.update(whole(true)), said("This pull request is not in this checkout's stack"));
    }

    /// `[s` to a parent with two on it, then `]s`: back up the checkout's own branch.
    #[test]
    fn a_step_back_up_a_fork_is_the_checkouts_own() {
        let mut m = opened();
        let on = |number, head, base| (number, head, base, Some(OID));
        prs_at(&mut m, "feature", &[on(684, "store", "main"), on(685, "feature", "store"), on(690, "other", "store")]);
        m.stack_step(ROOT, false, &mut Vec::new());
        assert_eq!(picked(&m).pr, Some(684));
        m.stack_step(ROOT, true, &mut Vec::new());
        assert_eq!(m.shown_pr(ROOT).map(|pr| pr.number), Some(685));
    }

    /// A diff whose list was closed still steps.
    #[test]
    fn a_diff_steps_with_its_list_closed() {
        let (mut m, id) = diffed();
        let list = *m.reviews.keys().next().unwrap();
        m.update(Action::Close { pane: Some(list) });
        m.update(Action::Focus { pane: id });
        keys(&mut m, &["[", "s"]);
        answer(&mut m, "origin/store", &["b.rs"]);
        assert_eq!(path(&m, id), "/code/app/b.rs");
    }

    /// Pushed to while it shows: its open diff is of the new commit too.
    #[test]
    fn a_push_to_the_picked_pull_request_turns_its_diff() {
        let (mut m, id) = diffed();
        m.update(pick_of(684));
        answer(&mut m, "origin/store", &["a.rs"]);
        let pushed = "e".repeat(40);
        let stack: Vec<_> = STACK.iter().map(|(n, h, b)| (*n, *h, *b, Some(pushed.as_str()))).collect();
        prs_at(&mut m, "feature", &stack);
        answer(&mut m, "origin/store", &["a.rs"]);
        assert_eq!(m.viewer(id).unwrap().base.as_ref().unwrap().head, Some(pushed));
    }

    /// A tour is of the change it was asked for: another pull request's list has none.
    #[test]
    fn a_pick_ends_the_tour() {
        let (mut m, _) = diffed();
        let list = *m.reviews.keys().next().unwrap();
        m.reviews.get_mut(&list).unwrap().tour.asked = true;
        m.update(pick_of(684));
        answer(&mut m, "origin/store", &["a.rs"]);
        assert!(!m.reviews[&list].tour.asked);
    }

    /// A long stack on one row: what shows and its neighbours, the ends, a `…` for the rest; whole if it fits.
    #[test]
    fn a_long_stack_folds_to_one_row() {
        use crate::changes::{Bit, fold};
        let said = |me, room| {
            let bits = fold(&[10.; 15], me, 5., room, 0.);
            let say = |bit: &Bit| match bit {
                Bit::Chip(at) => at.to_string(),
                Bit::Fold(from, to) => format!("({from}-{to})"),
            };
            bits.iter().map(say).collect::<Vec<_>>().join(" ")
        };
        assert!(!said(8, 150.).contains('('), "all fit");
        assert_eq!(said(8, 60.), "0 (1-6) 7 8 9 (10-13) 14");
        assert_eq!(said(8, 80.), "0 (1-5) 6 7 8 9 10 (11-13) 14");
        assert_eq!(said(0, 60.), "0 1 2 3 (4-13) 14");
        assert_eq!(said(14, 60.), "0 (1-10) 11 12 13 14");
        assert_eq!(said(8, 40.), "(0-6) 7 8 9 (10-14)", "the ends go first");
        assert_eq!(said(8, 1.), "(0-7) 8 (9-14)", "never none");
        assert_eq!(said(14, 1.), "(0-13) 14", "nor at an end");
        assert_eq!(said(0, 1.), "0 (1-14)");
        // The room for `3/3` is a whole row's to use.
        assert_eq!(fold(&[10.; 3], 2, 5., 25., 5.), [0, 1, 2].map(Bit::Chip));
        assert_eq!(fold(&[], 0, 5., 10., 0.), []);
    }

    /// A `…`'s menu: the pull requests it stands for, each shown by a pick.
    #[test]
    fn a_folded_pull_request_is_picked_from_its_menu() {
        use crate::row_menu::{Item, MenuOf};
        let mut m = stacked();
        m.open_review_list(ROOT);
        let list = m.focused.unwrap();
        let row = MenuOf::ReviewStack(crate::model::city::At::Pane(list), 1, 2);
        m.update(Action::RowMenu { row: row.clone(), dots: None, keys: true });
        assert_eq!(m.menu_items(&row), [Item::Pr(683), Item::Pr(684)]);
        assert!(!m.menu_faded(Item::Pr(683)));
        m.update(Action::RowMenuChoose { index: Some(0) });
        assert_eq!(picked(&m).pr, Some(683));
    }
}
