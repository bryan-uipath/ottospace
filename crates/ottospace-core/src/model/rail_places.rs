//! The worktrees and repositories the side rail's display may show instead of the workspace's own: a list, opened by
//! the checkout's name there, or by itself while there is nothing to show. A pick changes that display alone.
//! Design: `docs/ai/side-rail/plan.md`.

use std::collections::HashMap;

use super::Model;
use super::city::At;
use super::repo_dots::Activity;
use super::worktrees::paths;

/// A checkout's change from its base.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Lines {
    pub files: usize,
    pub added: u32,
    pub removed: u32,
}

/// The list's parts, top first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// An agent works there, or needs the user.
    Agents,
    /// Something changed there, or a worktree not read yet.
    Changes,
    /// The other repositories' own folders.
    Repos,
    /// Worktrees where nothing changed.
    Rest,
}

/// A row of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub path: String,
    /// A worktree's branch, or a repository's name.
    pub name: String,
    /// A worktree's repository.
    pub repo: Option<String>,
    pub part: Part,
    pub activity: Activity,
    /// None: not read, or git could not.
    pub lines: Option<Lines>,
    /// On that display now.
    pub shown: bool,
    /// The front workspace's own.
    pub own: bool,
}

/// The user's pick.
#[derive(Clone, Debug, PartialEq)]
struct Pick {
    path: String,
    /// Kept over a workspace that has a checkout of its own.
    kept: bool,
    /// The front workspace's own as it was picked: another gives way to it.
    over: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Places {
    pick: Option<Pick>,
    /// Opened by the user.
    open: bool,
    /// The list's rows while it is shown, each in its part: none moves under the pointer.
    order: Vec<(Part, String)>,
    lines: HashMap<String, Lines>,
    /// Up by one each time the changes are to be read again; the backdrop was in sight at the last step.
    asked: u64,
    seen: bool,
}

impl Model {
    /// The checkout the user picked for the rail's display, while Repos lists it.
    pub(super) fn rail_picked(&self) -> Option<&str> {
        let pick = self.side_rail.reading.places.pick.as_ref()?;
        self.repo_listed(&pick.path).then_some(pick.path.as_str())
    }

    /// The pick stays as the user changes workspace; none: nothing is picked.
    pub fn rail_pick_kept(&self) -> Option<bool> {
        self.rail_picked()?;
        self.side_rail.reading.places.pick.as_ref().map(|pick| pick.kept)
    }

    /// The front workspace's own checkout, or its report's: what a pick stands in for.
    fn rail_theirs(&self) -> Option<String> {
        self.own_folder(At::Rail).or_else(|| self.rail_report()).map(String::from)
    }

    fn rail_places_shown(&self) -> bool {
        self.side_rail_code_frame().is_some()
            && !self.repos.is_empty()
            && (self.side_rail.reading.places.open || self.empty_folder(At::Rail).is_none())
    }

    /// The list, while it is shown.
    pub fn rail_places(&self) -> Option<Vec<Place>> {
        if !self.rail_places_shown() {
            return None;
        }
        let (places, placed) = (&self.side_rail.reading.places, self.placed());
        let (shown, own) = (self.empty_folder(At::Rail), self.rail_theirs());
        let row = |(part, path): &(Part, String)| {
            let repo = self.repos.iter().find(|repo| paths(repo).any(|of| of == path))?;
            let tree = repo.worktrees.iter().find(|tree| tree.path == *path && repo.path != *path);
            Some(Place {
                path: path.clone(),
                name: tree.map_or(&*repo.name, |tree| tree.label()).to_string(),
                repo: tree.map(|_| repo.name.clone()),
                part: *part,
                activity: self.activity(&[path], &placed).0,
                lines: places.lines.get(path).copied(),
                shown: shown == Some(path),
                own: own.as_ref() == Some(path),
            })
        };
        Some(places.order.iter().filter_map(row).collect())
    }

    /// Every checkout in its part, the most useful first: one that needs the user, then by its last task.
    fn rail_places_order(&self) -> Vec<(Part, String)> {
        let placed = self.placed();
        let mut used: HashMap<&str, u64> = HashMap::new();
        for task in &self.tasks.list {
            let at = task.started_at.max(task.created).unwrap_or(0);
            let repo = self.task_repo(task).map(|repo| repo.path.as_str());
            for path in self.task_checkout(task).into_iter().chain(repo) {
                let last = used.entry(path).or_default();
                *last = at.max(*last);
            }
        }
        let place = |path, own: bool| {
            let activity = self.activity(&[path], &placed).0;
            let part = match self.side_rail.reading.places.lines.get(path) {
                _ if activity != Activity::Idle => Part::Agents,
                Some(lines) if lines.files > 0 => Part::Changes,
                _ if own => Part::Repos,
                None => Part::Changes,
                Some(_) => Part::Rest,
            };
            let used = used.get(path).copied().unwrap_or(0);
            ((part, std::cmp::Reverse(activity), std::cmp::Reverse(used)), path)
        };
        let mut all: Vec<_> =
            self.repos.iter().flat_map(|repo| paths(repo).map(move |path| place(path, path == repo.path))).collect();
        all.sort_by_key(|(key, _)| *key);
        let mut order: Vec<(Part, String)> = Vec::new();
        for ((part, ..), path) in all {
            // A folder listed twice is one row.
            if !order.iter().any(|(_, of)| of == path) {
                order.push((part, path.to_string()));
            }
        }
        order
    }

    /// The checkouts whose change the list says, each with the bases to read it from, as the list has them; read
    /// again when the number moves. None before the backdrop was opened.
    pub fn rail_places_asked(&self) -> (u64, Vec<(String, Vec<String>)>) {
        let base = |path: &str| {
            let pr = self.checkout_pr(path).and_then(|pr| pr.base_ref_name.as_deref());
            (path.to_string(), crate::review::bases(pr))
        };
        let order = self.rail_places_order();
        (self.rail_places_ask(), order.iter().map(|(_, path)| base(path)).collect())
    }

    /// The number alone: asked each tick.
    pub fn rail_places_ask(&self) -> u64 {
        self.side_rail.reading.places.asked
    }

    /// The shell read a checkout's change; none: git could not.
    pub(super) fn rail_counted(&mut self, path: String, lines: Option<Lines>) {
        if !self.repo_listed(&path) {
            return;
        }
        let all = &mut self.side_rail.reading.places.lines;
        match lines {
            Some(lines) => drop(all.insert(path, lines)),
            None => drop(all.remove(&path)),
        }
    }

    pub(super) fn rail_places_open(&mut self, on: bool) {
        self.side_rail.reading.places.open = on && self.side_rail_code_frame().is_some();
    }

    /// The user picked `path`. The workspace's own: as if nothing was.
    pub(super) fn rail_show(&mut self, path: String) {
        if self.side_rail_code_frame().is_none() || !self.repo_listed(&path) {
            return;
        }
        let over = self.rail_theirs();
        let places = &mut self.side_rail.reading.places;
        places.open = false;
        let kept = places.pick.take().is_some_and(|pick| pick.kept);
        if over.as_ref() != Some(&path) {
            places.pick = Some(Pick { path, kept, over });
        }
    }

    pub(super) fn rail_keep(&mut self, on: bool) {
        let over = self.rail_theirs();
        if let Some(pick) = self.side_rail.reading.places.pick.as_mut() {
            // Let go, it stays until the next workspace.
            (pick.kept, pick.over) = (on, over);
        }
    }

    /// After every step: a pick gives way to another workspace's own checkout; the list's order is set as it opens.
    pub(super) fn settle_rail_places(&mut self) {
        let theirs = self.rail_theirs();
        if let Some(pick) = self.side_rail.reading.places.pick.as_mut() {
            let gives = theirs.is_some() && pick.over != theirs && !pick.kept;
            // Through one with none, back on the one it was picked over is a change too.
            pick.over = theirs;
            if gives || self.rail_picked().is_none() {
                self.side_rail.reading.places.pick = None;
            }
        }
        let seen = self.side_rail_code_frame().is_some();
        let listed: Vec<String> = self.repos.iter().flat_map(paths).map(String::from).collect();
        let places = &mut self.side_rail.reading.places;
        places.open &= seen;
        places.lines.retain(|path, _| listed.contains(path));
        let opened = seen && !std::mem::replace(&mut places.seen, seen);
        let (shown, had) = (self.rail_places_shown(), !self.side_rail.reading.places.order.is_empty());
        if shown {
            let order = self.rail_places_order();
            let places = &mut self.side_rail.reading.places;
            // Shown already: one listed since goes last in its part.
            places.order.retain(|(_, path)| listed.contains(path));
            let new: Vec<_> =
                order.into_iter().filter(|(_, path)| !places.order.iter().any(|o| o.1 == *path)).collect();
            places.order.extend(new);
            places.order.sort_by_key(|(part, _)| *part);
        } else {
            self.side_rail.reading.places.order.clear();
        }
        if opened || shown && !had {
            self.side_rail.reading.places.asked += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::rail_review::Step;
    use crate::model::side_rail::Act;
    use crate::model::{Action, HOME_TAB, Origin};
    use crate::repos::{Repo, Worktree};

    fn tree(name: &str) -> Worktree {
        Worktree { name: name.into(), path: format!("/w/{name}"), branch: Some(format!("fix/{name}")), locked: false }
    }

    fn repo(name: &str, worktrees: Vec<Worktree>) -> Repo {
        Repo { name: name.into(), path: format!("/code/{name}"), branch: Some("main".into()), worktrees }
    }

    fn step(m: &mut Model, step: Step) {
        m.update(Action::SideRail(Act::Review(step)).sent_by(Origin::User));
    }

    fn count(m: &mut Model, path: &str, files: usize) {
        let lines = Some(Lines { files, added: 5, removed: 2 });
        m.update(Action::SideRail(Act::Counted { path: path.into(), lines }).sent_by(Origin::System));
    }

    fn go(m: &mut Model, tab: u32) {
        let index = m.tabs.iter().position(|of| of.id == tab).unwrap();
        m.update(Action::SelectTab { index });
    }

    fn shown(m: &Model) -> Option<&str> {
        m.empty_folder(At::Rail)
    }

    fn names(m: &Model) -> Vec<(Part, String)> {
        m.rail_places().expect("the list is shown").into_iter().map(|place| (place.part, place.name)).collect()
    }

    /// The backdrop open on the other display, Home in front; two repositories, the first with two worktrees.
    fn backdrop() -> Model {
        let mut m = Model::default();
        let repos = vec![repo("app", vec![tree("a"), tree("b")]), repo("web", vec![])];
        m.update(Action::SetRepos { repos }.sent_by(Origin::System));
        let display = |uid: &str, x| {
            let frame = crate::ax::Frame::new(x, 0., 1920., 1080.);
            crate::model::displays::Display { uid: uid.into(), frame, scale: 2., visible: None }
        };
        let displays = vec![display("a", -1920.), display("b", 0.)];
        m.update(Action::SetDisplays { displays, main: Some("b".into()) }.sent_by(Origin::System));
        go(&mut m, HOME_TAB);
        m.update(Action::SideRail(Act::Code).sent_by(Origin::User));
        m
    }

    /// Nothing to show: the list is there by itself; its rows stay put as they are read, and are in order next time.
    #[test]
    fn with_nothing_to_show_the_list_is() {
        use Part::*;
        let mut m = backdrop();
        assert_eq!((shown(&m), m.rail_places_ask()), (None, 1));
        let row = |part, name: &str| (part, name.to_string());
        let first = [row(Changes, "fix/a"), row(Changes, "fix/b"), row(Repos, "app"), row(Repos, "web")];
        assert_eq!(names(&m), first);
        assert_eq!(m.rail_places().unwrap()[0].repo.as_deref(), Some("app"));
        count(&mut m, "/w/a", 0);
        count(&mut m, "/w/b", 2);
        count(&mut m, "/code/web", 1);
        count(&mut m, "/code/none", 1);
        assert_eq!(names(&m), first, "none moves under the pointer");
        assert_eq!(m.rail_places().unwrap()[1].lines, Some(Lines { files: 2, added: 5, removed: 2 }));
        step(&mut m, Step::Show { path: "/w/a".into() });
        assert_eq!((shown(&m), m.rail_places()), (Some("/w/a"), None));
        step(&mut m, Step::Places { on: true });
        assert_eq!(names(&m), [row(Changes, "fix/b"), row(Changes, "web"), row(Repos, "app"), row(Rest, "fix/a")]);
        assert_eq!(m.rail_places_ask(), 2, "read again as it opens");
        // One listed meanwhile joins its part.
        let repos = vec![repo("app", vec![tree("a"), tree("b"), tree("c")]), repo("web", vec![])];
        m.update(Action::SetRepos { repos }.sent_by(Origin::System));
        assert_eq!(names(&m)[2], row(Changes, "fix/c"));
        // Out of sight, it is closed.
        m.update(Action::SideRail(Act::Code).sent_by(Origin::User));
        m.update(Action::SideRail(Act::Code).sent_by(Origin::User));
        assert_eq!((shown(&m), m.rail_places()), (Some("/w/a"), None));
    }

    /// A pick is the rail's display's alone. It gives way to the next workspace with a checkout, unless kept.
    #[test]
    fn a_pick_gives_way_to_another_workspaces_own_checkout_unless_kept() {
        let mut m = backdrop();
        m.update(Action::RepoClick { path: "/code/app".into(), axis: crate::Axis::Right });
        let app = m.tabs[m.active].id;
        m.update(Action::RepoClick { path: "/code/web".into(), axis: crate::Axis::Right });
        let web = m.tabs[m.active].id;
        go(&mut m, app);
        assert_eq!((shown(&m), m.rail_pick_kept()), (Some("/code/app"), None));
        let pick = |m: &mut Model| step(m, Step::Show { path: "/w/b".into() });
        pick(&mut m);
        assert_eq!((shown(&m), m.rail_pick_kept()), (Some("/w/b"), Some(false)));
        assert_eq!(m.own_folder(At::Rail), Some("/code/app"), "ottospace's window: as it was");
        assert!(!m.rail_is_last());
        // Through Home it stays; then the workspace it was picked over is a change as any other.
        go(&mut m, HOME_TAB);
        assert_eq!(shown(&m), Some("/w/b"));
        go(&mut m, app);
        assert_eq!((shown(&m), m.rail_pick_kept()), (Some("/code/app"), None));
        pick(&mut m);
        step(&mut m, Step::Keep { on: true });
        go(&mut m, web);
        assert_eq!((shown(&m), m.rail_pick_kept()), (Some("/w/b"), Some(true)));
        // Let go there, it stays until the next.
        step(&mut m, Step::Keep { on: false });
        assert_eq!(shown(&m), Some("/w/b"));
        go(&mut m, app);
        assert_eq!(shown(&m), Some("/code/app"));
        // The workspace's own picked, or the pick's worktree gone: nothing is.
        pick(&mut m);
        step(&mut m, Step::Show { path: "/code/app".into() });
        assert_eq!((shown(&m), m.rail_pick_kept()), (Some("/code/app"), None));
        pick(&mut m);
        m.update(Action::SetRepos { repos: vec![repo("app", vec![]), repo("web", vec![])] }.sent_by(Origin::System));
        assert_eq!((shown(&m), m.rail_pick_kept()), (Some("/code/app"), None));
        // Only the user picks.
        let show = Action::SideRail(Act::Review(Step::Show { path: "/code/web".into() }));
        m.update(show.sent_by(Origin::Socket));
        assert_eq!(shown(&m), Some("/code/app"));
    }
}
