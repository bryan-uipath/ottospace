//! Reading the front workspace's change on the side rail's display: over the code backdrop, a file's
//! diff beside the change's files, its city a map above them. The diff is a viewer (`RAIL`) of no pane in
//! ottospace's window: nothing there moves for it. Design: `docs/ai/side-rail/plan.md`.

use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use super::city::{At, Hunk};
use super::{Effect, Kind, Model, Pane, PaneId};
use crate::changes::{Area, Done, Tree, tree};
use crate::inline_input::InlineInput;
use crate::review::{
    BRIEF, BRIEF_NAME, Base, File, Listing, MAX_FILES, Page as Sheet, Seen, UNCOMMITTED, generated, order,
};
use crate::tasks::TaskId;
use crate::viewer::{Read, Viewer};

/// The viewer that shows the diff there.
pub const RAIL: PaneId = PaneId::MAX - 1;

/// The folder of each group's generated files (`review::generated`), last and closed at first: a name no file has.
const GENERATED: &str = "\0generated";

/// What the user does to it (`side_rail::Act::Review`). In its city a file opens by `Action::CityDiff`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// The city shown, or hidden: then the files and their diffs alone. Remembered.
    City { on: bool },
    /// The files as a tree, or as a list. Remembered.
    Tree { on: bool },
    /// The city over the whole display again.
    Expand,
    /// A file of the list, its uncommitted change (`local`) or its committed one.
    File { path: String, local: bool },
    /// The description of the pull request that shows (`Line::Brief`).
    Brief,
    /// It is read, or no longer.
    BriefDone,
    /// A folder of the tree, by path, closed or open.
    Folder { path: String, local: bool },
    /// A file, or every file under a folder (`folder`), read; or no longer, if all are.
    Done { path: String, folder: bool, local: bool },
    /// The open diff's file, as its change is drawn.
    DoneShown,
    /// Its display's window took the keyboard, or gave it back.
    Keys { on: bool },
    /// The files have it, not the open diff (`rail_rows`); or the diff again.
    Rows { on: bool },
    /// `j`, `k` in the files.
    Row { down: bool },
    /// ↵ there: the row's file or folder opens.
    RowOpen,
    /// Space there: the row's file, or every file of its folder, read; or no longer.
    RowDone,
    /// The list of worktrees and repositories (`rail_places`), open or closed.
    Places { on: bool },
    /// Another checkout there: one of that list.
    Show { path: String },
    /// That pick kept as the workspace changes, or no longer.
    Keep { on: bool },
    /// Who calls the function the caret is in and what it uses, listed in the files' place (`rail_uses`).
    Callers { on: bool },
    /// Its callers, what it uses, or both.
    Links { show: super::rail_uses::Show },
    /// What one commit of the change (`rail_commits`), or of the history, changed alone; none: all of it.
    Commit { id: Option<String> },
    /// The pointer is over that one in a list of them, or left it: the city lights what it changed.
    Point { id: String, on: bool },
    /// The list of them open, or folded.
    Commits { on: bool },
    /// In the whole stack, the heading over a pull request's commits, or over those of none: folded, or open.
    CommitsPr { number: Option<u32> },
}

/// A line of the files, as drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// The description of the pull request that shows, over its files: the first page to read.
    Brief { done: bool },
    /// Over the uncommitted files, and over the committed ones after them: how many, and their lines. With
    /// nothing uncommitted there is none.
    Group { local: bool, files: usize, added: u32, removed: u32 },
    /// Its path (`Step::Folder`), its name as drawn (`crates/app/src`), and its files' lines.
    Folder { path: String, name: String, depth: usize, shut: bool, added: u32, removed: u32, done: bool, local: bool },
    /// Its place in `Model::rail_files`; `dir`: its folder is said too, over it in no tree.
    File { at: usize, depth: usize, done: bool, local: bool, dir: bool },
}

/// What the code backdrop draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// The city, over all of it.
    City,
    /// The files, a diff beside them; `map`: the city, small, over the files.
    Files { map: bool },
}

/// What the shell reads for the open diff: its file, whole path, from which base, and its change as listed
/// (`File::seen`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reads {
    pub path: String,
    pub base: Base,
    pub seen: String,
    /// White space alone is no change (`editor.ignore_whitespace`, `gw`).
    pub spaceless: bool,
}

/// The diff open on it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Open {
    pub(super) root: String,
    /// Of that task's worktree on its machine, not the checkout here (`code_away`).
    away: Option<TaskId>,
    /// From the checkout's top.
    pub(super) path: String,
    /// `Uncommitted`, or `Branch`.
    pub(super) area: Area,
    /// Between a picked strip's commits (`Hunk`) while its change is still this one (`File::seen`).
    pinned: Option<String>,
    /// What that commit alone changed.
    pub(super) commit: Option<String>,
    /// Its pull request's description, or the message of a commit of the history, no file: `path` is its name.
    pub(super) brief: bool,
    /// The change its rows are of; none read yet.
    seen: Option<String>,
    /// What those rows are in is here too (`Action::ViewerOutline`).
    pub(super) outlined: bool,
    /// It came at this step: a function on another line than before may be the same one.
    pub(super) anew: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Reading {
    pub(super) tree: bool,
    pub(super) city: bool,
    pub(super) open: Option<Open>,
    /// `RAIL`, while a diff is open: its file, whole path.
    pub(super) pane: Option<Pane>,
    pub(super) keys: bool,
    /// The closed folders, each with its checkout, and whether of the uncommitted files; `GENERATED`: the open ones.
    shut: BTreeSet<(String, bool, String)>,
    /// The checkouts of the last workspaces that had one, the newest first.
    last: Vec<String>,
    /// The diff that was open of another checkout.
    before: Option<(Open, Viewer)>,
    pub(super) places: super::rail_places::Places,
    pub(super) function: Option<super::rail_uses::Picked>,
    pub(super) links: super::rail_uses::Show,
    /// They are listed.
    pub(super) listed: bool,
    /// The commit picked, of the change of a checkout; and their list folded.
    pub(super) commit: Option<(String, String)>,
    pub(super) commits_shut: bool,
    /// The checkouts' histories read, the last first.
    pub(super) history: Vec<super::rail_history::History>,
    /// The commit picked, when it was picked from the history.
    pub(super) past: Option<crate::review::Commit>,
    /// The commit the pointer is over, of a checkout.
    pub(super) pointed: Option<(String, String)>,
    pub(super) rows: super::rail_rows::Rows,
    /// What was on show of each diff opened, by what its tick would be.
    seen: HashMap<Done, Seen>,
    /// The tours of the changes it showed, by workspace and checkout.
    pub(super) tours: HashMap<(super::spaces::Owner, String), super::tour::Tour>,
    /// The pull requests whose commits are folded, each with its checkout; none: those of none.
    pub(super) prs_shut: BTreeSet<(String, Option<u32>)>,
}

impl Default for Reading {
    fn default() -> Self {
        Reading {
            tree: true,
            city: true,
            open: None,
            pane: None,
            keys: false,
            shut: BTreeSet::new(),
            last: Vec::new(),
            before: None,
            places: Default::default(),
            function: None,
            links: Default::default(),
            listed: false,
            commit: None,
            commits_shut: false,
            history: Vec::new(),
            past: None,
            pointed: None,
            rows: Default::default(),
            seen: HashMap::new(),
            tours: HashMap::new(),
            prs_shut: BTreeSet::new(),
        }
    }
}

fn under(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

/// `file` is under `folder`, or generated under `GENERATED`: in no other folder then.
fn within(file: &File, folder: &str) -> bool {
    match generated(&file.path) {
        true => folder == GENERATED,
        false => under(&file.path, folder),
    }
}

/// Which of a file's changes a diff from `base` is.
fn area_of(base: &Base) -> Area {
    if base.base == UNCOMMITTED { Area::Uncommitted } else { Area::Branch }
}

pub fn area(local: bool) -> Area {
    if local { Area::Uncommitted } else { Area::Branch }
}

fn joined(root: &str, path: &str) -> String {
    format!("{}/{path}", root.trim_end_matches('/'))
}

impl Model {
    /// The front workspace's checkout and its change's files, the uncommitted first; none read yet: none. The
    /// picked commit's alone.
    pub(super) fn rail_change(&self) -> Option<(&str, Vec<(Area, &File)>)> {
        let change = self.city_change(At::Rail)?;
        if let Some(commit) = self.rail_commit() {
            return Some((
                self.empty_folder(At::Rail)?,
                commit.files.iter().map(|file| (Area::Branch, file)).collect(),
            ));
        }
        if change.local_files().is_empty() && !matches!(change.listing, Listing::Read { .. }) {
            return None;
        }
        let local = change.local_files().iter().map(|file| (Area::Uncommitted, file));
        let files = local.chain(change.files().iter().map(|file| (Area::Branch, file)));
        Some((self.empty_folder(At::Rail)?, files.collect()))
    }

    /// Those files, as `Line::File` counts them.
    pub fn rail_files(&self) -> Vec<&File> {
        self.rail_change().into_iter().flat_map(|(_, files)| files).map(|(_, file)| file).collect()
    }

    /// The change to `path` a click on its building opens: what is not committed yet, else what is.
    pub(super) fn rail_area(&self, path: &str) -> Option<Area> {
        Some(self.rail_change()?.1.into_iter().find(|(_, file)| file.path == path)?.0)
    }

    /// Where the diff of one of those starts.
    fn rail_base(&self, area: Area, path: &str) -> Option<Base> {
        if area != Area::Uncommitted {
            return self.base_of(At::Rail, path).map(|(_, base)| base);
        }
        // A picked commit has none.
        let change = self.city_change(At::Rail).filter(|_| self.rail_commit().is_none())?;
        let file = change.local_files().iter().find(|file| file.path == path)?;
        let root = self.empty_folder(At::Rail)?.to_string();
        Some(Base { root, base: UNCOMMITTED.into(), from: file.from.clone(), head: None, layers: Vec::new() })
    }

    /// The checkout whose uncommitted files the shell reads, again and again: the code view's while it is open,
    /// else the one its button counts.
    pub fn rail_local_asked(&self) -> Option<&str> {
        let root = if self.code_open() { self.empty_folder(At::Rail) } else { self.own_folder(At::Rail) };
        // A machine's come with its look (`looks`).
        let root = root.filter(|_| self.code_away().is_none());
        root.filter(|root| self.features.on(crate::features::Feature::SideRail) && self.changes.contains_key(*root))
    }

    /// The shell read them; none: as they were. Another commit is checked out since: the branch's change is
    /// read again.
    pub(super) fn rail_local(&mut self, root: &str, head: Option<String>, files: Option<Vec<File>>, cut: bool) {
        let Some(mut files) = files else {
            // Too much for git to list, say: the commit it could is seen all the same.
            if head.is_some() {
                self.review_head(root, head, false);
            }
            return;
        };
        let Some(change) = self.changes.get_mut(root) else { return };
        let plain = |path: &str| !path.is_empty() && path.split('/').all(crate::explorer::listable);
        files.retain(|file| plain(&file.path));
        files.sort_by(|a, b| a.path.cmp(&b.path));
        files.dedup_by(|a, b| a.path == b.path);
        let cut = cut || files.len() > MAX_FILES;
        files.truncate(MAX_FILES);
        let now = Some((files, cut));
        // Every few seconds, most often the same: a review list that holds the change shares it still.
        if change.local == now && change.local_head == head {
            return;
        }
        let change = std::sync::Arc::make_mut(change);
        change.checked_out(head);
        change.local = now;
        change.relight();
    }

    /// The open diff's file is in the other group alone now (committed since, or another pull request picked):
    /// that is its diff, once no comment is being typed on this one.
    fn settle_rail_area(&mut self) {
        if self.typed_comment(RAIL).is_some() || self.rail_commit().is_some() {
            return;
        }
        let open = self.rail_open().filter(|open| !open.brief);
        let Some((open, change)) = open.zip(self.city_change(At::Rail)) else { return };
        let has = |files: &[File]| files.iter().any(|file| file.path == open.path);
        // Each group once it is read: one still being read has none of its files yet.
        let read = matches!(change.listing, Listing::Read { .. })
            && !change.moved
            && (change.local.is_some() || change.head.is_some());
        let area = match (has(change.local_files()), has(change.files())) {
            (true, false) => Area::Uncommitted,
            (false, true) => Area::Branch,
            _ => return,
        };
        if read && let Some(open) = self.side_rail.reading.open.as_mut() {
            open.area = area;
        }
    }

    /// What the rail's display shows while the workspace on show has no checkout: where the run whose report it
    /// holds worked, or else the last workspace's, its open file and all.
    pub(super) fn rail_kept(&self) -> Option<&str> {
        let last = || self.side_rail.reading.last.iter().find(|path| self.repo_listed(path));
        self.rail_report().or_else(|| last().map(String::as_str))
    }

    /// The listed checkout of the routine's run whose report the tab on show holds.
    pub(super) fn rail_report(&self) -> Option<&str> {
        let run = |id: crate::PaneId| match &self.pane(id)?.kind {
            crate::Kind::Page { page: crate::model::web::Page::Report { task } } => Some(*task),
            crate::Kind::File { path } => {
                let folder = path.strip_suffix("/report.md")?.rsplit('/').next()?;
                self.tasks
                    .list
                    .iter()
                    .find(|t| t.report.is_some() && crate::routines::run_folder(t) == folder)
                    .map(|t| t.id)
            }
            _ => None,
        };
        self.task_worktree(self.focused.into_iter().chain(self.shown_panes()).find_map(run)?)
    }

    /// The rail's display shows the last workspace's checkout: the one on show has none.
    pub fn rail_is_last(&self) -> bool {
        self.rail_picked().is_none() && self.own_folder(At::Rail).is_none() && self.rail_report().is_none()
    }

    /// After every step: the checkout on show first of the last ones, its repository's own folder after it (a
    /// worktree goes once its task is done).
    fn settle_rail_last(&mut self) {
        const LAST: usize = 8;
        let Some(own) = self.own_folder(At::Rail) else { return };
        if self.side_rail.reading.last.first().is_some_and(|last| last == own) {
            return;
        }
        let repo = self.repos.iter().find(|repo| super::worktrees::paths(repo).any(|path| path == own));
        let mut last = vec![own.to_string()];
        last.extend(repo.map(|repo| repo.path.clone()).filter(|path| path != own));
        let before = std::mem::take(&mut self.side_rail.reading.last);
        let before: Vec<_> = before.into_iter().filter(|path| !last.contains(path)).collect();
        last.extend(before);
        last.truncate(LAST);
        self.side_rail.reading.last = last;
    }

    /// Another checkout's diff was opened there meanwhile: this one's is open again, read anew.
    fn settle_rail_open(&mut self) {
        let Some(root) = self.empty_folder(At::Rail).map(String::from) else { return };
        let away = self.code_away();
        let reading = &mut self.side_rail.reading;
        if reading.open.as_ref().is_none_or(|open| open.root != root || open.away != away)
            && let Some((open, mut view)) = reading.before.take_if(|(open, _)| open.root == root && open.away == away)
        {
            view.read = Read::Reading;
            self.rail_set(Open { seen: None, outlined: false, anew: false, ..open }, view);
        }
    }

    /// Its rows' outline came since last asked.
    pub(super) fn rail_outline_anew(&mut self) -> bool {
        self.side_rail.reading.open.as_mut().is_some_and(|open| std::mem::take(&mut open.anew))
    }

    /// `open` in the rail's viewer; another checkout's there stays to come back to.
    fn rail_set(&mut self, open: Open, mut view: Viewer) {
        view.there = open.away.is_some() && open.commit.is_none();
        let kind = Kind::File { path: joined(&open.root, &open.path) };
        let was = self.viewers.insert(RAIL, view);
        let reading = &mut self.side_rail.reading;
        if let Some(was) =
            reading.open.take().zip(was).filter(|(was, _)| (&was.root, was.away) != (&open.root, open.away))
        {
            reading.before = Some(was);
        }
        reading.pane = Some(Pane { id: RAIL, kind, cwd: None, fit: None, owned: false });
        (reading.open, reading.function) = (Some(open), None);
        // A comment being written on the file before ends with it.
        self.inline_input.take_if(|input| matches!(input, InlineInput::Comment { pane: RAIL, .. }));
    }

    /// The rail's diff has the keyboard, and shows.
    pub fn rail_keys(&self) -> bool {
        let reading = &self.side_rail.reading;
        (reading.keys || self.code_reads()) && !reading.rows.on && self.rail_open().is_some()
    }

    /// A comment on its diff is being typed.
    pub fn rail_writing(&self) -> bool {
        self.rail_keys() && matches!(self.inline_input, Some(InlineInput::Comment { pane: RAIL, .. }))
    }

    /// The comment being typed on its diff is not kept.
    pub(super) fn rail_write_end(&mut self, effects: &mut Vec<Effect>) {
        let there = |input: &mut InlineInput| matches!(input, InlineInput::Comment { pane: RAIL, .. });
        if self.inline_input.take_if(there).is_some() {
            self.settle_editor(effects);
        }
    }

    /// The files are drawn as a tree.
    pub fn rail_tree(&self) -> bool {
        self.side_rail.reading.tree
    }

    pub(super) fn rail_open(&self) -> Option<&Open> {
        self.code_open().then_some(())?;
        let root = self.empty_folder(At::Rail)?;
        self.side_rail.reading.open.as_ref().filter(|open| open.root == root && open.away == self.code_away())
    }

    /// The diff open on the rail's display: its file, from the checkout's top, and its view.
    pub fn rail_diff(&self) -> Option<(&str, &Viewer)> {
        self.rail_open().and_then(|open| Some((open.path.as_str(), self.viewer(RAIL)?)))
    }

    /// What the backdrop draws, while it is open over a checkout.
    pub fn rail_page(&self) -> Option<Page> {
        self.code_open().then_some(())?;
        self.empty_folder(At::Rail)?;
        let city = self.side_rail.reading.city;
        Some(if city && self.rail_open().is_none() { Page::City } else { Page::Files { map: city } })
    }

    /// A file's change now, as listed.
    fn rail_seen(&self, area: Area, path: &str) -> String {
        self.rail_listed(area, path).map(|file| file.seen.clone()).unwrap_or_default()
    }

    fn rail_listed(&self, area: Area, path: &str) -> Option<&File> {
        let (_, files) = self.rail_change()?;
        files.into_iter().find(|(of, file)| *of == area && file.path == path).map(|(_, file)| file)
    }

    /// The open diff's file as listed: its uncommitted change and its branch's may differ.
    pub fn rail_shown_file(&self) -> Option<&File> {
        self.rail_open().filter(|open| !open.brief).and_then(|open| self.rail_listed(open.area, &open.path))
    }

    /// What the shell is to read for that diff: another once the change moved, and it is read again.
    pub fn rail_reads(&self) -> Option<Reads> {
        let open = self.rail_open().filter(|open| !open.brief)?;
        // Another pull request picked: this one's stays on show until that is read.
        if self.change_pick(&open.root).is_some_and(|pick| pick.fresh) {
            return None;
        }
        // Another commit picked, or its own no more: it follows (`settle_rail_commit`).
        if open.commit.as_ref() != self.rail_commit().map(|commit| &commit.id) {
            return None;
        }
        let seen = self.rail_seen(open.area, &open.path);
        let pinned = open.pinned.as_ref() == Some(&seen);
        let now = self.rail_base(open.area, &open.path).filter(|_| !pinned);
        // Not uncommitted any more: it stays while a comment is typed on it, or until its commit is read.
        if now.is_none() && !pinned && open.area == Area::Uncommitted {
            let moved = self.city_change(At::Rail).is_some_and(|change| change.moved);
            if moved || self.typed_comment(RAIL).is_some() {
                return None;
            }
        }
        let mut base = now.clone().or(self.viewer(RAIL)?.base.clone())?;
        // Not changed any more on its machine: as it is there now.
        if now.is_none() && !pinned && self.viewer(RAIL)?.there {
            base.head = self.city_change(At::Rail)?.head.clone();
        }
        Some(Reads { path: joined(&open.root, &open.path), base, seen, spaceless: self.whitespace_ignored() })
    }

    /// What `rail_reads` would be with file `path` opened: read ahead of the click.
    pub fn rail_reads_of(&self, area: Area, path: &str) -> Option<Reads> {
        let base = self.rail_base(area, path)?;
        let (seen, spaceless) = (self.rail_seen(area, path), self.whitespace_ignored());
        Some(Reads { path: joined(&base.root, path), base, seen, spaceless })
    }

    /// The whole change as listed, as a number: a diff's moved code is found over all of it.
    pub fn rail_change_id(&self) -> u64 {
        let mut hasher = std::hash::DefaultHasher::new();
        for (area, file) in self.rail_change().into_iter().flat_map(|(_, files)| files) {
            (area, &file.path, &file.seen).hash(&mut hasher);
        }
        hasher.finish()
    }

    /// Each group's files as listed, whatever is closed: a tree's lines, or in reading order (`review::order`), the
    /// biggest change of a folder first and a test after its code; and its generated ones in `GENERATED`, last.
    fn rail_groups(&self, files: &[(Area, &File)]) -> Vec<(Area, Vec<Tree>)> {
        let group = |area: Area| {
            let of: Vec<usize> = (0..files.len()).filter(|at| files[*at].0 == area).collect();
            let (code, made) = order(&of.iter().map(|at| files[*at].1).collect::<Vec<_>>());
            let code: Vec<usize> = code.into_iter().flat_map(|(_, ats)| ats).map(|at| of[at]).collect();
            let mut lines: Vec<Tree> = if self.side_rail.reading.tree {
                let paths: Vec<&str> = code.iter().map(|at| files[*at].1.path.as_str()).collect();
                let line = |line| match line {
                    Tree::File { at, depth } => Tree::File { at: code[at], depth },
                    folder => folder,
                };
                tree(&paths).into_iter().map(line).collect()
            } else {
                code.into_iter().map(|at| Tree::File { at, depth: 0 }).collect()
            };
            lines.extend((!made.is_empty()).then(|| Tree::Folder { name: GENERATED.into(), depth: 0 }));
            lines.extend(made.into_iter().map(|at| Tree::File { at: of[at], depth: 1 }));
            (area, lines)
        };
        [Area::Uncommitted, Area::Branch].map(group).into_iter().filter(|(_, lines)| !lines.is_empty()).collect()
    }

    /// The change's files as listed there, whatever is closed.
    fn rail_order(&self, files: &[(Area, &File)]) -> Vec<usize> {
        let at = |line| if let Tree::File { at, .. } = line { Some(at) } else { None };
        self.rail_groups(files).into_iter().flat_map(|(_, lines)| lines).filter_map(at).collect()
    }

    /// Whether folder `path` is closed; `GENERATED` until it is opened.
    fn rail_shut(&self, root: &str, local: bool, path: &str) -> bool {
        self.side_rail.reading.shut.contains(&(root.to_string(), local, path.to_string())) != (path == GENERATED)
    }

    /// `file` is still to be read: not one a tool wrote, unless those are open.
    fn rail_unread(&self, root: &str, area: Area, file: &File) -> bool {
        (self.rail_past().is_some() || !self.done.contains(&Self::rail_tick(root, area, file)))
            && !self.rail_tucked(root, area, file)
    }

    /// A generated file, those folded away.
    fn rail_tucked(&self, root: &str, area: Area, file: &File) -> bool {
        generated(&file.path) && self.rail_shut(root, area == Area::Uncommitted, GENERATED)
    }

    /// The file after the open one not read yet, round from the end to the start, or with none open the first with
    /// lines: most likely the next.
    pub fn rail_next(&self) -> Option<(Area, &str)> {
        let (open, (root, files)) = (self.rail_open(), self.rail_change()?);
        let mut order: Vec<_> = self.rail_order(&files).into_iter().map(|at| files[at]).collect();
        // One no longer of the change: from the first.
        let open_file = open.filter(|open| !open.brief);
        let here =
            |(area, file): &(Area, &File)| open_file.is_some_and(|of| (*area, &file.path) == (of.area, &of.path));
        if let Some(at) = order.iter().position(here) {
            order.rotate_left(at);
            order.remove(0);
        }
        let lines = |file: &File| open.is_some() || !file.binary && file.added + file.removed > 0;
        order
            .into_iter()
            .find(|(area, file)| lines(file) && self.rail_unread(root, *area, file))
            .map(|(area, file)| (area, file.path.as_str()))
    }

    /// `]f` or `[f` in the open diff: the next or previous file's, as listed, the pull request's description before
    /// the first; at the end, none. From one no longer of the change, the first or last.
    pub(super) fn rail_file_step(&mut self, forward: bool) {
        let Some((open, (_, files))) = self.rail_open().zip(self.rail_change()) else { return };
        let order = self.rail_order(&files);
        let here = |at: &usize| !open.brief && (files[*at].0, &files[*at].1.path) == (open.area, &open.path);
        let at = order.iter().position(here);
        if !forward && (open.brief || at == Some(0)) {
            return self.rail_brief_open();
        }
        let next = match at {
            Some(at) => at.checked_add_signed(if forward { 1 } else { -1 }).and_then(|at| order.get(at)),
            None if forward => order.first(),
            None => order.last(),
        };
        if let Some((area, path)) = next.map(|at| (files[*at].0, files[*at].1.path.clone())) {
            self.rail_file(area, &path, None);
        }
    }

    fn rail_shown_tick(&self) -> Option<Done> {
        let open = self.rail_open()?;
        if open.brief {
            let drawn = matches!(self.viewer(RAIL)?.read, Read::Shown { .. });
            return self.brief_tick(&open.root).filter(|_| drawn && open.commit.is_none());
        }
        // The history is not reviewed: nothing of it is ticked.
        if self.rail_past().is_some() {
            return None;
        }
        Some((open.root.clone(), open.area, open.path.clone(), open.seen.clone()?))
    }

    /// Its view was still for a moment: the changed rows on show in it were seen. One strip's commits alone: not the
    /// file's.
    pub(super) fn rail_rested(&mut self) {
        let whole = self.rail_open().is_some_and(|open| !open.brief && open.pinned.is_none());
        let Some((tick, view)) = self.rail_shown_tick().filter(|_| whole).zip(self.viewer(RAIL)) else { return };
        let (changes, rows) = (view.changes(), view.rows_shown());
        self.side_rail.reading.seen.entry(tick.clone()).or_default().rest(tick.3, changes, rows);
    }

    /// Each change of the open diff, whether it was on show. None of one strip's commits alone.
    pub fn rail_seen_changes(&self) -> Vec<bool> {
        let whole = self.rail_open().filter(|open| open.pinned.is_none()).and_then(|_| self.viewer(RAIL));
        let changes = whole.map(Viewer::changes).unwrap_or_default();
        let seen = self.rail_shown_tick().and_then(|tick| self.side_rail.reading.seen.get(&tick));
        seen.filter(|seen| seen.changes == changes).map_or(vec![false; changes.len()], Seen::whole)
    }

    /// What there is to read, as listed: the description, then each file (`row`, its place in `rail_files`), generated
    /// ones only while they are open; and how many of `rail_files`, the first, are not committed.
    pub fn rail_pages(&self) -> (usize, Vec<Sheet>) {
        let Some((root, files)) = self.rail_change().filter(|_| self.rail_past().is_none()) else {
            return Default::default();
        };
        let brief = self.rail_brief().map(|_| Sheet::brief(0, self.brief_done(root)));
        let page = |at: usize| {
            let (area, file) = files[at];
            let tick = Self::rail_tick(root, area, file);
            let seen = self.side_rail.reading.seen.get(&tick);
            (!self.rail_tucked(root, area, file)).then(|| Sheet::file(at, file, self.done.contains(&tick), seen))
        };
        let locals = files.iter().filter(|(area, _)| *area == Area::Uncommitted).count();
        (locals, brief.into_iter().chain(self.rail_order(&files).into_iter().filter_map(page)).collect())
    }

    /// The same, while its rows are the change as listed now: moved since, they are read again first.
    fn rail_shown_now(&self) -> Option<Done> {
        let brief = self.rail_brief_shown();
        self.rail_shown_tick().filter(|(_, area, path, seen)| brief || self.rail_seen(*area, path) == *seen)
    }

    /// Space in the open diff: its file is read, and on to the next not read yet (`rail_next`). It never clears one.
    /// Not drawn yet, or not as listed now: it waits. Its change gone, or one strip's commits alone: on, nothing read.
    pub(super) fn rail_reads_on(&mut self) {
        let Some((open, view)) = self.rail_open().zip(self.viewer(RAIL)) else { return };
        if open.brief {
            // Its words came and are not drawn yet: it waits. None came: on.
            match self.rail_shown_tick() {
                Some(tick) => drop(self.done.insert(tick)),
                None if view.read == Read::Reading
                    && open.commit.is_none()
                    && self.brief_tick(&open.root).is_some() =>
                {
                    return;
                }
                None => {}
            }
        } else if self.rail_marks() {
            let drawn = !matches!(view.read, Read::Reading | Read::Unreadable | Read::Missing);
            let Some(tick) = self.rail_shown_now().filter(|_| drawn) else { return };
            self.done.insert(tick);
        }
        if let Some((area, path)) = self.rail_next().map(|(area, path)| (area, path.to_string())) {
            self.rail_file(area, &path, None);
        } else if self.rail_brief_left() {
            self.rail_brief_open();
        }
    }

    /// Space marks the open page read: not one no longer of the change, nor one strip's commits alone.
    pub fn rail_marks(&self) -> bool {
        let Some((open, view)) = self.rail_open().zip(self.viewer(RAIL)) else { return false };
        let whole = self.rail_base(open.area, &open.path);
        self.rail_past().is_none() && (open.brief || whole.is_some() && (open.pinned.is_none() || view.base == whole))
    }

    fn rail_brief_left(&self) -> bool {
        self.rail_brief().is_some() && self.rail_change().is_some_and(|(root, _)| !self.brief_done(root))
    }

    /// The page Space goes on to: the next file not read (`rail_next`), else the description if it is another.
    pub fn rail_next_page(&self) -> Option<&str> {
        let brief = || (self.rail_brief_left() && !self.rail_brief_shown()).then_some(BRIEF_NAME);
        self.rail_next().map(|(_, path)| path).or_else(brief)
    }

    /// The pull request whose description is the first page of what is listed there: the one that shows, its change
    /// whole and with a file.
    pub(super) fn rail_brief(&self) -> Option<super::pr_comments::Of> {
        self.code_open().then_some(())?;
        let (root, files) = self.rail_change().filter(|_| self.rail_commit().is_none())?;
        // The checkout's here: none of a machine's.
        self.review_pr(root).filter(|_| !files.is_empty() && self.code_away().is_none())
    }

    /// The open page is that description.
    pub fn rail_brief_shown(&self) -> bool {
        self.rail_open().is_some_and(|open| open.brief)
    }

    /// Its first page: the pull request's description, or the message of the commit of the history being read.
    pub(super) fn rail_brief_open(&mut self) {
        let past = self.rail_past().map(|commit| commit.id.clone());
        let root = match &past {
            Some(_) => self.empty_folder(At::Rail).map(String::from),
            None => self.rail_brief().map(|of| of.root),
        };
        let Some(root) = root else { return };
        if self.rail_open().is_some_and(|open| open.brief && open.commit == past) {
            return;
        }
        // Its words' record comes in `settle_briefs`.
        let base = Base { root: root.clone(), base: BRIEF.into(), head: past.clone(), ..Default::default() };
        let view = Viewer::brief(None, base);
        let (path, area) = (BRIEF_NAME.to_string(), Area::Branch);
        self.rail_set(
            Open {
                root,
                away: None,
                path,
                area,
                pinned: None,
                commit: past,
                brief: true,
                seen: None,
                outlined: false,
                anew: false,
            },
            view,
        );
    }

    /// The open diff, as drawn, is read.
    pub fn rail_shown_done(&self) -> bool {
        self.rail_shown_tick().is_some_and(|tick| self.done.contains(&tick))
    }

    fn rail_tick(root: &str, area: Area, file: &File) -> Done {
        (root.to_string(), area, file.path.clone(), file.seen.clone())
    }

    /// The change's files as drawn, top first: with some not committed, each group under its heading.
    pub fn rail_lines(&self) -> Vec<Line> {
        let Some((root, files)) = self.rail_change() else { return Vec::new() };
        let past = self.rail_past().is_some();
        let ticked = |(area, file): &(Area, &File)| !past && self.done.contains(&Self::rail_tick(root, *area, file));
        let done: Vec<bool> = files.iter().map(ticked).collect();
        let reading = &self.side_rail.reading;
        let groups = files.first().is_some_and(|(area, _)| *area == Area::Uncommitted);
        let heading = |of: Area| {
            let group = || files.iter().filter(|(area, _)| *area == of).map(|(_, file)| file);
            let sum = |lines: fn(&File) -> u32| group().fold(0u32, |sum, file| sum.saturating_add(lines(file)));
            let (added, removed) = (sum(|file| file.added), sum(|file| file.removed));
            Line::Group { local: of == Area::Uncommitted, files: group().count(), added, removed }
        };
        // Each folder's files together: their lines, whether all are read, and how many.
        let mut sums: HashMap<(Area, &str), (u32, u32, bool, usize)> = HashMap::new();
        for ((area, file), done) in files.iter().zip(&done) {
            let folders = file.path.match_indices('/').map(|(at, _)| &file.path[..at]);
            let made = generated(&file.path);
            for folder in folders.filter(|_| !made).chain(made.then_some(GENERATED)) {
                let (added, removed, all, count) = sums.entry((*area, folder)).or_insert((0, 0, true, 0));
                (*added, *removed) = (added.saturating_add(file.added), removed.saturating_add(file.removed));
                (*all, *count) = (*all & done, *count + 1);
            }
        }
        let brief = past.then_some(false).or_else(|| self.rail_brief().map(|_| self.brief_done(root)));
        let mut lines: Vec<Line> = brief.map(|done| Line::Brief { done }).into_iter().collect();
        for (area, shape) in self.rail_groups(&files) {
            let local = area == Area::Uncommitted;
            lines.extend(groups.then(|| heading(area)));
            // The folders a line is in, their whole paths; and how deep the closed one it is under is.
            let (mut within, mut hidden): (Vec<String>, Option<usize>) = (Vec::new(), None);
            for line in shape {
                let (Tree::Folder { depth, .. } | Tree::File { depth, .. }) = line;
                if hidden.is_some_and(|shut| depth > shut) {
                    continue;
                }
                hidden = None;
                lines.push(match line {
                    Tree::File { at, depth } => {
                        let dir = !reading.tree || generated(&files[at].1.path);
                        Line::File { at, depth, done: done[at], local, dir }
                    }
                    Tree::Folder { name, depth } => {
                        within.truncate(depth);
                        let path = within.last().map_or(name.clone(), |over| format!("{over}/{name}"));
                        within.push(path.clone());
                        let shut = self.rail_shut(root, local, &path);
                        hidden = shut.then_some(depth);
                        let (added, removed, done, count) =
                            sums.get(&(area, path.as_str())).copied().unwrap_or_default();
                        let name = if path == GENERATED { format!("{count} generated") } else { name };
                        Line::Folder { path, name, depth, shut, added, removed, done, local }
                    }
                });
            }
        }
        lines
    }

    /// The open diff is its file's uncommitted change.
    pub fn rail_is_local(&self) -> bool {
        self.rail_open().is_some_and(|open| open.area == Area::Uncommitted)
    }

    /// How many of the change's files are read.
    pub fn rail_done(&self) -> usize {
        let Some((root, files)) = self.rail_change() else { return 0 };
        files.iter().filter(|(area, file)| self.done.contains(&Self::rail_tick(root, *area, file))).count()
    }

    /// The user's click on a file of the change, in the files or the city there.
    pub(super) fn rail_file(&mut self, area: Area, id: &str, hunk: Option<Hunk>) {
        let Some(base) = self.rail_base(area, id) else { return };
        let root = base.root.clone();
        // A strip drawn before the commit was picked is of others.
        let hunk = hunk.filter(|hunk| {
            let of = |commit: &crate::review::Commit| (&hunk.base, &hunk.head) == (&commit.parent, &commit.id);
            self.rail_commit().is_none_or(of)
        });
        let mut view = Viewer::diff(id, None, Some(base));
        let pinned = hunk.is_some_and(|hunk| view.pin(hunk)).then(|| self.rail_seen(area, id));
        let (commit, away) = (self.rail_commit().map(|commit| commit.id.clone()), self.code_away());
        // Clicked again, it stays where it is.
        let same = |open: &Open| {
            pinned.is_none()
                && open.pinned.is_none()
                && !open.brief
                && (open.area, open.path.as_str(), &open.commit) == (area, id, &commit)
        };
        if !self.rail_open().is_some_and(same) {
            self.rail_set(
                Open {
                    root,
                    away,
                    path: id.to_string(),
                    area,
                    pinned,
                    commit,
                    brief: false,
                    seen: None,
                    outlined: false,
                    anew: false,
                },
                view,
            );
        }
    }

    /// After every step: the city hidden and no file open there, the first not read is, else the first; in a
    /// closed folder too.
    pub(super) fn settle_rail(&mut self, effects: &mut Vec<Effect>) {
        self.settle_rail_last();
        self.settle_rail_places();
        self.settle_rail_open();
        self.settle_rail_commit();
        self.settle_rail_area();
        // Its display gone, or another checkout there: no key goes to a comment nobody sees.
        if self.rail_open().is_none() {
            self.rail_write_end(effects);
        }
        self.settle_rail_function();
        if self.side_rail.reading.city || !self.code_open() || self.rail_open().is_some() {
            return;
        }
        self.rail_file_first();
    }

    /// Another pull request's change came: the open file not in it, its first not read is open instead; with no
    /// file in it, none.
    pub(super) fn rail_follow(&mut self, root: &str) {
        // Its description follows it by itself (`settle_briefs`).
        let stays = self.rail_brief().is_some();
        let open = self.rail_open().filter(|open| open.root == root && !(open.brief && stays));
        let open = open.map(|open| (open.path.clone(), open.brief));
        let Some(((path, brief), (_, files))) = open.zip(self.rail_change()) else { return };
        if files.is_empty() {
            self.side_rail.reading.open = None;
        } else if brief || !files.iter().any(|(_, file)| file.path == path) {
            self.rail_file_first();
        }
    }

    pub(super) fn rail_file_first(&mut self) {
        let Some((root, files)) = self.rail_change() else { return };
        let order = self.rail_order(&files);
        let unread = |at: &&usize| self.rail_unread(root, files[**at].0, files[**at].1);
        // All read: the first of the code. Of nothing but generated files, the first of those.
        let code = |at: &&usize| !generated(&files[**at].1.path);
        let first = order
            .iter()
            .find(unread)
            .or_else(|| order.iter().find(code))
            .or(order.first())
            .map(|at| (files[*at].0, files[*at].1.path.clone()));
        if let Some((area, path)) = first {
            self.rail_file(area, &path, None);
        }
    }

    /// The shell read the open diff. Its change moved meanwhile: not taken, it is read again.
    pub(super) fn rail_read(&mut self, of: Reads, read: Read) {
        if self.rail_reads().as_ref() != Some(&of) {
            return;
        }
        let Some(open) = self.side_rail.reading.open.as_mut() else { return };
        open.pinned = open.pinned.take().filter(|seen| *seen == of.seen);
        (open.seen, open.outlined) = (Some(of.seen), false);
        if let Some(view) = self.viewers.get_mut(&RAIL) {
            view.base = Some(of.base);
        }
        self.viewer_read(RAIL, &of.path, read);
        // Its changes are others now (white space hidden): none of them seen. One strip's say nothing of the file's.
        let whole = self.rail_open().is_some_and(|open| open.pinned.is_none());
        if let Some((tick, view)) = self.rail_shown_tick().filter(|_| whole).zip(self.viewer(RAIL)) {
            let changes = view.changes();
            self.side_rail.reading.seen.retain(|of, seen| *of != tick || seen.changes == changes);
        }
    }

    /// What the open diff's rows are in came.
    pub(super) fn rail_outlined(&mut self) {
        if let Some(open) = &mut self.side_rail.reading.open {
            (open.outlined, open.anew) = (true, true);
        }
    }

    /// `go` to the half of a move `to` in file `file` of the checkout (`from`: its own rename, never this one's):
    /// that file's diff, between the same commits.
    pub(super) fn rail_moved(&mut self, file: &str, from: Option<String>, to: (u32, bool)) {
        if self.rail_turn(file, from)
            && let Some(view) = self.viewers.get_mut(&RAIL)
        {
            view.start_move = Some(to);
        }
    }

    /// File `path` is of the change listed there.
    pub(super) fn rail_lists(&self, path: &str) -> bool {
        self.rail_change().is_some_and(|(root, files)| files.iter().any(|(_, file)| path == joined(root, &file.path)))
    }

    /// The diff of file `file` of the checkout there, between the same commits as the open one's.
    pub(super) fn rail_turn(&mut self, file: &str, from: Option<String>) -> bool {
        let Some(open) = self.rail_open() else { return false };
        let (root, pinned, commit) = (open.root.clone(), open.pinned.is_some(), open.commit.clone());
        let rel = file.strip_prefix(root.trim_end_matches('/'));
        let rel = rel.and_then(|rel| rel.strip_prefix('/')).map(String::from);
        let Some((path, base)) = rel.zip(self.viewer(RAIL).and_then(|view| view.base.clone())) else { return false };
        let area = area_of(&base);
        let from = from.or_else(|| self.rail_base(area, &path)?.from);
        let view = Viewer::diff(&path, None, Some(Base { from, ..base }));
        let pinned = pinned.then(|| self.rail_seen(area, &path));
        self.rail_set(
            Open {
                root,
                away: self.code_away(),
                path,
                area,
                pinned,
                commit,
                brief: false,
                seen: None,
                outlined: false,
                anew: false,
            },
            view,
        );
        true
    }

    pub(super) fn rail_step(&mut self, step: Step, effects: &mut Vec<Effect>) {
        // These with no checkout there too.
        let step = match step {
            Step::Places { on } => return self.rail_places_open(on),
            Step::Show { path } => return self.rail_show(path),
            Step::Keep { on } => return self.rail_keep(on),
            Step::Keys { on } => return self.rail_keys_told(on, effects),
            step => step,
        };
        let Some(root) = self.rail_page().and_then(|_| self.empty_folder(At::Rail)).map(String::from) else { return };
        match step {
            Step::Places { .. } | Step::Show { .. } | Step::Keep { .. } | Step::Keys { .. } => {}
            Step::Callers { on } => self.rail_callers(on),
            Step::Links { show } => self.side_rail.reading.links = show,
            Step::Commit { id } => self.rail_commit_pick(id, effects),
            Step::Point { id, on } => {
                // Onto the next row before off the last: that leaves the next one's.
                let pointed = &mut self.side_rail.reading.pointed;
                match on {
                    true => *pointed = Some((root, id)),
                    false => drop(pointed.take_if(|(_, at)| *at == id)),
                }
            }
            Step::Commits { on } => self.side_rail.reading.commits_shut = !on,
            Step::CommitsPr { number } => self.rail_commits_fold(root, number),
            Step::City { on } | Step::Tree { on } => {
                let reading = &mut self.side_rail.reading;
                let kept = if matches!(step, Step::City { .. }) { &mut reading.city } else { &mut reading.tree };
                if std::mem::replace(kept, on) != on {
                    effects.push(Effect::SaveRailReading { tree: reading.tree, city: reading.city });
                }
            }
            Step::Expand => {
                if self.side_rail.reading.city {
                    let reading = &mut self.side_rail.reading;
                    // Its files keep it, if it came by them.
                    (reading.open, reading.pane, reading.keys) = (None, None, reading.keys && reading.rows.back);
                }
            }
            Step::File { path, local } => {
                self.rail_rows_clicked();
                self.rail_file(area(local), &path, None)
            }
            Step::Rows { on: true } => self.rail_rows_start(),
            Step::Rows { on: false } => self.rail_rows_clicked(),
            Step::Row { down } => self.rail_row_move(down),
            Step::RowOpen => self.rail_row_open(effects),
            Step::RowDone => self.rail_row_done(effects),
            Step::Brief => {
                self.rail_rows_clicked();
                self.rail_brief_open()
            }
            Step::BriefDone => {
                if let Some(tick) = self.rail_brief().and_then(|_| self.brief_tick(&root)) {
                    self.turn_done(tick);
                }
            }
            Step::Folder { path, local } => {
                let known = |line: &Line| matches!(line, Line::Folder { path: of, local: group, .. } if (of, *group) == (&path, local));
                if self.rail_lines().iter().any(known) {
                    let folder = (root, local, path);
                    let shut = &mut self.side_rail.reading.shut;
                    if !shut.remove(&folder) {
                        shut.insert(folder);
                    }
                }
            }
            // The history is not reviewed.
            Step::Done { .. } if self.rail_past().is_some() => {}
            Step::Done { path, folder, local } => {
                let Some((_, files)) = self.rail_change() else { return };
                let of = files.iter().filter(|(of, _)| *of == area(local)).map(|(_, file)| file);
                let of = of.filter(|file| if folder { within(file, &path) } else { file.path == path });
                let ticks: Vec<Done> = of.map(|file| Self::rail_tick(&root, area(local), file)).collect();
                let all = ticks.iter().all(|tick| self.done.contains(tick));
                for tick in ticks {
                    if self.done.contains(&tick) == all {
                        self.turn_done(tick);
                    }
                }
            }
            Step::DoneShown => {
                if let Some(tick) = self.rail_shown_now() {
                    self.turn_done(tick);
                }
            }
        }
    }

    /// The code view's window has the keyboard, or no longer; a checkout there or not.
    pub(super) fn rail_keys_told(&mut self, on: bool, effects: &mut Vec<Effect>) {
        // Here it has them while nothing over it does (`code_reads`).
        if self.code_here() {
            if on && !self.rail_writing() {
                self.code_keys(effects);
            }
            return;
        }
        // A comment there ends as the keyboard goes to ottospace's window, as one in a pane does.
        if !on {
            self.rail_write_end(effects);
            self.rail_rows_end();
        }
        self.side_rail.reading.keys = on;
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::model::diff_comments::DiffComment;
    use crate::model::rail_commits::CommitLine;
    use crate::model::side_rail::Act;
    use crate::model::{Action, Origin};
    use crate::review::Status;

    pub(in crate::model) const APP: &str = "/code/app";

    pub(in crate::model) fn file(path: &str) -> File {
        let (path, from) = (path.to_string(), None);
        File {
            path,
            from,
            status: Status::Modified,
            added: 3,
            removed: 1,
            commits: 0,
            seen: "1".into(),
            binary: false,
            kept: false,
        }
    }

    pub(in crate::model) fn listed(m: &mut Model, files: Vec<File>) {
        let (root, base) = (APP.to_string(), Some("main".to_string()));
        let asked = m.changes_asked().iter().find(|(of, ..)| *of == APP).map(|(_, bases, _)| bases.to_vec());
        let asked = asked.expect("the backdrop asks its checkout's change");
        // As the shell does, the commit it was read at first.
        let head = m.changes[APP].local_head.clone().or(Some("1".into()));
        m.update(Action::ReviewHead { root: root.clone(), head, listed: true }.sent_by(Origin::System));
        let read = Action::ReviewListed { root, asked, base, files: Some(files), cut: false, head: None };
        m.update(read.sent_by(Origin::System));
    }

    /// The code backdrop open over `/code/app`, on the display ottospace is not on.
    pub(in crate::model) fn reading() -> Model {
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

    #[test]
    fn a_city_that_does_not_show_the_change_leaves_its_files_listed() {
        let mut m = reading();
        let lines = m.rail_lines().len();
        let layers = m.city_layers.picked(crate::city_layers::Pick::Changes);
        m.update(Action::CityLayers { layers }.sent_by(Origin::User));
        assert!(m.city_at(At::Rail).is_some_and(|city| city.changes.is_empty()));
        let files = m.city_change(At::Rail).unwrap().files();
        assert_eq!((files.len(), m.rail_lines().len()), (4, lines));
        open(&mut m, "z.md");
        assert_eq!(m.rail_diff().map(|(path, _)| path), Some("z.md"));
    }

    pub(in crate::model) fn step(m: &mut Model, step: Step) -> Vec<Effect> {
        m.update(Action::SideRail(Act::Review(step)).sent_by(Origin::User))
    }

    pub(in crate::model) fn open(m: &mut Model, id: &str) {
        m.update(Action::CityDiff { at: At::Rail, id: id.into(), hunk: None }.sent_by(Origin::User));
    }

    fn read(m: &mut Model, of: Reads, read: Read) -> Vec<Effect> {
        m.update(Action::SideRail(Act::Read { of, read }).sent_by(Origin::System))
    }

    fn window_keys(m: &mut Model, on: bool) {
        m.update(Action::SideRail(Act::Review(Step::Keys { on })).sent_by(Origin::System));
    }

    /// ⌃⌘C, as the shell sends it: the key's own step, then its files' keyboard.
    fn code_key(m: &mut Model) {
        let act = m.code_key();
        m.update(Action::SideRail(act).sent_by(Origin::User));
        if m.code_open() {
            step(m, Step::Rows { on: true });
            window_keys(m, true);
        }
    }

    /// The row the keyboard is on, as its folder's or file's path.
    fn row(m: &Model) -> Option<String> {
        let lines = m.rail_lines();
        Some(match &lines[m.rail_row(&lines)?] {
            Line::Folder { path, .. } => path.clone(),
            Line::File { at, .. } => m.rail_files()[*at].path.clone(),
            Line::Group { .. } => "a heading".into(),
            Line::Brief { .. } => "the brief".into(),
        })
    }

    #[test]
    fn its_files_are_gone_through_and_opened_by_keys() {
        let mut m = reading();
        assert_eq!((m.code_key(), row(&m)), (Act::Review(Step::Rows { on: true }), None), "in sight, without the keys");
        code_key(&mut m);
        assert_eq!((m.code_key(), row(&m).as_deref()), (Act::Code, Some("crates/app/src/a.rs")), "with them it closes");
        (0..9).for_each(|_| drop(step(&mut m, Step::Row { down: false })));
        assert_eq!(row(&m).as_deref(), Some("crates/app"), "no further up");
        // A folder folds and unfolds where it is.
        step(&mut m, Step::Row { down: true });
        assert_eq!(row(&m).as_deref(), Some("crates/app/src"));
        let whole = m.rail_lines().len();
        step(&mut m, Step::RowOpen);
        assert_eq!((m.rail_lines().len(), row(&m).as_deref()), (whole - 2, Some("crates/app/src")));
        step(&mut m, Step::RowOpen);
        // A file: its diff has the keyboard, Esc gives it back to its row.
        step(&mut m, Step::Row { down: true });
        step(&mut m, Step::Row { down: true });
        assert_eq!(m.rail_escape(), None);
        step(&mut m, Step::RowOpen);
        assert_eq!((m.rail_diff().map(|(path, _)| path), m.rail_keys()), (Some("crates/app/src/b.rs"), true));
        assert_eq!(row(&m), None);
        let back = m.rail_escape().expect("to its row");
        m.update(Action::SideRail(back).sent_by(Origin::User));
        assert_eq!((row(&m).as_deref(), m.rail_keys(), m.rail_escape()), (Some("crates/app/src/b.rs"), false, None));
        (0..9).for_each(|_| drop(step(&mut m, Step::Row { down: true })));
        assert_eq!(row(&m).as_deref(), Some("z.md"), "no further down");
        // Given back and taken again, it is on the row it was, not the open file's.
        window_keys(&mut m, false);
        assert_eq!(row(&m), None);
        code_key(&mut m);
        assert_eq!(row(&m).as_deref(), Some("z.md"));
        // A click's Esc is not theirs: on a file, in the city, in the diff (the callers listed or not).
        let file = Step::File { path: "z.md".into(), local: false };
        for click in [Some(file), None] {
            step(&mut m, Step::Rows { on: true });
            step(&mut m, Step::Callers { on: true });
            match click {
                Some(click) => drop(step(&mut m, click)),
                None => open(&mut m, "z.md"),
            }
            assert_eq!((m.rail_keys(), m.rail_escape(), m.rail_rows_came()), (true, None, false));
        }
        step(&mut m, Step::Rows { on: true });
        step(&mut m, Step::Places { on: true });
        step(&mut m, Step::Rows { on: false });
        assert_eq!((m.rail_keys(), m.rail_escape()), (true, None));
    }

    #[test]
    fn with_no_checkout_the_key_closes_it_all_the_same() {
        let mut m = reading();
        m.update(Action::SetRepos { repos: vec![] }.sent_by(Origin::System));
        m.side_rail.reading.last.clear();
        let mut m = Model { side_rail: m.side_rail.clone(), ..Model::default() };
        let screen = |uid: &str, x| {
            let frame = crate::ax::Frame::new(x, 0., 1920., 1080.);
            crate::model::displays::Display { uid: uid.into(), frame, scale: 2., visible: None }
        };
        let displays = vec![screen("a", -1920.), screen("b", 0.)];
        m.update(Action::SetDisplays { displays, main: Some("b".into()) }.sent_by(Origin::System));
        assert!(m.side_rail_code_seen() && m.rail_page().is_none());
        window_keys(&mut m, true);
        assert_eq!((m.rail_window_keys(), m.code_key()), (true, Act::Code));
        window_keys(&mut m, false);
        assert!(!m.rail_window_keys());
    }

    #[test]
    fn its_files_start_at_the_open_one_and_keep_the_keys_as_the_city_grows() {
        let mut m = reading();
        open(&mut m, "z.md");
        window_keys(&mut m, true);
        window_keys(&mut m, false);
        code_key(&mut m);
        assert_eq!((row(&m).as_deref(), m.keyboard_viewer()), (Some("z.md"), None));
        // The file `]f` went to since is where Esc goes.
        step(&mut m, Step::RowOpen);
        m.rail_file_step(false);
        m.update(Action::SideRail(m.rail_escape().unwrap()).sent_by(Origin::User));
        assert_eq!(row(&m).as_deref(), Some("crates/app/tests/c.rs"));
        step(&mut m, Step::Expand);
        assert_eq!((m.rail_page(), row(&m).as_deref()), (Some(Page::City), Some("crates/app/tests/c.rs")));
        // The list of checkouts is in their place: no key goes to a file unseen.
        step(&mut m, Step::Places { on: true });
        assert_eq!(row(&m), None);
        // A client moves nothing there.
        step(&mut m, Step::Places { on: false });
        let was = row(&m);
        m.update(Action::SideRail(Act::Review(Step::Row { down: true })).sent_by(Origin::Socket));
        assert_eq!(row(&m), was);
    }

    /// The function the open diff's caret is in has its arcs, over the whole city too, until it is in another.
    #[test]
    fn the_carets_function_shows_who_calls_it_and_what_it_uses() {
        use crate::model::rail_uses::{End, Links, Of, Show};
        let mut m = reading();
        listed(&mut m, vec![file("z.rs")]);
        // Rows 30 to 50 of its diff are `go`, from line `line` of its file; its type's method `run` is in rows 60 to 73, one more
        // by that name (another trait's) from 74.
        let read_there = |m: &mut Model, line: u32| {
            open(m, "z.rs");
            let of = m.rail_reads().unwrap();
            read(m, of.clone(), diff(90));
            let text = vec!["a line"; 90].join("\n").into();
            let text = Action::ViewerText { pane: RAIL, path: of.path.clone(), file: of.path, text, stamp: None };
            m.update(text.sent_by(Origin::System));
            let mut outline = crate::outline::Outline::default();
            outline.push("fn", "go".into(), [line, 9], None);
            let of = Some(outline.push("impl", "Rail".into(), [20, 40], None));
            outline.push("fn", "run".into(), [22, 30], of);
            outline.push("fn", "run".into(), [36, 38], of);
            let rows: Vec<u32> = (0..50).map(|line| if line < 10 { 26 + line } else { 38 + line }).collect();
            let outline = outline.on_rows(&rows, |[from, to]| ([from, to.max(from + 15)], [0; 2]));
            let of = std::sync::Arc::new([outline, Default::default()]);
            m.update(Action::ViewerOutline { pane: RAIL, of }.sent_by(Origin::System));
        };
        assert!(m.rail_function().is_none() && m.rail_diff().is_none());
        read_there(&mut m, 4);
        assert_eq!(m.rail_diff().unwrap().1.on, Some(40));
        let (of, change) = m.rail_links_asked().unwrap();
        assert_eq!((of.path.as_str(), of.name.as_str(), of.line), ("z.rs", "go", 4));
        let end = |path: &str| End { path: path.into(), name: None, line: 0, times: 1, sure: true, test: false };
        let test = End { test: true, ..end("a/t.rs") };
        let callers = vec![test, end("crates/a.rs"), end("crates/b.rs")];
        let links = Links { callers, uses: vec![end("y.rs")] };
        let linked = |m: &mut Model, of, change, links| {
            m.update(Action::SideRail(Act::Linked { of, change, links }).sent_by(Origin::System));
        };
        // Another's: not taken. Of a change that moved since: shown, and asked again.
        linked(&mut m, Of { name: "other".into(), ..of.clone() }, change, Some(links.clone()));
        assert!(m.rail_arcs(9).is_empty());
        linked(&mut m, of.clone(), change ^ 1, Some(links.clone()));
        assert_eq!((m.rail_arcs(9).len(), m.rail_links_asked()), (2, Some((of.clone(), change))));
        linked(&mut m, of.clone(), change, Some(links.clone()));
        assert_eq!(m.rail_links_asked(), None);
        let arcs = |m: &Model| m.rail_arcs(9).into_iter().map(|arc| (arc.path, arc.uses)).collect::<Vec<_>>();
        let (callers, uses) = (("crates".to_string(), false), ("y.rs".to_string(), true));
        assert_eq!(arcs(&m), [callers.clone(), uses.clone()]);
        use crate::model::rail_uses::LinkLine as L;
        let (head, one) =
            (|uses, count| L::Head { uses, count }, |uses, path| L::End { uses, end: end(path), touched: false });
        let callers_listed = [head(false, 2), one(false, "crates/a.rs"), one(false, "crates/b.rs")];
        let rest = [L::Rest { tests: 1, perhaps: 0 }, head(true, 1), one(true, "y.rs")];
        assert_eq!(m.rail_link_lines(), [&callers_listed[..], &rest].concat());
        step(&mut m, Step::Links { show: Show::Callers });
        assert_eq!(arcs(&m), [callers]);
        step(&mut m, Step::Links { show: Show::Uses });
        assert_eq!(arcs(&m), [uses]);
        // Its change moved, and its line: asked again as it is now, its arcs stay meanwhile.
        listed(&mut m, vec![File { seen: "2".into(), ..file("z.rs") }]);
        read_there(&mut m, 5);
        let asked = m.rail_links_asked().unwrap();
        assert_eq!((asked.0.line, arcs(&m).len()), (5, 1));
        linked(&mut m, asked.0.clone(), asked.1, Some(links.clone()));
        let of = asked.0;
        // Found before the diff is read again: they stay too.
        listed(&mut m, vec![File { seen: "3".into(), ..file("z.rs") }]);
        let change = m.rail_change_id();
        linked(&mut m, of, change, Some(links.clone()));
        read_there(&mut m, 6);
        let asked = m.rail_links_asked().unwrap();
        assert_eq!((asked.0.line, arcs(&m).len()), (6, 1));
        linked(&mut m, asked.0.clone(), asked.1, Some(links.clone()));
        let of = asked.0;
        // The whole city keeps it; its change moved, it is found again and stays meanwhile.
        step(&mut m, Step::Expand);
        assert_eq!((m.rail_page(), arcs(&m).len()), (Some(Page::City), 1));
        listed(&mut m, vec![file("z.rs")]);
        assert_eq!((m.rail_links_asked().map(|(of, _)| of), arcs(&m).len()), (Some(of.clone()), 1));
        let change = m.rail_change_id();
        linked(&mut m, of, change, None);
        assert_eq!((m.rail_links_asked(), m.rail_function().map(|p| p.missed), arcs(&m).len()), (None, Some(true), 0));
        // Its list closed over the whole city, the arcs go too. Opened, it is in the place of the checkouts' list.
        step(&mut m, Step::Places { on: true });
        step(&mut m, Step::Callers { on: true });
        assert!(m.rail_callers_listed() && !m.rail_places_shown());
        step(&mut m, Step::Callers { on: false });
        assert!(!m.rail_callers_listed() && m.rail_function().is_none());
        // The caret moved: between two, none; in a type's method, that.
        read_there(&mut m, 4);
        step(&mut m, Step::Keys { on: true });
        let at = |m: &mut Model, keys: &str| {
            for key in keys.split(' ') {
                m.update(Action::ViewerKey { key: key.into() }.sent_by(Origin::User));
            }
            m.rail_function().map(|p| (p.of.name.clone(), p.of.owner.clone()))
        };
        assert_eq!(at(&mut m, "j"), Some(("go".into(), "".into())));
        assert_eq!(at(&mut m, "5 2 G"), None);
        assert_eq!(at(&mut m, "6 3 G"), Some(("run".into(), "Rail".into())));
        // The other by its name, while the first's are to be found again: none of the first's.
        let (first, change) = m.rail_links_asked().unwrap();
        linked(&mut m, first, change ^ 1, Some(links.clone()));
        assert!(m.rail_function().unwrap().links.is_some());
        assert!(at(&mut m, "8 1 G").is_some() && m.rail_function().unwrap().links.is_none());
        // The side as it was has none.
        assert_eq!(at(&mut m, "g b"), None);
        assert_eq!(at(&mut m, "g b").map(|(name, _)| name), Some("run".into()));
        // Its list, with nothing left to say, does not come back by itself.
        assert_eq!(at(&mut m, "5 2 G"), None);
        step(&mut m, Step::Callers { on: true });
        assert!(m.rail_callers_listed());
        step(&mut m, Step::Expand);
        open(&mut m, "z.rs");
        assert!(!m.rail_callers_listed() && m.rail_function().is_none());
        // Another file: none until its own are known; of a language whose calls are not read, never.
        listed(&mut m, vec![file("a.go"), file("z.rs")]);
        open(&mut m, "a.go");
        let of = m.rail_reads().unwrap();
        read(&mut m, of, diff(90));
        let mut outline = crate::outline::Outline::default();
        outline.push("function", "go".into(), [0, 89], None);
        let of = std::sync::Arc::new([outline, Default::default()]);
        m.update(Action::ViewerOutline { pane: RAIL, of }.sent_by(Origin::System));
        assert!(!m.crumbs(RAIL).parts.is_empty() && m.rail_function().is_none());
    }

    /// A workspace with no checkout keeps the last one's city there, its open file too; a routine's run has its
    /// repository's.
    #[test]
    fn a_workspace_with_no_checkout_keeps_the_last_ones_city() {
        let mut m = reading();
        assert!(!m.rail_is_last());
        open(&mut m, "z.md");
        let (city, home) =
            (m.tabs[m.active].id, m.tabs.iter().position(|tab| tab.id == crate::model::HOME_TAB).unwrap());
        m.update(Action::SelectTab { index: home });
        let dir = |m: &Model| m.city_at(At::Rail).map(|city| city.dir.to_string());
        assert_eq!((dir(&m).as_deref(), m.rail_is_last()), (Some(APP), true));
        assert_eq!(m.rail_diff().map(|(path, _)| path), Some("z.md"));
        assert!(m.city_at(At::Tab(crate::model::HOME_TAB)).is_none(), "Taloplex's own window: none, as before");
        m.update(Action::SelectTab { index: m.tabs.iter().position(|tab| tab.id == city).unwrap() });
        assert_eq!((dir(&m).as_deref(), m.rail_is_last()), (Some(APP), false));
        // A repository's routine: its own, whatever was last.
        let mut repos = m.repos.clone();
        let web = "/code/web";
        repos.push(crate::repos::Repo { name: "web".into(), path: web.into(), branch: None, worktrees: vec![] });
        m.update(Action::SetRepos { repos }.sent_by(Origin::System));
        let ci = crate::routines::Routine { repo: Some(web.into()), ..crate::routines::tests::cron("ci", None) };
        let set = Action::SetRoutines { dir: Some("/r".into()), listed: vec![ci], broken: Vec::new() };
        m.update(set.sent_by(Origin::System));
        m.update(Action::RoutineRun { name: "/code/web/ci".into() });
        let task = m.routine_last("/code/web/ci").map(|task| task.id).unwrap();
        // Its report moved out of the run's own workspace, the user last in app's.
        for id in [city, crate::model::HOME_TAB] {
            let index = m.tabs.iter().position(|tab| tab.id == id).unwrap();
            m.update(Action::SelectTab { index });
        }
        assert_eq!((dir(&m).as_deref(), m.rail_is_last()), (Some(APP), true));
        m.update(Action::NewTab);
        assert!(m.own_folder(At::Rail).is_none(), "a workspace of the user's own, no checkout");
        m.tasks.set_report(task, Some(crate::routines::Report::Html));
        m.update(Action::PageOpen { page: crate::model::web::Page::Report { task } });
        assert_eq!((dir(&m).as_deref(), m.rail_is_last()), (Some(web), false));
        assert!(m.own_folder(At::Rail).is_none());
        // A file of it opened there: back on the last workspace's, its own is open as it was.
        let report = m.focused;
        let asked = m.changes_asked().iter().find(|(of, ..)| *of == web).map(|(_, asked, _)| asked.to_vec()).unwrap();
        let (base, files) = (Some("main".to_string()), Some(vec![file("w.rs")]));
        let read = Action::ReviewListed { root: web.into(), asked, base, files, cut: false, head: None };
        m.update(read.sent_by(Origin::System));
        open(&mut m, "w.rs");
        assert_eq!(m.rail_diff().map(|(path, _)| path), Some("w.rs"));
        m.update(Action::Close { pane: report });
        assert_eq!((dir(&m).as_deref(), m.rail_diff().map(|(path, _)| path)), (Some(APP), Some("z.md")));
        // None listed any more: nothing to show.
        m.update(Action::SetRepos { repos: vec![] }.sent_by(Origin::System));
        assert_eq!(dir(&m), None);
    }

    /// The last workspace's worktree goes with its task: its repository's own folder is kept.
    #[test]
    fn a_worktree_gone_leaves_its_repositorys_city() {
        let mut m = reading();
        let fix = "/code/app-fix";
        let worktree = crate::repos::Worktree { name: "app-fix".into(), path: fix.into(), branch: None, locked: false };
        let repos =
            |worktrees| vec![crate::repos::Repo { name: "app".into(), path: APP.into(), branch: None, worktrees }];
        m.update(Action::SetRepos { repos: repos(vec![worktree]) }.sent_by(Origin::System));
        m.update(Action::RepoClick { path: fix.into(), axis: crate::Axis::Right });
        let dir = |m: &Model| m.city_at(At::Rail).map(|city| city.dir.to_string());
        assert_eq!(dir(&m).as_deref(), Some(fix));
        let home = m.tabs.iter().position(|tab| tab.id == crate::model::HOME_TAB).unwrap();
        m.update(Action::SelectTab { index: home });
        assert_eq!(dir(&m).as_deref(), Some(fix));
        m.update(Action::SetRepos { repos: repos(vec![]) }.sent_by(Origin::System));
        assert_eq!((dir(&m).as_deref(), m.rail_is_last()), (Some(APP), true));
    }

    /// One city on screen is enough: ottospace's tab draws none behind its panes while the backdrop shows its own.
    #[test]
    fn no_city_is_behind_the_panes_while_the_backdrop_shows_one() {
        let mut m = reading();
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::Kind::Terminal });
        let terminal = m.focused.unwrap();
        let clear = Action::SettingsRead { text: r#"{"opacity": 0.85}"#.into(), written: true };
        m.update(clear.sent_by(Origin::System));
        let behind = |m: &Model| (m.city_behind().is_some(), m.pane_opacity(terminal));
        assert_eq!((m.rail_page(), behind(&m)), (Some(Page::City), (false, 1.)));
        // A map over the files is a city too; the files alone are not.
        open(&mut m, "z.md");
        assert_eq!((m.rail_page(), behind(&m)), (Some(Page::Files { map: true }), (false, 1.)));
        step(&mut m, Step::City { on: false });
        assert_eq!((m.rail_page(), behind(&m)), (Some(Page::Files { map: false }), (true, 0.85)));
        step(&mut m, Step::City { on: true });
        assert_eq!(behind(&m), (false, 1.));
        // Closed, there is none; opened, there is again; an app over it hides it.
        m.update(Action::SideRail(Act::Code).sent_by(Origin::User));
        assert_eq!(behind(&m), (true, 0.85));
        m.update(Action::SideRail(Act::Code).sent_by(Origin::User));
        assert_eq!(behind(&m), (false, 1.));
        let frame = crate::ax::Frame::new(-1900., 40., 800., 600.);
        let (app, title) = ("/Applications/Slack.app".into(), String::new());
        let slack = crate::model::desktop::Window {
            id: 9,
            pid: 7,
            app,
            name: "Slack".into(),
            frame,
            title,
            ..Default::default()
        };
        m.update(Action::DesktopWindows { windows: vec![slack] }.sent_by(Origin::System));
        m.update(Action::SideRail(Act::Covered).sent_by(Origin::System));
        assert_eq!(behind(&m), (true, 0.85));
        // The app gone, the backdrop is in sight again, no click needed.
        m.update(Action::DesktopWindows { windows: vec![] }.sent_by(Origin::System));
        assert_eq!(behind(&m), (false, 1.));
    }

    /// The rail's city turned while it is the one on screen: the one behind the panes comes back as it was.
    #[test]
    fn turning_the_backdrops_city_leaves_the_hidden_ones_camera() {
        use crate::model::city::CameraStep;
        let mut m = reading();
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::Kind::Terminal });
        let clear = Action::SettingsRead { text: r#"{"opacity": 0.85}"#.into(), written: true };
        m.update(clear.sent_by(Origin::System));
        let tab = At::Tab(m.tabs[m.active].id);
        let was = m.city_view(tab);
        let turn = CameraStep::Orbit { yaw: 40., pitch: 0. };
        m.update(Action::CityCamera { at: At::Rail, step: turn }.sent_by(Origin::User));
        assert_ne!(m.city_view(At::Rail), was);
        step(&mut m, Step::City { on: false });
        assert_eq!(m.city_behind().map(|(at, city)| (at, city.view)), Some((tab, was)));
    }

    #[test]
    fn its_layers_menu_is_open_only_over_the_whole_city_in_sight() {
        let row = crate::row_menu::MenuOf::CityLayers(At::Rail);
        let menu = |m: &mut Model| {
            m.update(Action::RowMenu { row: row.clone(), dots: None, keys: false }.sent_by(Origin::User));
            m.row_menu().is_some()
        };
        let mut m = reading();
        assert!(menu(&mut m));
        // A file open, the city is a map. An app comes over it: no menu keeps the user's keys unseen.
        open(&mut m, "z.md");
        assert!(m.row_menu().is_none() && !menu(&mut m));
        step(&mut m, Step::Expand);
        assert!(menu(&mut m));
        m.update(Action::SideRail(Act::Covered).sent_by(Origin::System));
        assert!(m.row_menu().is_none());
        assert!(menu(&mut m), "a part of it still shows");
    }

    fn diff(rows: u32) -> Read {
        let (hunks, ends, folds) = (vec![40], vec![41], vec![[0, 30], [50, 80]]);
        Read::Diff { rows, hunks, ends, added: 1, removed: 1, cut: false, gone: false, folds, moved: Vec::new() }
    }

    /// `src/ 1/2 ✓`-like: each line's depth, its name, a closed folder's `+`, a read one's `✓`. Its description's
    /// left out.
    fn lines(m: &Model) -> Vec<String> {
        let files = m.rail_files();
        let says = |line: Line| {
            Some(match line {
                Line::Brief { .. } => return None,
                Line::Folder { name, depth, shut, added, done, .. } => {
                    format!("{depth} {name}/ {added}{}{}", if shut { "+" } else { "" }, if done { " ✓" } else { "" })
                }
                Line::Group { local, files, added, .. } => {
                    format!("{} {files} {added}", if local { "uncommitted" } else { "committed" })
                }
                Line::File { at, depth, done, .. } => {
                    format!("{depth} {}{}", files[at].path, if done { " ✓" } else { "" })
                }
            })
        };
        m.rail_lines().into_iter().filter_map(says).collect()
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
        assert_eq!((m.panes.len(), m.focused), panes, "Taloplex's window is as it was");
        let of = m.rail_reads().unwrap();
        assert_eq!((of.path.as_str(), of.base.base.as_str(), of.seen.as_str()), ("/code/app/z.md", "main", "1"));
        // Its change moved: read again.
        listed(&mut m, vec![File { seen: "2".into(), ..file("z.md") }]);
        assert_eq!(m.rail_reads().unwrap().seen, "2");
        step(&mut m, Step::Expand);
        assert_eq!(page(&m), (Some(Page::City), None));
        // Of the change alone.
        open(&mut m, "other.rs");
        assert_eq!(page(&m), (Some(Page::City), None));
    }

    #[test]
    fn hidden_the_city_leaves_the_files_and_the_first_not_read() {
        let mut m = reading();
        step(&mut m, Step::Done { path: "crates/app/src/a.rs".into(), folder: false, local: false });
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
        step(&mut m, Step::Folder { path: "crates/app/src".into(), local: false });
        assert_eq!(lines(&m), [&["0 crates/app/ 9", "1 src/ 6+"], &rest[..]].concat());
        step(&mut m, Step::Folder { path: "crates/app".into(), local: false });
        assert_eq!(lines(&m), ["0 crates/app/ 9+", "0 z.md"]);
        step(&mut m, Step::Folder { path: "crates/app".into(), local: false });
        // One read, then the folder: all; again: none.
        step(&mut m, Step::Done { path: "crates/app/src/a.rs".into(), folder: false, local: false });
        step(&mut m, Step::Done { path: "crates/app/src".into(), folder: true, local: false });
        assert_eq!((lines(&m)[1].as_str(), m.rail_done()), ("1 src/ 6+ ✓", 2));
        step(&mut m, Step::Done { path: "crates/app/src".into(), folder: true, local: false });
        assert_eq!(m.rail_done(), 0);
        // Changed since, a file is not read.
        step(&mut m, Step::Done { path: "z.md".into(), folder: false, local: false });
        let effects = step(&mut m, Step::Tree { on: false });
        assert_eq!(effects, [Effect::SaveRailReading { tree: false, city: true }]);
        let all = ["z.md ✓", "crates/app/src/a.rs", "crates/app/src/b.rs", "crates/app/tests/c.rs"];
        assert_eq!(lines(&m), all.map(|path| format!("0 {path}")));
        listed(&mut m, vec![File { seen: "2".into(), ..file("z.md") }]);
        assert_eq!(lines(&m), ["0 z.md"]);
    }

    #[test]
    fn a_diff_opens_at_its_first_change_and_folds_where_it_is_clicked() {
        let mut m = reading();
        open(&mut m, "z.md");
        // Read of a change since gone: not taken.
        let of = m.rail_reads().unwrap();
        assert_eq!(read(&mut m, Reads { seen: "0".into(), ..of.clone() }, diff(90)), []);
        assert_eq!(m.rail_diff().unwrap().1.read, Read::Reading);
        read(&mut m, of.clone(), diff(90));
        let top = |m: &Model| m.rail_diff().unwrap().1.top;
        assert_eq!(top(&m), 40 - crate::viewer::CONTEXT);
        read(&mut m, of.clone(), diff(91));
        assert_eq!(top(&m), 40 - crate::viewer::CONTEXT, "read again, it stays");
        let fold = |m: &mut Model, at| {
            m.update(Action::DiffFold { pane: RAIL, at: Some(at) }.sent_by(Origin::User));
            m.rail_diff().unwrap().1.insets.folds().to_vec()
        };
        assert_eq!(fold(&mut m, 50), [[50, 80]]);
        assert_eq!(fold(&mut m, 40), [[50, 80]], "a change folds nothing");
        assert_eq!(fold(&mut m, 20), [[0, 30], [50, 80]]);
        read(&mut m, of, diff(91));
        assert_eq!(m.rail_diff().unwrap().1.insets.folds(), [[0, 30], [50, 80]]);
    }

    /// `]f` and `[f` there: the files as listed, one in a closed folder too, before each is read; none past an end.
    #[test]
    fn bracket_f_goes_between_the_rails_files() {
        let mut m = reading();
        listed(&mut m, ["z.md", "a/one.rs", "b/two.rs"].map(file).to_vec());
        open(&mut m, "z.md");
        let turn = |m: &mut Model, bracket: &str| {
            for key in [bracket, "f"] {
                m.update(Action::ViewerKey { key: key.into() }.sent_by(Origin::User));
            }
            m.rail_open().map(|open| open.path.clone()).unwrap_or_default()
        };
        assert_eq!(turn(&mut m, "["), "z.md", "without the keyboard");
        step(&mut m, Step::Keys { on: true });
        let list = |m: &mut Model, tree| step(m, Step::Tree { on: tree });
        list(&mut m, false);
        assert_eq!(
            ["[", "]", "]", "]", "["].map(|key| turn(&mut m, key)),
            ["z.md", "a/one.rs", "b/two.rs", "b/two.rs", "a/one.rs"],
            "the checkout's top first"
        );
        list(&mut m, true);
        step(&mut m, Step::Folder { path: "b".into(), local: false });
        let went = ["[", "]", "]", "]"].map(|key| turn(&mut m, key));
        assert_eq!(went, ["a/one.rs", "b/two.rs", "z.md", "z.md"]);
        // Reverted meanwhile, the open one is in no list.
        listed(&mut m, ["a/one.rs", "b/two.rs"].map(file).to_vec());
        assert_eq!(["]", "["].map(|key| turn(&mut m, key)), ["a/one.rs", "a/one.rs"]);
        assert_eq!(m.keyboard_viewer(), Some(RAIL));
    }

    /// Vim's keys and a comment, as in a pane's diff, once it has the keyboard; none in ottospace's window.
    #[test]
    fn the_diff_takes_the_viewers_keys_and_comments() {
        let mut m = reading();
        open(&mut m, "z.md");
        let of = m.rail_reads().unwrap();
        read(&mut m, of.clone(), diff(90));
        let text = vec!["fn a() {"; 90].join("\n").into();
        let text = Action::ViewerText { pane: RAIL, path: of.path.clone(), file: of.path, text, stamp: None };
        m.update(text.sent_by(Origin::System));
        let on = |m: &Model| m.rail_diff().unwrap().1.on;
        let key = |m: &mut Model, key: &str| m.update(Action::ViewerKey { key: key.into() }.sent_by(Origin::User));
        assert_ne!(m.keyboard_viewer(), Some(RAIL));
        step(&mut m, Step::Keys { on: true });
        assert_eq!((m.keyboard_viewer(), on(&m)), (Some(RAIL), Some(40)));
        key(&mut m, "j");
        assert_eq!(on(&m), Some(41));
        key(&mut m, "g");
        key(&mut m, "m");
        assert!(matches!(m.inline_input, Some(crate::inline_input::InlineInput::Comment { pane: RAIL, .. })));
        assert!(m.rail_writing());
        // Another file: its field goes with the one before.
        open(&mut m, "crates/app/src/a.rs");
        assert!(m.inline_input.is_none() && !m.rail_writing() && m.keyboard_viewer() == Some(RAIL));
        step(&mut m, Step::Expand);
        assert!(m.viewer(RAIL).is_none() && m.pane(RAIL).is_none() && m.keyboard_viewer() != Some(RAIL));
    }

    /// Whatever ottospace's window has open, the diff's keys are its own, and none of them reaches that window.
    #[test]
    fn the_diffs_keys_leave_ottospaces_window_as_it_is() {
        use crate::model::threads::ThreadAct;
        let mut m = reading();
        open(&mut m, "z.md");
        let of = m.rail_reads().unwrap();
        read(&mut m, of.clone(), diff(90));
        let text = vec!["fn a() {"; 90].join("\n").into();
        let text = Action::ViewerText { pane: RAIL, path: of.path.clone(), file: of.path.clone(), text, stamp: None };
        m.update(text.sent_by(Origin::System));
        let key = |m: &mut Model, key: &str| m.update(Action::ViewerKey { key: key.into() }.sent_by(Origin::User));
        let keys =
            |m: &mut Model, on| m.update(Action::SideRail(Act::Review(Step::Keys { on })).sent_by(Origin::System));
        m.update(Action::PaletteOpen.sent_by(Origin::User));
        assert!(m.palette.is_some());
        keys(&mut m, true);
        assert_eq!(m.keyboard_viewer(), Some(RAIL));
        let at = m.rail_diff().unwrap().1.on;
        key(&mut m, "j");
        assert_eq!(m.rail_diff().unwrap().1.on, at.map(|at| at + 1));
        // No pane opens beside it, no line of it wraps, no breadcrumbs open.
        let panes = (m.panes.clone(), m.focused);
        for of in ["ctrl-g", "alt-z", "g", "s"] {
            key(&mut m, of);
        }
        m.update(Action::ViewerEdit { pane: Some(RAIL) }.sent_by(Origin::User));
        m.update(Action::Focus { pane: RAIL }.sent_by(Origin::User));
        assert_eq!((&m.panes, m.focused, m.viewer_columns(RAIL)), (&panes.0, panes.1, None));
        assert!(m.row_menu().is_none());
        // White space hidden, it is read again so, by the rail.
        key(&mut m, "escape");
        key(&mut m, "g");
        assert!(!key(&mut m, "w").contains(&Effect::DiffAgain { pane: RAIL }));
        assert_eq!(m.rail_reads(), Some(Reads { spaceless: true, ..of }));
        // A comment kept, and clicked with the keyboard elsewhere: no pane is focused.
        key(&mut m, "c");
        for edit in ["o", "k"] {
            m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert(edit.into()) }.sent_by(Origin::User));
        }
        m.update(Action::InlineSubmit.sent_by(Origin::User));
        let id = m.diff_comments[0].id;
        assert!(m.comments_send_takes());
        // ⌘↵ is a field's only here: one left half typed in ottospace's window is not sent from this one.
        key(&mut m, "j");
        key(&mut m, "c");
        assert_eq!(m.comments_go(), Some(Action::DiffCommentNow));
        let mut there = m.inline_input.clone();
        if let Some(InlineInput::Comment { pane, .. }) = &mut there {
            *pane = 1;
        }
        let here = std::mem::replace(&mut m.inline_input, there);
        assert_eq!(m.comments_go(), Some(Action::DiffCommentsSend));
        assert!(m.update(Action::DiffCommentNow.sent_by(Origin::User)).is_empty() && m.compose.is_none());
        m.inline_input = here;
        m.update(Action::InlineCancel.sent_by(Origin::User));
        keys(&mut m, false);
        m.update(Action::Thread { pane: RAIL, thread: id, act: ThreadAct::Fold }.sent_by(Origin::User));
        assert_eq!(m.focused, panes.1);
        // One half typed ends as the keyboard goes.
        keys(&mut m, true);
        key(&mut m, "j");
        key(&mut m, "c");
        assert!(m.rail_writing());
        keys(&mut m, false);
        assert!(m.inline_input.is_none());
        // And as its display does.
        keys(&mut m, true);
        key(&mut m, "c");
        assert!(m.rail_writing());
        let frame = crate::ax::Frame::new(0., 0., 1920., 1080.);
        let one = crate::model::displays::Display { uid: "b".into(), frame, scale: 2., visible: None };
        m.update(Action::SetDisplays { displays: vec![one], main: Some("b".into()) }.sent_by(Origin::System));
        assert!(m.inline_input.is_none() && m.keyboard_viewer() != Some(RAIL));
    }

    /// `]n` there goes on to the user's comment on another file of the change, in the same display.
    #[test]
    fn comments_there_are_gone_through_across_files() {
        let mut m = reading();
        open(&mut m, "crates/app/src/a.rs");
        let of = m.rail_reads().unwrap();
        read(&mut m, of.clone(), diff(90));
        let text = vec!["fn a() {"; 90].join("\n").into();
        let text = Action::ViewerText { pane: RAIL, path: of.path.clone(), file: of.path, text, stamp: None };
        m.update(text.sent_by(Origin::System));
        m.update(Action::SideRail(Act::Review(Step::Keys { on: true })).sent_by(Origin::System));
        let key = |m: &mut Model, key: &str| m.update(Action::ViewerKey { key: key.into() }.sent_by(Origin::User));
        key(&mut m, "c");
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("one".into()) }.sent_by(Origin::User));
        m.update(Action::InlineSubmit.sent_by(Origin::User));
        let mut next = m.diff_comments[0].clone();
        (next.id, next.path, next.shown) = (5, format!("{APP}/z.md"), "z.md".into());
        // On a file the change has not: not opened there.
        let mut gone = next.clone();
        (gone.id, gone.path, gone.shown) = (6, format!("{APP}/crates/x.rs"), "crates/x.rs".into());
        m.diff_comments.extend([next, gone]);
        let panes = (m.panes.clone(), m.focused);
        key(&mut m, "]");
        key(&mut m, "n");
        assert_eq!(m.rail_diff().map(|(path, _)| path), Some("z.md"));
        let of = m.rail_reads().unwrap();
        read(&mut m, of, diff(90));
        assert_eq!(m.focused_thread(RAIL).map(|c| c.id), Some(5));
        assert!(m.rail_keys() && (&m.panes, m.focused) == (&panes.0, panes.1));
        key(&mut m, "[");
        key(&mut m, "n");
        assert_eq!(m.rail_diff().map(|(path, _)| path), Some("crates/app/src/a.rs"));
    }

    /// Another checkout picked there: a comment on its diff is its own workspace's, whatever is on show.
    #[test]
    fn a_comment_there_is_its_checkouts_workspaces() {
        let mut m = reading();
        let first = m.space().clone();
        let repo =
            |path: &str| crate::repos::Repo { name: path.into(), path: path.into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo(APP), repo("/code/web")] }.sent_by(Origin::System));
        m.update(Action::RepoClick { path: "/code/web".into(), axis: crate::Axis::Right });
        assert_ne!(*m.space(), first);
        assert_eq!(m.pane_space(RAIL), Some(m.space()));
        step(&mut m, Step::Places { on: true });
        step(&mut m, Step::Show { path: APP.into() });
        assert_eq!(m.empty_folder(At::Rail), Some(APP));
        assert_eq!(m.pane_space(RAIL), Some(&first));
        // Each workspace's discarded by itself, and back by its own Undo.
        let there = m.space().clone();
        listed(&mut m, vec![file("z.md")]);
        open(&mut m, "z.md");
        for (id, space) in [(1, first.clone()), (2, there.clone())] {
            let place = m.comment_place(RAIL).unwrap();
            m.diff_comments.push(DiffComment { id, space, said: vec!["made up".into()], ..place });
        }
        let kept = |m: &Model| m.diff_comments.iter().map(|c| c.id).collect::<Vec<_>>();
        step(&mut m, Step::Keys { on: true });
        m.update(Action::DiffCommentsDiscard.sent_by(Origin::User));
        assert_eq!((kept(&m), m.space_discarded().is_some()), (vec![2], true));
        step(&mut m, Step::Keys { on: false });
        assert!(m.space_discarded().is_none());
        step(&mut m, Step::Keys { on: true });
        m.update(Action::DiffCommentsUndo.sent_by(Origin::User));
        assert_eq!(kept(&m), [2, 1]);
    }

    /// Its change still being listed as it opens, and in a closed folder: opened all the same.
    #[test]
    fn with_no_city_the_first_not_read_opens_once_listed_whatever_is_closed() {
        let mut m = reading();
        step(&mut m, Step::Folder { path: "crates/app".into(), local: false });
        step(&mut m, Step::Done { path: "z.md".into(), folder: false, local: false });
        step(&mut m, Step::City { on: false });
        assert_eq!(page(&m).1, Some("crates/app/src/a.rs"));
        let mut m = reading();
        listed(&mut m, Vec::new());
        step(&mut m, Step::City { on: false });
        assert_eq!(page(&m).1, None);
        listed(&mut m, vec![file("z.md")]);
        assert_eq!(page(&m).1, Some("z.md"));
    }

    /// A file replaced by a folder of its name: each is read by itself.
    #[test]
    fn a_file_and_a_folder_of_one_name_are_read_apart() {
        let mut m = reading();
        listed(&mut m, vec![file("config"), file("config/app.toml")]);
        step(&mut m, Step::Done { path: "config".into(), folder: false, local: false });
        assert_eq!(lines(&m), ["0 config/ 3", "1 config/app.toml", "0 config ✓"]);
        step(&mut m, Step::Done { path: "config".into(), folder: true, local: false });
        step(&mut m, Step::Done { path: "config".into(), folder: false, local: false });
        assert_eq!(lines(&m), ["0 config/ 3 ✓", "1 config/app.toml ✓", "0 config"]);
    }

    /// The diff's own box is of the change its rows are of, its folder closed or not.
    #[test]
    fn a_diff_is_marked_read_as_it_is_drawn() {
        let mut m = reading();
        let id = "crates/app/src/a.rs";
        open(&mut m, id);
        step(&mut m, Step::DoneShown);
        assert_eq!(m.rail_done(), 0, "nothing drawn yet");
        let of = m.rail_reads().unwrap();
        read(&mut m, of, diff(90));
        step(&mut m, Step::DoneShown);
        step(&mut m, Step::Folder { path: "crates/app".into(), local: false });
        assert!(m.rail_shown_done() && m.rail_done() == 1);
        // Changed since: the old rows' box marks nothing until the new ones are drawn.
        step(&mut m, Step::DoneShown);
        listed(&mut m, vec![File { seen: "2".into(), ..file(id) }]);
        step(&mut m, Step::DoneShown);
        assert_eq!((m.rail_shown_done(), m.rail_done()), (false, 0));
    }

    /// Space in a diff: read, and the next not read, in a closed folder too, round to the start; at the last one,
    /// it stays. Again on a read one, it stays read.
    #[test]
    fn space_marks_the_diff_read_and_opens_the_next_not_read() {
        let mut m = reading();
        let drawn = |m: &mut Model| {
            let of = m.rail_reads().unwrap();
            read(m, of, diff(90));
        };
        let space = |m: &mut Model, origin| drop(m.update(Action::ViewerKey { key: "space".into() }.sent_by(origin)));
        let shown = |m: &Model| m.rail_diff().map(|(path, _)| path.to_string());
        step(&mut m, Step::Keys { on: true });
        let files = m.rail_files().len();
        open(&mut m, "z.md");
        space(&mut m, Origin::User);
        assert_eq!((m.rail_done(), shown(&m).as_deref()), (0, Some("z.md")), "nothing drawn yet");
        drawn(&mut m);
        space(&mut m, Origin::Socket);
        assert_eq!(m.rail_done(), 0, "only the user reads");
        step(&mut m, Step::Folder { path: "crates/app".into(), local: false });
        for done in 1..=files {
            drawn(&mut m);
            let was = shown(&m);
            space(&mut m, Origin::User);
            assert_eq!((m.rail_done(), shown(&m) != was), (done, done < files));
        }
        space(&mut m, Origin::User);
        assert_eq!(m.rail_done(), files, "read, it stays so");
    }

    /// Its pull request's description is the first page: by its row, `[f` and `k`; Space goes on from it, once drawn,
    /// and other words are to be read again. A commit alone has none.
    #[test]
    fn a_pull_requests_description_is_the_first_page() {
        let mut m = reading();
        step(&mut m, Step::Keys { on: true });
        assert!(m.prs_viewed().is_empty() && !matches!(m.rail_lines()[0], Line::Brief { .. }), "no pull request");
        let mut repos = m.repos.clone();
        repos[0].branch = Some("top".into());
        m.update(Action::SetRepos { repos }.sent_by(Origin::System));
        let pr = crate::prs::Pr {
            number: 7,
            head_ref_name: Some("top".into()),
            head_ref_oid: Some("a".repeat(40)),
            url: Some("https://github.com/o/app/pull/7".into()),
            base_ref_name: Some("main".into()),
            head_repository_owner: Some(crate::prs::Login { login: "o".into() }),
            head_repository: Some(crate::prs::Named { name: "app".into() }),
            ..Default::default()
        };
        let (path, name, slug) = (APP.into(), "top".into(), Some("o/app".into()));
        let branches =
            vec![crate::prs::Branch { path, name, slug, tracked: false, upstream: None, oid: None, prs: None }];
        m.update(Action::SetPrs { repo: APP.into(), branches, prs: vec![pr] }.sent_by(Origin::System));
        listed(&mut m, vec![file("a.rs"), file(BRIEF_NAME)]);
        assert_eq!(m.rail_lines()[0], Line::Brief { done: false });
        assert_eq!(m.prs_viewed().len(), 1, "read with the code view open");
        let key =
            |m: &mut Model, key: &str| drop(m.update(Action::ViewerKey { key: key.into() }.sent_by(Origin::User)));
        let shown = |m: &Model| (m.rail_brief_shown(), m.rail_diff().map(|(path, _)| path.to_string()).unwrap());
        // A file named as it is, is not it.
        open(&mut m, BRIEF_NAME);
        assert_eq!(shown(&m), (false, BRIEF_NAME.into()));
        step(&mut m, Step::Brief);
        assert_eq!(shown(&m), (true, BRIEF_NAME.into()));
        assert!(m.rail_reads().is_none(), "no file to read");
        let briefed = |m: &mut Model, words: &str| {
            let of = m.review_pr(APP).unwrap();
            let read = Action::SetPrThreads { of, threads: Vec::new(), mine: false, brief: words.into() };
            m.update(read.sent_by(Origin::System));
        };
        let drawn = |m: &mut Model| {
            let (path, read) = (joined(APP, BRIEF_NAME), Read::Shown { lines: 3 });
            m.update(Action::ViewerRead { pane: RAIL, path, read }.sent_by(Origin::System));
        };
        briefed(&mut m, "# t");
        key(&mut m, "space");
        assert_eq!((shown(&m).0, m.rail_lines()[0].clone()), (true, Line::Brief { done: false }), "not drawn yet");
        drawn(&mut m);
        key(&mut m, "space");
        assert_eq!((shown(&m), m.rail_lines()[0].clone()), ((false, "a.rs".into()), Line::Brief { done: true }));
        assert_eq!(m.rail_done(), 0, "it counts as no file");
        briefed(&mut m, "# t, again");
        assert_eq!(m.rail_lines()[0], Line::Brief { done: false }, "other words");
        for _ in 0..2 {
            key(&mut m, "[");
            key(&mut m, "f");
            assert!(shown(&m).0, "before the first, and no further");
        }
        key(&mut m, "]");
        key(&mut m, "f");
        assert_eq!(shown(&m), (false, "a.rs".into()), "the first as listed");
        // By its row: opened, and marked by Space.
        step(&mut m, Step::Rows { on: true });
        (0..9).for_each(|_| drop(step(&mut m, Step::Row { down: false })));
        step(&mut m, Step::RowDone);
        assert_eq!(m.rail_lines()[0], Line::Brief { done: true });
        step(&mut m, Step::RowOpen);
        assert!(shown(&m).0);
        // The page Space's hint names.
        assert_eq!(m.rail_next_page(), Some("a.rs"));
        m.side_rail.reading.open = None;
        while let Some((area, path)) = m.rail_next().map(|(area, path)| (area, path.to_string())) {
            step(&mut m, Step::Done { path, folder: false, local: area == Area::Uncommitted });
        }
        assert_eq!(m.rail_next_page(), None, "all read");
        step(&mut m, Step::BriefDone);
        assert_eq!(m.rail_next_page(), Some(BRIEF_NAME), "the files read, not it");
        step(&mut m, Step::Brief);
        assert_eq!(m.rail_next_page(), None, "it is the open one");
        // A picked commit has none, a file named as it is in it or not.
        commits(&mut m, vec![commit(2, &["a.rs", BRIEF_NAME])]);
        step(&mut m, Step::Commit { id: Some("2".repeat(40)) });
        assert!(!shown(&m).0 && !matches!(m.rail_lines()[0], Line::Brief { .. }));
        step(&mut m, Step::Commit { id: None });
        step(&mut m, Step::Brief);
        // Closed on GitHub: its row goes, its page says so.
        m.update(Action::SetPrs { repo: APP.into(), branches: vec![], prs: vec![] }.sent_by(Origin::System));
        assert!(!matches!(m.rail_lines()[0], Line::Brief { .. }));
        assert_eq!(m.viewer(RAIL).map(|view| view.read.clone()), Some(Read::Missing));
    }

    /// What was not seen is not read: git could not say it, a strip's commits alone, or its change is gone.
    #[test]
    fn space_marks_nothing_read_that_was_not_shown_whole() {
        let space = |m: &mut Model| drop(m.update(Action::ViewerKey { key: "space".into() }.sent_by(Origin::User)));
        let shown = |m: &Model| m.rail_diff().map(|(path, _)| path.to_string());
        let mut m = reading();
        step(&mut m, Step::Keys { on: true });
        open(&mut m, "z.md");
        let of = m.rail_reads().unwrap();
        read(&mut m, of, Read::Unreadable);
        space(&mut m);
        assert_eq!((m.rail_done(), shown(&m).as_deref()), (0, Some("z.md")));
        listed(&mut m, vec![file("a.rs"), file("b.rs")]);
        space(&mut m);
        assert_eq!((m.rail_done(), shown(&m).as_deref()), (0, Some("a.rs")), "gone from the change: on to the first");
        let hunk = Some(Hunk { row: 0, base: "1".repeat(40), head: "2".repeat(40) });
        m.update(Action::CityDiff { at: At::Rail, id: "a.rs".into(), hunk }.sent_by(Origin::User));
        let of = m.rail_reads().unwrap();
        read(&mut m, of, diff(90));
        space(&mut m);
        assert_eq!((m.rail_done(), shown(&m).as_deref()), (0, Some("b.rs")), "one strip's commits");
    }

    /// A list: by folder, the biggest change first, a test after its code. What a tool wrote is last and closed, in a
    /// tree too, and Space passes it by until it is opened.
    #[test]
    fn a_list_is_in_reading_order_and_generated_files_come_last() {
        let sized = |path: &str, added| File { added, ..file(path) };
        let files = vec![
            sized("Cargo.lock", 90),
            sized("src/a.rs", 2),
            sized("src/b.rs", 40),
            sized("src/__snapshots__/b.snap", 7),
            sized("src/tests/b.rs", 1),
        ];
        let mut m = reading();
        listed(&mut m, files);
        assert_eq!(
            lines(&m),
            ["0 src/ 43", "1 tests/ 1", "2 src/tests/b.rs", "1 src/a.rs", "1 src/b.rs", "0 2 generated/ 97+"]
        );
        step(&mut m, Step::Tree { on: false });
        assert_eq!(lines(&m), ["0 src/b.rs", "0 src/tests/b.rs", "0 src/a.rs", "0 2 generated/ 97+"]);
        step(&mut m, Step::Done { path: "src".into(), folder: true, local: false });
        assert_eq!((m.rail_done(), m.rail_next()), (3, None), "its snapshot is not in it");
        let made = || Step::Folder { path: GENERATED.into(), local: false };
        step(&mut m, made());
        assert_eq!(lines(&m)[3..], ["0 2 generated/ 97", "1 Cargo.lock", "1 src/__snapshots__/b.snap"]);
        assert_eq!(m.rail_next().map(|(_, path)| path), Some("Cargo.lock"));
        step(&mut m, Step::Done { path: GENERATED.into(), folder: true, local: false });
        step(&mut m, made());
        assert_eq!((m.rail_done(), lines(&m)[3].as_str()), (5, "0 2 generated/ 97+ ✓"));
        // All read: the first of the code opens, not what is folded. Said in a tree too, its folder tells two apart.
        local(&mut m, "1", vec![sized("Cargo.lock", 1)]);
        step(&mut m, Step::Done { path: GENERATED.into(), folder: true, local: true });
        m.rail_file_first();
        assert_eq!(m.rail_open().map(|open| open.path.as_str()), Some("src/b.rs"));
        step(&mut m, Step::Tree { on: true });
        step(&mut m, made());
        let dirs = |m: &Model| m.rail_lines().iter().filter(|l| matches!(l, Line::File { dir: true, .. })).count();
        assert_eq!(dirs(&m), 2);
    }

    /// A change is seen once each row of it was on show at rest; another file and back, it still is; the file's change
    /// another's, it is not.
    #[test]
    fn the_changes_on_show_in_the_diff_are_seen() {
        let mut m = reading();
        listed(&mut m, vec![file("a.rs"), file("b.rs"), file("Cargo.lock")]);
        let rest = |m: &mut Model, top| {
            m.update(Action::ViewerScrolled { pane: RAIL, top, most: 90, page: 10 }.sent_by(Origin::System));
            m.update(Action::ViewerRested { pane: RAIL }.sent_by(Origin::System));
        };
        let show = |m: &mut Model, path: &str| {
            open(m, path);
            let of = m.rail_reads().unwrap();
            read(m, of, diff(90));
            m.update(Action::DiffFold { pane: RAIL, at: None }.sent_by(Origin::User));
        };
        show(&mut m, "a.rs");
        assert_eq!(m.rail_seen_changes(), [false]);
        let row = m.viewer(RAIL).unwrap().insets.clone();
        let at = (0..90).find(|at| row.at(*at) == crate::insets::Shown::Line(40)).unwrap();
        rest(&mut m, at - 9);
        assert_eq!(m.rail_seen_changes(), [false], "its last row is under the view");
        rest(&mut m, at - 5);
        assert_eq!(m.rail_seen_changes(), [true]);
        show(&mut m, "b.rs");
        assert_eq!(m.rail_seen_changes(), [false]);
        let pages = |m: &Model| m.rail_pages().1.iter().map(|p| (p.name().to_string(), p.seen())).collect::<Vec<_>>();
        assert_eq!(pages(&m), [("a.rs".into(), 1), ("b.rs".into(), 0)], "none folded away");
        show(&mut m, "a.rs");
        assert_eq!(m.rail_seen_changes(), [true]);
        // One strip's commits of it: none of them were, and Space only goes on.
        let hunk = Some(Hunk { row: 0, base: "1".repeat(40), head: "2".repeat(40) });
        m.update(Action::CityDiff { at: At::Rail, id: "a.rs".into(), hunk }.sent_by(Origin::User));
        let of = m.rail_reads().unwrap();
        read(&mut m, of, diff(80));
        assert_eq!((m.rail_seen_changes(), m.rail_marks()), (vec![], false));
        assert_eq!(pages(&m)[0], ("a.rs".into(), 1), "the file's own stay seen");
        listed(&mut m, vec![File { seen: "2".into(), ..file("a.rs") }]);
        assert_eq!(pages(&m), [("a.rs".into(), 0)]);
    }

    /// Space on a row of the files: it alone, or its whole folder; again, no longer.
    #[test]
    fn space_on_a_row_marks_it_read_or_not() {
        let mut m = reading();
        step(&mut m, Step::Keys { on: true });
        step(&mut m, Step::City { on: false });
        step(&mut m, Step::Rows { on: true });
        (0..9).for_each(|_| drop(step(&mut m, Step::Row { down: false })));
        step(&mut m, Step::RowDone);
        let folder = m.rail_done();
        assert!(folder > 0 && matches!(m.rail_lines()[0], Line::Folder { done: true, .. }));
        step(&mut m, Step::RowDone);
        assert_eq!(m.rail_done(), 0);
        (0..9).for_each(|_| drop(step(&mut m, Step::Row { down: true })));
        step(&mut m, Step::RowDone);
        assert!(m.rail_done() == 1 && m.rail_rows_keys(), "the keyboard stays on it");
    }

    /// A strip's diff is of its commits until the file changes again; code moved to another file is looked
    /// for between the same ones.
    #[test]
    fn a_strips_diff_keeps_its_commits_until_the_change_moves() {
        let mut m = reading();
        let (base, head) = ("a".repeat(40), "b".repeat(40));
        let hunk = Some(Hunk { row: 0, base: base.clone(), head: head.clone() });
        m.update(Action::CityDiff { at: At::Rail, id: "z.md".into(), hunk }.sent_by(Origin::User));
        let of = m.rail_reads().unwrap();
        assert_eq!((&of.base.base, of.base.head.as_ref()), (&base, Some(&head)));
        let half = crate::moves::Moved {
            rows: [40, 41],
            away: true,
            file: Some("/code/app/crates/app/src/a.rs".into()),
            at: 40,
            lines: 2,
            edited: 0,
            line: 41,
            to: 7,
            from: None,
            name: None,
        };
        let Read::Diff { rows, hunks, ends, added, removed, cut, gone, folds, .. } = diff(90) else { return };
        let there = Read::Diff { rows, hunks, ends, added, removed, cut, gone, folds, moved: vec![half] };
        read(&mut m, of, there);
        m.update(Action::DiffMoved { pane: RAIL, at: 40 }.sent_by(Origin::User));
        let of = m.rail_reads().unwrap();
        assert_eq!((of.path.as_str(), of.base.head.as_ref()), ("/code/app/crates/app/src/a.rs", Some(&head)));
        listed(&mut m, vec![File { seen: "2".into(), ..file("crates/app/src/a.rs") }]);
        let of = m.rail_reads().unwrap();
        assert_eq!((of.base.base.as_str(), of.base.head), ("main", None));
    }

    /// The shell read what is not committed, commit `head` checked out.
    pub(in crate::model) fn local(m: &mut Model, head: &str, files: Vec<File>) {
        let (root, head) = (APP.to_string(), Some(head.to_string()));
        let act = Act::Local { root, head, files: Some(files), cut: false };
        m.update(Action::SideRail(act).sent_by(Origin::System));
    }

    #[test]
    fn what_is_not_committed_is_listed_above_what_is_each_with_its_own_diff_and_tick() {
        let mut m = reading();
        listed(&mut m, vec![file("src/a.rs"), file("z.md")]);
        assert_eq!(lines(&m), ["0 src/ 3", "1 src/a.rs", "0 z.md"], "all committed: no headings");
        let a = File { seen: "w1".into(), added: 5, ..file("src/a.rs") };
        local(&mut m, "1", vec![File { status: Status::Added, seen: "w1".into(), ..file("new.rs") }, a.clone()]);
        let all = [
            "uncommitted 2 8",
            "0 src/ 5",
            "1 src/a.rs",
            "0 new.rs",
            "committed 2 6",
            "0 src/ 3",
            "1 src/a.rs",
            "0 z.md",
        ];
        assert_eq!(lines(&m), all);
        // The city lights each once, its lines together.
        let lit: Vec<_> = m.city_at(At::Rail).unwrap().changes.iter().map(|f| (f.path.clone(), f.added)).collect();
        assert_eq!(lit, [("src/a.rs".into(), 8), ("z.md".into(), 3), ("new.rs".into(), 3)]);
        assert_eq!(m.code_button().unwrap().lines, Some((14, 4)));
        // Its building opens the change not committed; the list, either.
        open(&mut m, "src/a.rs");
        let of = |m: &Model| m.rail_reads().map(|of| (of.base.base, of.seen)).unwrap();
        assert_eq!((of(&m), m.rail_is_local()), ((UNCOMMITTED.into(), "w1".into()), true));
        step(&mut m, Step::File { path: "src/a.rs".into(), local: false });
        assert_eq!((of(&m), m.rail_is_local()), (("main".into(), "1".into()), false));
        // Each read by itself; its building once both are.
        let read = |m: &Model| {
            let city = m.city_at(At::Rail).unwrap();
            m.city_reviewed(APP, city.changes).get("src/a.rs").is_some_and(|(read, _)| *read)
        };
        step(&mut m, Step::Done { path: "src/a.rs".into(), folder: false, local: false });
        assert_eq!(
            (m.rail_done(), read(&m), &lines(&m)[2], &lines(&m)[6]),
            (1, false, &"1 src/a.rs".into(), &"1 src/a.rs ✓".into())
        );
        step(&mut m, Step::Done { path: "src".into(), folder: true, local: true });
        assert_eq!((m.rail_done(), read(&m)), (2, true));
        // Closed in one group alone.
        step(&mut m, Step::Folder { path: "src".into(), local: true });
        assert_eq!((lines(&m)[1].as_str(), lines(&m)[4].as_str()), ("0 src/ 5+ ✓", "0 src/ 3 ✓"));
        // As a list: under the same headings.
        step(&mut m, Step::Tree { on: false });
        assert_eq!(
            lines(&m),
            ["uncommitted 2 8", "0 new.rs", "0 src/a.rs ✓", "committed 2 6", "0 z.md", "0 src/a.rs ✓"]
        );
    }

    /// Renamed on the branch, deleted since: each of its two changes says its own.
    #[test]
    fn the_open_files_fate_is_that_of_the_change_shown() {
        let mut m = reading();
        listed(&mut m, vec![File { status: Status::Renamed, from: Some("old.rs".into()), ..file("a.rs") }]);
        local(&mut m, "1", vec![File { status: Status::Removed, seen: "w1".into(), ..file("a.rs") }]);
        let fate = |m: &Model| m.rail_shown_file().and_then(|file| file.fate(80));
        assert_eq!(fate(&m), None);
        step(&mut m, Step::File { path: "a.rs".into(), local: true });
        assert_eq!(fate(&m).as_deref(), Some("This file was deleted"));
        let kept = File { status: Status::Removed, seen: "w1".into(), kept: true, ..file("a.rs") };
        local(&mut m, "1", vec![kept]);
        assert_eq!(fate(&m).as_deref(), Some("Git no longer tracks this file"));
        step(&mut m, Step::File { path: "a.rs".into(), local: false });
        assert_eq!(fate(&m).as_deref(), Some("Renamed from old.rs"));
    }

    #[test]
    fn with_no_base_or_nothing_committed_what_is_not_shows_alone() {
        let mut m = reading();
        listed(&mut m, vec![]);
        local(&mut m, "1", vec![file("a.rs")]);
        assert_eq!(lines(&m), ["uncommitted 1 3", "0 a.rs"]);
        step(&mut m, Step::City { on: false });
        assert_eq!((page(&m).1, m.rail_is_local()), (Some("a.rs"), true));
        local(&mut m, "1", vec![]);
        assert!(lines(&m).is_empty());
    }

    #[test]
    fn a_file_committed_while_its_diff_is_open_shows_what_was_committed() {
        let mut m = reading();
        listed(&mut m, vec![]);
        local(&mut m, "1", vec![file("a.rs")]);
        open(&mut m, "a.rs");
        let asks = |m: &Model| m.changes_asked().iter().find(|(root, ..)| *root == APP).map(|(.., asks)| *asks);
        let was = asks(&m);
        local(&mut m, "1", vec![File { seen: "2".into(), ..file("a.rs") }]);
        assert_eq!((asks(&m), m.rail_reads().unwrap().seen), (was, "2".into()), "the same commit: its diff alone");
        local(&mut m, "2", vec![]);
        assert_ne!(asks(&m), was, "another commit: the branch's change is read again");
        listed(&mut m, vec![File { seen: "3".into(), ..file("a.rs") }]);
        let of = m.rail_reads().unwrap();
        assert_eq!((of.base.base.as_str(), of.seen.as_str(), m.rail_is_local()), ("main", "3", false));
        assert_eq!(page(&m).1, Some("a.rs"));
    }

    /// Too much uncommitted for git to list: another commit checked out is seen all the same, one not read is none.
    #[test]
    fn a_commit_is_seen_while_what_is_not_committed_cannot_be_listed() {
        let mut m = reading();
        listed(&mut m, vec![]);
        local(&mut m, "1", vec![file("a.rs")]);
        let look = |m: &mut Model, head: Option<&str>| {
            let act = Act::Local { root: APP.into(), head: head.map(String::from), files: None, cut: false };
            m.update(Action::SideRail(act).sent_by(Origin::System));
            m.changes[APP].asking
        };
        let was = m.changes[APP].asking;
        assert_eq!((look(&mut m, None), look(&mut m, Some("1"))), (was, was));
        let again = look(&mut m, Some("2"));
        assert_ne!(again, was, "the branch's change is read again");
        assert_eq!((look(&mut m, Some("2")), m.changes[APP].local_files().len()), (again, 1), "once, the files kept");
    }

    /// Its file is in both groups, or a comment is being typed on it: nothing of it goes before the commit is read.
    #[test]
    fn a_commit_keeps_the_open_diff_and_the_comment_typed_on_it() {
        let mut m = reading();
        listed(&mut m, vec![file("a.rs")]);
        local(&mut m, "1", vec![file("a.rs")]);
        open(&mut m, "a.rs");
        let of = m.rail_reads().unwrap();
        read(&mut m, of, diff(90));
        local(&mut m, "2", vec![]);
        assert_eq!((m.rail_is_local(), m.rail_reads()), (true, None), "the branch's files are the last commit's");
        listed(&mut m, vec![File { seen: "2".into(), ..file("a.rs") }]);
        assert_eq!((m.rail_is_local(), m.rail_reads().unwrap().seen), (false, "2".into()));

        local(&mut m, "2", vec![file("a.rs")]);
        step(&mut m, Step::File { path: "a.rs".into(), local: true });
        let of = m.rail_reads().unwrap();
        read(&mut m, of, diff(90));
        let (path, text) = (format!("{APP}/a.rs"), vec!["fn a() {"; 90].join("\n").into());
        let text = Action::ViewerText { pane: RAIL, path: path.clone(), file: path, text, stamp: None };
        m.update(text.sent_by(Origin::System));
        step(&mut m, Step::Keys { on: true });
        for key in ["j", "c"] {
            m.update(Action::ViewerKey { key: key.into() }.sent_by(Origin::User));
        }
        assert!(m.rail_writing());
        local(&mut m, "3", vec![]);
        listed(&mut m, vec![file("a.rs")]);
        assert_eq!((m.rail_writing(), m.rail_is_local(), m.rail_reads()), (true, true, None));
        m.update(Action::InlineCancel.sent_by(Origin::User));
        assert_eq!((m.rail_writing(), m.rail_is_local()), (false, false));
    }

    /// Commit `n`, its parent the one before it.
    pub(in crate::model) fn commit(n: usize, files: &[&str]) -> crate::review::Commit {
        let id = |n: usize| n.to_string().repeat(40);
        let files = files.iter().map(|path| File { seen: format!("{n}"), ..file(path) }).collect();
        crate::review::Commit {
            id: id(n),
            parent: id(n - 1),
            subject: format!("commit {n}"),
            at: 1,
            files,
            cut: false,
            pr: None,
            by: String::new(),
            body: String::new(),
        }
    }

    fn commits(m: &mut Model, commits: Vec<crate::review::Commit>) {
        let (of, asking) = m.rail_commits_asked().expect("they are asked for");
        let by_pr = !of.layers.is_empty();
        let act = Act::Commits { root: of.root, asking, commits: Some(commits), cut: false, by_pr };
        m.update(Action::SideRail(act).sent_by(Origin::System));
        assert_eq!(m.rail_commits_asked(), None, "once");
    }

    #[test]
    fn a_picked_commit_shows_what_it_alone_changed() {
        let mut m = reading();
        listed(&mut m, vec![file("a.rs"), file("b.rs"), file("c.rs")]);
        local(&mut m, "1", vec![file("a.rs")]);
        commits(&mut m, vec![commit(3, &["a.rs", "c.rs"]), commit(2, &["b.rs"]), commit(1, &["a.rs"])]);
        let of = |m: &Model| {
            let at = m.rail_open().map(|open| (open.path.clone(), open.area));
            (m.rail_commit().map(|commit| commit.subject.clone()), at)
        };
        let shows = |m: &Model| m.rail_reads().map(|of| (of.base.base, of.base.head)).unwrap();
        // The city alone: it stays, the commit's files lit.
        let button = m.code_button();
        step(&mut m, Step::Commit { id: Some("2".repeat(40)) });
        assert_eq!((page(&m).0, lines(&m)), (Some(Page::City), vec!["0 b.rs".into()]));
        let lit = |m: &Model| m.city_at(At::Rail).unwrap().changes.iter().map(|f| f.path.clone()).collect::<Vec<_>>();
        assert_eq!((lit(&m), m.code_button()), (vec!["b.rs".into()], button));
        assert!(!m.city_changed(At::Rail, "a.rs") && m.city_changed(At::Rail, "b.rs"));
        open(&mut m, "b.rs");
        assert_eq!(shows(&m), ("1".repeat(40), Some("2".repeat(40))));
        // Its tick is its own.
        step(&mut m, Step::Done { path: "b.rs".into(), folder: false, local: false });
        assert_eq!(m.rail_done(), 1);
        // The next in the order they were made: its first file, as it has none of the one open.
        let turn = |m: &mut Model, forward| {
            m.update(Action::SideRail(Act::Review(Step::Keys { on: true })).sent_by(Origin::System));
            for key in [if forward { "]" } else { "[" }, "k"] {
                m.update(Action::ViewerKey { key: key.into() }.sent_by(Origin::User));
            }
        };
        turn(&mut m, true);
        assert_eq!(of(&m), (Some("commit 3".into()), Some(("a.rs".into(), Area::Branch))));
        turn(&mut m, true);
        assert_eq!(of(&m).0, Some("commit 3".into()), "the last");
        // The open file stays where the commit has it too.
        step(&mut m, Step::Commit { id: Some("1".repeat(40)) });
        assert_eq!(of(&m), (Some("commit 1".into()), Some(("a.rs".into(), Area::Branch))));
        assert_eq!(shows(&m), ("0".repeat(40), Some("1".repeat(40))));
        // One it has not is none to pick; the whole change: its committed diff.
        step(&mut m, Step::Commit { id: Some("9".repeat(40)) });
        assert_eq!(of(&m).0, Some("commit 1".into()));
        step(&mut m, Step::Commit { id: None });
        assert_eq!((of(&m), m.rail_done()), ((None, Some(("a.rs".into(), Area::Branch))), 0));
        assert_eq!(shows(&m), ("main".into(), None));
        // From it, the first made, or the last.
        turn(&mut m, true);
        assert_eq!(of(&m).0, Some("commit 1".into()));
        step(&mut m, Step::Commit { id: None });
        turn(&mut m, false);
        assert_eq!(of(&m).0, Some("commit 3".into()));
    }

    /// Kept while the change is read again; gone then (amended), the whole change shows.
    #[test]
    fn a_picked_commit_stays_until_it_is_gone() {
        let mut m = reading();
        listed(&mut m, vec![file("a.rs"), file("b.rs")]);
        local(&mut m, "1", vec![]);
        commits(&mut m, vec![commit(2, &["b.rs"]), commit(1, &["a.rs"])]);
        step(&mut m, Step::Commit { id: Some("2".repeat(40)) });
        open(&mut m, "b.rs");
        let picked = |m: &Model| m.rail_commit().map(|commit| commit.subject.clone());
        local(&mut m, "2", vec![]);
        assert_eq!((picked(&m), m.rail_commits_asked()), (Some("commit 2".into()), None), "the change first");
        listed(&mut m, vec![file("a.rs"), file("b.rs"), file("c.rs")]);
        assert_eq!((picked(&m), lines(&m)), (Some("commit 2".into()), vec!["0 b.rs".into()]));
        commits(&mut m, vec![commit(3, &["b.rs", "c.rs"]), commit(1, &["a.rs"])]);
        assert_eq!((picked(&m), m.rail_reads().unwrap().base.base.as_str()), (None, "main"));
        assert_eq!(page(&m).1, Some("b.rs"));
        // One with no file, then none read: nothing stays open on the wrong change.
        local(&mut m, "3", vec![]);
        listed(&mut m, vec![file("a.rs")]);
        commits(&mut m, vec![commit(4, &[])]);
        step(&mut m, Step::Commit { id: Some("4".repeat(40)) });
        assert_eq!((m.rail_reads(), m.rail_diff().map(|(path, _)| path)), (None, None));
    }

    /// Another base wanted: the commits wait for the files read from it, not from the one before.
    #[test]
    fn commits_are_read_from_the_base_the_files_are() {
        let mut m = reading();
        listed(&mut m, vec![file("a.rs")]);
        local(&mut m, "1", vec![]);
        commits(&mut m, vec![commit(1, &["a.rs"])]);
        let was = m.changes[APP].asking;
        std::sync::Arc::make_mut(m.changes.get_mut(APP).unwrap()).asked = vec!["other".into()];
        m.update(Action::SetRepos { repos: m.repos.clone() }.sent_by(Origin::System));
        assert!(m.changes[APP].asking > was);
        assert_eq!((m.rail_commits_asked(), m.rail_commits().len()), (None, 1));
        listed(&mut m, vec![file("a.rs")]);
        assert_eq!(m.rail_commits_asked().unwrap().0.head.as_deref(), Some("1"), "to the commit the files are of");
    }

    /// One with no file is gone past; a strip of another diff opens the picked commit's all the same; and a
    /// comment on a commit of the branch's own is on what is checked out.
    #[test]
    fn a_commit_with_no_file_an_old_strip_and_a_comment() {
        let mut m = reading();
        listed(&mut m, vec![file("a.rs"), file("c.rs")]);
        local(&mut m, "1", vec![]);
        commits(&mut m, vec![commit(4, &[]), commit(3, &["c.rs"]), commit(2, &[]), commit(1, &["a.rs"])]);
        let id = |n: usize| Some(n.to_string().repeat(40));
        assert_eq!((m.rail_commit_next(true), m.rail_commit_next(false)), (id(1).as_deref(), id(3).as_deref()));
        step(&mut m, Step::Commit { id: id(1) });
        assert_eq!((m.rail_commit_next(true), m.rail_commit_next(false)), (id(3).as_deref(), None));
        step(&mut m, Step::Commit { id: id(3) });
        assert_eq!((m.rail_commit_next(true), m.rail_commit_next(false)), (None, id(1).as_deref()));

        let strip = |base: usize, head: usize| crate::model::city::Hunk {
            row: 0,
            base: base.to_string().repeat(40),
            head: head.to_string().repeat(40),
        };
        m.rail_file(Area::Branch, "c.rs", Some(strip(7, 8)));
        assert_eq!((m.rail_reads().unwrap().base.head, m.rail_open().unwrap().pinned.is_some()), (id(3), false));
        m.rail_file(Area::Branch, "c.rs", Some(strip(2, 3)));
        assert!(m.rail_open().unwrap().pinned.is_some());

        let said = |m: &Model| m.comment_place(RAIL).unwrap();
        assert_eq!(said(&m).base.as_deref(), Some("2222222 at 3333333"));
        assert!(said(&m).on_checkout(None));
        std::sync::Arc::make_mut(m.changes.get_mut(APP).unwrap()).commits = None;
        assert!(!said(&m).on_checkout(None), "not one of its own");
    }

    /// What is not committed is on what is checked out: another pull request of the stack has none of it.
    #[test]
    fn another_pull_request_picked_has_nothing_uncommitted() {
        let mut m = reading();
        let oid = |n: u32| Some(n.to_string().repeat(40));
        let pr = |number: u32, head: &str, base: &str| crate::prs::Pr {
            number,
            head_ref_name: Some(head.into()),
            base_ref_name: Some(base.into()),
            head_ref_oid: oid(number),
            url: Some(format!("https://github.com/o/app/pull/{number}")),
            head_repository_owner: Some(crate::prs::Login { login: "o".into() }),
            head_repository: Some(crate::prs::Named { name: "app".into() }),
            ..Default::default()
        };
        let mut repos = m.repos.clone();
        repos[0].branch = Some("top".into());
        m.update(Action::SetRepos { repos }.sent_by(Origin::System));
        let (path, name, slug) = (APP.into(), "top".into(), Some("o/app".into()));
        let branches =
            vec![crate::prs::Branch { path, name, slug, tracked: false, upstream: None, oid: None, prs: None }];
        let prs = vec![pr(1, "low", "main"), pr(2, "top", "low")];
        m.update(Action::SetPrs { repo: APP.into(), branches, prs }.sent_by(Origin::System));
        let answer = |m: &mut Model, files: Vec<File>| {
            let change = m.changes[APP].clone();
            let (root, asked, head) = (APP.into(), change.asked.clone(), change.head.clone());
            let base = asked.first().cloned();
            let read = Action::ReviewListed { root, asked, base, files: Some(files), cut: false, head };
            m.update(read.sent_by(Origin::System));
        };
        answer(&mut m, vec![file("z.md")]);
        local(&mut m, "1", vec![file("a.rs"), file("n.rs")]);
        // One commit of it picked: another pull request has its own, all of them again.
        commits(&mut m, vec![commit(1, &["z.md"])]);
        step(&mut m, Step::Commit { id: Some("1".repeat(40)) });
        m.update(Action::ChangesPr { root: APP.into(), number: Some(1) }.sent_by(Origin::User));
        assert!(m.rail_commit().is_none() && m.rail_commits().is_empty());
        m.update(Action::ChangesPr { root: APP.into(), number: None }.sent_by(Origin::User));
        answer(&mut m, vec![file("z.md")]);
        commits(&mut m, vec![commit(1, &["z.md"])]);
        assert!(m.rail_commit().is_none());
        open(&mut m, "a.rs");
        assert!(m.rail_is_local());
        m.update(Action::ChangesPr { root: APP.into(), number: Some(1) }.sent_by(Origin::User));
        assert_eq!((m.rail_reads(), lines(&m)), (None, vec![]), "being read");
        // Its own diff of the same file; read again meanwhile, what is not committed is still none of it.
        answer(&mut m, vec![file("a.rs")]);
        local(&mut m, "1", vec![file("a.rs")]);
        let of = m.rail_reads().unwrap();
        assert_eq!((of.base.head, m.rail_is_local(), lines(&m)), (oid(1), false, vec!["0 a.rs".into()]));
        assert_eq!(m.city_at(At::Rail).unwrap().changes.len(), 1);
        step(&mut m, Step::File { path: "a.rs".into(), local: true });
        assert!(!m.rail_is_local());
        // Read again with nothing in it: no diff of what is checked out stays.
        m.update(Action::ChangesPr { root: APP.into(), number: None }.sent_by(Origin::User));
        answer(&mut m, vec![]);
        assert!(m.rail_is_local());
        m.update(Action::ChangesPr { root: APP.into(), number: Some(1) }.sent_by(Origin::User));
        answer(&mut m, vec![]);
        assert_eq!((m.rail_reads(), m.rail_diff().map(|(path, _)| path)), (None, None));
        answer(&mut m, vec![file("a.rs")]);
        open(&mut m, "a.rs");
        // Back: there again, the file open in it, once the branch's change is read.
        m.update(Action::ChangesPr { root: APP.into(), number: None }.sent_by(Origin::User));
        assert!(!m.rail_is_local());
        answer(&mut m, vec![file("z.md")]);
        assert_eq!(lines(&m), ["uncommitted 1 3", "0 a.rs", "committed 1 3", "0 z.md"]);
        assert_eq!((m.rail_is_local(), m.rail_reads().unwrap().base.base.as_str()), (true, UNCOMMITTED));
        // The whole stack, and one commit picked, between two pull requests' own: that commit's alone. No numbers, and
        // a comment there is offered to none of them.
        m.update(Action::ChangesWhole { root: APP.into(), whole: true }.sent_by(Origin::User));
        answer(&mut m, vec![file("z.md")]);
        open(&mut m, "z.md");
        let layers = |m: &Model| m.viewer(RAIL).unwrap().base.as_ref().unwrap().layers.len();
        assert_eq!(layers(&m), 2);
        commits(&mut m, vec![commit(2, &["z.md"]), commit(1, &["z.md"])]);
        step(&mut m, Step::Commit { id: oid(2) });
        let of = m.rail_reads().unwrap().base;
        assert_eq!((Some(of.base), of.head, layers(&m)), (oid(1), oid(2), 0));
        assert_eq!((m.viewer_prs(RAIL), m.comment_spots(RAIL, None)), (Vec::new(), Vec::new()));
        // Each pull request's under its heading, the top one's first, over them those of none.
        std::sync::Arc::make_mut(m.changes.get_mut(APP).unwrap()).commits_of = None;
        assert_eq!(m.rail_commits_asked().unwrap().0.layers.len(), 2);
        let of = |n: usize, pr: Option<u32>| crate::review::Commit { pr, ..commit(n, &["z.md"]) };
        commits(&mut m, vec![of(1, Some(1)), of(4, Some(2)), of(3, Some(1)), of(5, None), of(2, Some(2))]);
        let says = |m: &Model| -> Vec<String> {
            let line = |line| match line {
                CommitLine::All => "all".into(),
                CommitLine::Pr { number, commits, shut, picked, .. } => {
                    let marks = [if shut { "+" } else { "" }, if picked { "*" } else { "" }].concat();
                    format!("#{} {commits}{marks}", number.unwrap_or(0))
                }
                CommitLine::Commit(at) => m.rail_commits()[at].subject.clone(),
            };
            m.rail_commit_lines().into_iter().map(line).collect()
        };
        let all = ["all", "#0 1", "commit 5", "#2 2", "commit 4", "commit 2", "#1 2", "commit 1", "commit 3"];
        assert_eq!(says(&m), all);
        // Folded, the one picked is said by its heading; gone to by key, the heading opens.
        assert_eq!(m.rail_commit().map(|commit| commit.subject.as_str()), Some("commit 2"));
        step(&mut m, Step::CommitsPr { number: Some(2) });
        step(&mut m, Step::CommitsPr { number: Some(1) });
        step(&mut m, Step::CommitsPr { number: Some(9) });
        assert_eq!(says(&m), ["all", "#0 1", "commit 5", "#2 2+*", "#1 2+"]);
        assert_eq!(m.rail_commit_next(false), oid(1).as_deref(), "on into the one under it");
        step(&mut m, Step::Commit { id: oid(1) });
        assert_eq!(says(&m), ["all", "#0 1", "commit 5", "#2 2+", "#1 2", "commit 1", "commit 3"]);
        // All made again since, not pushed: of none of them, and said so.
        std::sync::Arc::make_mut(m.changes.get_mut(APP).unwrap()).commits_of = None;
        commits(&mut m, vec![of(4, None), of(3, None)]);
        assert_eq!(says(&m), ["all", "#0 2", "commit 4", "commit 3"]);
        // Back to one: its commits are others.
        m.update(Action::ChangesWhole { root: APP.into(), whole: false }.sent_by(Origin::User));
        assert!(m.rail_commit().is_none() && m.rail_commits().is_empty());
        // Pushed to: the commit picked stays while it is read again.
        m.update(Action::ChangesPr { root: APP.into(), number: Some(1) }.sent_by(Origin::User));
        answer(&mut m, vec![file("a.rs")]);
        commits(&mut m, vec![commit(1, &["a.rs"])]);
        step(&mut m, Step::Commit { id: Some("1".repeat(40)) });
        let (path, name, slug) = (APP.into(), "top".into(), Some("o/app".into()));
        let branches =
            vec![crate::prs::Branch { path, name, slug, tracked: false, upstream: None, oid: None, prs: None }];
        let prs = vec![crate::prs::Pr { head_ref_oid: oid(5), ..pr(1, "low", "main") }, pr(2, "top", "low")];
        m.update(Action::SetPrs { repo: APP.into(), branches, prs }.sent_by(Origin::System));
        assert_eq!((m.changes[APP].head.clone(), m.rail_commits_asked()), (oid(5), None));
        assert!(m.rail_commit().is_some());
        answer(&mut m, vec![file("a.rs"), file("b.rs")]);
        assert!(m.rail_commit().is_some());
        commits(&mut m, vec![commit(5, &["b.rs"]), commit(1, &["a.rs"])]);
        assert_eq!(m.rail_commit().map(|commit| commit.subject.as_str()), Some("commit 1"));
    }

    /// `]f` goes from what is not committed on to what is.
    #[test]
    fn bracket_f_goes_on_from_the_uncommitted_files() {
        let mut m = reading();
        listed(&mut m, vec![file("a.rs"), file("b.rs")]);
        local(&mut m, "1", vec![file("a.rs")]);
        open(&mut m, "a.rs");
        let at = |m: &mut Model, forward| {
            m.rail_file_step(forward);
            m.rail_open().map(|open| (open.path.clone(), open.area)).unwrap()
        };
        assert_eq!(at(&mut m, true), ("a.rs".into(), Area::Branch));
        assert_eq!(at(&mut m, true), ("b.rs".into(), Area::Branch));
        at(&mut m, false);
        assert_eq!(at(&mut m, false), ("a.rs".into(), Area::Uncommitted));
    }

    /// The next file not read is read ahead: as its click then asks for it.
    #[test]
    fn the_next_file_is_read_ahead_as_its_click_asks() {
        let mut m = reading();
        let paths: Vec<String> = m.rail_files().iter().map(|file| file.path.clone()).collect();
        let order: Vec<String> =
            m.rail_order(&m.rail_change().unwrap().1).iter().map(|at| paths[*at].clone()).collect();
        assert_eq!(m.rail_next(), Some((Area::Branch, order[0].as_str())), "none open: the first");
        // A picture has no moved code to have ready.
        let mut picture = m.city_change(At::Rail).unwrap().files().to_vec();
        picture.iter_mut().find(|file| file.path == order[0]).unwrap().binary = true;
        let was = m.city_change(At::Rail).unwrap().files().to_vec();
        listed(&mut m, picture);
        assert_eq!(m.rail_next(), Some((Area::Branch, order[1].as_str())));
        listed(&mut m, was);
        open(&mut m, &order[0]);
        assert_eq!(m.rail_next(), Some((Area::Branch, order[1].as_str())));
        step(&mut m, Step::Done { path: order[1].clone(), folder: false, local: false });
        assert_eq!(m.rail_next(), order.get(2).map(|path| (Area::Branch, path.as_str())));
        let ahead = m.rail_reads_of(Area::Branch, &order[1]);
        open(&mut m, &order[1]);
        assert_eq!(m.rail_reads(), ahead);
        // Another file changed again: moved code may be elsewhere now.
        let was = m.rail_change_id();
        listed(&mut m, vec![File { seen: "2".into(), ..file("z.md") }]);
        assert_ne!(m.rail_change_id(), was);
    }

    #[test]
    fn only_the_user_reads_there_and_only_the_shell_says_what_was_read() {
        let mut m = reading();
        for origin in [Origin::Socket, Origin::System] {
            m.update(Action::SideRail(Act::Review(Step::City { on: false })).sent_by(origin));
        }
        assert_eq!(page(&m), (Some(Page::City), None));
        open(&mut m, "z.md");
        let act = Act::Local { root: APP.into(), head: None, files: Some(vec![file("n.rs")]), cut: false };
        m.update(Action::SideRail(act).sent_by(Origin::Socket));
        assert!(!m.rail_files().iter().any(|file| file.path == "n.rs"));
        let act = Act::Read { of: m.rail_reads().unwrap(), read: Read::NoChange };
        m.update(Action::SideRail(act).sent_by(Origin::Socket));
        assert_eq!(m.rail_diff().unwrap().1.read, Read::Reading);
    }
}
