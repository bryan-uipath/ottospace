//! The worktrees and repositories the side rail's display may show instead of the workspace's own: a list, opened by
//! the checkout's name there, or by itself while there is nothing to show. A pick changes that display alone.
//! Design: `docs/ai/side-rail/plan.md`.

use std::collections::HashMap;

use super::city::At;
use super::repo_dots::{Activity, Dot};
use super::worktrees::{Placed, paths};
use super::{Model, Owner};

/// A checkout's change from its base.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Lines {
    pub files: usize,
    pub added: u32,
    pub removed: u32,
    /// Not all of it: too many files.
    pub cut: bool,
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
    /// Worktrees with nothing committed.
    Rest,
    /// Listed since the list opened: after the others, which stay where they are.
    New,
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
    pub dot: Dot,
    /// None: not read, or git could not.
    pub lines: Option<Lines>,
    /// On that display now.
    pub shown: bool,
    /// The front workspace's own.
    pub own: bool,
}

type Front = (Owner, Option<String>);

/// The user's pick.
#[derive(Clone, Debug, PartialEq)]
struct Pick {
    path: String,
    /// Kept over a workspace that has a checkout of its own.
    kept: bool,
    /// The front workspace, and its tab's own folder: at another with a checkout it gives way.
    over: Option<Front>,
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
        self.side_rail.reading.places.pick.as_ref().map(|pick| pick.kept)
    }

    fn rail_front(&self) -> Option<Front> {
        self.tabs.get(self.active).map(|tab| (tab.space.clone(), tab.folder.clone()))
    }

    /// The front workspace's own checkout, or its report's: what a pick stands in for.
    fn rail_theirs(&self) -> Option<String> {
        self.own_folder(At::Rail).or_else(|| self.rail_report()).map(String::from)
    }

    /// The list is shown (`rail_places`).
    pub fn rail_places_shown(&self) -> bool {
        self.code_open()
            && !self.repos.is_empty()
            && (self.side_rail.reading.places.open || self.empty_folder(At::Rail).is_none())
    }

    /// The list, while it is shown.
    pub fn rail_places(&self) -> Option<Vec<Place>> {
        if !self.rail_places_shown() {
            return None;
        }
        let (places, placed, waiting) = (&self.side_rail.reading.places, self.placed(), self.rail_waiting());
        let (shown, own) = (self.empty_folder(At::Rail), self.rail_theirs());
        let row = |(part, path): &(Part, String)| {
            Some(Place {
                path: path.clone(),
                name: self.checkout_title(path)?,
                repo: self.linked_worktree(path).map(|(repo, _)| repo.name.clone()),
                part: *part,
                dot: self.rail_dot(path, &placed, &waiting),
                lines: places.lines.get(path).copied(),
                shown: shown == Some(path),
                own: own.as_ref() == Some(path),
            })
        };
        Some(places.order.iter().filter_map(row).collect())
    }

    /// The checkouts a session in a terminal, no task's, needs the user in.
    fn rail_waiting(&self) -> Vec<&str> {
        let cards = self.session_cards().into_iter().filter(|card| card.state == crate::sessions::CardState::NeedsYou);
        cards.filter_map(|card| self.card_checkout(&card)).collect()
    }

    /// The listed checkout a session's card is of: as listed, else its terminal's folder.
    pub(super) fn card_checkout(&self, card: &crate::sessions::Card) -> Option<&str> {
        let listed = self.session(&card.row.runner, &card.row.id).and_then(|found| self.checkout_at(&found.repo));
        let terminal = || self.terminals.iter().find(|t| Some(t.pane) == card.row.pane)?.cwd.as_deref();
        listed.or_else(|| self.checkout_at(terminal()?))
    }

    /// A checkout's dot (`checkout_dot`), such a session's too. No commit's pulse.
    fn rail_dot(&self, path: &str, placed: &[Placed], waiting: &[&str]) -> Dot {
        let dot = self.dot(path, 0, placed);
        let waits = dot.activity != Activity::NeedsYou && waiting.contains(&path);
        if waits { Dot { activity: Activity::NeedsYou, task: None, ..dot } } else { dot }
    }

    /// Every checkout in its part, the most useful first: one that needs the user, then by its last task.
    fn rail_places_order(&self) -> Vec<(Part, String)> {
        let (placed, waiting) = (self.placed(), self.rail_waiting());
        let mut used: HashMap<&str, u64> = HashMap::new();
        for task in &self.tasks.list {
            let at = task.started_at.max(task.created).unwrap_or(0);
            // Work in a repository's worktree is use of the repository.
            let repo = self.task_repo(task).map(|repo| repo.path.as_str());
            for path in self.task_checkout(task).into_iter().chain(repo) {
                let last = used.entry(path).or_default();
                *last = at.max(*last);
            }
        }
        let place = |path, own: bool| {
            let activity = self.rail_dot(path, &placed, &waiting).activity;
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
        all.into_iter().map(|((part, ..), path)| (part, path.to_string())).collect()
    }

    /// The checkouts whose change the list says, each with the bases to read it from, as the list has them.
    pub fn rail_places_asked(&self) -> Vec<(String, Vec<String>)> {
        let base = |path: String| {
            let pr = self.checkout_pr(&path).and_then(|pr| pr.base_ref_name.as_deref());
            let bases = crate::review::bases(pr);
            (path, bases)
        };
        self.rail_places_order().into_iter().map(|(_, path)| base(path)).collect()
    }

    /// They are to be read again when this moves.
    pub fn rail_places_ask(&self) -> u64 {
        self.side_rail.reading.places.asked
    }

    /// The shell read a checkout's change; none: git could not.
    pub(super) fn rail_counted(&mut self, path: String, lines: Option<Lines>) {
        let all = &mut self.side_rail.reading.places.lines;
        match lines {
            Some(lines) => drop(all.insert(path, lines)),
            None => drop(all.remove(&path)),
        }
    }

    pub(super) fn rail_places_open(&mut self, on: bool) {
        self.side_rail.reading.places.open = on;
    }

    /// The user picked `path`. The workspace's own: as if nothing was.
    pub(super) fn rail_show(&mut self, path: String) {
        if !self.code_open() || !self.repo_listed(&path) {
            return;
        }
        let (own, over) = (self.rail_theirs(), self.rail_front());
        let places = &mut self.side_rail.reading.places;
        places.open = false;
        let kept = places.pick.take().is_some_and(|pick| pick.kept);
        if own.as_ref() != Some(&path) {
            places.pick = Some(Pick { path, kept, over });
        }
    }

    /// Let go, it stays until the next workspace.
    pub(super) fn rail_keep(&mut self, on: bool) {
        if let Some(pick) = self.side_rail.reading.places.pick.as_mut() {
            pick.kept = on;
        }
    }

    /// After every step: a pick gives way to another workspace's own checkout; the list's order is set as it opens.
    pub(super) fn settle_rail_places(&mut self) {
        let (theirs, front) = (self.rail_theirs(), self.rail_front());
        if let Some(pick) = self.side_rail.reading.places.pick.as_mut() {
            // The same one's checkout may move meanwhile (its agent's new worktree): not a change.
            let gives = theirs.is_some() && pick.over != front && !pick.kept;
            pick.over = front;
            if gives || self.rail_picked().is_none() {
                self.side_rail.reading.places.pick = None;
            }
        }
        let (seen, listed) = (self.code_open(), self.checkout_roots());
        let places = &mut self.side_rail.reading.places;
        places.open &= seen;
        places.lines.retain(|path, _| listed.contains(path));
        let was = std::mem::replace(&mut places.seen, seen);
        let shown = self.rail_places_shown();
        let opens = shown && self.side_rail.reading.places.order.is_empty();
        let order = if opens { self.rail_places_order() } else { Vec::new() };
        let places = &mut self.side_rail.reading.places;
        let had = places.order.len();
        if shown {
            let rows = order.into_iter().chain(listed.into_iter().map(|path| (Part::New, path)));
            for (part, path) in rows {
                // A folder listed twice is one row.
                if !places.order.iter().any(|(_, of)| *of == path) {
                    places.order.push((part, path));
                }
            }
        } else {
            places.order.clear();
        }
        if seen && !was || places.order.len() > had {
            places.asked += 1;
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
        let lines = Some(Lines { files, added: 5, removed: 2, cut: false });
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
        assert_eq!(m.rail_places().unwrap()[1].lines, Some(Lines { files: 2, added: 5, removed: 2, cut: false }));
        step(&mut m, Step::Show { path: "/w/a".into() });
        assert_eq!((shown(&m), m.rail_places()), (Some("/w/a"), None));
        step(&mut m, Step::Places { on: true });
        assert_eq!(names(&m), [row(Changes, "fix/b"), row(Changes, "web"), row(Repos, "app"), row(Rest, "fix/a")]);
        assert_eq!(m.rail_places_ask(), 2, "read again as it opens");
        // One listed meanwhile moves none.
        let repos = vec![repo("app", vec![tree("a"), tree("b"), tree("c")]), repo("web", vec![])];
        m.update(Action::SetRepos { repos }.sent_by(Origin::System));
        assert_eq!((names(&m)[4].clone(), m.rail_places_ask()), (row(New, "fix/c"), 3), "read too");
        // Out of sight, it is closed.
        m.update(Action::SideRail(Act::Code).sent_by(Origin::User));
        m.update(Action::SideRail(Act::Code).sent_by(Origin::User));
        assert_eq!((shown(&m), m.rail_places()), (Some("/w/a"), None));
        assert_eq!(m.rail_places_ask(), 4, "in sight again: read again");
    }

    /// A session in a terminal that waits for the user is first, as a task that does.
    #[test]
    fn a_checkout_whose_session_waits_for_the_user_is_first() {
        let mut m = backdrop();
        m.update(Action::RepoClick { path: "/w/b".into(), axis: crate::Axis::Right });
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::Kind::Terminal });
        let pane = m.focused.unwrap();
        let cwd = Some("/w/b/src".into());
        let terminals = vec![crate::model::TerminalInfo { pane, cwd, program: None, shell: None }];
        m.update(Action::SetTerminals { terminals, home: None }.sent_by(Origin::System));
        let waits = crate::sessions::InPane {
            pane,
            runner: "claude".into(),
            id: "c".into(),
            len: None,
            last_activity: Some(0),
            waits_for: Some(crate::sessions::WaitsFor::Permission),
            cwd: None,
            busy: false,
        };
        m.update(Action::SessionsInPanes { found: vec![waits] }.sent_by(Origin::System));
        step(&mut m, Step::Places { on: true });
        let first = m.rail_places().unwrap().remove(0);
        assert_eq!((first.part, &*first.path, first.dot.activity), (Part::Agents, "/w/b", Activity::NeedsYou));
    }

    /// With a second display a new task opens no city beside it: its code view open, closed or pinned to another
    /// checkout. With none (the display gone), one opens.
    #[test]
    fn a_new_task_opens_no_city_beside_it_while_there_is_a_side_rail() {
        let cities = |set: &dyn Fn(&mut Model)| {
            let mut m = backdrop();
            m.update(Action::RepoClick { path: "/code/app".into(), axis: crate::Axis::Right });
            set(&mut m);
            m.update(Action::OpenCompose { text: "fix it".into() });
            m.update(Action::ComposeEnter);
            m.panes.iter().filter(|pane| pane.kind == crate::Kind::City).count()
        };
        assert_eq!(cities(&|_| {}), 0);
        assert_eq!(cities(&|m| drop(m.update(Action::SideRail(Act::Code).sent_by(Origin::User)))), 0);
        let pinned = |m: &mut Model| {
            step(m, Step::Show { path: "/code/web".into() });
            step(m, Step::Keep { on: true });
        };
        assert_eq!(cities(&pinned), 0);
        let alone = |m: &mut Model| {
            let displays = m.displays[1..].to_vec();
            m.update(Action::SetDisplays { displays, main: Some("b".into()) }.sent_by(Origin::System));
            assert!(m.side_rail().is_none());
        };
        assert_eq!(cities(&alone), 1);
    }

    /// Its agent moved the front workspace's own checkout: the pick stays. A workspace of the same one is another.
    #[test]
    fn a_pick_stays_as_its_workspaces_checkout_moves_not_as_the_workspace_does() {
        let mut m = backdrop();
        let task = |m: &mut Model, title: &str| {
            let (assign, state) = (Default::default(), crate::tasks::State::Running);
            m.update(Action::TaskAdd { title: title.into(), priority: 3, state, tab: None, assign });
            let task = m.tasks.list.last_mut().unwrap();
            task.repo = Some("/code/app".into());
            task.id
        };
        let (one, two) = (task(&mut m, "one"), task(&mut m, "two"));
        let space = |m: &mut Model, id| m.update(Action::TaskTalk { id });
        space(&mut m, one);
        assert_eq!(shown(&m), Some("/code/app"));
        step(&mut m, Step::Show { path: "/w/b".into() });
        m.tasks.list.iter_mut().find(|t| t.id == one).unwrap().worktree = Some("/w/a".into());
        m.update(Action::Tick { now: 1 }.sent_by(Origin::System));
        assert_eq!((m.own_folder(At::Rail), shown(&m)), (Some("/w/a"), Some("/w/b")));
        m.tasks.list.iter_mut().find(|t| t.id == one).unwrap().worktree = None;
        m.update(Action::Tick { now: 2 }.sent_by(Origin::System));
        space(&mut m, two);
        assert_eq!(shown(&m), Some("/code/app"));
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
        assert_eq!(m.own_folder(At::Rail), Some("/code/app"), "Taloplex's window: as it was");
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
