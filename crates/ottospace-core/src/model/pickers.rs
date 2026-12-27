//! The new-task box's pickers, in its field's bottom edge: project (`#`), repository (`>`), machine
//! (`%`, once a worker is paired) and agent (`@`), each showing what ↵ will use. A click, or Tab and ⇧Tab, opens one's list; taking a
//! row is the picker's choice (`Picked`), kept off the line, so the line is only what is asked (typed
//! or spoken). A tag typed in the line still wins over its picker's; taking a row takes it out.
//! ⌥↵ on an agent makes it the default (`default_agent`), the user's act alone. The effort's (`!`)
//! shows beside the agent's while its runner and model take effort levels: `@claude@high` in the line.
//! Then the permission mode's (`?`), while its runner takes one: never typed, the user's alone.

use serde::Serialize;

use super::quick::PillKind;
use super::{Action, Effect, Model};
use crate::agents;
use crate::complete::{self, Dropdown, Row};
use crate::compose;
use crate::later::{CLOCKS, Clock};
use crate::runner::RunnerId;

/// Why a client's ⌥↵ in the agent list is refused: it writes the user's settings.
pub const DEFAULT_USERS: &str = "only the user sets the default agent";

/// What the pickers show: the project (none: untagged), where ↵ starts the agent (`app · main`, a
/// folder; none: the home folder), and the agent, `default` when it is `default_agent`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Choices {
    pub project: Option<String>,
    pub place: Option<String>,
    /// The machine's picker, while a worker is paired: its name, else `this Mac`.
    pub machine: Option<String>,
    pub agent: String,
    pub default: bool,
    /// The effort's picker, while it shows: `high effort`, `effort` (the CLI's own).
    pub effort: Option<String>,
    /// The permission mode's picker, while it shows: `plan`, `mode` (the CLI's own).
    pub permission: Option<String>,
    /// The clock's words: `now`, `at 22:00`. None: this instance keeps no `later.json` (another
    /// one read it).
    pub when: Option<String>,
}

/// The kind of a list's first row, the one that takes the choice back.
pub(super) const NONE: &str = "none";
/// The kind of a row of `>`'s that says which workspace, not which repository.
pub(super) const PLACE: &str = "place";
/// A checkout's row in where's Existing branch tab, by its branch; and the row over them, back to the repositories.
pub(super) const CHECKOUT: &str = "checkout";
/// A branch with no checkout: its worktree is made.
const BRANCH: &str = "branch";
pub const BACK: &str = "back";

/// The box's own menus, by their marks: + (`ADD`), the attachments' "+2", and "…" (`ComposeMore`).
pub const ADD_MENU: char = '+';
pub const ATTACHED_MENU: char = '&';
pub const MORE_MENU: char = '…';
const ADD: [&str; 3] = ["Attach a file", "Mark up a snapshot", "Write in your editor"];

/// A picker as the box's row draws it: what ↵ uses, and whether it is the user's choice (`set`), not the default.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shown {
    pub mark: char,
    pub label: String,
    pub set: bool,
    /// The agent's colour, a place in `theme::IDENTITY`.
    pub colour: Option<u8>,
    /// Where's badge.
    pub badge: Option<Badge>,
    /// The branch where's checkout is on, cut before its repository: `main` (its commit, when on none). None for a new one.
    pub branch: Option<String>,
}

/// What where's icon says: ↵ makes a branch, works on what a checkout has, or works in a folder of no repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Badge {
    NewBranch,
    Branch,
    Folder,
}

/// Where's list, by the box's choice: a new branch's repositories, or the checkouts there are of one, by branch
/// (`Repos`: choosing which one's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceTab {
    New,
    Checkouts,
    Repos,
}

/// What a box's task will point at, each with × to leave it out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attached {
    Pill(PillKind),
    Folder,
    Snapshot(u32),
    /// By its place in `compose_images`.
    Image(usize),
}

impl Attached {
    /// Its × as the shell names it, and its row in the list: never its words.
    pub fn id(&self) -> String {
        match self {
            Attached::Pill(PillKind::Meeting) => "pill:meeting".into(),
            Attached::Pill(PillKind::Transcript) => "pill:transcript".into(),
            Attached::Pill(PillKind::Front) => "pill:front".into(),
            Attached::Folder => "compose-folder-clear".into(),
            Attached::Snapshot(n) => format!("snapshot:{n}"),
            Attached::Image(n) => format!("compose-image:{n}"),
        }
    }
}

/// A `BRANCH` row's key: no checkout's path.
fn branch_key(branch: &str) -> String {
    format!("refs/heads/{branch}")
}

/// A `PLACE` row's name in `compose_picker`: a line break is in no repository's.
fn place_key(row: &Row) -> String {
    format!("\n{}", row.name)
}

const PICKER_NAMES: [(char, &str); 7] =
    [('>', "Where"), ('@', "Agent"), ('!', "Effort"), ('?', "Mode"), ('~', "When"), ('%', "Machine"), ('#', "Project")];

fn picker_name(mark: char) -> &'static str {
    PICKER_NAMES.iter().find(|(m, _)| *m == mark).map_or("", |(_, name)| name)
}

fn picker_mark(name: &str) -> Option<char> {
    PICKER_NAMES.iter().find(|(_, n)| *n == name).map(|(mark, _)| *mark)
}

/// The machine picker's first row.
const HERE: &str = "this Mac";

impl Model {
    /// The pickers the open box shows, in the order drawn, Tab's too. The quick note has no clock (its ↵ files it).
    pub fn compose_pickers(&self) -> Vec<char> {
        if self.compose.is_none() {
            return Vec::new();
        }
        // An agent's file is written in the agents folder: only the choice of its workspace.
        let place = self.compose_agent.is_none() || self.compose_where().is_some();
        // A time only where it can be kept: this instance holds later.json.
        let timed = self.later.read && self.quick.is_none();
        let shown = [
            ('>', place),
            ('@', true),
            ('!', !self.compose_efforts().is_empty()),
            ('?', self.compose_modes()),
            ('~', timed),
            // One picked and removed since still shows, to pick another.
            ('%', self.box_machines() || self.compose_picked.machine.is_some()),
            ('#', self.compose_offers_project()),
        ];
        shown.into_iter().filter(|(_, on)| *on).map(|(mark, _)| mark).collect()
    }

    /// Whether `agent` starts in a permission mode the user can pick: its runner takes one.
    pub(super) fn takes_mode(&self, agent: &str) -> bool {
        self.agent(agent).runner.is_some_and(|runner| runner.spec().terminal.mode_flag.is_some())
    }

    /// The box's agent takes a permission mode, or one its call has. A worker's task: its `Start` carries none.
    fn compose_modes(&self) -> bool {
        let Some(plan) = self.compose_plan().filter(|_| !self.box_sends()) else { return false };
        let called = || self.compose_draft().filter(|draft| self.box_calls(draft)).map(|draft| draft.agents);
        self.takes_mode(&plan.agent) || called().is_some_and(|all| all.iter().any(|(name, _)| self.takes_mode(name)))
    }

    /// The mode the box's own agent (a call's mediator) starts in. The user's own ↵ alone: a client's line never starts
    /// in a mode they picked.
    pub(super) fn chosen_permission(&self) -> Option<agents::Permission> {
        self.compose_picked.permission.filter(|_| {
            self.by_user && !self.box_sends() && self.compose_plan().is_some_and(|plan| self.takes_mode(&plan.agent))
        })
    }

    /// The effort levels the box's agent takes (`Models::levels`): none, no effort picker.
    pub(super) fn compose_efforts(&self) -> Vec<String> {
        let Some(plan) = self.compose_plan() else { return Vec::new() };
        let (default, models, saved) = (self.default_agent(), &self.models, &self.saved_agents);
        let launch = agents::launch(Some(&plan.agent), default, models, saved, String::new());
        launch.map(|launch| models.levels(launch.runner, launch.model.as_deref())).unwrap_or_default()
    }

    /// The level the box's task would start at: the line's or picked, its saved agent's, the worker's.
    fn compose_effort(&self, draft: &compose::Draft, agent: &str) -> Option<String> {
        let (default, effort) = (self.default_agent(), self.default_effort.as_deref());
        agents::effort(agent, draft.effort.as_deref(), default, effort, &self.models, &self.saved_agents)
    }

    /// What the pickers show, while the box has them.
    pub fn compose_choices(&self) -> Option<Choices> {
        let draft = self.compose_draft()?;
        let plan = self.compose_plan()?;
        let place = plan.dir.map(|dir| match plan.branch {
            Some(branch) => format!("{dir} · {branch}"),
            None => dir,
        });
        let default = plan.agent.eq_ignore_ascii_case(self.default_agent());
        let when = self.compose_pickers().contains(&'~').then(|| self.compose_picked.when.label(self.now, &self.zone));
        let effort = self.compose_pickers().contains(&'!').then(|| match self.compose_effort(&draft, &plan.agent) {
            Some(level) => format!("{level} effort"),
            None => "effort".into(),
        });
        let project = if self.quick.is_some() { self.quick_project() } else { draft.project };
        let machine = draft.machine.clone().unwrap_or_else(|| HERE.to_string());
        let machine = self.compose_pickers().contains(&'%').then_some(machine);
        let permission = self.compose_pickers().contains(&'?').then(|| match self.compose_picked.permission {
            Some(mode) => mode.label().into(),
            None => "mode".into(),
        });
        Some(Choices { project, place, machine, agent: plan.agent, default, effort, permission, when })
    }

    /// The box's row of pickers, in the order drawn: where, who, how hard, in which mode, when, on which machine, and
    /// a project once some task has one.
    pub fn compose_shown(&self) -> Vec<Shown> {
        let (Some(draft), Some(choices)) = (self.compose_draft(), self.compose_choices()) else { return Vec::new() };
        let one = |mark: char| -> Option<Shown> {
            let shown = |label: String, set: bool| Shown { mark, label, set, colour: None, badge: None, branch: None };
            Some(match mark {
                '>' => {
                    let (label, badge, branch) = self.place_shown(&draft);
                    Shown { badge, branch, ..shown(label, self.place_set(&draft)) }
                }
                '@' => {
                    let label = self.agent_label(&choices.agent);
                    let colour = self.shown_colour(&choices.agent);
                    Shown { colour, ..shown(label, !choices.default) }
                }
                '!' => shown(choices.effort.clone()?, draft.effort.is_some()),
                '?' => shown(choices.permission.clone()?, self.compose_picked.permission.is_some()),
                '~' => shown(choices.when.clone()?, self.compose_picked.when != Clock::Now),
                '%' => match &draft.machine {
                    Some(name) => shown(format!("on {name}"), true),
                    None => shown(HERE.into(), false),
                },
                _ => shown(choices.project.clone().unwrap_or_else(|| "no project".into()), choices.project.is_some()),
            })
        };
        self.compose_pickers().into_iter().filter_map(one).collect()
    }

    /// Where the task goes, its badge and its branch: `app` (a new branch), `app` on `main`, `~/notes/`; with no worktree
    /// to choose, `app · new workspace`, `new workspace`.
    fn place_shown(&self, draft: &compose::Draft) -> (String, Option<Badge>, Option<String>) {
        let choice = self.compose_worktree();
        let (dir, branch) = self.compose_plan().map_or((None, None), |plan| (plan.dir, plan.branch));
        // Both by the repository, also from a worktree of it: the branch says which checkout.
        match (&choice, &branch) {
            (Some(choice), _) if choice.there => {
                return (choice.repo.clone(), Some(Badge::Branch), Some(choice.branch.clone()));
            }
            (Some(choice), _) if choice.new => return (choice.repo.clone(), Some(Badge::NewBranch), None),
            (Some(choice), Some(_)) => return (choice.repo.clone(), Some(Badge::Branch), branch),
            // Nothing to choose, e.g. a routine's: the checkout its line names.
            (None, Some(_)) if self.compose_where().is_none() => {
                if let Some(dir) = dir {
                    return (self.repo_of(&dir).map_or(dir.clone(), str::to_string), Some(Badge::Branch), branch);
                }
            }
            _ => {}
        }
        let place = match () {
            // An agent's or routine's own folder is no choice to show.
            _ if self.compose_agent.is_some() || self.compose_routine && draft.repo.is_none() => None,
            _ if draft.machine.is_some() => Some(draft.repo.clone().unwrap_or_else(|| "pick a folder".into())),
            // With no place, a project's task works in its notes: said here alone, never in the state's plan.
            _ => dir.or_else(|| {
                draft.project.as_deref().and_then(|name| self.project_home(name)).map(|_| "its notes folder".into())
            }),
        };
        let folder = place.is_some() && branch.is_none() && draft.machine.is_none();
        let label = match (place, self.compose_where()) {
            (Some(place), Some(goes)) if choice.is_none() => format!("{place} · {goes}"),
            (Some(place), _) => place,
            (None, Some(goes)) => goes.into(),
            (None, None) => "no repository".into(),
        };
        (label, folder.then_some(Badge::Folder), None)
    }

    /// What picks the checkout at `path`: a repository's name, unless another has it too; else the path.
    pub(crate) fn place_key(&self, path: &str) -> String {
        let own = self.repos.iter().find(|repo| repo.path == path).map(|repo| &repo.name);
        let alone = |name: &&String| self.repo_names().filter(|(n, _)| n.eq_ignore_ascii_case(name)).count() == 1;
        own.filter(alone).map_or_else(|| path.to_string(), String::clone)
    }

    /// The box says where: a place or a machine chosen, or any `>word` in its line (a pick would remove it).
    pub(crate) fn compose_place_said(&self) -> bool {
        let tagged = self.compose_untagged('>').is_some_and(|text| self.compose_line() != Some(&text));
        tagged || self.compose_draft().is_some_and(|draft| draft.machine.is_some() || self.place_set(&draft))
    }

    /// Where it goes is the user's choice, not the box's default.
    fn place_set(&self, draft: &compose::Draft) -> bool {
        let stays = self.compose_where().is_some() && !self.compose_worktree;
        // One a machine fills in is not the user's.
        let named = draft.machine.is_none() && draft.repo.is_some() || self.compose_picked.repo.is_some();
        stays || named || self.compose_picked.no_repo || self.compose_folder().is_some()
    }

    /// The colour Agents gives it; none for a plain runner that is not the default.
    pub fn shown_colour(&self, name: &str) -> Option<u8> {
        let listed = self.is_saved(name) || name.eq_ignore_ascii_case(self.default_agent());
        let key = listed.then(|| self.agent_key(Some(name)))?;
        self.personas().into_iter().find(|p| p.key() == key).map(|p| p.colour)
    }

    /// An agent as the box names it: the default runner's is `worker`, as Agents lists it.
    pub fn agent_label(&self, name: &str) -> String {
        let worker = name.eq_ignore_ascii_case(self.default_agent()) && !self.is_saved(name);
        if worker { super::personas::WORKER.into() } else { name.into() }
    }

    /// The question an Esc asked, whose answer drops the captures: the box says it whatever its room.
    pub fn compose_asks(&self) -> Option<String> {
        self.capture.as_ref().filter(|draft| draft.asked)?;
        self.compose_tip()
    }

    /// What the box's task will point at, in the order drawn.
    pub fn compose_attached(&self) -> Vec<Attached> {
        if self.compose.is_none() {
            return Vec::new();
        }
        let pills = self.quick_pills().unwrap_or_default().iter().map(|pill| Attached::Pill(pill.kind()));
        let folder = self.compose_folder().map(|_| Attached::Folder);
        let snapshots = self.capture.iter().flat_map(|draft| &draft.materials).map(|m| Attached::Snapshot(m.n));
        let images = (0..self.compose_images().len()).map(Attached::Image);
        pills.chain(folder).chain(snapshots).chain(images).collect()
    }

    /// The heading over row `at` of the open list: the user's agents, then the runners alone.
    pub fn picker_heading(&self, menu: &Dropdown, at: usize) -> Option<String> {
        let row = menu.rows.get(at)?;
        let before = at.checked_sub(1).and_then(|at| menu.rows.get(at));
        match menu.mark {
            '@' => {
                let mine = |row: &Row| self.is_saved(&row.name) || row.name.eq_ignore_ascii_case(self.default_agent());
                match (before.map(mine), mine(row)) {
                    (None, true) => Some("Your agents".into()),
                    (None | Some(true), false) => Some("Without an agent's instructions".into()),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The box offers a project dropdown once some task has a project, or this one does.
    pub fn compose_offers_project(&self) -> bool {
        !self.project_names().is_empty() || self.compose_draft().is_some_and(|draft| draft.project.is_some())
    }

    /// The tab of where's list, while a worktree can be made: what the box's choice is. None: no tabs.
    pub fn where_tab(&self) -> Option<PlaceTab> {
        self.compose_worktree()?;
        Some(match self.compose_worktree {
            true => PlaceTab::New,
            false if self.compose_repos => PlaceTab::Repos,
            false => PlaceTab::Checkouts,
        })
    }

    /// The checkout the box's task works in, or its worktree is made from: the line's or picked, else the workspace's.
    fn place_checkout(&self) -> Option<String> {
        self.compose_repo().or_else(|| self.box_shared_place().0)
    }

    /// The checkouts of the box's repository, `(path, label)`: the workspace's first, then its own folder, then its
    /// worktrees. By branch; two on one label (detached at one commit), by path.
    fn tab_checkouts(&self) -> Vec<(String, String)> {
        let of = self.box_worktree().map(|made| made.repo);
        let Some(repo) = self.repos.iter().find(|repo| Some(&repo.path) == of.as_ref()) else { return Vec::new() };
        let own = (repo.path.as_str(), repo.branch.as_deref().unwrap_or(&repo.name));
        let mut all: Vec<_> =
            std::iter::once(own).chain(repo.worktrees.iter().map(|tree| (tree.path.as_str(), tree.label()))).collect();
        let here = self.box_shared_place().0;
        all.sort_by_key(|(path, _)| Some(*path) != here.as_deref());
        let twice = |label: &str| all.iter().filter(|(_, other)| *other == label).count() > 1;
        let short = |path: &str| super::short(self.home.as_deref(), path);
        let named = |&(path, label): &(&str, &str)| {
            (path.to_string(), if twice(label) { short(path) } else { label.to_string() })
        };
        all.iter().map(named).collect()
    }

    /// The key (`tab_rows`) of the row a tab's list opens on: the box's repository, or its checkout.
    fn tab_current(&self, tab: PlaceTab) -> Option<String> {
        if tab != PlaceTab::Checkouts {
            return self.box_worktree().map(|made| made.repo);
        }
        self.box_branch().map(branch_key).or_else(|| self.place_checkout())
    }

    /// Where's rows under its tabs, each with its key, as two may share a name: its path, `""` for none, `BACK`. The
    /// repositories, then none; or a repository's checkouts, by branch. ✓ on the box's own.
    fn tab_rows(&self) -> Vec<(String, Row)> {
        let Some((tab, choice)) = self.where_tab().zip(self.compose_worktree()) else { return Vec::new() };
        let current = self.tab_current(tab);
        let row = |kind: &'static str, key: &str, name: String, detail: &str| {
            let mark = if current.as_deref() == Some(key) { "✓ " } else { "" };
            (key.to_string(), Row { name, kind, detail: format!("{mark}{detail}"), matched: Vec::new() })
        };
        if tab != PlaceTab::Checkouts {
            let short = |path: &str| super::short(self.home.as_deref(), path);
            let repos = self.repos.iter().map(|r| row("repo", &r.path, r.name.clone(), &short(&r.path)));
            return repos.chain([row(NONE, "", "no repository".into(), "")]).collect();
        }
        let here = self.box_shared_place().0;
        let own = |path: &str| self.repos.iter().any(|repo| repo.path == path);
        let checkouts = self.tab_checkouts().into_iter().map(|(path, label)| {
            let what = match path.as_str() {
                path if Some(path) == here.as_deref() => "this checkout",
                path if own(path) => "main checkout",
                _ => "has a worktree",
            };
            row(CHECKOUT, &path, label, what)
        });
        // Then its other branches, latest first: one taken gets a worktree.
        let of = self.box_worktree().map(|made| made.repo).unwrap_or_default();
        let held = self.branches.iter().filter(|(repo, _)| *repo == of).flat_map(|(_, held)| held);
        let others = held.filter(|branch| !self.checked_out(&of, &branch.name)).map(|branch| {
            let what = match &branch.remote {
                Some(remote) => format!("from {remote} · makes a worktree"),
                None => "makes a worktree".into(),
            };
            row(BRANCH, &branch_key(&branch.name), branch.name.clone(), &what)
        });
        let back = row(BACK, BACK, choice.repo, "change repository");
        std::iter::once(back).chain(checkouts).chain(others).collect()
    }

    /// Row `index` of where's list under its tabs, taken.
    fn tab_take(&mut self, tab: PlaceTab, index: usize) {
        let Some((key, row)) = self.tab_rows().into_iter().nth(index) else { return };
        // Which checkout an agent works in is the user's alone, as `ComposeWorktree` is.
        if tab != PlaceTab::New && !self.by_user {
            (self.compose_picker, self.compose_repos) = (None, false);
            return;
        }
        if row.kind == BACK {
            (self.compose_picker, self.compose_repos) = (Some(('>', None)), true);
            return;
        }
        let of = self.box_worktree().map(|made| made.repo);
        let branch = (row.kind == BRANCH).then_some(row.name);
        let key = of.filter(|_| branch.is_some()).unwrap_or(key);
        // A repository by its name, unless another has it too: that one's, should this go. A branch's: always its path.
        let place = if branch.is_none() { self.place_key(&key) } else { key };
        self.compose_pick('>', (row.kind != NONE).then_some(place));
        self.compose_picked.branch = branch;
        // Another repository in Existing branch: its checkouts next, its own folder's chosen.
        if tab == PlaceTab::Repos && row.kind != NONE {
            self.compose_picker = Some(('>', None));
        }
    }

    /// The name a picker's list has highlighted at first: the line's own (`""` for its none row).
    fn picker_current(&self, mark: char) -> String {
        let draft = self.compose_draft();
        let draft = draft.as_ref();
        match mark {
            '#' if self.quick.is_some() => self.quick_project(),
            '#' => draft.and_then(|draft| draft.project.clone()),
            '>' => draft.and_then(|draft| draft.repo.clone()),
            '%' => draft.and_then(|draft| draft.machine.clone()),
            // None picked or typed is the none row.
            '!' => draft.and_then(|draft| draft.effort.clone()),
            '?' => self.compose_picked.permission.map(|mode| mode.label().into()),
            ADD_MENU | ATTACHED_MENU | MORE_MENU => None,
            // Now is the none row.
            '~' => Some(self.compose_picked.when).filter(|when| *when != Clock::Now).map(|when| when.name().into()),
            _ => Some(draft.and_then(|draft| draft.agent.clone()).unwrap_or_else(|| self.default_agent().into())),
        }
        .unwrap_or_default()
    }

    /// A picker's rows: for a project first "none" (a repository, last), which takes the choice back; the
    /// agent's default first, then each runner and its models, then the saved agents.
    pub(super) fn picker_rows(&self, mark: char) -> Vec<Row> {
        let row = |kind: &'static str, name: String, detail: String| Row { name, kind, detail, matched: Vec::new() };
        let none = |name: &str| row(NONE, name.into(), String::new());
        let home = self.home.as_deref();
        let named = |kind| self.candidates(mark).into_iter().map(move |c| row(kind, c.name, c.detail));
        match mark {
            '#' => {
                let mut rows: Vec<Row> = std::iter::once(none("no project"))
                    .chain(self.project_names().into_iter().map(|c| row(c.kind, c.name, c.detail)))
                    .collect();
                // A project typed that no task has yet: still the one chosen.
                let typed = self.picker_current('#');
                if !typed.is_empty() && !rows.iter().any(|row| row.name == typed) {
                    rows.push(row("project", typed, "new".into()));
                }
                rows
            }
            '%' => std::iter::once(none(HERE)).chain(named("machine")).collect(),
            // On a worker: its folders alone, always one.
            '>' if self.compose_draft().is_some_and(|draft| self.box_machine(&draft).is_some()) => {
                named("repo").collect()
            }
            '>' if self.where_tab().is_some() => self.tab_rows().into_iter().map(|(_, row)| row).collect(),
            // With no branch to choose: its own workspace or this one, the one it is marked (⌥⌘N goes to the
            // other), then the repositories, not their worktrees; one the line names is still the one chosen.
            '>' => {
                let mark = |new: bool| if new == self.compose_worktree { "✓" } else { "⌥⌘N" };
                let goes = self.compose_where().map(|_| [("new workspace", true), ("this workspace", false)]);
                let goes = goes.into_iter().flatten().map(|(name, new)| row(PLACE, name.into(), mark(new).into()));
                let mut rows: Vec<Row> = goes.collect();
                if self.compose_agent.is_some() {
                    return rows;
                }
                rows.extend(self.repos.iter().map(|r| row("repo", r.name.clone(), super::short(home, &r.path))));
                let typed = self.picker_current('>');
                let listed = |row: &Row| row.kind == "repo" && row.name.eq_ignore_ascii_case(&typed);
                if !typed.is_empty() && !rows.iter().any(listed) {
                    rows.push(row("repo", typed, "worktree".into()));
                }
                rows.push(none("no repository"));
                rows
            }
            // Its own first (the saved agent's or the worker's, or the CLI's), then each level.
            '!' => {
                let draft = self.compose_draft().unwrap_or_default();
                let agent = self.compose_plan().map(|plan| plan.agent).unwrap_or_default();
                let own = self.compose_effort(&compose::Draft { effort: None, ..draft }, &agent);
                let own = own.map_or_else(|| "default effort".into(), |level| format!("default · {level}"));
                let levels = self.compose_efforts().into_iter().map(|level| row("effort", level, String::new()));
                std::iter::once(none(&own)).chain(levels).collect()
            }
            '?' => {
                let modes = agents::Permission::ALL.map(|mode| row("mode", mode.label().into(), String::new()));
                std::iter::once(none("default mode")).chain(modes).collect()
            }
            // Now, then each time still ahead with its local time.
            '~' => {
                let (now, zone) = (self.now, self.zone);
                let at = |clock: Clock| clock.at(now, &zone).map(|at| crate::calendar::clock(at, zone.at(at)));
                let times = CLOCKS.into_iter().filter_map(|clock| Some(row("time", clock.name().into(), at(clock)?)));
                std::iter::once(none(Clock::Now.name())).chain(times).collect()
            }
            '@' => {
                let mut names = self.compose_picks().whos;
                // The saved agents, and a model typed that no list has: still the one chosen.
                let typed = self.picker_current('@');
                for name in self.known.names.agents.iter().chain([&typed]) {
                    if !names.iter().any(|seen| seen.eq_ignore_ascii_case(name)) {
                        names.push(name.clone());
                    }
                }
                // Only a name that reads back as the tag (no space in it).
                names.retain(|name| compose::taggable('@', name));
                let default = self.default_agent();
                // Personas first: the default, then the saved agents, then each runner and its models.
                let saved = |name: &String| self.is_saved(name);
                names.sort_by_key(|name| (!name.eq_ignore_ascii_case(default), !saved(name)));
                // The default is the worker, unless a saved agent is the default.
                let worker = if self.is_saved(default) { "default" } else { "worker · default" };
                let detail = |name: &str| match name.eq_ignore_ascii_case(default) {
                    true => worker.into(),
                    false => self.agent_kind(name),
                };
                names.into_iter().map(|name| row("agent", name.clone(), detail(&name))).collect()
            }
            ADD_MENU => {
                let keys = ["", "⌘⇧M", "⌃G"];
                ADD.into_iter().zip(keys).map(|(name, key)| row("add", name.into(), key.into())).collect()
            }
            ATTACHED_MENU => self.compose_attached().iter().map(|a| row("attached", a.id(), String::new())).collect(),
            // Each picker with no room, by name, and what it says now.
            MORE_MENU => {
                let over = |shown: &Shown| self.compose_over.contains(&shown.mark);
                let shown = self.compose_shown().into_iter().filter(over);
                shown
                    .map(|shown| {
                        // Its chip says `effort` or `mode` for the default: said twice here.
                        let label = if matches!((shown.mark, shown.label.as_str()), ('!', "effort") | ('?', "mode")) {
                            "default".into()
                        } else {
                            shown.label
                        };
                        row("picker", picker_name(shown.mark).into(), label)
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// The open picker's list: its rows, the one highlighted (that ↑ ↓ went to, else the line's
    /// own). `None`: no picker is open, or the line does not have the keyboard.
    pub fn picker_menu(&self) -> Option<Dropdown> {
        // Only a picker the box shows: the quick note has none.
        let (mark, moved) =
            self.compose_picker.as_ref().filter(|(mark, _)| self.composing() && self.picker_offered(*mark))?;
        if let Some(tab) = self.where_tab().filter(|_| *mark == '>') {
            let (keys, rows): (Vec<_>, Vec<_>) = self.tab_rows().into_iter().unzip();
            let at = |key: &String| keys.iter().position(|k| k == key);
            let current = self.tab_current(tab);
            let selected = moved.as_ref().and_then(at).or_else(|| current.as_ref().and_then(at)).or(Some(0));
            return Some(Dropdown {
                mark: *mark,
                typed: String::new(),
                start: 0,
                rows,
                selected,
                note: None,
                stale: false,
            });
        }
        let rows = self.picker_rows(*mark);
        let current = self.picker_current(*mark);
        // The row moved to by its exact name (`Foo` and `foo` are two projects); the line's own by
        // its name, then whatever its case.
        let named = |row: &Row| !matches!(row.kind, NONE | PLACE);
        let exact = |name: &str| rows.iter().position(|row| row.name == name && named(row));
        let alike = |name: &str| rows.iter().position(|row| row.name.eq_ignore_ascii_case(name) && named(row));
        // A workspace's row by a name no repository has (`place_key`).
        let place = |name: &str| rows.iter().position(|row| row.kind == PLACE && place_key(row) == name);
        let none = rows.iter().position(|row| row.kind == NONE);
        let mine = if current.is_empty() { none } else { exact(&current).or_else(|| alike(&current)) };
        let moved =
            moved.as_deref().map(|name| if name.is_empty() { none } else { place(name).or_else(|| exact(name)) });
        let selected = moved.flatten().or(mine).or((!rows.is_empty()).then_some(0));
        Some(Dropdown { mark: *mark, typed: String::new(), start: 0, rows, selected, note: None, stale: false })
    }

    /// Whether the box has a list for `mark`: a picker it shows, or a menu of its own with something in it.
    pub(crate) fn picker_offered(&self, mark: char) -> bool {
        match mark {
            ADD_MENU => self.compose.is_some(),
            ATTACHED_MENU => !self.compose_attached().is_empty(),
            MORE_MENU => self.compose_pickers().iter().any(|mark| self.compose_over.contains(mark)),
            _ => self.compose_pickers().contains(&mark),
        }
    }

    /// A click on "…": the pickers its row had no room for, as the page says (`marks`), in a list.
    pub(super) fn picker_more(&mut self, marks: Vec<char>) {
        let shown = self.compose_pickers();
        self.compose_over = marks.into_iter().filter(|mark| shown.contains(mark)).collect();
        self.picker_toggle(Some(MORE_MENU));
    }

    /// A click on a picker: its list opens, or closes if it is the one open. `None` closes any.
    pub(super) fn picker_toggle(&mut self, mark: Option<char>) {
        let open = self.compose_picker.as_ref().map(|(open, _)| *open);
        self.compose_repos = false;
        self.compose_picker = match mark {
            Some(mark) if self.composing() && self.picker_offered(mark) && open != Some(mark) => Some((mark, None)),
            _ => None,
        };
    }

    /// Tab (`delta` 1) or ⇧Tab (-1) with no tag to finish: the next picker's list, and after the
    /// last none (back to typing). One step, whatever the size of `delta`.
    pub(super) fn picker_step(&mut self, delta: i32) {
        let order = self.compose_pickers();
        if !self.composing() || order.is_empty() {
            return;
        }
        let at = self.compose_picker.as_ref().and_then(|(open, _)| order.iter().position(|mark| mark == open));
        // Positions 0..len are the pickers, len is the line.
        let len = order.len() as i32 + 1;
        let from = at.map_or(len - 1, |at| at as i32);
        let to = (from + delta.signum()).rem_euclid(len) as usize;
        (self.compose_picker, self.compose_repos) = (order.get(to).map(|mark| (*mark, None)), false);
    }

    /// ↑ or ↓ in the open list.
    pub(super) fn picker_move(&mut self, delta: i32) {
        let Some(menu) = self.picker_menu() else { return };
        let to = complete::moved(menu.selected, delta, menu.rows.len());
        // The none row by no name: a project may be called "no project".
        let name = to.and_then(|at| menu.rows.get(at)).map(|row| match row.kind {
            NONE => String::new(),
            PLACE => place_key(row),
            _ => row.name.clone(),
        });
        let tabs = menu.mark == '>' && self.where_tab().is_some();
        let key = to.filter(|_| tabs).and_then(|at| self.tab_rows().into_iter().nth(at)).map(|(key, _)| key);
        if let Some((_, moved)) = &mut self.compose_picker {
            *moved = key.or(name);
        }
    }

    /// Row `index` of the open list taken: the picker's choice (none: taken back), the list closed. Of
    /// the box's own menus: what the row does. An attachment's goes, and the list stays while any is left.
    pub(super) fn picker_take(&mut self, index: usize, effects: &mut Vec<Effect>) {
        let Some(menu) = self.picker_menu() else { return };
        let Some(row) = menu.rows.get(index) else { return };
        if let Some(tab) = self.where_tab().filter(|_| menu.mark == '>') {
            return self.tab_take(tab, index);
        }
        match (menu.mark, row.kind) {
            (_, PLACE) => {
                self.compose_picker = None;
                // The user's alone, as `ComposeWorktree` is.
                if !self.by_user {
                    return;
                }
                self.act(Action::ComposeWorktree { new: Some(row.name.starts_with("new")) }, effects);
            }
            (ADD_MENU, _) => {
                self.compose_picker = None;
                // Each is the user's alone, as its key is: a file panel, a capture, an editor.
                match index {
                    _ if !self.by_user => {}
                    0 => effects.push(Effect::ComposeFiles),
                    1 => self.act(Action::ComposePen, effects),
                    _ => self.act(Action::EditorOpen, effects),
                }
            }
            (ATTACHED_MENU, _) => {
                let Some(attached) = self.compose_attached().into_iter().nth(index) else { return };
                self.leave_out(attached, effects);
                self.compose_picker = (!self.compose_attached().is_empty()).then_some((ATTACHED_MENU, None));
            }
            (MORE_MENU, _) => {
                let mark = menu.rows.get(index).and_then(|row| picker_mark(&row.name));
                self.compose_picker = mark.map(|mark| (mark, None));
            }
            (mark, kind) => self.compose_pick(mark, (kind != NONE).then(|| row.name.clone())),
        }
    }

    /// × on an attachment: the user's alone, as each kind's own is.
    fn leave_out(&mut self, attached: Attached, effects: &mut Vec<Effect>) {
        if !self.by_user {
            return;
        }
        let action = match attached {
            Attached::Pill(kind) => Action::QuickPill { kind },
            Attached::Folder => Action::ComposeFolderClear,
            Attached::Snapshot(material) => Action::CaptureRemove { material },
            Attached::Image(n) => {
                let Some(image) = self.compose_images().get(n) else { return };
                Action::ImageRemove { id: image.id().into() }
            }
        };
        self.act(action, effects);
    }

    /// The short line at the box's right: a list's keys while one is open, else the one other thing ↵ can do.
    pub fn compose_tip(&self) -> Option<String> {
        let status = self.compose_status()?;
        let asks = self.capture.as_ref().is_some_and(|draft| draft.asked);
        if asks || self.picker_menu().is_some() || self.dropdown().is_some() {
            return Some(status);
        }
        let when = self.compose_picked.when;
        Some(match self.compose_plan()?.starts {
            _ if self.quick.is_some() => "⌘↵ starts it now".into(),
            false => "nothing starts".into(),
            true if when != Clock::Now => format!("starts {}", when.label(self.now, &self.zone)),
            true => "⌘⇧↵ for later".into(),
        })
    }

    /// Whether ⌥↵ would make the agent highlighted in the open list the default: a runner, or a
    /// runner and a model (a saved agent is never `default_agent`). Its name.
    pub fn picker_default(&self) -> Option<String> {
        let menu = self.picker_menu().filter(|menu| menu.mark == '@')?;
        let name = &menu.rows.get(menu.selected?)?.name;
        // A saved agent too, once its file names a runner: a default must start something.
        let built_in = RunnerId::named(name).is_some() || agents::typed(name).is_some();
        if built_in {
            return Some(name.clone());
        }
        // In small letters, as the settings take it: `Bob.md` is the default `bob`.
        let saved = self.is_saved(name) && self.agent(name).runner.is_some();
        Some(name.to_ascii_lowercase()).filter(|name| saved && agents::default_name(name))
    }

    /// ⌥↵ in the agent list: the highlighted agent becomes `default_agent`, written to the settings
    /// as the user's own act. The choice, and the line's `@agent`, go: the default needs none.
    pub(super) fn picker_make_default(&mut self, effects: &mut Vec<Effect>) {
        let Some(agent) = self.picker_default().filter(|_| self.by_user) else { return };
        self.compose_picker = None;
        self.compose_pick('@', None);
        if !self.default_agent().eq_ignore_ascii_case(&agent) {
            self.default_agent = Some(agent.clone());
            effects.push(Effect::SaveDefaultAgent { agent });
        }
    }
}
