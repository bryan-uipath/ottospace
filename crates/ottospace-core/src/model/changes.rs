//! The Changes section in the model (`changes` flag): which checkout it is of, its rows in order,
//! and a row opened. Pure parts in `crate::changes`.

use super::{Action, Effect, Model, PaneId};
use crate::changes::{Area, Changes, Chip, Choice, Local, Locals, MAX_LOCAL, Picked, Row, StateRow};
use crate::explorer::{listable, natural};
use crate::review::{Base, Listing, Status};

impl Model {
    /// The checkout the Changes section is of: the workspace's folder (`workspace_folder`), while
    /// Repos lists it.
    pub fn changes_root(&self) -> Option<&str> {
        self.workspace_folder().filter(|root| crate::viewer::sound(root) && self.repo_listed(root))
    }

    /// The branch's change of the section's checkout, from its base (the one picked, else the
    /// shared one review lists read), if read.
    pub fn changes_branch(&self) -> Option<&crate::review::Change> {
        let root = self.changes_root()?;
        let own = self.changes_bar.own.as_deref().filter(|_| self.changes_bar.root.as_deref() == Some(root));
        own.or_else(|| self.changes.get(root).map(|change| &**change))
    }

    /// The stack of the section's checkout's pull request (`changes::stack`); none without one.
    pub fn changes_stack(&self) -> Vec<Chip> {
        let Some(root) = self.changes_root() else { return Vec::new() };
        let Some(me) = self.checkout_pr(root) else { return Vec::new() };
        let prs = self.prs.iter().find(|(_, _, branches)| branches.iter().any(|b| b.path == root));
        crate::changes::stack(prs.map_or(&[][..], |(_, prs, _)| prs.as_slice()), me)
    }

    /// The bases the branch group may be read from, the default first (`changes::choices`).
    pub fn changes_choices(&self) -> Vec<Choice> {
        crate::changes::choices(&self.changes_stack())
    }

    /// The base the branch group is read from, by its ref: the one picked, else the pull
    /// request's base unless the read fell back past it (none: the default branch).
    pub fn changes_base_ref(&self) -> Option<String> {
        if let Some(pick) = &self.changes_bar.pick {
            return Some(pick.base.clone());
        }
        let pr = self.changes_root().and_then(|root| self.checkout_pr(root)?.base_ref_name.clone())?;
        let fell = match self.changes_branch().map(|c| &c.listing) {
            Some(crate::review::Listing::Read { base, .. }) => !crate::changes::pick_bases(&pr).contains(base),
            _ => false,
        };
        (!fell).then_some(pr)
    }

    /// The base's words on its button: a parent's number (`vs #683`), `vs last commit`, else the
    /// branch (`vs main`: the whole stack's lit on its strip).
    pub fn changes_base_label(&self) -> String {
        let stack = self.changes_stack();
        let base = self.changes_base_ref();
        let chip =
            stack.iter().find(|chip| chip.place != crate::changes::Place::Me && Some(&chip.name) == base.as_ref());
        match (base.as_deref(), chip) {
            (Some(crate::review::LAST_COMMIT), _) => "vs last commit".into(),
            (_, Some(Chip { number: Some(n), .. })) => format!("vs #{n}"),
            (_, Some(root)) => format!("vs {}", root.name),
            _ => match self.changes_branch().map(|c| &c.listing) {
                Some(crate::review::Listing::Read { base, .. }) => format!("vs {base}"),
                _ => base.map_or("vs the default branch".into(), |base| format!("vs {base}")),
            },
        }
    }

    /// The user picked a base: one of the choices, kept while its branch is checked out; the
    /// default (none, or the pull request's own base) drops the pick.
    pub(crate) fn changes_base(&mut self, base: Option<String>) {
        let pr = self.changes_root().and_then(|root| self.checkout_pr(root)?.base_ref_name.clone());
        let base = base.filter(|base| Some(base) != pr.as_ref());
        let chosen = |choice: &Choice| choice.base == base;
        // Before the section's first read of its checkout, a pick would go with that read's reset.
        let read = self.changes_root().is_some() && self.changes_bar.root.as_deref() == self.changes_root();
        if !read || !self.changes_choices().iter().any(chosen) {
            return;
        }
        let branch = self.changes_root().and_then(|root| self.checkout_branch_name(root));
        self.changes_bar.pick = base.map(|base| Picked { base, branch });
        self.changes_bar.gone = None;
    }

    /// The branch checked out at `root` now, as Repos lists it.
    fn checkout_branch_name(&self, root: &str) -> Option<String> {
        self.repos.iter().flat_map(crate::model::Repo::checkouts).find(|c| c.path == root).map(|c| c.branch)
    }

    /// After every step, before the changes are asked: a pick lasts while its branch is checked
    /// out and it is still a choice (a parent merged: the default, said on that branch); its read
    /// asked. No pull requests read (gh failed, or off) never takes a pick: it waits for a read.
    pub(super) fn settle_changes_base(&mut self) {
        let root = self.changes_root().map(str::to_string);
        let branch = root.as_deref().and_then(|root| self.checkout_branch_name(root));
        if self.changes_bar.gone.as_ref().is_some_and(|gone| gone.branch != branch) {
            self.changes_bar.gone = None;
        }
        let of = |b: &crate::prs::Branch| root.as_deref() == Some(b.path.as_str());
        let read = self.prs.iter().any(|(_, prs, branches)| !prs.is_empty() && branches.iter().any(of));
        if let Some(pick) = &self.changes_bar.pick {
            let there = !read || self.changes_choices().iter().any(|c| c.base.as_ref() == Some(&pick.base));
            if pick.branch != branch || !there {
                self.changes_bar.gone = self.changes_bar.pick.take().filter(|pick| pick.branch == branch);
            }
        }
        let on = self.features.on(crate::features::Feature::Changes) && root == self.changes_bar.root;
        let asked = self.changes_bar.pick.as_ref().filter(|_| on).map(|pick| crate::changes::pick_bases(&pick.base));
        let Some(asked) = asked else {
            self.changes_bar.own = None;
            return;
        };
        if self.changes_bar.own.as_ref().is_some_and(|own| own.asked == asked) {
            return;
        }
        self.change_asks += 1;
        let listing = crate::review::Listing::Reading;
        let change = crate::review::Change { listing, asked, pr: false, asking: self.change_asks };
        self.changes_bar.own = Some(std::sync::Arc::new(change));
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
        if let Some(own) = self.changes_bar.own.as_mut() {
            std::sync::Arc::make_mut(own).asked.clear();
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
    fn a_renamed_row_says_what_it_was_renamed_from() {
        let mut m = opened();
        let moved = Local {
            path: "src/new.rs".into(),
            area: Area::Staged,
            status: Status::Renamed,
            from: Some("src/old.rs".into()),
            conflict: false,
        };
        let copied = Local {
            path: "src/copy.rs".into(),
            area: Area::Staged,
            status: Status::Added,
            from: Some("src/old.rs".into()),
            conflict: false,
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
        m.update(Action::SetFeatures { features: crate::features::Features::default().with(Feature::Changes, false) });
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

    /// Open pull requests of `o/app`, by number, branch and base.
    fn prs(m: &mut Model, branch: &str, prs: &[(u32, &str, &str)]) {
        let branch = crate::prs::Branch {
            path: ROOT.into(),
            name: branch.into(),
            slug: Some("o/app".into()),
            tracked: false,
            oid: None,
            prs: None,
        };
        let pr = |(number, head, base): &(u32, &str, &str)| crate::prs::Pr {
            number: *number,
            head_ref_name: Some(head.to_string()),
            base_ref_name: Some(base.to_string()),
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
            m.changes_stack().iter().map(|c| (c.place, c.number)).collect();
        use crate::changes::Place::*;
        assert_eq!(
            chips,
            [(Root, None), (Parent, Some(683)), (Parent, Some(684)), (Me, Some(685)), (Child, Some(686))]
        );
        let choices = m.changes_choices();
        let choices: Vec<(Option<&str>, &str)> =
            choices.iter().map(|c| (c.base.as_deref(), c.label.as_str())).collect();
        assert_eq!(
            choices,
            [
                (None, "This pull request"),
                (Some("store"), "With #684"),
                (Some("main"), "The whole stack"),
                (Some(crate::review::LAST_COMMIT), "The last commit"),
            ]
        );
        assert_eq!(m.changes_base_label(), "vs main", "the rows still read from main");
        let asked = m.changes.get(ROOT).map(|c| c.asked.clone()).unwrap_or_default();
        let read = Action::ReviewListed {
            root: ROOT.into(),
            asked,
            base: Some("store-new".into()),
            files: Some(vec![]),
            cut: false,
        };
        m.update(read.sent_by(Origin::System));
        assert_eq!(m.changes_base_label(), "vs #684");
        let mut alone = opened();
        assert_eq!(
            alone.changes_choices().iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
            ["The default branch", "The last commit"]
        );
        prs(&mut alone, "feature", &[(9, "feature", "main"), (9, "feature", "main")]);
        assert!(alone.changes_stack().is_empty(), "two of one branch: none is surely its");
    }

    /// A loop of bases ends the walk: no hang, the stack's root where it closed.
    #[test]
    fn a_loop_of_bases_ends_the_stack() {
        let mut m = opened();
        prs(&mut m, "feature", &[(1, "a", "feature"), (2, "feature", "a")]);
        let chips: Vec<Option<u32>> = m.changes_stack().iter().map(|c| c.number).collect();
        assert_eq!(chips, [None, Some(1), Some(2), Some(1)], "a's chip again as the child, the root its branch");
    }

    /// A pick reads the section's own change from its base: the shared one (review lists', the
    /// city's) stays. Its answer lands in the section alone; the default drops it.
    #[test]
    fn a_picked_base_is_the_sections_own_read() {
        let mut m = opened();
        prs(&mut m, "feature", &STACK);
        let shared = m.changes.get(ROOT).map(|c| c.asked.clone()).unwrap_or_default();
        m.update(Action::ChangesBase { base: Some("main".into()) });
        let asked = crate::changes::pick_bases("main");
        assert!(m.changes_asked().iter().any(|(root, bases, _)| *root == ROOT && *bases == asked.as_slice()));
        assert_eq!(m.changes.get(ROOT).map(|c| c.asked.clone()), Some(shared), "review lists keep theirs");
        assert_eq!(m.changes_rows().iter().filter(|r| r.area == Area::Branch).count(), 0, "reading");
        assert_eq!(m.changes_base_label(), "vs main");
        let file = |path: &str| File {
            path: path.into(),
            from: None,
            status: Status::Added,
            added: 1,
            removed: 0,
            binary: false,
        };
        let read = Action::ReviewListed {
            root: ROOT.into(),
            asked,
            base: Some("origin/main".into()),
            files: Some(vec![file("a"), file("b"), file("c")]),
            cut: false,
        };
        m.update(read.sent_by(Origin::System));
        assert_eq!(m.changes_rows().iter().filter(|r| r.area == Area::Branch).count(), 3);
        m.update(Action::ChangesOpen { row: 3 });
        let view = m.viewer(m.focused.unwrap_or_default()).cloned().unwrap_or_default();
        assert_eq!(view.base.map(|b| b.base), Some("origin/main".to_string()), "its diff from the base picked");
        // The pull request's own base, from its strip's chip, is the default: no pick.
        m.update(Action::ChangesBase { base: Some("store-new".into()) });
        assert_eq!((m.changes_bar.pick.clone(), m.changes_bar.own.is_none()), (None, true));
        m.update(Action::ChangesBase { base: Some("elsewhere".into()) });
        assert_eq!(m.changes_bar.pick, None, "no base that is not a choice");
    }

    /// A pick lasts while its branch is checked out; its parent merged (no longer a choice), the
    /// default comes back, and the section says so.
    #[test]
    fn a_pick_goes_with_its_branch_or_its_parent() {
        let mut m = opened();
        prs(&mut m, "feature", &STACK);
        m.update(Action::ChangesBase { base: Some("store".into()) });
        assert!(m.changes_bar.pick.is_some());
        // gh failed (an empty read): the pick waits for a read.
        prs(&mut m, "feature", &[]);
        assert_eq!(m.changes_bar.pick.as_ref().map(|p| p.base.as_str()), Some("store"), "a failed read takes none");
        prs(&mut m, "feature", &[(684, "store-new", "main"), (685, "feature", "store-new")]);
        assert_eq!((m.changes_bar.pick.is_none(), m.changes_bar.gone.is_some()), (true, true), "#683 merged");
        m.update(Action::ChangesBase { base: Some(crate::review::LAST_COMMIT.into()) });
        assert!(m.changes_bar.gone.is_none() && m.changes_bar.pick.is_some());
        assert_eq!(m.changes_base_label(), "vs last commit");
        let repo = Repo { name: "app".into(), path: ROOT.into(), branch: Some("other".into()), worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] });
        assert_eq!(
            (m.changes_bar.pick.is_none(), m.changes_bar.gone.is_none()),
            (true, true),
            "another branch: quietly"
        );
    }

    /// The note of a pick gone is its branch's: another checked out in the same place says none.
    #[test]
    fn a_gone_note_stays_with_its_branch() {
        let mut m = opened();
        prs(&mut m, "feature", &STACK);
        m.update(Action::ChangesBase { base: Some("store".into()) });
        prs(&mut m, "feature", &[(684, "store-new", "main"), (685, "feature", "store-new")]);
        assert!(m.changes_bar.gone.is_some());
        let repo = Repo { name: "app".into(), path: ROOT.into(), branch: Some("other".into()), worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] });
        assert!(m.changes_bar.gone.is_none());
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
        };
        m.update(read.sent_by(Origin::System));
        assert_eq!((m.changes_base_ref(), m.changes_base_label()), (None, "vs origin/main".to_string()));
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
        assert_eq!(m.changes_bar.pick.map(|p| p.base), Some("main".to_string()));
    }
}
