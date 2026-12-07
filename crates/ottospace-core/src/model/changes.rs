//! The Changes section in the model (`changes` flag): which checkout it is of, its rows in order,
//! and a row opened. Pure parts in `crate::changes`.

use super::{Action, Effect, Model, PaneId};
use crate::changes::{Area, Changes, Local, Locals, MAX_LOCAL, Row, StateRow};
use crate::explorer::{listable, natural};
use crate::review::{Base, Listing, Status};

impl Model {
    /// The checkout the Changes section is of: the workspace's folder (`workspace_folder`), while
    /// Repos lists it.
    pub fn changes_root(&self) -> Option<&str> {
        self.workspace_folder().filter(|root| crate::viewer::sound(root) && self.repo_listed(root))
    }

    /// The branch's change of the section's checkout, from its base, if read.
    pub fn changes_branch(&self) -> Option<&crate::review::Change> {
        self.changes.get(self.changes_root()?).map(|change| &**change)
    }

    /// The section's files, in order: staged, unstaged, untracked (each by name), then the branch's
    /// in reading order (`review::order`), its generated files last.
    pub fn changes_files(&self) -> Vec<(Row, Status)> {
        let locals = match &self.changes_bar.locals {
            Locals::Read(files) if self.changes_bar.root.as_deref() == self.changes_root() => files.as_slice(),
            _ => &[],
        };
        let local = locals.iter().map(|f| ((f.area, f.path.clone()), f.status));
        let files = self.changes_branch().map(crate::review::Change::files).unwrap_or_default();
        let (groups, made) = crate::review::order(files);
        let order = groups.into_iter().flat_map(|(_, ats)| ats).chain(made);
        let branch = order.map(|at| ((Area::Branch, files[at].path.clone()), files[at].status));
        local.chain(branch).collect()
    }

    /// The section's rows as the state gives them.
    pub fn changes_rows(&self) -> Vec<StateRow> {
        let read = |row: &Row| self.changes_bar.read.contains(row);
        (self.changes_files().into_iter())
            .map(|(row, status)| StateRow { area: row.0, status, read: read(&row) })
            .collect()
    }

    /// The shell read the uncommitted files of `root` (none: git could not). Another checkout's is
    /// taken as the section's now: its ticks go. A local row gone takes its tick with it (a new
    /// change to the file is unread), and asks the branch's change again: a commit moved it there.
    pub(crate) fn changes_read(&mut self, root: String, files: Option<Vec<Local>>) {
        if self.changes_bar.root.as_deref() != Some(root.as_str()) {
            self.changes_bar = Changes { root: Some(root), ..Default::default() };
        }
        let mut files = files.map(|files| {
            let plain = |f: &Local| f.area != Area::Branch && !f.path.is_empty() && f.path.split('/').all(listable);
            files.into_iter().filter(plain).take(MAX_LOCAL).collect::<Vec<_>>()
        });
        if let Some(files) = files.as_mut() {
            files.sort_by(|a, b| a.area.cmp(&b.area).then_with(|| natural(&a.path, &b.path)));
            let had = |f: &&Local| files.iter().any(|now| (now.area, &now.path) == (f.area, &f.path));
            let gone = match &self.changes_bar.locals {
                Locals::Read(old) => old.iter().any(|f| !had(&f)),
                _ => false,
            };
            let rows: std::collections::BTreeSet<Row> = files.iter().map(|f| (f.area, f.path.clone())).collect();
            self.changes_bar.read.retain(|row| row.0 == Area::Branch || rows.contains(row));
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

    /// A row of the section, by its place: ticked, and its file in the viewer beside the focused
    /// pane. A staged change's diff from the last commit (`git diff --cached`), an unstaged one's from
    /// the index (`git diff`), an untracked file as it is, a branch file's diff from the branch's base.
    pub(crate) fn changes_open(&mut self, at: usize, effects: &mut Vec<Effect>) {
        let Some(root) = self.changes_root().map(str::to_string) else { return };
        let Some(((area, path), _)) = self.changes_files().into_iter().nth(at) else { return };
        let full = format!("{}/{path}", root.trim_end_matches('/'));
        self.changes_bar.read.insert((area, path.clone()));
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
                };
                self.act(open, effects);
                // The viewer it shows in takes the keyboard, as a diff's does.
                if let Some(id) = anchor.and_then(|anchor| self.reusable(anchor)) {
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
                let base = Base { root, base: base.into(), from };
                self.open_diff(full, anchor, Some(base), effects);
            }
            Area::Branch => {
                let Some(Listing::Read { base, files, .. }) = self.changes_branch().map(|c| &c.listing) else { return };
                let from = files.iter().find(|f| f.path == path).and_then(|f| f.from.clone());
                let base = Base { root, base: base.clone(), from };
                self.open_diff(full, anchor, Some(base), effects);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::Feature;
    use crate::layout::Axis;
    use crate::model::{Kind, Origin, Repo, Section};
    use crate::review::File;

    const ROOT: &str = "/code/app";

    /// A listed checkout on show (a terminal in it), the section open, its locals and branch read.
    fn opened() -> Model {
        let mut m = Model::default();
        let repo = Repo { name: "app".into(), path: ROOT.into(), branch: Some("feature".into()), worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] });
        m.update(Action::OpenRepo { path: ROOT.into(), axis: Axis::Right });
        m.update(Action::ToggleSection { section: Section::Changes });
        assert_eq!(m.sidebar, Some(Section::Changes));
        let local = |path: &str, area, status| Local { path: path.into(), area, status, from: None, conflict: false };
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
            binary: false,
        };
        let read = Action::ReviewListed {
            root: ROOT.into(),
            asked,
            base: Some("main".into()),
            files: Some(vec![file("Cargo.lock"), file("src/lib.rs")]),
            cut: false,
        };
        m.update(read.sent_by(Origin::System));
        m
    }

    fn areas(m: &Model) -> Vec<(Area, String)> {
        m.changes_files().into_iter().map(|(row, _)| row).collect()
    }

    #[test]
    fn the_section_lists_staged_unstaged_untracked_then_the_branch_in_reading_order() {
        let m = opened();
        assert_eq!(m.changes_root(), Some(ROOT));
        let want = [
            (Area::Staged, "src/a.rs"),
            (Area::Unstaged, "src/b.rs"),
            (Area::Untracked, "notes.md"),
            (Area::Branch, "src/lib.rs"),
            (Area::Branch, "Cargo.lock"),
        ];
        assert_eq!(areas(&m), want.map(|(a, p)| (a, p.to_string())), "the lock file last");
        let state = serde_json::to_string(&m).unwrap_or_default();
        assert!(!state.contains("notes.md") && !state.contains("src/a.rs"), "{state}");
    }

    /// A staged file opens its diff from the last commit, an unstaged one its diff from the index; an
    /// untracked one opens as it is; a branch file its diff from the branch's base. Each is ticked, all in one viewer.
    #[test]
    fn a_row_opens_its_diff_beside_and_is_ticked() {
        let mut m = opened();
        let terminal = m.focused.unwrap_or_default();
        let panes = m.panes.len();
        m.update(Action::ChangesOpen { row: 0 });
        let viewer = m.focused.unwrap_or_default();
        assert_ne!(viewer, terminal);
        let view = m.viewer(viewer).cloned().unwrap_or_default();
        let local = Base { root: ROOT.into(), base: crate::review::STAGED.into(), from: None };
        assert_eq!((view.diff, view.base), (true, Some(local)));
        assert_eq!(m.pane(viewer).map(|p| p.kind.clone()), Some(Kind::File { path: format!("{ROOT}/src/a.rs") }));
        m.update(Action::ChangesOpen { row: 1 });
        let view = m.viewer(viewer).cloned().unwrap_or_default();
        let unstaged = Base { root: ROOT.into(), base: crate::review::UNSTAGED.into(), from: None };
        assert_eq!(view.base, Some(unstaged), "the working tree's change from the index");
        m.update(Action::ChangesOpen { row: 3 });
        let view = m.viewer(m.focused.unwrap_or_default()).cloned().unwrap_or_default();
        assert_eq!(view.base, Some(Base { root: ROOT.into(), base: "main".into(), from: None }));
        m.update(Action::ChangesOpen { row: 2 });
        assert_eq!(m.focused, Some(viewer), "the untracked file in the same viewer, focused");
        let view = m.viewer(viewer).cloned().unwrap_or_default();
        assert!(!view.diff, "an untracked file has no diff from HEAD");
        assert_eq!(m.panes.len(), panes + 1, "one viewer, reused");
        let read: Vec<bool> = m.changes_rows().iter().map(|r| r.read).collect();
        assert_eq!(read, [true, true, true, true, false]);
    }

    /// A local row gone takes its tick (a new change to it is unread) and asks the branch again:
    /// a commit moved it there.
    #[test]
    fn a_row_gone_loses_its_tick_and_asks_the_branch_again() {
        let mut m = opened();
        m.update(Action::ChangesOpen { row: 0 });
        let asking = |m: &Model| m.changes.get(ROOT).map(|c| c.asking);
        let before = asking(&m);
        let b = Local {
            path: "src/b.rs".into(),
            area: Area::Unstaged,
            status: Status::Modified,
            from: None,
            conflict: false,
        };
        m.update(Action::SetChanges { root: ROOT.into(), locals: Some(vec![b]) }.sent_by(Origin::System));
        assert!(m.changes_bar.read.is_empty());
        assert_ne!(asking(&m), before, "the branch's change asked again");
        let a =
            Local { path: "src/a.rs".into(), area: Area::Staged, status: Status::Added, from: None, conflict: false };
        m.update(Action::SetChanges { root: ROOT.into(), locals: Some(vec![a]) }.sent_by(Origin::System));
        assert!(!m.changes_rows()[0].read, "back, unread");
    }

    /// A read of another checkout is the section's now: the ticks go. A client says no change.
    #[test]
    fn another_checkouts_read_drops_the_ticks_and_a_client_reads_none() {
        let mut m = opened();
        m.update(Action::ChangesOpen { row: 0 });
        let evil = Action::SetChanges { root: ROOT.into(), locals: Some(vec![]) };
        m.update(evil.sent_by(Origin::Socket));
        assert_eq!(m.changes_rows().len(), 5, "a client's read is refused");
        m.update(Action::SetChanges { root: "/code/other".into(), locals: Some(vec![]) }.sent_by(Origin::System));
        assert!(m.changes_bar.read.is_empty());
        assert_eq!(m.changes_rows().len(), 2, "the other checkout is not on show: only the branch's");
    }

    #[test]
    fn the_section_is_behind_its_flag() {
        let mut m = Model::default();
        m.update(Action::SetFeatures { features: crate::features::Features::default() });
        assert!(!m.sections().contains(&Section::Changes));
        m.update(Action::ToggleSection { section: Section::Changes });
        assert_eq!(m.sidebar, None);
        let on = crate::features::Features::default().with(Feature::Changes, true);
        m.update(Action::SetFeatures { features: on });
        assert!(m.sections().contains(&Section::Changes) && Section::Changes.tool());
    }

    #[test]
    fn enter_in_list_mode_opens_the_row() {
        let mut m = opened();
        if m.list.is_none() {
            m.update(Action::FocusList);
        }
        m.update(Action::ListMove { delta: 1 });
        assert_eq!((m.sidebar, m.list, m.list_rows().len()), (Some(Section::Changes), Some(1), 5));
        let effects = m.update(Action::ListChoose { axis: Axis::Right });
        assert!(effects.iter().any(|e| matches!(e, Effect::ViewFile { .. })), "{effects:?}");
        assert_eq!(m.changes_rows().iter().filter(|r| r.read).count(), 1);
    }

    /// A row the user chose closes the overlay, as any pick does, also into the viewer it reuses.
    #[test]
    fn a_users_pick_closes_the_overlay_each_time() {
        let mut m = opened();
        for row in [0, 3] {
            m.update(Action::ToggleSection { section: Section::Changes }.sent_by(Origin::User));
            if m.sidebar.is_none() {
                m.update(Action::ToggleSection { section: Section::Changes }.sent_by(Origin::User));
            }
            m.update(Action::ChangesOpen { row }.sent_by(Origin::User));
            assert_eq!(m.sidebar, None, "row {row}");
        }
    }

    /// A conflict's row shows its diff from `HEAD`, markers and all: from the index it has none.
    #[test]
    fn a_conflicts_row_reads_from_head() {
        let mut m = opened();
        let c =
            Local { path: "c.rs".into(), area: Area::Unstaged, status: Status::Modified, from: None, conflict: true };
        m.update(Action::SetChanges { root: ROOT.into(), locals: Some(vec![c]) }.sent_by(Origin::System));
        m.update(Action::ChangesOpen { row: 0 });
        let view = m.viewer(m.focused.unwrap_or_default()).cloned().unwrap_or_default();
        assert_eq!(view.base.map(|b| b.base), Some(crate::review::CONFLICTED.to_string()));
    }
}
