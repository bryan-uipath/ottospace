//! Reading the front workspace's change on the side rail's display: over the code backdrop, a file's
//! diff beside the change's files, its city a map above them. The diff is the rail's own, no pane's:
//! nothing in ottospace's window moves for it. Design: `docs/ai/side-rail/plan.md`.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::city::{At, Hunk};
use super::{Effect, Model};
use crate::changes::{Area, Done, Tree, trees};
use crate::insets::Insets;
use crate::review::{Base, File, Listing, commit_id};
use crate::viewer::{Read, Viewer};

/// What the user does to it (`side_rail::Act::Review`). A file opens by `Action::CityDiff`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// The city shown, or hidden: then the files and their diffs alone. Remembered.
    City { on: bool },
    /// The files as a tree, or as a list. Remembered.
    Tree { on: bool },
    /// The city over the whole display again.
    Expand,
    /// A folder of the tree, by path, closed or open.
    Folder { path: String },
    /// A file, or every file under a folder, read; or no longer, if all are.
    Done { path: String },
    /// The diff's unchanged stretch or moved block at a row, folded or open again.
    Fold { at: u32 },
    /// To the other half of the moved block at a row.
    Moved { at: u32 },
}

/// A line of the files, as drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// Its path (`Step::Folder`), its name as drawn (`crates/app/src`), and its files' lines.
    Folder { path: String, name: String, depth: usize, shut: bool, added: u32, removed: u32, done: bool },
    /// Its place in the change's files.
    File { at: usize, depth: usize, done: bool },
}

/// What the code backdrop draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// The city, over all of it.
    City,
    /// The files, a diff beside them; `map`: the city, small, over the files.
    Files { map: bool },
}

/// The diff open on it.
#[derive(Clone, Debug, PartialEq)]
struct Open {
    root: String,
    /// From the checkout's top.
    path: String,
    view: Viewer,
    /// Its base is a picked commit's (`Hunk`), whatever the change's is now.
    pinned: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Reading {
    pub(super) tree: bool,
    pub(super) city: bool,
    open: Option<Open>,
    /// The closed folders, each with its checkout.
    shut: BTreeSet<(String, String)>,
}

impl Default for Reading {
    fn default() -> Self {
        Reading { tree: true, city: true, open: None, shut: BTreeSet::new() }
    }
}

fn under(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn joined(root: &str, path: &str) -> String {
    format!("{}/{path}", root.trim_end_matches('/'))
}

impl Model {
    /// The front workspace's checkout and its change's files.
    fn rail_change(&self) -> Option<(&str, &[File])> {
        let Listing::Read { files, .. } = &self.city_change(At::Rail)?.listing else { return None };
        Some((self.empty_folder(At::Rail)?, files))
    }

    /// The files are drawn as a tree.
    pub fn rail_tree(&self) -> bool {
        self.side_rail.reading.tree
    }

    fn rail_open(&self) -> Option<&Open> {
        self.side_rail_code_frame()?;
        let root = self.empty_folder(At::Rail)?;
        self.side_rail.reading.open.as_ref().filter(|open| open.root == root)
    }

    /// The diff open on the rail's display: its file, from the checkout's top, and its view.
    pub fn rail_diff(&self) -> Option<(&str, &Viewer)> {
        self.rail_open().map(|open| (open.path.as_str(), &open.view))
    }

    /// What the backdrop draws, while it is open over a checkout.
    pub fn rail_page(&self) -> Option<Page> {
        self.side_rail_code_frame()?;
        self.empty_folder(At::Rail)?;
        let city = self.side_rail.reading.city;
        Some(if city && self.rail_open().is_none() { Page::City } else { Page::Files { map: city } })
    }

    /// What the shell is to read for that diff: its file, whole path, from which base, and its change as
    /// listed (`File::seen`). Another once the change moved: it is read again.
    pub fn rail_reads(&self) -> Option<(String, Base, String)> {
        let open = self.rail_open()?;
        let now = self.city_diff_base(At::Rail, &open.path).filter(|_| !open.pinned);
        let seen = self.rail_change().and_then(|(_, files)| files.iter().find(|file| file.path == open.path));
        let seen = seen.map(|file| file.seen.clone()).unwrap_or_default();
        Some((joined(&open.root, &open.path), now.or(open.view.base.clone())?, seen))
    }

    fn rail_tick(root: &str, file: &File) -> Done {
        (root.to_string(), Area::Branch, file.path.clone(), file.seen.clone())
    }

    /// The change's files as drawn, top first.
    pub fn rail_lines(&self) -> Vec<Line> {
        let Some((root, files)) = self.rail_change() else { return Vec::new() };
        let done: Vec<bool> = files.iter().map(|file| self.done.contains(&Self::rail_tick(root, file))).collect();
        let reading = &self.side_rail.reading;
        if !reading.tree {
            return done.iter().enumerate().map(|(at, done)| Line::File { at, depth: 0, done: *done }).collect();
        }
        let rows: Vec<_> = files.iter().map(|file| (Area::Branch, file.path.clone())).collect();
        // The folders a line is in, their whole paths; and how deep the closed one it is under is.
        let (mut within, mut hidden): (Vec<String>, Option<usize>) = (Vec::new(), None);
        let mut lines = Vec::new();
        for line in trees(&rows).into_iter().flat_map(|(_, lines)| lines) {
            let (Tree::Folder { depth, .. } | Tree::File { depth, .. }) = line;
            if hidden.is_some_and(|shut| depth > shut) {
                continue;
            }
            hidden = None;
            let Tree::Folder { name, .. } = line else {
                let Tree::File { at, .. } = line else { continue };
                lines.push(Line::File { at, depth, done: done[at] });
                continue;
            };
            within.truncate(depth);
            let path = within.last().map_or(name.clone(), |over| format!("{over}/{name}"));
            within.push(path.clone());
            let shut = reading.shut.contains(&(root.to_string(), path.clone()));
            hidden = shut.then_some(depth);
            let mut folder = Line::Folder { path, name, depth, shut, added: 0, removed: 0, done: true };
            if let Line::Folder { path, added, removed, done: all, .. } = &mut folder {
                for (file, done) in files.iter().zip(&done).filter(|(file, _)| under(&file.path, path)) {
                    (*added, *removed) = (added.saturating_add(file.added), removed.saturating_add(file.removed));
                    *all &= done;
                }
            }
            lines.push(folder);
        }
        lines
    }

    /// How many of the change's files are read.
    pub fn rail_done(&self) -> usize {
        let Some((root, files)) = self.rail_change() else { return 0 };
        files.iter().filter(|file| self.done.contains(&Self::rail_tick(root, file))).count()
    }

    /// The user's click on a file of the change, in the files or the city there.
    pub(super) fn rail_file(&mut self, id: &str, base: Base, hunk: Option<Hunk>) {
        let root = base.root.clone();
        let mut view = Viewer::diff(id, None, Some(base));
        let hunk = hunk.filter(|hunk| commit_id(&hunk.head) && commit_id(&hunk.base));
        let pinned = hunk.is_some();
        if let (Some(hunk), Some(base)) = (hunk, &mut view.base) {
            (base.base, base.head, view.start_hunk) = (hunk.base, Some(hunk.head), Some(hunk.row));
        }
        // Clicked again, it stays where it is.
        let same = |open: &Open| !pinned && !open.pinned && (open.root == root) && open.path == id;
        if !self.rail_open().is_some_and(same) {
            self.side_rail.reading.open = Some(Open { root, path: id.to_string(), view, pinned });
        }
    }

    /// The city hidden with no file open: the first not read, else the first.
    pub(super) fn rail_first(&mut self) {
        if self.side_rail.reading.city || self.side_rail_code_frame().is_none() || self.rail_open().is_some() {
            return;
        }
        let files = |line: &Line| if let Line::File { at, done, .. } = line { Some((*at, *done)) } else { None };
        let all: Vec<(usize, bool)> = self.rail_lines().iter().filter_map(files).collect();
        let first = all.iter().find(|(_, done)| !done).or(all.first()).map(|(at, _)| *at);
        let path = first.and_then(|at| Some(self.rail_change()?.1.get(at)?.path.clone()));
        if let Some((path, base)) = path.and_then(|path| Some((path.clone(), self.city_diff_base(At::Rail, &path)?))) {
            self.rail_file(&path, base, None);
        }
    }

    /// The shell read the open diff: `path` whole, as `rail_reads` gave it.
    pub(super) fn rail_read(&mut self, path: &str, read: Read, effects: &mut Vec<Effect>) {
        if matches!(read, Read::Shown { .. } | Read::Picture { .. } | Read::TooManyPixels { .. } | Read::Broken) {
            return;
        }
        let Some(open) = self.side_rail.reading.open.as_mut() else { return };
        if joined(&open.root, &open.path) != path {
            return;
        }
        let view = &mut open.view;
        let fresh = view.take_read(read).1;
        view.insets = Insets::default().folding(view.folds_asked());
        let (hunk, half) = (view.start_hunk.take(), view.start_move.take());
        let Read::Diff { hunks, moved, .. } = &view.read else { return };
        let half = half.and_then(|of| moved.iter().find(|half| (half.line, half.away) == of)).map(|half| half.rows[0]);
        let hunk = hunks.get(hunk.map_or(0, |n| (n as usize).min(hunks.len().saturating_sub(1))));
        if let Some(at) = half.or(hunk.copied()).filter(|_| fresh) {
            effects.push(Effect::RailScroll { row: view.insets.shown(at).saturating_sub(crate::viewer::CONTEXT) });
        }
    }

    pub(super) fn rail_step(&mut self, step: Step, effects: &mut Vec<Effect>) {
        if self.rail_page().is_none() {
            return;
        }
        let root = self.empty_folder(At::Rail).unwrap_or_default().to_string();
        match step {
            Step::City { on } | Step::Tree { on } => {
                let reading = &mut self.side_rail.reading;
                let kept = if matches!(step, Step::City { .. }) { &mut reading.city } else { &mut reading.tree };
                if std::mem::replace(kept, on) != on {
                    effects.push(Effect::SaveRailReading { tree: reading.tree, city: reading.city });
                }
                self.rail_first();
            }
            Step::Expand => {
                if self.side_rail.reading.city {
                    self.side_rail.reading.open = None;
                }
            }
            Step::Folder { path } => {
                let known = |line: &Line| matches!(line, Line::Folder { path: of, .. } if *of == path);
                if self.rail_lines().iter().any(known) {
                    let folder = (root, path);
                    let shut = &mut self.side_rail.reading.shut;
                    if !shut.remove(&folder) {
                        shut.insert(folder);
                    }
                }
            }
            Step::Done { path } => {
                let Some((_, files)) = self.rail_change() else { return };
                let of = files.iter().filter(|file| under(&file.path, &path));
                let ticks: Vec<Done> = of.map(|file| Self::rail_tick(&root, file)).collect();
                let all = ticks.iter().all(|tick| self.done.contains(tick));
                for tick in ticks {
                    if self.done.contains(&tick) == all {
                        self.turn_done(tick);
                    }
                }
            }
            Step::Fold { at } => {
                let Some(open) = self.side_rail.reading.open.as_mut().filter(|open| open.root == root) else { return };
                if open.view.fold_at(at) {
                    let next = Insets::default().folding(open.view.folds_asked());
                    let was = std::mem::replace(&mut open.view.insets, next);
                    // The row clicked stays under the pointer.
                    let by = i64::from(open.view.insets.shown(at)) - i64::from(was.shown(at));
                    effects.push(Effect::RailShift { by });
                }
            }
            Step::Moved { at } => {
                let Some(view) = self.rail_open().map(|open| &open.view) else { return };
                let Some(half) = view.moved_near(at).map(|n| view.moved()[n].clone()) else { return };
                let to = (half.to, !half.away);
                let Some(path) = half.file else {
                    let other = view.moved().iter().find(|other| (other.line, other.away) == to);
                    if let Some(at) = other.map(|other| other.rows[0]) {
                        let row = view.insets.shown(at).saturating_sub(crate::viewer::CONTEXT);
                        effects.push(Effect::RailScroll { row });
                    }
                    return;
                };
                let rel = path.strip_prefix(root.trim_end_matches('/')).and_then(|rel| rel.strip_prefix('/'));
                let Some((rel, base)) = rel.and_then(|rel| Some((rel, self.city_diff_base(At::Rail, rel)?))) else {
                    return;
                };
                self.rail_file(rel, base, None);
                if let Some(open) = &mut self.side_rail.reading.open {
                    open.view.start_move = Some(to);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::side_rail::Act;
    use crate::model::{Action, Origin};
    use crate::review::Status;

    const APP: &str = "/code/app";

    fn file(path: &str) -> File {
        let (path, from) = (path.to_string(), None);
        File { path, from, status: Status::Modified, added: 3, removed: 1, commits: 0, seen: "1".into(), binary: false }
    }

    fn listed(m: &mut Model, files: Vec<File>) {
        let (root, base) = (APP.to_string(), Some("main".to_string()));
        let asked = m.changes_asked().iter().find(|(of, ..)| *of == APP).map(|(_, bases, _)| bases.to_vec());
        let asked = asked.expect("the backdrop asks its checkout's change");
        let read = Action::ReviewListed { root, asked, base, files: Some(files), cut: false, head: None };
        m.update(read.sent_by(Origin::System));
    }

    /// The code backdrop open over `/code/app`, on the display ottospace is not on.
    fn reading() -> Model {
        let mut m = Model::default();
        let app = crate::repos::Repo { name: "app".into(), path: APP.into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![app] }.sent_by(Origin::System));
        m.update(Action::RepoClick { path: APP.into(), axis: crate::Axis::Right });
        let display = |uid: &str, x| {
            let frame = crate::ax::Frame::new(x, 0., 1920., 1080.);
            crate::model::displays::Display { uid: uid.into(), frame, scale: 2., visible: None }
        };
        let displays = vec![display("a", -1920.), display("b", 0.)];
        m.update(Action::SetDisplays { displays, main: Some("b".into()) }.sent_by(Origin::System));
        m.update(Action::SideRail(Act::Code).sent_by(Origin::User));
        let files = ["crates/app/src/a.rs", "crates/app/src/b.rs", "crates/app/tests/c.rs", "z.md"];
        listed(&mut m, files.map(file).to_vec());
        m
    }

    fn step(m: &mut Model, step: Step) -> Vec<Effect> {
        m.update(Action::SideRail(Act::Review(step)).sent_by(Origin::User))
    }

    fn open(m: &mut Model, id: &str) {
        m.update(Action::CityDiff { at: At::Rail, id: id.into(), hunk: None }.sent_by(Origin::User));
    }

    fn read(m: &mut Model, path: &str, read: Read) -> Vec<Effect> {
        m.update(Action::SideRail(Act::Read { path: path.into(), read }).sent_by(Origin::System))
    }

    /// `src/ 1/2 ✓`-like: each line's depth, its name, a closed folder's `+`, a read one's `✓`.
    fn lines(m: &Model) -> Vec<String> {
        let files = m.rail_change().map(|(_, files)| files.to_vec()).unwrap_or_default();
        let says = |line: Line| match line {
            Line::Folder { name, depth, shut, added, done, .. } => {
                format!("{depth} {name}/ {added}{}{}", if shut { "+" } else { "" }, if done { " ✓" } else { "" })
            }
            Line::File { at, depth, done } => format!("{depth} {}{}", files[at].path, if done { " ✓" } else { "" }),
        };
        m.rail_lines().into_iter().map(says).collect()
    }

    fn page(m: &Model) -> (Option<Page>, Option<&str>) {
        (m.rail_page(), m.rail_diff().map(|(path, _)| path))
    }

    #[test]
    fn a_changed_file_opens_beside_the_files_with_the_city_a_map() {
        let mut m = reading();
        let panes = (m.panes.len(), m.focused);
        assert_eq!(page(&m), (Some(Page::City), None));
        open(&mut m, "z.md");
        assert_eq!(page(&m), (Some(Page::Files { map: true }), Some("z.md")));
        assert_eq!((m.panes.len(), m.focused), panes, "ottospace's window is as it was");
        let (path, base, seen) = m.rail_reads().unwrap();
        assert_eq!((path.as_str(), base.base.as_str(), seen.as_str()), ("/code/app/z.md", "main", "1"));
        // Its change moved: read again.
        listed(&mut m, vec![File { seen: "2".into(), ..file("z.md") }]);
        assert_eq!(m.rail_reads().unwrap().2, "2");
        step(&mut m, Step::Expand);
        assert_eq!(page(&m), (Some(Page::City), None));
        // Of the change alone.
        open(&mut m, "other.rs");
        assert_eq!(page(&m), (Some(Page::City), None));
    }

    #[test]
    fn hidden_the_city_leaves_the_files_and_the_first_not_read() {
        let mut m = reading();
        step(&mut m, Step::Done { path: "crates/app/src/a.rs".into() });
        let saved = |tree, city| vec![Effect::SaveRailReading { tree, city }];
        assert_eq!(step(&mut m, Step::City { on: false }), saved(true, false));
        assert_eq!(page(&m), (Some(Page::Files { map: false }), Some("crates/app/src/b.rs")));
        step(&mut m, Step::Expand);
        assert_eq!(page(&m).1, Some("crates/app/src/b.rs"), "no city to expand");
        // Shown again, a map; the backdrop opened again with it hidden, straight on the files.
        assert_eq!(step(&mut m, Step::City { on: true }), saved(true, true));
        assert_eq!(page(&m).0, Some(Page::Files { map: true }));
        assert_eq!(step(&mut m, Step::City { on: true }), []);
        step(&mut m, Step::Expand);
        step(&mut m, Step::City { on: false });
        open(&mut m, "z.md");
        for _ in 0..2 {
            m.update(Action::SideRail(Act::Code).sent_by(Origin::User));
        }
        assert_eq!(page(&m), (Some(Page::Files { map: false }), Some("z.md")));
    }

    #[test]
    fn the_files_are_a_tree_or_a_list_and_a_folder_is_read_with_its_files() {
        let mut m = reading();
        let tree = ["0 crates/app/ 9", "1 src/ 6", "2 crates/app/src/a.rs", "2 crates/app/src/b.rs"];
        let rest = ["1 tests/ 3", "2 crates/app/tests/c.rs", "0 z.md"];
        assert_eq!(lines(&m), [&tree[..], &rest[..]].concat());
        step(&mut m, Step::Folder { path: "crates/app/src".into() });
        assert_eq!(lines(&m), [&["0 crates/app/ 9", "1 src/ 6+"], &rest[..]].concat());
        step(&mut m, Step::Folder { path: "crates/app".into() });
        assert_eq!(lines(&m), ["0 crates/app/ 9+", "0 z.md"]);
        step(&mut m, Step::Folder { path: "crates/app".into() });
        // One read, then the folder: all; again: none.
        step(&mut m, Step::Done { path: "crates/app/src/a.rs".into() });
        step(&mut m, Step::Done { path: "crates/app/src".into() });
        assert_eq!((lines(&m)[1].as_str(), m.rail_done()), ("1 src/ 6+ ✓", 2));
        step(&mut m, Step::Done { path: "crates/app/src".into() });
        assert_eq!(m.rail_done(), 0);
        // Changed since, a file is not read.
        step(&mut m, Step::Done { path: "z.md".into() });
        let effects = step(&mut m, Step::Tree { on: false });
        assert_eq!(effects, [Effect::SaveRailReading { tree: false, city: true }]);
        let all = ["crates/app/src/a.rs", "crates/app/src/b.rs", "crates/app/tests/c.rs", "z.md ✓"];
        assert_eq!(lines(&m), all.map(|path| format!("0 {path}")));
        listed(&mut m, vec![File { seen: "2".into(), ..file("z.md") }]);
        assert_eq!(lines(&m), ["0 z.md"]);
    }

    #[test]
    fn a_diff_opens_at_its_first_change_and_folds_where_it_is_clicked() {
        let mut m = reading();
        open(&mut m, "z.md");
        let diff = |rows| Read::Diff {
            rows,
            hunks: vec![40],
            ends: vec![41],
            added: 1,
            removed: 1,
            cut: false,
            gone: false,
            folds: vec![[0, 30], [50, 80]],
            moved: Vec::new(),
        };
        // Another file's read, or no diff's: not taken.
        assert_eq!(read(&mut m, "/code/app/a.rs", diff(90)), []);
        assert_eq!(read(&mut m, "/code/app/z.md", Read::Shown { lines: 3 }), []);
        assert_eq!(m.rail_diff().unwrap().1.read, Read::Reading);
        let to = |row| vec![Effect::RailScroll { row: row - crate::viewer::CONTEXT }];
        assert_eq!(read(&mut m, "/code/app/z.md", diff(90)), to(40));
        assert_eq!(read(&mut m, "/code/app/z.md", diff(91)), [], "read again, it stays");
        // Folded, a stretch is one row; what is clicked stays.
        assert_eq!(step(&mut m, Step::Fold { at: 50 }), [Effect::RailShift { by: 0 }]);
        assert_eq!(m.rail_diff().unwrap().1.insets.folds(), [[50, 80]]);
        assert_eq!(step(&mut m, Step::Fold { at: 20 }), [Effect::RailShift { by: -20 }]);
        assert_eq!(step(&mut m, Step::Fold { at: 40 }), [], "a change folds nothing");
        assert_eq!(read(&mut m, "/code/app/z.md", diff(91)), []);
        assert_eq!(m.rail_diff().unwrap().1.insets.folds(), [[0, 30], [50, 80]]);
    }

    #[test]
    fn only_the_user_reads_there_and_only_the_shell_says_what_was_read() {
        let mut m = reading();
        for origin in [Origin::Socket, Origin::System] {
            m.update(Action::SideRail(Act::Review(Step::City { on: false })).sent_by(origin));
        }
        assert_eq!(page(&m), (Some(Page::City), None));
        open(&mut m, "z.md");
        let act = Act::Read { path: "/code/app/z.md".into(), read: Read::NoChange };
        m.update(Action::SideRail(act).sent_by(Origin::Socket));
        assert_eq!(m.rail_diff().unwrap().1.read, Read::Reading);
    }
}
